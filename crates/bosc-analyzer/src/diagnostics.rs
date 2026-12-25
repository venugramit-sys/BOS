use bosc_ir::*;

pub(crate) fn sift_advice(tables: &[TableIR]) -> Vec<CompilerDiagnosticIR> {
    let mut diags = Vec::new();
    for table in tables {
        for field in &table.flow_fields {
            let measured = matches!(
                field.func,
                FlowFieldFuncIR::Sum | FlowFieldFuncIR::Average | FlowFieldFuncIR::Min | FlowFieldFuncIR::Max
            );
            if measured && field.index_columns.is_empty() {
                let line = if field.span.line > 0 { field.span.line as usize } else { 1 };
                let column = if field.span.column > 0 { field.span.column as usize } else { 1 };
                let end_line = if field.span.end_line > 0 { field.span.end_line as usize } else { line };
                let end_column = if field.span.end_column > 0 {
                    field.span.end_column as usize
                } else {
                    column + field.name.len()
                };
                diags.push(CompilerDiagnosticIR {
                    severity: DiagnosticSeverity::Warning,
                    code: diag_codes::SIFT_INDEX_ADVICE.to_string(),
                    message: format!(
                        "FlowField '{}' has no equality filter, so its SIFT index is only _tenant_id.",
                        field.name
                    ),
                    line,
                    column,
                    end_line,
                    end_column,
                    hint: Some("Filter on the child key, for example customerNo = rec.no.".to_string()),
                    ..Default::default()
                });
            }
        }
    }
    diags
}

pub(crate) fn permission_set_diagnostics(
    tables: &[&TableIR],
    permission_sets: &[PermissionSetIR],
) -> Vec<CompilerDiagnosticIR> {
    let mut diags = Vec::new();
    let table_map: std::collections::HashMap<String, &TableIR> = tables
        .iter()
        .copied()
        .map(|t| (t.name.to_ascii_lowercase(), t))
        .collect();

    for ps in permission_sets {
        let line = if ps.span.line > 0 { ps.span.line as usize } else { 1 };
        let column = if ps.span.column > 0 { ps.span.column as usize } else { 1 };
        let end_line = if ps.span.end_line > 0 { ps.span.end_line as usize } else { line };
        let end_column = if ps.span.end_column > 0 {
            ps.span.end_column as usize
        } else {
            column + ps.name.len()
        };
        for perm in &ps.permissions {
            let target_name = perm.table_name.trim();
            if target_name == "*" || target_name.starts_with('_') || target_name.contains('.') {
                continue;
            }
            if let Some(tbl) = table_map.get(&target_name.to_ascii_lowercase()) {
                for excluded in &perm.exclude_fields {
                    let field_exists = tbl
                        .columns
                        .iter()
                        .any(|c| c.name.eq_ignore_ascii_case(excluded) || c.sql_name.eq_ignore_ascii_case(excluded))
                        || tbl
                            .flow_fields
                            .iter()
                            .any(|f| f.name.eq_ignore_ascii_case(excluded));
                    if !field_exists {
                        diags.push(CompilerDiagnosticIR {
                            severity: DiagnosticSeverity::Warning,
                            code: diag_codes::PERMISSION_EXCLUDE_UNKNOWN.to_string(),
                            message: format!(
                                "PermissionSet '{}' excludes field '{}' which does not exist on table '{}'.",
                                ps.name, excluded, tbl.name
                            ),
                            line,
                            column,
                            end_line,
                            end_column,
                            hint: Some(format!(
                                "Verify field name spelling against columns of table '{}'.",
                                tbl.name
                            )),
                            ..Default::default()
                        });
                    }
                }
            } else if !tables.is_empty() {
                diags.push(CompilerDiagnosticIR {
                    severity: DiagnosticSeverity::Warning,
                    code: diag_codes::PERMISSION_TARGET_UNKNOWN.to_string(),
                    message: format!(
                        "PermissionSet '{}' references table '{}' which is not declared in this compilation unit.",
                        ps.name, perm.table_name
                    ),
                    line,
                    column,
                    end_line,
                    end_column,
                    hint: Some(format!(
                        "Ensure table '{}' exists or is imported from a dependency package.",
                        perm.table_name
                    )),
                    ..Default::default()
                });
            }
        }
    }
    diags
}
