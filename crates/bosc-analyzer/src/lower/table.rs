use bosc_ir::*;
use bosc_syntax::ast::*;
use crate::{
    AnalyzerError, SemanticAnalyzer, copy_bindings, expr_to_sql_fragment,
    parse_data_classification, property_text,
    script_pipeline::{compile_script, ScriptContext},
};
use super::{
    expr_to_sql_default, format_expr_dsl, sql_expr::lower_filter_to_sql,
    sift_index_columns, to_snake_case,
};
use std::collections::{HashMap, HashSet};

pub(super) fn lower_secondary_key(table_sql_name: &str, k: &KeyDef) -> IndexIR {
    let col_fields: Vec<String> = k.fields.iter().map(|f| to_snake_case(f)).collect();
    let idx_name = match &k.name {
        Some(custom) => to_snake_case(custom),
        None => format!("idx_{}_{}", table_sql_name, col_fields.join("_")),
    };
    IndexIR {
        name: idx_name,
        columns: col_fields,
        is_unique: k.unique,
        include_columns: Vec::new(),
    }
}

pub(super) fn merge_same_name_triggers(triggers: &mut Vec<TriggerIR>) {
    let mut merged: Vec<TriggerIR> = Vec::new();
    for trg in triggers.drain(..) {
        if let Some(existing) = merged.iter_mut().find(|t| t.name.eq_ignore_ascii_case(&trg.name)) {
            if let Some(src) = trg.script {
                match &mut existing.script {
                    Some(dst) => {
                        if !dst.contains(&src) {
                            dst.push('\n');
                            dst.push_str(&src);
                        }
                    }
                    None => existing.script = Some(src),
                }
            }
            existing.actions.extend(trg.actions);
        } else {
            merged.push(trg);
        }
    }
    *triggers = merged;
}

pub(super) fn record_lowering_error(
    first_fatal: &mut Option<AnalyzerError>,
    diags: &mut Vec<CompilerDiagnosticIR>,
    err: AnalyzerError,
    span: bosc_syntax::Span,
    fallback_len: usize,
) {
    let (code, hint) = match &err {
        AnalyzerError::UnknownType(_) => (
            diag_codes::UNKNOWN_FIELD_TYPE,
            Some("Check the field type spelling or declare the referenced Enum/CustomMetadata.".to_string()),
        ),
        AnalyzerError::InvalidProperty { .. } => (diag_codes::INVALID_PROPERTY_VALUE, None),
        AnalyzerError::InvalidTransition(_, _, _) => (diag_codes::INVALID_STATE_TRANSITION, None),
        AnalyzerError::TableNotFound(_) => (diag_codes::LOWER_ERROR, None),
    };
    let line = if span.line > 0 { span.line as usize } else { 1 };
    let column = if span.column > 0 { span.column as usize } else { 1 };
    diags.push(CompilerDiagnosticIR {
        severity: DiagnosticSeverity::Error,
        code: code.to_string(),
        message: err.to_string(),
        line,
        column,
        end_line: line,
        end_column: column + fallback_len.max(1),
        hint,
        ..Default::default()
    });
    if first_fatal.is_none() {
        *first_fatal = Some(err);
    }
}

