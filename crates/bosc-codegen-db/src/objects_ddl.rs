use bosc_ir::*;
use crate::PostgresGenerator;

use crate::sanitize::{rls_isolation_policy_ddl, sql_literal, truncate_pg_ident};

impl PostgresGenerator {
    pub fn generate_state_machine_infrastructure(&self, sm: &StateMachineIR) -> String {
        let mut sql = String::new();
        let target_clean = Self::sanitize_ddl_identifier(&sm.target_table)
            .unwrap_or_else(|_| crate::sanitize::to_snake_case(&sm.target_table));
        let history_table = truncate_pg_ident(&format!("{}_state_history", target_clean));

        sql.push_str(&format!("-- State Machine Infrastructure for {}\n", sm.name));
        sql.push_str(&format!("CREATE TABLE IF NOT EXISTS \"{}\" (\n", history_table));
        sql.push_str("    \"id\" UUID PRIMARY KEY DEFAULT gen_random_uuid(),\n");
        sql.push_str("    \"entity_id\" UUID NOT NULL,\n");
        sql.push_str("    \"from_state\" VARCHAR(50) NOT NULL,\n");
        sql.push_str("    \"to_state\" VARCHAR(50) NOT NULL,\n");
        sql.push_str("    \"action\" VARCHAR(100) NOT NULL,\n");
        sql.push_str("    \"actor_id\" UUID,\n");
        sql.push_str("    \"comments\" TEXT,\n");
        sql.push_str("    \"params\" JSONB,\n");
        sql.push_str("    \"_tenant_id\" UUID,\n");
        sql.push_str("    \"_company_id\" UUID,\n");
        sql.push_str("    \"timestamp\" TIMESTAMPTZ DEFAULT NOW()\n");
        sql.push_str(");\n\n");

        sql.push_str(&format!(
            "ALTER TABLE \"{tbl}\" ADD COLUMN IF NOT EXISTS \"_tenant_id\" UUID;\nALTER TABLE \"{tbl}\" ADD COLUMN IF NOT EXISTS \"_company_id\" UUID;\nCREATE INDEX IF NOT EXISTS \"idx_{tbl}_entity\" ON \"{tbl}\" (\"entity_id\");\nALTER TABLE \"{tbl}\" ENABLE ROW LEVEL SECURITY;\nALTER TABLE \"{tbl}\" FORCE ROW LEVEL SECURITY;\nDROP POLICY IF EXISTS \"bos_base_{tbl}\" ON \"{tbl}\";\nDROP POLICY IF EXISTS \"bos_isolation_{tbl}\" ON \"{tbl}\";\nCREATE POLICY \"bos_base_{tbl}\" ON \"{tbl}\"\n    FOR ALL\n    USING (true)\n    WITH CHECK (true);\n",
            tbl = history_table
        ));
        sql.push_str(&rls_isolation_policy_ddl(&history_table, true, true));

        sql
    }

    /// Generate adaptive DDL for Table Extensions (non-invasive schema evolution)

    pub fn generate_plpgsql_procedure(&self, cu_name: &str, method: &bosc_ir::MethodIR) -> String {
        let safe_cu = Self::sanitize_ddl_identifier(&cu_name.to_lowercase())
            .unwrap_or_else(|_| "invalid_cu".to_string());
        let safe_method = Self::sanitize_ddl_identifier(&method.name.to_lowercase())
            .unwrap_or_else(|_| "invalid_method".to_string());
        let proc_name = truncate_pg_ident(&format!("bos_proc_{}_{}", safe_cu, safe_method));
        let mut sql = format!(
            "CREATE OR REPLACE FUNCTION \"{}\"(p_params JSONB, p_ctx JSONB)\nRETURNS JSONB LANGUAGE plpgsql AS $$\nDECLARE\n    v_rec JSONB;\nBEGIN\n",
            proc_name
        );

        match crate::pushdown::body(method) {
            Ok(translated) => sql.push_str(&translated),
            Err(reason) => {
                sql.push_str(&format!(
                    "    RAISE EXCEPTION '{}';\n",
                    reason.replace('\'', "''")
                ));
            }
        }

        sql.push_str("    RETURN p_params;\nEND;\n$$;\n");
        sql
    }

