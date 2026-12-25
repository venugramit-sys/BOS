use std::collections::{BTreeMap, HashMap, HashSet};
use bosc_ir::*;
use bosc_syntax::ast::*;
use crate::script_pipeline::{compile_script, ScriptContext};
use crate::{AnalyzerError, SemanticAnalyzer, page_lower, property_text};
use super::{
    format_expr,
    sql_expr::{
        generate_query_sql, lower_expr_to_sql_filter, lower_query_expr_to_sql,
        lower_view_select_expr,
    },
    to_snake_case,
};

impl SemanticAnalyzer {
    pub(super) fn lower_job(&self, job: &JobDef) -> JobIR {
        JobIR {
            name: job.name.clone(),
            description: job.description.clone(),
            cron: job.cron.clone(),
            codeunit: job.codeunit.clone(),
            procedure: job.procedure.clone(),
            timeout_seconds: job.timeout_seconds,
            enabled: job.enabled,
            parameters: serde_json::to_value(&job.parameters).unwrap_or(serde_json::json!([])),
            next_run_at: None,
        }
    }

    pub(super) fn lower_wasm_plugin(&self, plugin: &WasmPluginDef) -> WasmPluginIR {
        WasmPluginIR {
            name: plugin.name.clone(),
            description: plugin.description.clone(),
            path: plugin.path.clone(),
            memory_limit_mb: plugin.memory_limit_mb,
            allowed_hosts: plugin.allowed_hosts.clone(),
            exports: plugin.exports.clone(),
        }
    }


    pub(super) fn lower_enum(&self, e: &EnumDef) -> Result<EnumIR, AnalyzerError> {
        let mut members = Vec::new();
        for m in &e.members {
            members.push(EnumMemberIR {
                name: m.name.clone(),
                bound_codeunit: m.bound_codeunit.clone(),
            });
        }
        Ok(EnumIR {
            name: e.name.clone(),
            implements_interface: e.implements_interface.clone(),
            members,
        })
    }

    pub fn lower_enum_extension(&self, ee: &EnumExtDef) -> Result<EnumExtensionIR, AnalyzerError> {
        let mut members = Vec::new();
        for m in &ee.members {
            members.push(EnumMemberIR {
                name: m.name.clone(),
                bound_codeunit: m.bound_codeunit.clone(),
            });
        }
        Ok(EnumExtensionIR {
            name: ee.name.clone(),
            package_name: self.package_name.clone(),
            target_enum: ee.target_enum.clone(),
            members,
        })
    }

    pub fn lower_permission_set(&self, ps: &PermissionSetDef) -> Result<PermissionSetIR, AnalyzerError> {
        let mut caption = None;
        for prop in &ps.properties {
            if prop.name.eq_ignore_ascii_case("caption") {
                caption = Some(format_expr(&prop.value));
            }
        }

        let mut permissions = Vec::new();
        for perm in &ps.permissions {
            let sql_table_name = to_snake_case(&perm.table_name);
            let mut can_read = false;
            let mut can_insert = false;
            let mut can_modify = false;
            let mut can_delete = false;

            for action in &perm.actions {
                match action {
                    PermissionAction::Read => can_read = true,
                    PermissionAction::Insert => can_insert = true,
                    PermissionAction::Modify => can_modify = true,
                    PermissionAction::Delete => can_delete = true,
                }
            }

            let row_filter = perm.row_filter.as_ref().map(|f| lower_expr_to_sql_filter(f, &sql_table_name));
            let exclude_fields = perm.exclude_fields.iter().map(|f| to_snake_case(f)).collect();

            permissions.push(TablePermissionIR {
                table_name: perm.table_name.clone(),
                sql_table_name,
                can_read,
                can_insert,
                can_modify,
                can_delete,
                row_filter,
                exclude_fields,
            });
        }

        Ok(PermissionSetIR {
            name: ps.name.clone(),
            caption,
            permissions,
            execute: ps.execute.clone(),
            span: SourceSpanIR::new(ps.span.line, ps.span.column, ps.span.line, ps.span.column + ps.name.len() as u32),
        })
    }