pub(super) fn field_script_triggers_recovering(
    fields: &[FieldDef],
    first_fatal: &mut Option<AnalyzerError>,
    diags: &mut Vec<CompilerDiagnosticIR>,
) -> Vec<TriggerIR> {
    let mut triggers = Vec::new();
    for field in fields {
        for prop in &field.properties {
            if prop.name == "series" || prop.name == "numberSeries" {
                let Some(code) = property_text(&prop.value) else {
                    record_lowering_error(
                        first_fatal,
                        diags,
                        AnalyzerError::InvalidProperty {
                            owner: format!("field '{}'", field.name),
                            property: "series".to_string(),
                            reason: "expected the number series code, for example series = \"SO\"".to_string(),
                        },
                        field.span,
                        field.name.len(),
                    );
                    continue;
                };
                let escaped = code.replace('\\', "\\\\").replace('"', "\\\"");
                let name = &field.name;
                triggers.push(TriggerIR {
                    name: "onInsert".to_string(),
                    params: vec!["rec".to_string(), "ctx".to_string()],
                    actions: Vec::new(),
                    script: Some(format!(
                        "if (rec.{name} === undefined || rec.{name} === null || rec.{name} === \"\") {{ rec.{name} = ctx.noseries.next(\"{escaped}\"); }}"
                    )),
                    ..Default::default()
                });
            }
            if prop.name == "copyFrom" || prop.name == "copy_from" {
                let bindings = match copy_bindings(&prop.value) {
                    Ok(b) => b,
                    Err(reason) => {
                        record_lowering_error(
                            first_fatal,
                            diags,
                            AnalyzerError::InvalidProperty {
                                owner: format!("field '{}'", field.name),
                                property: "copyFrom".to_string(),
                                reason,
                            },
                            field.span,
                            field.name.len(),
                        );
                        continue;
                    }
                };
                if bindings.is_empty() {
                    continue;
                }
                let source_table = &bindings[0].source_table;
                if bindings.iter().any(|b| b.source_table != *source_table) {
                    record_lowering_error(
                        first_fatal,
                        diags,
                        AnalyzerError::InvalidProperty {
                            owner: format!("field '{}'", field.name),
                            property: "copyFrom".to_string(),
                            reason: "every copied field must come from the same table".to_string(),
                        },
                        field.span,
                        field.name.len(),
                    );
                    continue;
                }
                let fk = &field.name;
                let mut script = format!(
                    "const __bosSrc = {source_table}.get(rec.{fk});\nif (!__bosSrc) throw new Error(\"{source_table} '\" + rec.{fk} + \"' does not exist.\");\n"
                );
                for binding in &bindings {
                    script.push_str(&format!(
                        "rec.{} = __bosSrc.{};\n",
                        binding.target_field, binding.source_field
                    ));
                }
                triggers.push(TriggerIR {
                    name: format!("onValidate{}", field.name),
                    params: vec!["rec".to_string()],
                    actions: Vec::new(),
                    script: Some(script),
                    ..Default::default()
                });
            }
        }
    }
    triggers
}


fn compile_table_block(
    raw_source: Option<&String>,
    body_line: u32,
    body_column: u32,
    decs: &HashSet<String>,
    table_decimals: &HashMap<String, HashSet<String>>,
    script_diags: &mut Vec<CompilerDiagnosticIR>,
) -> (Option<String>, Vec<ActionIR>) {
    match raw_source {
        Some(s) => {
            let ctx = ScriptContext {
                decimal_fields: decs,
                table_decimal_catalog: Some(table_decimals),
                body_line,
                body_column,
                ..ScriptContext::plain(decs)
            };
            let compiled = compile_script(s, &ctx);
            script_diags.extend(compiled.diagnostics);
            (Some(compiled.javascript), compiled.actions)
        }
        None => (None, Vec::new()),
    }
}

impl SemanticAnalyzer {
    pub fn lower_table_extension(&self, ext: &TableExtDef) -> Result<TableExtensionIR, AnalyzerError> {
        let mut diags = Vec::new();
        let mut first_fatal = None;
        let ir = self.lower_table_extension_recovering(ext, &mut diags, &mut first_fatal);
        if let Some(err) = first_fatal {
            Err(err)
        } else {
            Ok(ir)
        }
    }

    pub(super) fn lower_table_extension_recovering(
        &self,
        ext: &TableExtDef,
        diags: &mut Vec<CompilerDiagnosticIR>,
        first_fatal: &mut Option<AnalyzerError>,
    ) -> TableExtensionIR {
        let mut added_columns = Vec::new();
        for f in &ext.fields {
            added_columns.push(self.lower_field_recovering(f, first_fatal, diags));
        }

        let target_sql_name = to_snake_case(&ext.target_table);
        let added_indexes: Vec<IndexIR> = ext
            .keys
            .iter()
            .map(|k| lower_secondary_key(&target_sql_name, k))
            .collect();

        TableExtensionIR {
            name: ext.name.clone(),
            package_name: self.package_name.clone(),
            target_table: ext.target_table.clone(),
            added_columns,
            added_indexes,
        }
    }

    pub fn lower_table_logic(&self, tl: &TableLogicDef) -> Result<TableLogicIR, AnalyzerError> {
        let empty_decs = HashMap::new();
        let mut diags = Vec::new();
        self.lower_table_logic_with_context(tl, &empty_decs, &mut diags)
    }