    /// Generate PostgreSQL DDL for a BOS View (Normal or Materialized View)
    pub fn generate_view_ddl(&self, view: &bosc_ir::ViewIR) -> String {
        let mut ddl = String::new();
        let _view_type_str = if view.is_materialized { "MATERIALIZED VIEW" } else { "VIEW" };
        let view_name = match Self::sanitize_ddl_identifier(&view.sql_view_name) {
            Ok(id) => id,
            Err(reason) => {
                return format!(
                    "-- REJECTED unsafe view DDL\nDO $$ BEGIN RAISE EXCEPTION 'Unsafe view DDL: {}'; END $$;",
                    reason
                );
            }
        };
        let source_table = match Self::sanitize_ddl_identifier(&view.source_table) {
            Ok(id) => id,
            Err(reason) => {
                return format!(
                    "-- REJECTED unsafe view DDL\nDO $$ BEGIN RAISE EXCEPTION 'Unsafe view source_table: {}'; END $$;",
                    reason
                );
            }
        };

        ddl.push_str(&format!("-- BOS View: {}\n", view.name));

        let mut select_cols = Vec::new();
        if view.select_fields.is_empty() {
            select_cols.push("*".to_string());
        } else {
            for sf in &view.select_fields {
                let expr = match Self::sanitize_ddl_fragment(&sf.expr) {
                    Ok(e) => e,
                    Err(reason) => {
                        return format!(
                            "-- REJECTED unsafe view select expression\nDO $$ BEGIN RAISE EXCEPTION 'Unsafe view select expression: {}'; END $$;",
                            reason
                        );
                    }
                };
                if let Some(alias) = &sf.alias {
                    let safe_alias = match Self::sanitize_ddl_identifier(alias) {
                        Ok(a) => a,
                        Err(reason) => {
                            return format!(
                                "-- REJECTED unsafe view select alias\nDO $$ BEGIN RAISE EXCEPTION 'Unsafe view select alias: {}'; END $$;",
                                reason
                            );
                        }
                    };
                    select_cols.push(format!("{} AS \"{}\"", expr, safe_alias));
                } else {
                    select_cols.push(expr);
                }
            }
        }

        let mut joins_sql = String::new();
        for j in &view.joins {
            let safe_join_type = match Self::sanitize_join_type(&j.join_type) {
                Ok(jt) => jt,
                Err(reason) => {
                    return format!(
                        "-- REJECTED unsafe view join type\nDO $$ BEGIN RAISE EXCEPTION 'Unsafe view join type: {}'; END $$;",
                        reason
                    );
                }
            };
            let safe_target = match Self::sanitize_ddl_identifier(&j.target_table) {
                Ok(t) => t,
                Err(reason) => {
                    return format!(
                        "-- REJECTED unsafe view join target\nDO $$ BEGIN RAISE EXCEPTION 'Unsafe view join target: {}'; END $$;",
                        reason
                    );
                }
            };
            let alias_clause = match &j.alias {
                Some(a) => match Self::sanitize_ddl_identifier(a) {
                    Ok(safe_a) => format!(" AS \"{}\"", safe_a),
                    Err(reason) => {
                        return format!(
                            "-- REJECTED unsafe view join alias\nDO $$ BEGIN RAISE EXCEPTION 'Unsafe view join alias: {}'; END $$;",
                            reason
                        );
                    }
                },
                None => String::new(),
            };
            let safe_cond = match Self::sanitize_ddl_fragment(&j.condition) {
                Ok(c) => c,
                Err(reason) => {
                    return format!(
                        "-- REJECTED unsafe view join condition\nDO $$ BEGIN RAISE EXCEPTION 'Unsafe view join condition: {}'; END $$;",
                        reason
                    );
                }
            };
            joins_sql.push_str(&format!(
                "\n    {} JOIN \"{}\"{} ON {}",
                safe_join_type, safe_target, alias_clause, safe_cond
            ));
        }

        let where_sql = match &view.where_clause {
            Some(w) => match Self::sanitize_ddl_fragment(w) {
                Ok(safe_w) => format!("\n    WHERE {}", safe_w),
                Err(reason) => {
                    return format!(
                        "-- REJECTED unsafe view where clause\nDO $$ BEGIN RAISE EXCEPTION 'Unsafe view where clause: {}'; END $$;",
                        reason
                    );
                }
            },
            None => String::new(),
        };

        if view.is_materialized {
            ddl.push_str(&format!("DROP MATERIALIZED VIEW IF EXISTS \"{}\" CASCADE;\n", view_name));
            ddl.push_str(&format!(
                "CREATE MATERIALIZED VIEW \"{}\" AS\n    SELECT {}\n    FROM \"{}\"{}{};\n",
                view_name,
                select_cols.join(", "),
                source_table,
                joins_sql,
                where_sql
            ));
            let mat_idx = truncate_pg_ident(&format!("idx_{}_mat_pk", view_name));
            ddl.push_str(&format!(
                "CREATE UNIQUE INDEX IF NOT EXISTS \"{}\" ON \"{}\" (\"_id\");\n",
                mat_idx, view_name
            ));
        } else {
            ddl.push_str(&format!(
                "CREATE OR REPLACE VIEW \"{}\" AS\n    SELECT {}\n    FROM \"{}\"{}{};\n",
                view_name,
                select_cols.join(", "),
                source_table,
                joins_sql,
                where_sql
            ));
        }

        ddl
    }