    pub fn lower_view(&self, v: &ViewDef) -> Result<ViewIR, AnalyzerError> {
        let sql_view_name = to_snake_case(&v.name);
        let mut is_materialized = false;
        let mut refresh_interval = None;

        for prop in &v.properties {
            if prop.name.eq_ignore_ascii_case("materialized") {
                if let Expr::BoolLit(b) = prop.value {
                    is_materialized = b;
                }
            } else if prop.name.eq_ignore_ascii_case("refreshInterval") {
                refresh_interval = Some(format_expr(&prop.value));
            }
        }

        let mut select_fields = Vec::new();
        for sf in &v.select_fields {
            select_fields.push(ViewSelectFieldIR {
                expr: lower_view_select_expr(&sf.field_expr),
                alias: sf.alias.as_ref().map(|a| to_snake_case(a)),
            });
        }

        let src_table = to_snake_case(&v.source_table);
        let mut joins = Vec::new();
        for j in &v.joins {
            joins.push(ViewJoinIR {
                join_type: match j.join_type {
                    JoinType::Left => "LEFT".to_string(),
                    JoinType::Inner => "INNER".to_string(),
                },
                target_table: to_snake_case(&j.target_table),
                alias: j.alias.as_ref().map(|a| to_snake_case(a)),
                condition: lower_expr_to_sql_filter(&j.condition, &to_snake_case(&j.target_table)),
            });
        }

        let where_clause = v.where_filter.as_ref().map(|f| lower_expr_to_sql_filter(f, &src_table));

        Ok(ViewIR {
            name: v.name.clone(),
            sql_view_name,
            is_materialized,
            refresh_interval,
            select_fields,
            source_table: to_snake_case(&v.source_table),
            joins,
            where_clause,
        })
    }

    pub fn lower_query(&self, q: &QueryDef) -> Result<QueryIR, AnalyzerError> {
        let mut caption = None;
        for prop in &q.properties {
            if prop.name.eq_ignore_ascii_case("caption") {
                caption = Some(format_expr(&prop.value));
            }
        }

        let mut elements = Vec::new();
        for elem in &q.elements {
            elements.push(self.lower_dataitem(elem)?);
        }

        let mut order_by = Vec::new();
        for ord in &q.order_by {
            order_by.push((ord.column.clone(), ord.ascending));
        }

        let having = q.having.as_ref().map(|h| lower_query_expr_to_sql(h, ""));

        // Synthesize full SQL query string
        let sql_query = generate_query_sql(&elements, &q.group_by, having.as_deref(), &order_by);

        Ok(QueryIR {
            name: q.name.clone(),
            caption,
            elements,
            group_by: q.group_by.clone(),
            having,
            order_by,
            sql_query,
        })
    }

    pub(super) fn lower_dataitem(&self, di: &DataItemDef) -> Result<DataItemIR, AnalyzerError> {
        let mut columns = Vec::new();
        for col in &di.columns {
            columns.push(QueryColumnIR {
                name: col.name.clone(),
                source_field: to_snake_case(&col.source_field),
                aggregation: col.aggregation.as_ref().map(|a| match a {
                    AggregationFunc::Sum => "SUM".to_string(),
                    AggregationFunc::Average => "AVG".to_string(),
                    AggregationFunc::Count => "COUNT".to_string(),
                    AggregationFunc::Min => "MIN".to_string(),
                    AggregationFunc::Max => "MAX".to_string(),
                    _ => "SUM".to_string(),
                }),
            });
        }

        let mut child_dataitems = Vec::new();
        for child in &di.data_items {
            child_dataitems.push(self.lower_dataitem(child)?);
        }

        Ok(DataItemIR {
            name: di.name.clone(),
            table_name: to_snake_case(&di.table_name),
            columns,
            filter: di.filter.as_ref().map(|f| lower_query_expr_to_sql(f, &di.name)),
            join_type: di.join_type.map(|j| match j {
                JoinType::Left => "LEFT JOIN".to_string(),
                JoinType::Inner => "INNER JOIN".to_string(),
            }),
            join_condition: di.join_condition.as_ref().map(|c| lower_query_expr_to_sql(c, &di.name)),
            data_items: child_dataitems,
        })
    }