    pub(super) fn lower_table_logic_with_context(
        &self,
        tl: &TableLogicDef,
        table_decimals: &HashMap<String, HashSet<String>>,
        script_diags: &mut Vec<CompilerDiagnosticIR>,
    ) -> Result<TableLogicIR, AnalyzerError> {
        let sql_table_name = to_snake_case(&tl.target_table);
        let empty = HashSet::new();
        let decs = table_decimals
            .get(&tl.target_table.to_ascii_lowercase())
            .unwrap_or(&empty);

        let mut field_validations = Vec::new();
        for fv in &tl.field_validations {
            let script = fv
                .body
                .raw_source
                .as_ref()
                .map(|s| {
                    let ctx = ScriptContext {
                        table_decimal_catalog: Some(table_decimals),
                        body_line: fv.body.body_line,
                        body_column: fv.body.body_column,
                        ..ScriptContext::plain(decs)
                    };
                    let compiled = compile_script(s, &ctx);
                    script_diags.extend(compiled.diagnostics);
                    compiled.javascript
                })
                .unwrap_or_default();
            field_validations.push(FieldValidationIR {
                field_name: fv.field_name.clone(),
                param_name: fv.param_name.clone(),
                old_param_name: fv.old_param_name.clone(),
                script,
            });
        }

        let mut triggers = Vec::new();
        for trg in &tl.triggers {
            let (script, actions) = compile_table_block(
                trg.body.raw_source.as_ref(),
                trg.body.body_line,
                trg.body.body_column,
                decs,
                table_decimals,
                script_diags,
            );
            triggers.push(TriggerIR {
                name: trg.name.clone(),
                params: trg.params.clone(),
                actions,
                script,
                source_file: None,
                body_line: trg.body.body_line,
            });
        }

        let mut methods = Vec::new();
        for m in &tl.methods {
            let params = m.params.iter().map(|p| (p.name.clone(), p.param_type.clone())).collect();
            let (script, actions) = compile_table_block(
                m.body.raw_source.as_ref(),
                m.body.body_line,
                m.body.body_column,
                decs,
                table_decimals,
                script_diags,
            );
            methods.push(MethodIR {
                name: m.name.clone(),
                is_public: m.is_public,
                is_static: m.is_static,
                params,
                return_type: m.return_type.clone(),
                trigger_event: None,
                annotations: m.annotations.clone(),
                actions,
                script,
                is_pushdown: false,
                is_wasm: false,
                wasm_bytes: None,
                pushdown_body: Vec::new(),
                source_file: None,
                body_line: m.body.body_line,
                span: SourceSpanIR::new(m.span.line, m.span.column, m.span.line, m.span.column + m.name.len() as u32),
            });
        }

        Ok(TableLogicIR {
            name: tl.name.clone(),
            package_name: self.package_name.clone(),
            target_table: tl.target_table.clone(),
            sql_table_name,
            field_validations,
            triggers,
            methods,
        })
    }

    pub fn lower_table_logic_extension(&self, tle: &TableLogicExtDef) -> Result<TableLogicExtensionIR, AnalyzerError> {
        let empty_decs = HashMap::new();
        let mut diags = Vec::new();
        self.lower_table_logic_extension_with_context(tle, &empty_decs, &mut diags)
    }