    /// Generate PostgreSQL DDL for a BOS Permission Set (Catalog registration + RLS Policies).
    /// The catalog row is stored in `package`, the package being applied.
    pub fn generate_permission_set_ddl(&self, ps: &bosc_ir::PermissionSetIR, package: &str) -> String {
        let role_token = match Self::sanitize_role_token(&ps.name) {
            Ok(r) => r,
            Err(reason) => {
                return format!(
                    "-- REJECTED unsafe permission set DDL\nDO $$ BEGIN RAISE EXCEPTION 'Unsafe permission set name: {}'; END $$;",
                    reason
                );
            }
        };
        let ps_name_clean = match Self::sanitize_ddl_identifier(&role_token.replace([' ', '-'], "_")) {
            Ok(id) => id,
            Err(reason) => {
                return format!(
                    "-- REJECTED unsafe permission set DDL\nDO $$ BEGIN RAISE EXCEPTION 'Unsafe permission set identifier: {}'; END $$;",
                    reason
                );
            }
        };

        let mut ddl = String::new();
        ddl.push_str(&format!("-- BOS Permission Set: {}\n", ps.name.replace(['\r', '\n'], " ")));

        const ROLES_EXPR: &str = "COALESCE(string_to_array(LOWER(NULLIF((SELECT current_setting('bos.current_roles', true)), '')), ','), ARRAY[]::text[])";
        let role_guard = if role_token == ps_name_clean {
            format!("NOT ('{role_token}'::text = ANY({ROLES_EXPR}))")
        } else {
            format!("NOT (ARRAY['{role_token}', '{ps_name_clean}']::text[] && {ROLES_EXPR})")
        };

        for perm in &ps.permissions {
            let table_name = match Self::sanitize_ddl_identifier(&perm.sql_table_name) {
                Ok(t) => t,
                Err(reason) => {
                    return format!(
                        "-- REJECTED unsafe permission set table\nDO $$ BEGIN RAISE EXCEPTION 'Unsafe permission set table: {}'; END $$;",
                        reason
                    );
                }
            };

            if let Some(filter) = &perm.row_filter {
                let safe_filter = match Self::sanitize_ddl_fragment(filter) {
                    Ok(f) => f,
                    Err(reason) => {
                        return format!(
                            "-- REJECTED unsafe permission set row_filter\nDO $$ BEGIN RAISE EXCEPTION 'Unsafe permission set filter: {}'; END $$;",
                            reason
                        );
                    }
                };
                let policy_name = truncate_pg_ident(&format!("rls_{}_{}", ps_name_clean, table_name));
                ddl.push_str(&format!("ALTER TABLE IF EXISTS \"{}\" ENABLE ROW LEVEL SECURITY;\n", table_name));
                ddl.push_str(&format!(
                    "DO $$ BEGIN IF to_regclass('\"{tbl}\"') IS NOT NULL AND NOT EXISTS (SELECT 1 FROM pg_policies WHERE schemaname = current_schema() AND tablename = '{tbl}' AND permissive = 'PERMISSIVE') THEN CREATE POLICY \"bos_base_{tbl}\" ON \"{tbl}\" FOR ALL USING (true) WITH CHECK (true); END IF; END $$;\n",
                    tbl = table_name
                ));
                ddl.push_str(&format!("DROP POLICY IF EXISTS \"{}\" ON \"{}\";\n", policy_name, table_name));
                for suffix in ["select", "insert", "update", "delete"] {
                    ddl.push_str(&format!("DROP POLICY IF EXISTS \"{}_{}\" ON \"{}\";\n", policy_name, suffix, table_name));
                }

                let mut cmd_list = Vec::new();
                if perm.can_read { cmd_list.push("SELECT"); }
                if perm.can_insert { cmd_list.push("INSERT"); }
                if perm.can_modify { cmd_list.push("UPDATE"); }
                if perm.can_delete { cmd_list.push("DELETE"); }

                let scoped_expr = format!("(\n        {}\n        OR ({})\n    )", role_guard, safe_filter);

                if cmd_list.is_empty() || cmd_list.len() == 4 {
                    ddl.push_str(&format!(
                        "CREATE POLICY \"{}\" ON \"{}\"\n    AS RESTRICTIVE\n    FOR ALL\n    USING {}\n    WITH CHECK {};\n",
                        policy_name, table_name, scoped_expr, scoped_expr
                    ));
                } else if cmd_list.len() == 1 {
                    let cmd = cmd_list[0];
                    match cmd {
                        "INSERT" => ddl.push_str(&format!(
                            "CREATE POLICY \"{}\" ON \"{}\"\n    AS RESTRICTIVE\n    FOR INSERT\n    WITH CHECK {};\n",
                            policy_name, table_name, scoped_expr
                        )),
                        "UPDATE" => ddl.push_str(&format!(
                            "CREATE POLICY \"{}\" ON \"{}\"\n    AS RESTRICTIVE\n    FOR UPDATE\n    USING {}\n    WITH CHECK {};\n",
                            policy_name, table_name, scoped_expr, scoped_expr
                        )),
                        _ => ddl.push_str(&format!(
                            "CREATE POLICY \"{}\" ON \"{}\"\n    AS RESTRICTIVE\n    FOR {}\n    USING {};\n",
                            policy_name, table_name, cmd, scoped_expr
                        )),
                    }
                } else {
                    for cmd in cmd_list {
                        let cmd_policy = format!("{}_{}", policy_name, cmd.to_ascii_lowercase());
                        match cmd {
                            "INSERT" => ddl.push_str(&format!(
                                "CREATE POLICY \"{}\" ON \"{}\"\n    AS RESTRICTIVE\n    FOR INSERT\n    WITH CHECK {};\n",
                                cmd_policy, table_name, scoped_expr
                            )),
                            "UPDATE" => ddl.push_str(&format!(
                                "CREATE POLICY \"{}\" ON \"{}\"\n    AS RESTRICTIVE\n    FOR UPDATE\n    USING {}\n    WITH CHECK {};\n",
                                cmd_policy, table_name, scoped_expr, scoped_expr
                            )),
                            _ => ddl.push_str(&format!(
                                "CREATE POLICY \"{}\" ON \"{}\"\n    AS RESTRICTIVE\n    FOR {}\n    USING {};\n",
                                cmd_policy, table_name, cmd, scoped_expr
                            )),
                        }
                    }
                }
            }
        }

        // Register Permission Set in _bos_meta_objects catalog
        let perm_json = serde_json::to_string(ps).unwrap_or_else(|_| "{}".to_string());
        ddl.push_str(&format!(
            r#"INSERT INTO "_bos_meta_objects" ("object_type", "object_name", "package_name", "caption", "definition")
VALUES ('permissionset', {}, {}, {}, {}::jsonb)
ON CONFLICT ("object_type", "object_name", "package_name") DO UPDATE
SET "definition" = EXCLUDED."definition", "caption" = EXCLUDED."caption", "updated_at" = NOW();
"#,
            sql_literal(&ps.name),
            sql_literal(package),
            sql_literal(ps.caption.as_deref().unwrap_or(&ps.name)),
            sql_literal(&perm_json)
        ));

        ddl
    }

    /// Register a BOS Query in `_bos_meta_objects` for the package being applied.
    pub fn generate_query_catalog_ddl(&self, query: &bosc_ir::QueryIR, package: &str) -> String {
        let query_json = serde_json::to_string(query).unwrap_or_else(|_| "{}".to_string());
        format!(
            r#"-- BOS Query Registration: {}
INSERT INTO "_bos_meta_objects" ("object_type", "object_name", "package_name", "caption", "definition")
VALUES ('query', {}, {}, {}, {}::jsonb)
ON CONFLICT ("object_type", "object_name", "package_name") DO UPDATE
SET "definition" = EXCLUDED."definition", "caption" = EXCLUDED."caption", "updated_at" = NOW();
"#,
            query.name,
            sql_literal(&query.name),
            sql_literal(package),
            sql_literal(query.caption.as_deref().unwrap_or(&query.name)),
            sql_literal(&query_json)
        )
    }
}