    pub fn lower_page(&self, p: &PageDef) -> Result<PageIR, AnalyzerError> {
        Ok(page_lower::lower_page(p))
    }

    pub(super) fn lower_page_with_context(
        &self,
        p: &PageDef,
        table_decimals: &HashMap<String, HashSet<String>>,
        script_diags: &mut Vec<CompilerDiagnosticIR>,
    ) -> PageIR {
        page_lower::lower_page_with_context(p, table_decimals, script_diags)
    }

    pub fn lower_page_extension(&self, pe: &PageExtDef) -> Result<PageExtensionIR, AnalyzerError> {
        Ok(page_lower::lower_page_extension(pe))
    }

    pub(super) fn lower_page_extension_with_context(
        &self,
        pe: &PageExtDef,
        decs: &HashSet<String>,
        script_diags: &mut Vec<CompilerDiagnosticIR>,
    ) -> PageExtensionIR {
        page_lower::lower_page_extension_with_context(pe, decs, script_diags)
    }
    pub fn lower_menu(&self, m: &MenuDef) -> MenuIR {
        let mut label = None;
        let mut role = None;
        for prop in &m.properties {
            match prop.name.as_str() {
                "caption" | "label" => label = property_text(&prop.value),
                "role" => role = property_text(&prop.value),
                _ => {}
            }
        }
        MenuIR {
            name: m.name.clone(),
            label,
            role,
            items: m.items.iter().map(|it| self.lower_menu_item(it)).collect(),
        }
    }

    pub(super) fn lower_menu_item(&self, item: &MenuItemDef) -> MenuItemIR {
        let mut label = None;
        let mut icon = None;
        let mut page = None;
        let mut action = None;
        let mut codeunit = None;
        let mut method = None;
        let mut target_type = None;
        let mut action_script = None;
        let mut shortcut = None;
        let mut badge_field = None;
        for prop in &item.properties {
            match prop.name.as_str() {
                "caption" | "label" => label = property_text(&prop.value),
                "icon" => icon = property_text(&prop.value),
                "page" => page = property_text(&prop.value),
                "action" => action = property_text(&prop.value),
                "codeunit" => codeunit = property_text(&prop.value),
                "method" => method = property_text(&prop.value),
                "targetType" | "target_type" => target_type = property_text(&prop.value),
                "actionScript" | "action_script" => action_script = property_text(&prop.value),
                "shortcut" | "shortcutKey" => shortcut = property_text(&prop.value),
                "badge" | "badgeField" => badge_field = property_text(&prop.value),
                _ => {}
            }
        }
        MenuItemIR {
            name: item.name.clone(),
            label,
            icon,
            target_type,
            page,
            codeunit,
            method,
            action_script,
            action,
            shortcut,
            badge_field,
            items: item.items.iter().map(|ch| self.lower_menu_item(ch)).collect(),
            ..Default::default()
        }
    }

    pub(super) fn lower_report_parameter(&self, p: &ReportParameterDef) -> ReportParameterIR {
        let mut caption = None;
        let mut default_value = None;
        let mut required = false;
        let mut lookup_table = None;

        for prop in &p.properties {
            match prop.name.as_str() {
                "caption" => caption = property_text(&prop.value),
                "default" => default_value = property_text(&prop.value),
                "required" => {
                    required = match &prop.value {
                        Expr::BoolLit(b) => *b,
                        _ => false,
                    };
                }
                "lookup" | "lookupTable" => lookup_table = property_text(&prop.value),
                _ => {}
            }
        }

        ReportParameterIR {
            name: p.name.clone(),
            data_type: p.data_type.clone(),
            caption,
            default_value,
            required,
            lookup_table,
            ..Default::default()
        }
    }