    pub(super) fn lower_table_logic_extension_with_context(
        &self,
        tle: &TableLogicExtDef,
        table_decimals: &HashMap<String, HashSet<String>>,
        script_diags: &mut Vec<CompilerDiagnosticIR>,
    ) -> Result<TableLogicExtensionIR, AnalyzerError> {
        let sql_table_name = to_snake_case(&tle.target_table);
        let empty = HashSet::new();
        let decs = table_decimals
            .get(&tle.target_table.to_ascii_lowercase())
            .unwrap_or(&empty);

        let mut field_validations = Vec::new();
        for fv in &tle.field_validations {
            let script = fv
                .body
                .raw_source
                .as_ref()
                .map(|s| {
                    let ctx = ScriptContext {
                        table_decimal_catalog: Some(table_decimals),
                        body_line: fv.body.body_line,
                        body_column: fv.body.body_column,
                        ..ScriptContext::plain(decs)
                    };
                    let compiled = compile_script(s, &ctx);
                    script_diags.extend(compiled.diagnostics);
                    compiled.javascript
                })
                .unwrap_or_default();
            field_validations.push(FieldValidationIR {
                field_name: fv.field_name.clone(),
                param_name: fv.param_name.clone(),
                old_param_name: fv.old_param_name.clone(),
                script,
            });
        }

        let mut triggers = Vec::new();
        for trg in &tle.triggers {
            let (script, actions) = compile_table_block(
                trg.body.raw_source.as_ref(),
                trg.body.body_line,
                trg.body.body_column,
                decs,
                table_decimals,
                script_diags,
            );
            triggers.push(TriggerIR {
                name: trg.name.clone(),
                params: trg.params.clone(),
                actions,
                script,
                source_file: None,
                body_line: trg.body.body_line,
            });
        }

        let mut methods = Vec::new();
        for m in &tle.methods {
            let params = m.params.iter().map(|p| (p.name.clone(), p.param_type.clone())).collect();
            let (script, actions) = compile_table_block(
                m.body.raw_source.as_ref(),
                m.body.body_line,
                m.body.body_column,
                decs,
                table_decimals,
                script_diags,
            );
            methods.push(MethodIR {
                name: m.name.clone(),
                is_public: m.is_public,
                is_static: m.is_static,
                params,
                return_type: m.return_type.clone(),
                trigger_event: None,
                annotations: m.annotations.clone(),
                actions,
                script,
                is_pushdown: false,
                is_wasm: false,
                wasm_bytes: None,
                pushdown_body: Vec::new(),
                source_file: None,
                body_line: m.body.body_line,
                span: SourceSpanIR::new(m.span.line, m.span.column, m.span.line, m.span.column + m.name.len() as u32),
            });
        }

        Ok(TableLogicExtensionIR {
            name: tle.name.clone(),
            package_name: self.package_name.clone(),
            target_table: tle.target_table.clone(),
            sql_table_name,
            field_validations,
            triggers,
            methods,
        })
    }

