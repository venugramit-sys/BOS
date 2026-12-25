use bosc_ir::*;
use crate::PostgresGenerator;
use crate::migration::quote_ident;

fn append_scope_predicates(
    predicates: &mut Vec<String>,
    params: &mut Vec<String>,
    next_idx: &mut usize,
    data_per_company: bool,
    table_alias: Option<&str>,
) {
    let prefix = table_alias.map(|a| format!("{a}.")).unwrap_or_default();
    predicates.push(format!(r#"{prefix}"_tenant_id" IS NOT DISTINCT FROM ${}"#, *next_idx));
    params.push("_tenant_id".to_string());
    *next_idx += 1;

    if data_per_company {
        predicates.push(format!(r#"{prefix}"_company_id" IS NOT DISTINCT FROM ${}"#, *next_idx));
        params.push("_company_id".to_string());
        *next_idx += 1;
    }
}

fn append_pk_and_scope_predicates(
    pk_cols: &[String],
    include_version: bool,
    data_per_company: bool,
    start_idx: usize,
) -> (String, Vec<String>) {
    let mut predicates = Vec::with_capacity(pk_cols.len() + 3);
    let mut params = Vec::with_capacity(pk_cols.len() + 3);
    let mut idx = start_idx;

    for col in pk_cols {
        predicates.push(format!(r#"{} = ${idx}"#, quote_ident(col)));
        params.push(col.clone());
        idx += 1;
    }
    if include_version {
        predicates.push(format!(r#""_system_version" = ${idx}"#));
        params.push("_system_version".to_string());
        idx += 1;
    }
    append_scope_predicates(&mut predicates, &mut params, &mut idx, data_per_company, None);
    (predicates.join(" AND "), params)
}

impl PostgresGenerator {
    pub fn generate_aot_prepared_queries(&self, tables: &[TableIR]) -> Vec<AotPreparedStatementIR> {
        let mut queries = Vec::new();

        for table in tables {
            if matches!(table.table_type, TableTypeIR::Virtual | TableTypeIR::Temporary) {
                continue;
            }

            let Ok(tbl_name) = Self::sanitize_ddl_identifier(&table.sql_table_name) else {
                continue;
            };
            let quoted_tbl = quote_ident(&tbl_name);
            let raw_pk_cols: Vec<String> = if table.primary_key.is_empty() {
                vec!["_id".to_string()]
            } else {
                table
                    .primary_key
                    .iter()
                    .map(|pk| {
                        table
                            .columns
                            .iter()
                            .find(|c| c.name.eq_ignore_ascii_case(pk) || c.sql_name.eq_ignore_ascii_case(pk))
                            .map(|c| c.sql_name.clone())
                            .unwrap_or_else(|| pk.clone())
                    })
                    .collect()
            };
            let mut pk_cols = Vec::with_capacity(raw_pk_cols.len());
            let mut pk_valid = true;
            for pk in raw_pk_cols {
                match Self::sanitize_ddl_identifier(&pk) {
                    Ok(safe) => pk_cols.push(safe),
                    Err(_) => {
                        pk_valid = false;
                        break;
                    }
                }
            }
            if !pk_valid || pk_cols.is_empty() {
                continue;
            }

            let is_pk = |col: &ColumnIR| {
                pk_cols.iter().any(|pk| pk.eq_ignore_ascii_case(&col.sql_name))
                    || table
                        .primary_key
                        .iter()
                        .any(|pk| pk.eq_ignore_ascii_case(&col.name) || pk.eq_ignore_ascii_case(&col.sql_name))
            };

            // 1. GetById — always keyed on system `_id` so the runtime prepared fast path
            // (which binds a Uuid) hits. Authored PK lookups use a separate kind.
            if table.data_per_company {
                queries.push(AotPreparedStatementIR {
                    name: format!("{}_GetById", table.name),
                    table: table.name.clone(),
                    kind: "get_by_id".to_string(),
                    sql: format!(
                        r#"SELECT * FROM {quoted_tbl} WHERE "_id" = $1::uuid AND "_tenant_id" IS NOT DISTINCT FROM $2 AND "_company_id" IS NOT DISTINCT FROM $3 LIMIT 1;"#
                    ),
                    param_names: vec![
                        "_id".to_string(),
                        "_tenant_id".to_string(),
                        "_company_id".to_string(),
                    ],
                });
            } else {
                queries.push(AotPreparedStatementIR {
                    name: format!("{}_GetById", table.name),
                    table: table.name.clone(),
                    kind: "get_by_id".to_string(),
                    sql: format!(
                        r#"SELECT * FROM {quoted_tbl} WHERE "_id" = $1::uuid AND "_tenant_id" IS NOT DISTINCT FROM $2 LIMIT 1;"#
                    ),
                    param_names: vec!["_id".to_string(), "_tenant_id".to_string()],
                });
            }

            // 1b. GetByBusinessKey — authored primary key (supports composite PKs and company scoping)
            if !(pk_cols.len() == 1 && pk_cols[0].eq_ignore_ascii_case("_id")) {
                let (where_sql, param_names) =
                    append_pk_and_scope_predicates(&pk_cols, false, table.data_per_company, 1);
                queries.push(AotPreparedStatementIR {
                    name: format!("{}_GetByBusinessKey", table.name),
                    table: table.name.clone(),
                    kind: "get_by_business_key".to_string(),
                    sql: format!(r#"SELECT * FROM {quoted_tbl} WHERE {where_sql} LIMIT 1;"#),
                    param_names,
                });
            }

            // 2. Exists
            let (exists_where, exists_params) =
                append_pk_and_scope_predicates(&pk_cols, false, table.data_per_company, 1);
            queries.push(AotPreparedStatementIR {
                name: format!("{}_Exists", table.name),
                table: table.name.clone(),
                kind: "exists".to_string(),
                sql: format!(
                    r#"SELECT EXISTS(SELECT 1 FROM {quoted_tbl} WHERE {exists_where});"#
                ),
                param_names: exists_params,
            });

            // 3. Insert (for all writable physical columns + required system columns)
            let mut all_insert_cols = vec!["\"_id\"".to_string(), "\"_tenant_id\"".to_string()];
            let mut all_insert_params = vec!["_id".to_string(), "_tenant_id".to_string()];
            if table.data_per_company {
                all_insert_cols.push("\"_company_id\"".to_string());
                all_insert_params.push("_company_id".to_string());
            }

            let writable_cols: Vec<&ColumnIR> = table.columns.iter()
                .filter(|c| c.formula.is_none())
                .filter(|c| Self::sanitize_ddl_identifier(&c.sql_name).is_ok())
                .collect();
            
            for c in &writable_cols {
                all_insert_cols.push(quote_ident(&c.sql_name));
                all_insert_params.push(c.sql_name.clone());
            }

            let param_placeholders: Vec<String> = (1..=all_insert_cols.len()).map(|i| format!("${}", i)).collect();

            if !writable_cols.is_empty() {
                queries.push(AotPreparedStatementIR {
                    name: format!("{}_Insert", table.name),
                    table: table.name.clone(),
                    kind: "insert".to_string(),
                    sql: format!(
                        r#"INSERT INTO {quoted_tbl} ({}) VALUES ({}) RETURNING *;"#,
                        all_insert_cols.join(", "),
                        param_placeholders.join(", ")
                    ),
                    param_names: all_insert_params,
                });
            }

            // 4. UpdateOptimistic
            let non_pk_writable: Vec<&ColumnIR> = writable_cols.iter()
                .filter(|c| !is_pk(c) && c.sql_name != "_system_version")
                .cloned()
                .collect();

            if !non_pk_writable.is_empty() {
                let mut set_clauses = Vec::new();
                let mut update_params = Vec::new();
                let mut param_idx = 1;

                for c in &non_pk_writable {
                    set_clauses.push(format!(r#"{} = ${}"#, quote_ident(&c.sql_name), param_idx));
                    update_params.push(c.sql_name.clone());
                    param_idx += 1;
                }
                set_clauses.push("\"_system_version\" = \"_system_version\" + 1".to_string());

                let (where_sql, where_params) =
                    append_pk_and_scope_predicates(&pk_cols, true, table.data_per_company, param_idx);
                update_params.extend(where_params);

                queries.push(AotPreparedStatementIR {
                    name: format!("{}_UpdateOptimistic", table.name),
                    table: table.name.clone(),
                    kind: "update_optimistic".to_string(),
                    sql: format!(
                        r#"UPDATE {quoted_tbl} SET {} WHERE {where_sql} RETURNING *;"#,
                        set_clauses.join(", "),
                    ),
                    param_names: update_params,
                });
            }

            // 5. Delete
            let (delete_where, delete_params) =
                append_pk_and_scope_predicates(&pk_cols, true, table.data_per_company, 1);
            queries.push(AotPreparedStatementIR {
                name: format!("{}_Delete", table.name),
                table: table.name.clone(),
                kind: "delete".to_string(),
                sql: format!(
                    r#"DELETE FROM {quoted_tbl} WHERE {delete_where} RETURNING *;"#
                ),
                param_names: delete_params,
            });

            // 6. SIFT FlowField Covering Aggregation queries
            for ff in &table.flow_fields {
                let Ok(safe_ff_name) = Self::sanitize_ddl_identifier(&ff.name) else {
                    continue;
                };
                let expr = crate::table_ddl::flowfield_subquery_expr(table, ff);
                let mut preds = Vec::with_capacity(2);
                let mut params = Vec::with_capacity(2);
                let mut next_idx = 1;
                append_scope_predicates(&mut preds, &mut params, &mut next_idx, table.data_per_company, Some("t"));
                queries.push(AotPreparedStatementIR {
                    name: format!("{}_SIFT_{}", table.name, ff.name),
                    table: table.name.clone(),
                    kind: "sift_sum".to_string(),
                    sql: format!(
                        r#"SELECT {expr} AS {} FROM {quoted_tbl} t WHERE {};"#,
                        quote_ident(&safe_ff_name), preds.join(" AND ")
                    ),
                    param_names: params,
                });
            }

            // 7. Fused SIFT CTE List Query (eliminates N+1 FlowField queries on list pages)
            if !table.flow_fields.is_empty() {
                let mut ff_cols = Vec::with_capacity(table.flow_fields.len());
                for ff in &table.flow_fields {
                    let ff_snake = crate::sanitize::to_snake_case(&ff.name);
                    let Ok(safe_ff_col) = Self::sanitize_ddl_identifier(&ff_snake) else {
                        continue;
                    };
                    let expr = crate::table_ddl::flowfield_subquery_expr(table, ff);
                    ff_cols.push(format!(
                        r#"{expr} AS {}"#,
                        quote_ident(&safe_ff_col)
                    ));
                }
                if ff_cols.is_empty() {
                    continue;
                }
                let mut preds = Vec::with_capacity(2);
                let mut param_names = Vec::with_capacity(4);
                let mut next_idx = 1;
                append_scope_predicates(&mut preds, &mut param_names, &mut next_idx, table.data_per_company, Some("t"));
                let limit_idx = next_idx;
                let offset_idx = next_idx + 1;
                param_names.push("limit".to_string());
                param_names.push("offset".to_string());
                let order_by_cols: Vec<String> = pk_cols.iter().map(|c| format!(r#"t.{} ASC"#, quote_ident(c))).collect();
                let order_by_sql = order_by_cols.join(", ");

                queries.push(AotPreparedStatementIR {
                    name: format!("{}_ListWithFlowFields", table.name),
                    table: table.name.clone(),
                    kind: "sift_cte_list".to_string(),
                    sql: format!(
                        r#"WITH "base_rows" AS (SELECT * FROM {quoted_tbl} t WHERE {} ORDER BY {order_by_sql} LIMIT ${limit_idx} OFFSET ${offset_idx}) SELECT t.*, {} FROM "base_rows" t;"#,
                        preds.join(" AND "),
                        ff_cols.join(", ")
                    ),
                    param_names,
                });
            }
        }

        queries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aot_queries_uses_system_id_when_primary_key_empty_and_quotes_order_by() {
        let generator = PostgresGenerator::new();
        let table = TableIR {
            name: "AuditEntry".to_string(),
            sql_table_name: "audit_entry".to_string(),
            caption: "Audit Entry".to_string(),
            table_type: TableTypeIR::Normal,
            data_per_company: true,
            columns: vec![ColumnIR {
                name: "Amount".to_string(),
                sql_name: "amount".to_string(),
                sql_type: "NUMERIC(18,2)".to_string(),
                data_type: None,
                is_nullable: false,
                is_unique: false,
                default_val: None,
                caption: "Amount".to_string(),
                foreign_key: None,
                conditional_relation: vec![],
                check_constraint: None,
                formula: None,
                renamed_from: None,
                data_classification: None,
            }],
            primary_key: vec![],
            indexes: vec![],
            flow_fields: vec![FlowFieldIR {
                name: "EntryCount".to_string(),
                func: FlowFieldFuncIR::Count,
                target_table: "audit_entry".to_string(),
                target_column: Some("amount".to_string()),
                index_columns: vec![],
                sql_subquery: String::new(),
                filter_dsl: String::new(),
                drill_down_page: None,
                span: SourceSpanIR::default(),
            }],
            triggers: vec![],
            check_constraints: vec![],
            on_delete: None,
            renamed_from: None,
            data_classification: None,
            field_groups: vec![],
        };

        let stmts = generator.generate_aot_prepared_queries(&[table]);
        let exists = stmts.iter().find(|s| s.kind == "exists").expect("exists");
        assert!(exists.sql.contains(r#""_id" = $1"#), "{}", exists.sql);
        let list = stmts
            .iter()
            .find(|s| s.kind == "sift_cte_list")
            .expect("sift_cte_list");
        assert!(list.sql.contains(r#"ORDER BY t."_id" ASC"#), "{}", list.sql);
    }
}