    pub(super) fn lower_report_column(&self, c: &ReportColumnDef) -> ReportColumnIR {
        let mut caption = None;
        let mut include_caption = false;
        let mut aggregate = None;

        for prop in &c.properties {
            match prop.name.as_str() {
                "caption" => caption = property_text(&prop.value),
                "includeCaption" => {
                    include_caption = match &prop.value {
                        Expr::BoolLit(b) => *b,
                        _ => false,
                    };
                }
                "aggregate" => {
                    if let Some(s) = property_text(&prop.value) {
                        aggregate = match s.to_ascii_lowercase().as_str() {
                            "sum" => Some(ReportAggregateFunc::Sum),
                            "count" => Some(ReportAggregateFunc::Count),
                            "countdistinct" => Some(ReportAggregateFunc::CountDistinct),
                            "avg" => Some(ReportAggregateFunc::Avg),
                            "min" => Some(ReportAggregateFunc::Min),
                            "max" => Some(ReportAggregateFunc::Max),
                            _ => None,
                        };
                    }
                }
                _ => {}
            }
        }

        ReportColumnIR {
            name: c.name.clone(),
            source_expr: c.source_expr.clone(),
            caption,
            include_caption,
            aggregate,
            ..Default::default()
        }
    }

    pub(super) fn lower_report_data_source(&self, ds: &ReportDataSourceDef) -> ReportDataSourceIR {
        ReportDataSourceIR {
            name: ds.name.clone(),
            source_type: ReportDataSourceType::parse(&ds.source_type),
            source_name: ds.source_name.clone(),
            columns: ds.columns.iter().map(|c| self.lower_report_column(c)).collect(),
            span: SourceSpanIR::new(ds.span.line, ds.span.column, ds.span.line, ds.span.column + ds.name.len() as u32),
            ..Default::default()
        }
    }