    pub(super) fn lower_table_recovering(
        &self,
        t: &TableDef,
        script_diags: &mut Vec<CompilerDiagnosticIR>,
        first_fatal: &mut Option<AnalyzerError>,
    ) -> TableIR {
        let mut caption = t.name.clone();
        let mut table_type = TableTypeIR::Normal;
        let mut data_per_company = true;
        let mut on_delete = None;
        let mut renamed_from = None;
        let mut data_classification = None;

        for prop in &t.properties {
            match prop.name.as_str() {
                "caption" => {
                    if let Expr::StringLit(s) = &prop.value {
                        caption = s.clone();
                    }
                }
                "tableType" => {
                    if let Expr::Ident(tt) = &prop.value {
                        table_type = match tt.as_str() {
                            "Normal" => TableTypeIR::Normal,
                            "Document" => TableTypeIR::Document,
                            "Ledger" => TableTypeIR::Ledger,
                            "Temporal" => TableTypeIR::Temporal,
                            "Temporary" => TableTypeIR::Temporary,
                            "Virtual" => TableTypeIR::Virtual,
                            "Setup" => TableTypeIR::Setup,
                            _ => TableTypeIR::Normal,
                        };
                    }
                }
                "dataPerCompany" => {
                    if let Expr::BoolLit(b) = &prop.value {
                        data_per_company = *b;
                    }
                }
                "dataClassification" | "data_classification" => {
                    match parse_data_classification(&format!("table '{}'", t.name), &prop.value) {
                        Ok(dc) => data_classification = Some(dc),
                        Err(e) => record_lowering_error(first_fatal, script_diags, e, t.span, t.name.len()),
                    }
                }
                "onDelete" => {
                    if let Expr::Ident(od) = &prop.value {
                        on_delete = Some(od.clone());
                    } else if let Expr::StringLit(s) = &prop.value {
                        on_delete = Some(s.clone());
                    }
                }
                "renamedFrom" => {
                    if let Some(previous) = property_text(&prop.value) {
                        renamed_from = Some(to_snake_case(&previous));
                    } else {
                        record_lowering_error(
                            first_fatal,
                            script_diags,
                            AnalyzerError::InvalidProperty {
                                owner: format!("table '{}'", t.name),
                                property: "renamedFrom".to_string(),
                                reason: "expected the previous table name as a string".to_string(),
                            },
                            t.span,
                            t.name.len(),
                        );
                    }
                }
                _ => {}
            }
        }

        let sql_table_name = to_snake_case(&t.name);
        if renamed_from.as_deref() == Some(sql_table_name.as_str()) {
            renamed_from = None;
        }
        let mut columns = Vec::new();
        let mut flow_fields = Vec::new();

        for f in &t.fields {
            if let Some(computed) = &f.computed {
                let func = match computed.func {
                    AggregationFunc::Sum => FlowFieldFuncIR::Sum,
                    AggregationFunc::Average => FlowFieldFuncIR::Average,
                    AggregationFunc::Count => FlowFieldFuncIR::Count,
                    AggregationFunc::Min => FlowFieldFuncIR::Min,
                    AggregationFunc::Max => FlowFieldFuncIR::Max,
                    AggregationFunc::Lookup => FlowFieldFuncIR::Lookup,
                    AggregationFunc::Exist => FlowFieldFuncIR::Exist,
                };

                let target_table = to_snake_case(&computed.target_table);
                let target_col = computed.target_field.as_ref().map(|f| to_snake_case(f));

                let mut where_sql = match lower_filter_to_sql(&computed.filter, &target_table, &sql_table_name) {
                    Ok(sql) => sql,
                    Err(reason) => {
                        record_lowering_error(
                            first_fatal,
                            script_diags,
                            AnalyzerError::InvalidProperty {
                                owner: format!("FlowField '{}.{}'", t.name, f.name),
                                property: "computed".to_string(),
                                reason,
                            },
                            f.span,
                            f.name.len(),
                        );
                        continue;
                    }
                };
                // Keep FlowField aggregates company-scoped when the parent table is per-company.
                if data_per_company {
                    where_sql = format!(
                        "({}) AND \"{}\".\"_company_id\" = \"{}\".\"_company_id\"",
                        where_sql, target_table, sql_table_name
                    );
                }
                let index_columns = sift_index_columns(&computed.filter);
                let col_name = target_col.clone().unwrap_or_else(|| "amount".to_string());

                let subquery = match func {
                    FlowFieldFuncIR::Sum => format!(
                        "(SELECT COALESCE(SUM(\"{}\"), 0) FROM \"{}\" WHERE {})",
                        col_name, target_table, where_sql
                    ),
                    FlowFieldFuncIR::Average => format!(
                        "(SELECT COALESCE(AVG(\"{}\"), 0) FROM \"{}\" WHERE {})",
                        col_name, target_table, where_sql
                    ),
                    FlowFieldFuncIR::Count => format!(
                        "(SELECT COUNT(*) FROM \"{}\" WHERE {})",
                        target_table, where_sql
                    ),
                    FlowFieldFuncIR::Min => format!(
                        "(SELECT MIN(\"{}\") FROM \"{}\" WHERE {})",
                        col_name, target_table, where_sql
                    ),
                    FlowFieldFuncIR::Max => format!(
                        "(SELECT MAX(\"{}\") FROM \"{}\" WHERE {})",
                        col_name, target_table, where_sql
                    ),
                    FlowFieldFuncIR::Lookup => format!(
                        "(SELECT \"{}\" FROM \"{}\" WHERE {} LIMIT 1)",
                        col_name, target_table, where_sql
                    ),
                    FlowFieldFuncIR::Exist => format!(
                        "(SELECT EXISTS(SELECT 1 FROM \"{}\" WHERE {}))",
                        target_table, where_sql
                    ),
                };

                let filter_dsl = format_expr_dsl(&computed.filter);

                flow_fields.push(FlowFieldIR {
                    name: f.name.clone(),
                    func,
                    target_table: computed.target_table.clone(),
                    target_column: computed.target_field.clone(),
                    sql_subquery: subquery,
                    drill_down_page: None,
                    index_columns,
                    filter_dsl,
                    span: SourceSpanIR::new(f.span.line, f.span.column, f.span.line, f.span.column + f.name.len() as u32),
                });
            } else {
                columns.push(self.lower_field_recovering(f, first_fatal, script_diags));
            }
        }

        let indexes: Vec<IndexIR> = t
            .keys
            .iter()
            .map(|k| lower_secondary_key(&sql_table_name, k))
            .collect();

        let pk_cols: Vec<String> = t.primary_key.iter().map(|k| to_snake_case(k)).collect();
        for col in &mut columns {
            if pk_cols.iter().any(|pk| pk.eq_ignore_ascii_case(&col.sql_name) || pk.eq_ignore_ascii_case(&col.name)) {
                col.is_nullable = false;
                if pk_cols.len() == 1 {
                    col.is_unique = true;
                }
            }
        }

        let table_decs: HashSet<String> = columns
            .iter()
            .filter(|c| {
                let ty = c.sql_type.to_ascii_uppercase();
                ty.starts_with("NUMERIC") || ty.starts_with("DECIMAL")
            })
            .map(|c| c.name.clone())
            .collect();

        let mut triggers = Vec::new();
        let empty_catalog = HashMap::new();
        for trg in &t.triggers {
            let (script, actions) = compile_table_block(
                trg.body.raw_source.as_ref(),
                trg.body.body_line,
                trg.body.body_column,
                &table_decs,
                &empty_catalog,
                script_diags,
            );
            triggers.push(TriggerIR {
                name: trg.name.clone(),
                params: trg.params.clone(),
                actions,
                script,
                source_file: None,
                body_line: trg.body.body_line,
            });
        }
        for f in &t.fields {
            if let Some(ref vb) = f.validate_block {
                let trg_name = format!("onValidate_{}", to_snake_case(&f.name));
                let (script, actions) = compile_table_block(
                    vb.raw_source.as_ref(),
                    vb.body_line,
                    vb.body_column,
                    &table_decs,
                    &empty_catalog,
                    script_diags,
                );
                triggers.push(TriggerIR {
                    name: trg_name,
                    params: vec!["value".to_string()],
                    actions,
                    script,
                    source_file: None,
                    body_line: vb.body_line,
                });
            }
        }

        // Pass validate block check constraint (rendered below)
        triggers.extend(field_script_triggers_recovering(&t.fields, first_fatal, script_diags));
        merge_same_name_triggers(&mut triggers);

        let field_groups = t
            .field_groups
            .iter()
            .map(|fg| FieldGroupIR {
                name: fg.name.clone(),
                fields: fg.fields.iter().map(|f| to_snake_case(f)).collect(),
            })
            .collect();

        TableIR {
            name: t.name.clone(),
            sql_table_name,
            caption,
            table_type,
            data_per_company,
            columns,
            primary_key: t.primary_key.iter().map(|k| to_snake_case(k)).collect(),
            indexes,
            flow_fields,
            field_groups,
            triggers,
            check_constraints: Vec::new(),
            on_delete,
            renamed_from,
            data_classification,
        }
    }

    pub(super) fn lower_field(&self, f: &FieldDef) -> Result<ColumnIR, AnalyzerError> {
        let mut first_fatal = None;
        let mut diags = Vec::new();
        let col = self.lower_field_recovering(f, &mut first_fatal, &mut diags);
        if let Some(err) = first_fatal {
            Err(err)
        } else {
            Ok(col)
        }
    }

    pub(super) fn lower_field_recovering(
        &self,
        f: &FieldDef,
        first_fatal: &mut Option<AnalyzerError>,
        diags: &mut Vec<CompilerDiagnosticIR>,
    ) -> ColumnIR {
        let sql_name = to_snake_case(&f.name);
        let mut is_nullable = true;
        let mut is_unique = false;
        let mut caption = f.name.clone();
        let mut default_val = None;
        let mut foreign_key = None;
        let mut conditional_relation = Vec::new();
        let mut check_constraint = None;
        let mut formula = None;
        let mut on_delete_raw: Option<String> = None;
        let mut renamed_from = None;
        let mut data_classification = None;
        let owner = format!("field '{}'", f.name);

        if let Some(ref rel) = f.relation {
            match rel {
                TableRelationAST::Simple { target_table, target_column } => {
                    foreign_key = Some(ForeignKeyIR {
                        target_table: to_snake_case(target_table),
                        target_column: to_snake_case(target_column),
                        on_delete: "RESTRICT".to_string(),
                    });
                }
                TableRelationAST::Conditional(branches) => {
                    for b in branches {
                        conditional_relation.push(ConditionalRelationBranchIR {
                            condition: b.condition.clone(),
                            target_table: b.target_table.clone(),
                            target_column: b.target_column.clone(),
                            table_filter: b.table_filter.clone(),
                        });
                    }
                }
            }
        }

        for prop in &f.properties {
            match prop.name.as_str() {
                "notNull" => {
                    if let Expr::BoolLit(b) = &prop.value {
                        is_nullable = !b;
                    }
                }
                "unique" => {
                    if let Expr::BoolLit(b) = &prop.value {
                        is_unique = *b;
                    }
                }
                "caption" => {
                    if let Expr::StringLit(s) = &prop.value {
                        caption = s.clone();
                    }
                }
                "formula" => match expr_to_sql_fragment(&prop.value) {
                    Ok(sql) => formula = Some(sql),
                    Err(reason) => record_lowering_error(
                        first_fatal,
                        diags,
                        AnalyzerError::InvalidProperty {
                            owner: owner.clone(),
                            property: "formula".to_string(),
                            reason,
                        },
                        f.span,
                        f.name.len(),
                    ),
                },
                "default" => {
                    default_val = Some(expr_to_sql_default(&prop.value));
                }
                "check" | "validate" => match expr_to_sql_fragment(&prop.value) {
                    Ok(sql) => check_constraint = Some(sql),
                    Err(reason) => record_lowering_error(
                        first_fatal,
                        diags,
                        AnalyzerError::InvalidProperty {
                            owner: owner.clone(),
                            property: prop.name.clone(),
                            reason,
                        },
                        f.span,
                        f.name.len(),
                    ),
                },
                "relation" => {
                    if let Expr::MemberAccess { object, member } = &prop.value
                        && let Expr::Ident(tbl) = &**object
                    {
                        foreign_key = Some(ForeignKeyIR {
                            target_table: to_snake_case(tbl),
                            target_column: to_snake_case(member),
                            on_delete: "RESTRICT".to_string(),
                        });
                    } else {
                        record_lowering_error(
                            first_fatal,
                            diags,
                            AnalyzerError::InvalidProperty {
                                owner: owner.clone(),
                                property: "relation".to_string(),
                                reason: "expected `Table.field`, for example `relation: Customer.no`".to_string(),
                            },
                            f.span,
                            f.name.len(),
                        );
                    }
                }
                "onDelete" => match property_text(&prop.value) {
                    Some(t) => on_delete_raw = Some(t),
                    None => record_lowering_error(
                        first_fatal,
                        diags,
                        AnalyzerError::InvalidProperty {
                            owner: owner.clone(),
                            property: "onDelete".to_string(),
                            reason: "expected one of restrict, cascade, setNull, noAction".to_string(),
                        },
                        f.span,
                        f.name.len(),
                    ),
                },
                "renamedFrom" => match property_text(&prop.value) {
                    Some(previous) => renamed_from = Some(to_snake_case(&previous)),
                    None => record_lowering_error(
                        first_fatal,
                        diags,
                        AnalyzerError::InvalidProperty {
                            owner: owner.clone(),
                            property: "renamedFrom".to_string(),
                            reason: "expected the previous field name as a string".to_string(),
                        },
                        f.span,
                        f.name.len(),
                    ),
                },
                "dataClassification" | "data_classification" => {
                    match parse_data_classification(&owner, &prop.value) {
                        Ok(dc) => data_classification = Some(dc),
                        Err(e) => record_lowering_error(first_fatal, diags, e, f.span, f.name.len()),
                    }
                }
                _ => {}
            }
        }

        if let Some(raw) = on_delete_raw {
            if let Some(fk) = foreign_key.as_mut() {
                if let Some(action) = ForeignKeyIR::normalize_on_delete(&raw) {
                    if action == "SET NULL" && !is_nullable {
                        record_lowering_error(
                            first_fatal,
                            diags,
                            AnalyzerError::InvalidProperty {
                                owner: owner.clone(),
                                property: "onDelete".to_string(),
                                reason: "setNull cannot be used on a notNull field".to_string(),
                            },
                            f.span,
                            f.name.len(),
                        );
                    } else {
                        fk.on_delete = action.to_string();
                    }
                } else {
                    record_lowering_error(
                        first_fatal,
                        diags,
                        AnalyzerError::InvalidProperty {
                            owner: owner.clone(),
                            property: "onDelete".to_string(),
                            reason: format!("'{raw}' is not one of restrict, cascade, setNull, noAction"),
                        },
                        f.span,
                        f.name.len(),
                    );
                }
            } else {
                record_lowering_error(
                    first_fatal,
                    diags,
                    AnalyzerError::InvalidProperty {
                        owner: owner.clone(),
                        property: "onDelete".to_string(),
                        reason: "only valid together with a `relation`".to_string(),
                    },
                    f.span,
                    f.name.len(),
                );
            }
        }
        if renamed_from.as_deref() == Some(sql_name.as_str()) {
            renamed_from = None;
        }

        let sql_type = match &f.field_type {
            FieldType::UUID => "UUID".to_string(),
            FieldType::String(len) => match len {
                Some(l) => format!("VARCHAR({})", l),
                None => "TEXT".to_string(),
            },
            FieldType::Integer => "INTEGER".to_string(),
            FieldType::BigInt => "BIGINT".to_string(),
            FieldType::Decimal(p, s) => format!("NUMERIC({}, {})", p, s),
            FieldType::Boolean => "BOOLEAN".to_string(),
            FieldType::Date => "DATE".to_string(),
            FieldType::DateTime => "TIMESTAMPTZ".to_string(),
            FieldType::Enum(_) => "VARCHAR(50)".to_string(),
            FieldType::Json => "JSONB".to_string(),
            FieldType::Blob => "BYTEA".to_string(),
            FieldType::FlowFilter(_) => "VARCHAR(100)".to_string(),
            FieldType::Code(len) => format!("VARCHAR({})", len.unwrap_or(20)),
            FieldType::Name(len) => format!("VARCHAR({})", len.unwrap_or(100)),
            FieldType::Description(len) => format!("VARCHAR({})", len.unwrap_or(250)),
            FieldType::Money(_) => "NUMERIC(38, 2)".to_string(),
            FieldType::Amount(_) => "NUMERIC(38, 4)".to_string(),
            FieldType::UnitPrice => "NUMERIC(38, 6)".to_string(),
            FieldType::Quantity(_) => "NUMERIC(38, 4)".to_string(),
            FieldType::Percent => "NUMERIC(7, 4)".to_string(),
            FieldType::Email => "VARCHAR(254)".to_string(),
            FieldType::Phone => "VARCHAR(30)".to_string(),
            FieldType::Url => "VARCHAR(500)".to_string(),
            FieldType::Secret | FieldType::PasswordHash => "VARCHAR(255)".to_string(),
            FieldType::IpAddress => "VARCHAR(45)".to_string(),
            FieldType::Hash256 => "VARCHAR(64)".to_string(),
            FieldType::Id => "UUID".to_string(),
            FieldType::PostingDate => "DATE".to_string(),
            FieldType::CreatedAt | FieldType::UpdatedAt => "TIMESTAMPTZ".to_string(),
            FieldType::DurationMinutes | FieldType::Rating(_) | FieldType::IntegerRange(_, _) => "INTEGER".to_string(),
            FieldType::Custom(c) => c.clone(),
        };

        let data_type = Some(format!("{}", f.field_type));

        // Pushdown synthesis for declarative validate blocks and imperative guard checks
        if check_constraint.is_none()
            && let Some(ref vb) = f.validate_block
            && let Some(ref raw) = vb.raw_source
        {
            let empty_decs = HashSet::new();
            let ctx = ScriptContext {
                check_column_sql_name: Some(&sql_name),
                body_line: vb.body_line,
                body_column: vb.body_column,
                ..ScriptContext::plain(&empty_decs)
            };
            check_constraint = compile_script(raw, &ctx).check_sql;
        }

        ColumnIR {
            name: f.name.clone(),
            sql_name,
            sql_type,
            data_type,
            is_nullable,
            is_unique,
            default_val,
            caption,
            foreign_key,
            conditional_relation,
            check_constraint,
            formula,
            renamed_from,
            data_classification,
        }
    }


}