    pub(super) fn lower_report_data_item(
        &self,
        di: &ReportDataItemDef,
        table_decimals: &HashMap<String, HashSet<String>>,
        script_diags: &mut Vec<CompilerDiagnosticIR>,
    ) -> ReportDataItemIR {
        let mut link = None;
        let mut where_clause = None;
        let mut request_filter_fields = Vec::new();
        let empty = HashSet::new();
        let decs = table_decimals
            .get(&di.source_name.to_ascii_lowercase())
            .unwrap_or(&empty);

        for prop in &di.properties {
            match prop.name.as_str() {
                "link" => link = property_text(&prop.value),
                "where" => where_clause = property_text(&prop.value),
                "requestFilterFields" | "request_filter_fields" => {
                    match &prop.value {
                        Expr::ArrayLit(items) => {
                            for item in items {
                                if let Some(s) = property_text(item) {
                                    request_filter_fields.push(s);
                                }
                            }
                        }
                        _ => {
                            if let Some(s) = property_text(&prop.value) {
                                request_filter_fields.push(s);
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        let mut triggers = Vec::new();
        for trg in &di.triggers {
            let (script, actions) = match trg.body.raw_source.as_ref() {
                Some(s) => {
                    let ctx = ScriptContext {
                        body_line: trg.body.body_line,
                        body_column: trg.body.body_column,
                        ..ScriptContext::plain(decs)
                    };
                    let compiled = compile_script(s, &ctx);
                    script_diags.extend(compiled.diagnostics);
                    (Some(compiled.javascript), compiled.actions)
                }
                None => (None, Vec::new()),
            };
            triggers.push(TriggerIR {
                name: trg.name.clone(),
                params: trg.params.clone(),
                actions,
                script,
                source_file: None,
                body_line: trg.body.body_line,
            });
        }

        ReportDataItemIR {
            name: di.name.clone(),
            source_type: ReportDataSourceType::parse(&di.source_type),
            source_name: di.source_name.clone(),
            link,
            where_clause,
            request_filter_fields,
            columns: di.columns.iter().map(|c| self.lower_report_column(c)).collect(),
            data_items: di
                .data_items
                .iter()
                .map(|ch| self.lower_report_data_item(ch, table_decimals, script_diags))
                .collect(),
            triggers,
            span: SourceSpanIR::new(di.span.line, di.span.column, di.span.line, di.span.column + di.name.len() as u32),
            ..Default::default()
        }
    }

    fn lower_report_control(&self, c: &ReportControlDef, band_idx: usize, ctrl_idx: usize) -> ReportControlIR {
        let mut x = String::new();
        let mut y = String::new();
        let mut width = String::new();
        let mut height = String::new();
        let mut source_expr = None;
        let mut format_string = None;
        let mut can_grow = false;
        let mut can_shrink = false;
        let mut hide_duplicates = false;
        let mut barcode_format = None;
        let mut style = std::collections::BTreeMap::new();
        let mut properties = std::collections::BTreeMap::new();

        let mut row_group_expr: Option<String> = None;
        for prop in &c.properties {
            let text_val = property_text(&prop.value);
            let bool_val = matches!(&prop.value, Expr::BoolLit(true));
            match prop.name.as_str() {
                "x" | "left" => if let Some(s) = text_val { x = s; },
                "y" | "top" => if let Some(s) = text_val { y = s; },
                "width" | "w" => if let Some(s) = text_val { width = s; },
                "height" | "h" => if let Some(s) = text_val { height = s; },
                "sourceExpr" | "source_expr" => source_expr = text_val,
                "formatString" | "format_string" | "format" => format_string = text_val,
                "canGrow" | "can_grow" => can_grow = bool_val,
                "canShrink" | "can_shrink" => can_shrink = bool_val,
                "hideDuplicates" | "hide_duplicates" => hide_duplicates = bool_val,
                "barcodeFormat" | "barcode_format" => barcode_format = text_val,
                "rowGroup" | "row_group" | "groupExpr" | "group_expr" => {
                    row_group_expr = text_val;
                }
                "fontSize" | "fontWeight" | "fontStyle" | "fontFamily" | "color"
                | "backgroundColor" | "borderColor" | "textAlign" | "align" => {
                    if let Some(s) = text_val {
                        let key = if prop.name == "align" { "textAlign".to_string() } else { prop.name.clone() };
                        style.insert(key, s);
                    }
                }
                _ => {
                    let val = match &prop.value {
                        Expr::StringLit(s) => serde_json::Value::String(s.clone()),
                        Expr::IntLit(n) => serde_json::json!(n),
                        Expr::DecimalLit(d) => serde_json::Value::String(d.clone()),
                        Expr::BoolLit(b) => serde_json::Value::Bool(*b),
                        _ => serde_json::Value::String(format_expr(&prop.value)),
                    };
                    properties.insert(prop.name.clone(), val);
                }
            }
        }

        let kind = ReportControlKind::parse(&c.kind);
        let tablix = if kind == ReportControlKind::Tablix {
            row_group_expr.as_ref().map(|expr| {
                let group_name = format!("{}_RowGroup", c.name);
                TablixIR {
                    row_groups: vec![TablixGroupIR {
                        name: group_name.clone(),
                        group_expr: expr.clone(),
                        header_cells: vec![TablixCellIR {
                            col_span: 1,
                            row_span: 1,
                            controls: vec![ReportControlIR {
                                id: format!("{}_hdr", group_name),
                                kind: ReportControlKind::Textbox,
                                name: format!("{}_Header", c.name),
                                x: "0mm".to_string(),
                                y: "0mm".to_string(),
                                width: if width.is_empty() {
                                    "186mm".to_string()
                                } else {
                                    width.clone()
                                },
                                height: "6mm".to_string(),
                                source_expr: Some("=groupKey".to_string()),
                                style: {
                                    let mut m = BTreeMap::new();
                                    m.insert("fontWeight".to_string(), "bold".to_string());
                                    m.insert("fontSize".to_string(), "9pt".to_string());
                                    m
                                },
                                ..Default::default()
                            }],
                        }],
                        footer_cells: vec![TablixCellIR {
                            col_span: 1,
                            row_span: 1,
                            controls: vec![ReportControlIR {
                                id: format!("{}_ftr", group_name),
                                kind: ReportControlKind::Textbox,
                                name: format!("{}_Footer", c.name),
                                x: "0mm".to_string(),
                                y: "0mm".to_string(),
                                width: if width.is_empty() {
                                    "186mm".to_string()
                                } else {
                                    width.clone()
                                },
                                height: "6mm".to_string(),
                                source_expr: Some("=groupSubtotal".to_string()),
                                style: {
                                    let mut m = BTreeMap::new();
                                    m.insert("fontWeight".to_string(), "bold".to_string());
                                    m.insert("fontSize".to_string(), "9pt".to_string());
                                    m.insert("textAlign".to_string(), "right".to_string());
                                    m
                                },
                                ..Default::default()
                            }],
                        }],
                        sub_groups: Vec::new(),
                    }],
                    ..Default::default()
                }
            })
        } else {
            None
        };

        ReportControlIR {
            id: format!("b{}_{}_{}", band_idx, c.name, ctrl_idx),
            kind,
            name: c.name.clone(),
            x,
            y,
            width,
            height,
            source_expr,
            format_string,
            can_grow,
            can_shrink,
            hide_duplicates,
            style,
            properties,
            barcode_format,
            tablix,
            ..Default::default()
        }
    }

    fn lower_report_band(&self, b: &ReportBandDef, band_idx: usize) -> ReportBandIR {
        let mut name = None;
        let mut height = None;
        let mut data_item = None;
        let mut group_on = None;
        let mut reset_page_number = false;
        let mut print_at_bottom = false;
        let mut keep_together = false;
        let mut repeat_on_new_page = false;
        let mut page_break_before = false;
        let mut page_break_after = false;
        let mut fill_empty_space_with_lines = false;

        for prop in &b.properties {
            let text_val = property_text(&prop.value);
            let bool_val = matches!(&prop.value, Expr::BoolLit(true));
            match prop.name.as_str() {
                "name" => name = text_val,
                "height" => height = text_val,
                "dataItem" | "data_item" => data_item = text_val,
                "groupOn" | "group_on" => group_on = text_val,
                "resetPageNumber" | "reset_page_number" => reset_page_number = bool_val,
                "printAtBottom" | "print_at_bottom" => print_at_bottom = bool_val,
                "keepTogether" | "keep_together" => keep_together = bool_val,
                "repeatOnNewPage" | "repeat_on_new_page" => repeat_on_new_page = bool_val,
                "pageBreakBefore" | "page_break_before" => page_break_before = bool_val,
                "pageBreakAfter" | "page_break_after" => page_break_after = bool_val,
                "fillEmptySpaceWithLines" | "fill_empty_space_with_lines" => fill_empty_space_with_lines = bool_val,
                _ => {}
            }
        }

        let controls = b
            .controls
            .iter()
            .enumerate()
            .map(|(ci, c)| self.lower_report_control(c, band_idx, ci))
            .collect();

        ReportBandIR {
            band_type: ReportBandType::parse(&b.band_type),
            name,
            height,
            data_item,
            group_on,
            reset_page_number,
            print_at_bottom,
            keep_together,
            repeat_on_new_page,
            page_break_before,
            page_break_after,
            fill_empty_space_with_lines,
            controls,
        }
    }

    pub(super) fn lower_report_layout(&self, l: &ReportLayoutDef) -> ReportLayoutIR {
        let mut layout_type = ReportLayoutType::parse(&l.layout_type);
        let mut caption = None;
        let mut template_path = None;
        let mut is_default = false;

        for prop in &l.properties {
            match prop.name.as_str() {
                "type" => {
                    if let Some(s) = property_text(&prop.value) {
                        layout_type = ReportLayoutType::parse(&s);
                    }
                }
                "caption" => caption = property_text(&prop.value),
                "templatePath" => template_path = property_text(&prop.value),
                "embedFontPath" | "embed_font_path" => {
                    if template_path.is_none() {
                        template_path = property_text(&prop.value);
                    }
                }
                "isDefault" => {
                    is_default = match &prop.value {
                        Expr::BoolLit(b) => *b,
                        _ => false,
                    };
                }
                _ => {}
            }
        }

        let bands = l
            .bands
            .iter()
            .enumerate()
            .map(|(idx, b)| self.lower_report_band(b, idx))
            .collect();

        ReportLayoutIR {
            name: l.name.clone(),
            layout_type,
            caption,
            is_default,
            template_path,
            bands,
            ..Default::default()
        }
    }

    pub fn lower_report(&self, r: &ReportDef) -> Result<ReportIR, AnalyzerError> {
        let mut diags = Vec::new();
        self.lower_report_with_context(r, &HashMap::new(), &mut diags)
    }

    pub(super) fn lower_report_with_context(
        &self,
        r: &ReportDef,
        table_decimals: &HashMap<String, HashSet<String>>,
        script_diags: &mut Vec<CompilerDiagnosticIR>,
    ) -> Result<ReportIR, AnalyzerError> {
        let empty = HashSet::new();
        let decs = r
            .source_table
            .as_deref()
            .and_then(|t| table_decimals.get(&t.to_ascii_lowercase()))
            .unwrap_or(&empty);
        let mut caption = None;
        let mut usage_category = None;
        let mut default_layout = None;
        let mut processing_only = false;

        for prop in &r.properties {
            match prop.name.as_str() {
                "caption" => caption = property_text(&prop.value),
                "usageCategory" => usage_category = property_text(&prop.value),
                "defaultLayout" => default_layout = property_text(&prop.value),
                "processingOnly" => {
                    processing_only = match &prop.value {
                        Expr::BoolLit(b) => *b,
                        _ => false,
                    };
                }
                _ => {}
            }
        }

        let parameters = r.parameters.iter().map(|p| self.lower_report_parameter(p)).collect();
        let data_sources = r.data_sources.iter().map(|ds| self.lower_report_data_source(ds)).collect();
        let mut data_items: Vec<ReportDataItemIR> = r
            .data_items
            .iter()
            .map(|di| self.lower_report_data_item(di, table_decimals, script_diags))
            .collect();
        if data_items.is_empty() {
            if let Some(table_name) = r.source_table.clone().filter(|name| !name.trim().is_empty()) {
                data_items.push(ReportDataItemIR {
                    name: table_name.clone(),
                    source_type: ReportDataSourceType::Table,
                    source_name: table_name,
                    columns: r.columns.iter().map(|column| self.lower_report_column(column)).collect(),
                    ..Default::default()
                });
            }
        }
        let rendering = r.layouts.iter().map(|l| self.lower_report_layout(l)).collect();
        let request_page = r.request_page.as_ref().map(|rp| {
            let mut save_values = true;
            let mut rp_caption = None;
            for prop in &rp.properties {
                match prop.name.as_str() {
                    "saveValues" | "save_values" => {
                        if let Expr::BoolLit(b) = &prop.value {
                            save_values = *b;
                        }
                    }
                    "caption" => rp_caption = property_text(&prop.value),
                    _ => {}
                }
            }
            ReportRequestPageIR {
                save_values,
                caption: rp_caption,
                controls: rp
                    .controls
                    .iter()
                    .map(|c| page_lower::lower_control_with_context(c, decs, script_diags))
                    .collect(),
            }
        });

        let mut elements = Vec::new();
        for di in &r.elements {
            elements.push(self.lower_dataitem(di)?);
        }
        let mut triggers = Vec::new();
        for trg in &r.triggers {
            let (script, actions) = match trg.body.raw_source.as_ref() {
                Some(s) => {
                    let ctx = ScriptContext {
                        body_line: trg.body.body_line,
                        body_column: trg.body.body_column,
                        ..ScriptContext::plain(decs)
                    };
                    let compiled = compile_script(s, &ctx);
                    script_diags.extend(compiled.diagnostics);
                    (Some(compiled.javascript), compiled.actions)
                }
                None => (None, Vec::new()),
            };
            triggers.push(TriggerIR {
                name: trg.name.clone(),
                params: trg.params.clone(),
                actions,
                script,
                source_file: None,
                body_line: trg.body.body_line,
            });
        }
        Ok(ReportIR {
            name: r.name.clone(),
            caption,
            source_table: r.source_table.clone(),
            usage_category,
            default_layout,
            processing_only,
            parameters,
            data_sources,
            data_items,
            elements,
            request_page,
            rendering,
            triggers,
            ..Default::default()
        })
    }

    pub fn lower_report_extension(&self, re: &ReportExtDef) -> Result<ReportExtensionIR, AnalyzerError> {
        let mut diags = Vec::new();
        self.lower_report_extension_with_context(re, &mut diags)
    }

    pub(super) fn lower_report_extension_with_context(
        &self,
        re: &ReportExtDef,
        script_diags: &mut Vec<CompilerDiagnosticIR>,
    ) -> Result<ReportExtensionIR, AnalyzerError> {
        let empty = HashSet::new();
        let parameters = re.parameters.iter().map(|p| self.lower_report_parameter(p)).collect();
        let added_data_sources = re.data_sources.iter().map(|ds| self.lower_report_data_source(ds)).collect();
        let added_data_items = re
            .data_items
            .iter()
            .map(|di| self.lower_report_data_item(di, &HashMap::new(), script_diags))
            .collect();
        let added_layouts = re.layouts.iter().map(|l| self.lower_report_layout(l)).collect();

        let mut triggers = Vec::new();
        for trg in &re.triggers {
            let (script, actions) = match trg.body.raw_source.as_ref() {
                Some(s) => {
                    let ctx = ScriptContext {
                        body_line: trg.body.body_line,
                        body_column: trg.body.body_column,
                        ..ScriptContext::plain(&empty)
                    };
                    let compiled = compile_script(s, &ctx);
                    script_diags.extend(compiled.diagnostics);
                    (Some(compiled.javascript), compiled.actions)
                }
                None => (None, Vec::new()),
            };
            triggers.push(TriggerIR {
                name: trg.name.clone(),
                params: trg.params.clone(),
                actions,
                script,
                source_file: None,
                body_line: trg.body.body_line,
            });
        }
        Ok(ReportExtensionIR {
            name: re.name.clone(),
            target_report: re.target_report.clone(),
            parameters,
            added_data_sources,
            added_data_items,
            added_layouts,
            triggers,
            ..Default::default()
        })
    }

    pub fn lower_custom_metadata(&self, cm: &CustomMetadataDef) -> Result<CustomMetadataIR, AnalyzerError> {
        let mut diags = Vec::new();
        let mut first_fatal = None;
        let ir = self.lower_custom_metadata_recovering(cm, &mut diags, &mut first_fatal);
        if let Some(err) = first_fatal {
            Err(err)
        } else {
            Ok(ir)
        }
    }

    pub(super) fn lower_custom_metadata_recovering(
        &self,
        cm: &CustomMetadataDef,
        diags: &mut Vec<CompilerDiagnosticIR>,
        first_fatal: &mut Option<AnalyzerError>,
    ) -> CustomMetadataIR {
        let mut caption = None;
        for prop in &cm.properties {
            if prop.name == "caption" {
                if let Expr::StringLit(ref s) = prop.value {
                    caption = Some(s.clone());
                }
            }
        }
        let mut columns = Vec::new();
        for f in &cm.fields {
            if f.computed.is_none() {
                columns.push(self.lower_field_recovering(f, first_fatal, diags));
            }
        }
        let mut records = Vec::new();
        for rec in &cm.records {
            let mut map = serde_json::Map::new();
            for prop in rec {
                let val = match &prop.value {
                    Expr::StringLit(s) => serde_json::Value::String(s.clone()),
                    Expr::IntLit(n) => serde_json::json!(n),
                    Expr::DecimalLit(d) => serde_json::Value::String(d.clone()),
                    Expr::BoolLit(b) => serde_json::Value::Bool(*b),
                    _ => serde_json::Value::String(format_expr(&prop.value)),
                };
                map.insert(prop.name.clone(), val);
            }
            records.push(serde_json::Value::Object(map));
        }
        CustomMetadataIR {
            name: cm.name.clone(),
            caption,
            columns,
            records,
        }
    }


}
