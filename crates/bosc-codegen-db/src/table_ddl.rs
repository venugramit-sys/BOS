use bosc_ir::*;
use crate::PostgresGenerator;

use crate::relations;
use crate::sanitize::{rls_isolation_policy_ddl, to_snake_case};

pub fn flowfield_subquery_expr(table: &TableIR, ff: &bosc_ir::FlowFieldIR) -> String {
    if !ff.sql_subquery.trim().is_empty() {
        let mut rewritten = ff.sql_subquery.clone();
        rewritten = rewritten.replace(&format!("\"{}\".", table.sql_table_name), "t.");
        rewritten = rewritten.replace(&format!("\"{}\".", table.name.to_lowercase()), "t.");
        rewritten = rewritten.replace(&format!("\"{}\".", to_snake_case(&table.name)), "t.");
        rewritten = rewritten.replace(&format!("\"{}\".", table.name), "t.");
        rewritten = rewritten.replace(&format!("{}.", table.sql_table_name), "t.");
        let trimmed = rewritten.trim();
        if trimmed.starts_with('(') && trimmed.ends_with(')') {
            trimmed.to_string()
        } else {
            format!("({})", trimmed)
        }
    } else if let Some(target_col) = &ff.target_column {
        let mut where_parts = vec!["\"_tenant_id\" = t.\"_tenant_id\"".to_string()];
        if table.data_per_company {
            where_parts.push("\"_company_id\" = t.\"_company_id\"".to_string());
        }
        for col in &ff.index_columns {
            let safe_col = to_snake_case(col);
            let src_col = if table.columns.iter().any(|c| c.sql_name == safe_col) {
                safe_col.clone()
            } else if let Some(pk) = table.primary_key.first() {
                to_snake_case(pk)
            } else {
                safe_col.clone()
            };
            where_parts.push(format!("\"{}\" = t.\"{}\"", safe_col, src_col));
        }
        let where_clause = where_parts.join(" AND ");

        match ff.func {
            FlowFieldFuncIR::Exist => format!(
                "(SELECT EXISTS(SELECT 1 FROM \"{}\" WHERE {}))",
                to_snake_case(&ff.target_table),
                where_clause
            ),
            FlowFieldFuncIR::Lookup => format!(
                "(SELECT \"{}\" FROM \"{}\" WHERE {} LIMIT 1)",
                to_snake_case(target_col),
                to_snake_case(&ff.target_table),
                where_clause
            ),
            _ => {
                let func_sql = match ff.func {
                    FlowFieldFuncIR::Sum => "SUM",
                    FlowFieldFuncIR::Average => "AVG",
                    FlowFieldFuncIR::Count => "COUNT",
                    FlowFieldFuncIR::Min => "MIN",
                    FlowFieldFuncIR::Max => "MAX",
                    _ => "SUM",
                };
                format!(
                    "(SELECT COALESCE({}(\"{}\"), 0) FROM \"{}\" WHERE {})",
                    func_sql,
                    to_snake_case(target_col),
                    to_snake_case(&ff.target_table),
                    where_clause
                )
            }
        }
    } else {
        "NULL".to_string()
    }
}

/// Tenant / company placeholder of a setup row created before any tenant exists.
const NIL_UUID: &str = "00000000-0000-0000-0000-000000000000";

impl PostgresGenerator {
    /// Formats column DDL supporting PostgreSQL generated stored formula columns
    pub fn format_column_ddl(col: &ColumnIR) -> String {
        Self::format_column_ddl_opt(col, true)
    }

    /// Formats column DDL with option to omit inline UNIQUE (required for partitioned tables)
    pub fn format_column_ddl_opt(col: &ColumnIR, include_inline_unique: bool) -> String {
        let mut line = format!("    \"{}\" {}", col.sql_name, col.sql_type);
        if let Some(form) = &col.formula {
            line.push_str(&format!(" GENERATED ALWAYS AS ({}) STORED", form));
        } else {
            if !col.is_nullable {
                line.push_str(" NOT NULL");
            }
            if let Some(def) = &col.default_val {
                line.push_str(&format!(" DEFAULT {}", def));
            }
            if col.is_unique && include_inline_unique {
                line.push_str(" UNIQUE");
            }
            if let Some(chk) = &col.check_constraint {
                let trimmed = chk.trim();
                if !trimmed.is_empty() {
                    line.push_str(&format!(" CHECK ({})", trimmed));
                }
            }
        }
        line
    }

    fn append_table_check_constraints(ddl: &mut String, table: &TableIR) {
        for chk in &table.check_constraints {
            let cond = chk.condition.trim();
            if !cond.is_empty() {
                ddl.push_str(&format!("    CONSTRAINT \"{}\" CHECK ({}),\n", chk.name, cond));
            }
        }
    }


    pub fn generate_table_flowfield_views(&self, table: &TableIR) -> String {
        let mut ddl = String::new();
        if !table.flow_fields.is_empty() {
            let mut ff_selects = Vec::new();
            for ff in &table.flow_fields {
                let expr = flowfield_subquery_expr(table, ff);
                ff_selects.push(format!("{} AS \"{}\"", expr, to_snake_case(&ff.name)));
            }
            ddl.push_str(&format!(
                "CREATE OR REPLACE VIEW \"{}_view\" AS SELECT t.*, {} FROM \"{}\" t;\n",
                table.sql_table_name, ff_selects.join(", "), table.sql_table_name
            ));
        }
        ddl
    }

    /// SIFT (SumIndexField Technology) covering indexes on target tables for `table`'s FlowFields
    pub fn generate_table_sift_indexes(&self, table: &TableIR) -> String {
        let mut ddl = String::new();
        for ff in &table.flow_fields {
            if ff.target_column.is_some() || !ff.target_table.trim().is_empty() {
                ddl.push_str(&sift_index_ddl(ff, table.data_per_company));
            }
        }
        ddl
    }

    /// Foreign keys for the `relation` fields of `table` (see [`relations`]).
    pub fn generate_relations(&self, table: &TableIR) -> String {
        if matches!(table.table_type, TableTypeIR::Virtual | TableTypeIR::Temporary) {
            return String::new();
        }
        relations::generate_relations(self.strategy, table)
    }

    /// Structure, relations, sift indexes, and flowfield views of a single table.
    pub fn generate_table(&self, table: &TableIR) -> String {
        let mut ddl = self.generate_table_structure(table);
        ddl.push_str(&self.generate_relations(table));
        ddl.push_str(&self.generate_table_sift_indexes(table));
        ddl.push_str(&self.generate_table_flowfield_views(table));
        ddl
    }

    /// Generate Ahead-of-Time Prepared SQL Statements for instant database connection pipelining

    pub fn generate_table_structure(&self, table: &TableIR) -> String {
        let mut ddl = String::new();
        ddl.push_str(&format!(
            "-- Table: {} ({:?}, Strategy: {})\n",
            table.name,
            table.table_type,
            self.strategy.as_str()
        ));

        if table.table_type == TableTypeIR::Virtual {
            ddl.push_str(&format!(
                "-- Virtual Table {} (in-memory runtime projection; no physical DDL emitted)\n",
                table.name
            ));
            return ddl;
        }

        if table.table_type == TableTypeIR::Temporary {
            ddl.push_str(&format!(
                "CREATE UNLOGGED TABLE IF NOT EXISTS \"{}\" (\n",
                table.sql_table_name
            ));
            ddl.push_str("    \"_id\" UUID PRIMARY KEY DEFAULT gen_random_uuid(),\n");
            ddl.push_str("    \"_tenant_id\" UUID NOT NULL,\n");
            if table.data_per_company {
                ddl.push_str("    \"_company_id\" UUID NOT NULL,\n");
            }
            ddl.push_str("    \"_created_at\" TIMESTAMPTZ NOT NULL DEFAULT NOW(),\n");
            ddl.push_str("    \"_created_by\" UUID,\n");
            ddl.push_str("    \"_updated_at\" TIMESTAMPTZ NOT NULL DEFAULT NOW(),\n");
            ddl.push_str("    \"_updated_by\" UUID,\n");
            ddl.push_str("    \"_system_version\" BIGINT NOT NULL DEFAULT 1,\n");

            for col in &table.columns {
                ddl.push_str(&Self::format_column_ddl(col));
                ddl.push_str(",\n");
            }
            Self::append_table_check_constraints(&mut ddl, table);
            if ddl.ends_with(",\n") {
                ddl.pop();
                ddl.pop();
                ddl.push('\n');
            }
            ddl.push_str(");\n\n");
            return ddl;
        }

        match self.strategy {
            StorageStrategyIR::Partitioned => {
                // Partitioned table definition
                ddl.push_str(&format!("CREATE TABLE IF NOT EXISTS \"{}\" (\n", table.sql_table_name));
                ddl.push_str("    \"_id\" UUID DEFAULT gen_random_uuid(),\n");
                ddl.push_str("    \"_tenant_id\" UUID NOT NULL,\n");
                if table.data_per_company {
                    ddl.push_str("    \"_company_id\" UUID NOT NULL,\n");
                }
                ddl.push_str("    \"_created_at\" TIMESTAMPTZ NOT NULL DEFAULT NOW(),\n");
                ddl.push_str("    \"_created_by\" UUID,\n");
                ddl.push_str("    \"_updated_at\" TIMESTAMPTZ NOT NULL DEFAULT NOW(),\n");
                ddl.push_str("    \"_updated_by\" UUID,\n");
                ddl.push_str("    \"_system_version\" BIGINT NOT NULL DEFAULT 1,\n");

                for col in &table.columns {
                    ddl.push_str(&Self::format_column_ddl_opt(col, false));
                    ddl.push_str(",\n");
                }

                for col in &table.columns {
                    if col.is_unique {
                        let uq_name = crate::sanitize::truncate_pg_ident(&format!(
                            "uq_{}_{}",
                            table.sql_table_name, col.sql_name
                        ));
                        ddl.push_str(&format!(
                            "    CONSTRAINT \"{}\" UNIQUE (\"_tenant_id\", \"{}\"),\n",
                            uq_name, col.sql_name
                        ));
                    }
                }
                Self::append_table_check_constraints(&mut ddl, table);

                ddl.push_str("    PRIMARY KEY (\"_tenant_id\", \"_id\")\n");
                ddl.push_str(") PARTITION BY LIST (\"_tenant_id\");\n\n");

                // Default partition
                ddl.push_str(&format!(
                    "CREATE TABLE IF NOT EXISTS \"{}_default\" PARTITION OF \"{}\" DEFAULT;\n\n",
                    table.sql_table_name, table.sql_table_name
                ));
            }
            StorageStrategyIR::SchemaPerCompany => {
                if table.data_per_company {
                    ddl.push_str("CREATE SCHEMA IF NOT EXISTS \"comp_default\";\n");
                    ddl.push_str(&format!("CREATE TABLE IF NOT EXISTS \"comp_default\".\"{}\" (\n", table.sql_table_name));
                    ddl.push_str("    \"_id\" UUID PRIMARY KEY DEFAULT gen_random_uuid(),\n");
                    ddl.push_str("    \"_tenant_id\" UUID NOT NULL,\n");
                    ddl.push_str("    \"_company_id\" UUID NOT NULL,\n");
                    ddl.push_str("    \"_created_at\" TIMESTAMPTZ NOT NULL DEFAULT NOW(),\n");
                    ddl.push_str("    \"_created_by\" UUID,\n");
                    ddl.push_str("    \"_updated_at\" TIMESTAMPTZ NOT NULL DEFAULT NOW(),\n");
                    ddl.push_str("    \"_updated_by\" UUID,\n");
                    ddl.push_str("    \"_system_version\" BIGINT NOT NULL DEFAULT 1,\n");

                    for col in &table.columns {
                        ddl.push_str(&Self::format_column_ddl(col));
                        ddl.push_str(",\n");
                    }
                    Self::append_table_check_constraints(&mut ddl, table);
                    if ddl.ends_with(",\n") {
                        ddl.pop();
                        ddl.pop();
                        ddl.push('\n');
                    }
                    ddl.push_str(");\n\n");
                }

                // Also create public base table for fallback & shared tables
                ddl.push_str(&format!("CREATE TABLE IF NOT EXISTS \"public\".\"{}\" (\n", table.sql_table_name));
                ddl.push_str("    \"_id\" UUID PRIMARY KEY DEFAULT gen_random_uuid(),\n");
                ddl.push_str("    \"_tenant_id\" UUID NOT NULL,\n");
                if table.data_per_company {
                    ddl.push_str("    \"_company_id\" UUID NOT NULL,\n");
                }
                ddl.push_str("    \"_created_at\" TIMESTAMPTZ NOT NULL DEFAULT NOW(),\n");
                ddl.push_str("    \"_created_by\" UUID,\n");
                ddl.push_str("    \"_updated_at\" TIMESTAMPTZ NOT NULL DEFAULT NOW(),\n");
                ddl.push_str("    \"_updated_by\" UUID,\n");
                ddl.push_str("    \"_system_version\" BIGINT NOT NULL DEFAULT 1,\n");

                for col in &table.columns {
                    ddl.push_str(&Self::format_column_ddl(col));
                    ddl.push_str(",\n");
                }
                Self::append_table_check_constraints(&mut ddl, table);
                if ddl.ends_with(",\n") {
                    ddl.pop();
                    ddl.pop();
                    ddl.push('\n');
                }
                ddl.push_str(");\n\n");
            }
            StorageStrategyIR::TablePerCompany => {
                if table.data_per_company {
                    // Physical table per company: default$customer
                    ddl.push_str(&format!("CREATE TABLE IF NOT EXISTS \"default${}\" (\n", table.sql_table_name));
                    ddl.push_str("    \"_id\" UUID PRIMARY KEY DEFAULT gen_random_uuid(),\n");
                    ddl.push_str("    \"_tenant_id\" UUID NOT NULL,\n");
                    ddl.push_str("    \"_company_id\" UUID NOT NULL,\n");
                    ddl.push_str("    \"_created_at\" TIMESTAMPTZ NOT NULL DEFAULT NOW(),\n");
                    ddl.push_str("    \"_created_by\" UUID,\n");
                    ddl.push_str("    \"_updated_at\" TIMESTAMPTZ NOT NULL DEFAULT NOW(),\n");
                    ddl.push_str("    \"_updated_by\" UUID,\n");
                    ddl.push_str("    \"_system_version\" BIGINT NOT NULL DEFAULT 1,\n");

                    for col in &table.columns {
                        ddl.push_str(&Self::format_column_ddl(col));
                        ddl.push_str(",\n");
                    }
                    Self::append_table_check_constraints(&mut ddl, table);
                    if ddl.ends_with(",\n") {
                        ddl.pop();
                        ddl.pop();
                        ddl.push('\n');
                    }
                    ddl.push_str(");\n\n");
                }

                // Public table / fallback
                ddl.push_str(&format!("CREATE TABLE IF NOT EXISTS \"{}\" (\n", table.sql_table_name));
                ddl.push_str("    \"_id\" UUID PRIMARY KEY DEFAULT gen_random_uuid(),\n");
                ddl.push_str("    \"_tenant_id\" UUID NOT NULL,\n");
                if table.data_per_company {
                    ddl.push_str("    \"_company_id\" UUID NOT NULL,\n");
                }
                ddl.push_str("    \"_created_at\" TIMESTAMPTZ NOT NULL DEFAULT NOW(),\n");
                ddl.push_str("    \"_created_by\" UUID,\n");
                ddl.push_str("    \"_updated_at\" TIMESTAMPTZ NOT NULL DEFAULT NOW(),\n");
                ddl.push_str("    \"_updated_by\" UUID,\n");
                ddl.push_str("    \"_system_version\" BIGINT NOT NULL DEFAULT 1,\n");

                for col in &table.columns {
                    ddl.push_str(&Self::format_column_ddl(col));
                    ddl.push_str(",\n");
                }
                Self::append_table_check_constraints(&mut ddl, table);
                if ddl.ends_with(",\n") {
                    ddl.pop();
                    ddl.pop();
                    ddl.push('\n');
                }
                ddl.push_str(");\n\n");
            }
            StorageStrategyIR::SharedRLS => {
                // High density shared table
                ddl.push_str(&format!("CREATE TABLE IF NOT EXISTS \"{}\" (\n", table.sql_table_name));
                ddl.push_str("    \"_id\" UUID PRIMARY KEY DEFAULT gen_random_uuid(),\n");
                ddl.push_str("    \"_tenant_id\" UUID NOT NULL,\n");
                if table.data_per_company {
                    ddl.push_str("    \"_company_id\" UUID NOT NULL,\n");
                }
                ddl.push_str("    \"_created_at\" TIMESTAMPTZ NOT NULL DEFAULT NOW(),\n");
                ddl.push_str("    \"_created_by\" UUID,\n");
                ddl.push_str("    \"_updated_at\" TIMESTAMPTZ NOT NULL DEFAULT NOW(),\n");
                ddl.push_str("    \"_updated_by\" UUID,\n");
                ddl.push_str("    \"_system_version\" BIGINT NOT NULL DEFAULT 1,\n");

                for col in &table.columns {
                    ddl.push_str(&Self::format_column_ddl(col));
                    ddl.push_str(",\n");
                }
                Self::append_table_check_constraints(&mut ddl, table);
                if ddl.ends_with(",\n") {
                    ddl.pop();
                    ddl.pop();
                    ddl.push('\n');
                }
                ddl.push_str(");\n\n");
            }
        }

        // Auto-Evolve Schema: Automatically synchronize newly added columns to existing tables
        for col in &table.columns {
            let col_clause = if let Some(expr) = &col.formula {
                format!("{} GENERATED ALWAYS AS ({}) STORED", col.sql_type, expr)
            } else {
                let default_clause = col
                    .default_val
                    .as_ref()
                    .map(|d| format!(" DEFAULT {}", d))
                    .unwrap_or_default();
                let nullable_clause = if col.is_nullable { "" } else { " NOT NULL" };
                let check_clause = col
                    .check_constraint
                    .as_ref()
                    .map(|c| c.trim())
                    .filter(|c| !c.is_empty())
                    .map(|c| format!(" CHECK ({})", c))
                    .unwrap_or_default();
                format!("{}{}{}{}", col.sql_type, default_clause, nullable_clause, check_clause)
            };

            match self.strategy {
                StorageStrategyIR::SharedRLS | StorageStrategyIR::Partitioned => {
                    ddl.push_str(&format!(
                        "ALTER TABLE IF EXISTS \"{}\" ADD COLUMN IF NOT EXISTS \"{}\" {};\n",
                        table.sql_table_name, col.sql_name, col_clause
                    ));
                }
                StorageStrategyIR::SchemaPerCompany => {
                    if table.data_per_company {
                        ddl.push_str(&format!(
                            "ALTER TABLE IF EXISTS \"comp_default\".\"{}\" ADD COLUMN IF NOT EXISTS \"{}\" {};\n",
                            table.sql_table_name, col.sql_name, col_clause
                        ));
                    }
                    ddl.push_str(&format!(
                        "ALTER TABLE IF EXISTS \"public\".\"{}\" ADD COLUMN IF NOT EXISTS \"{}\" {};\n",
                        table.sql_table_name, col.sql_name, col_clause
                    ));
                }
                StorageStrategyIR::TablePerCompany => {
                    if table.data_per_company {
                        ddl.push_str(&format!(
                            "ALTER TABLE IF EXISTS \"default${}\" ADD COLUMN IF NOT EXISTS \"{}\" {};\n",
                            table.sql_table_name, col.sql_name, col_clause
                        ));
                    }
                    ddl.push_str(&format!(
                        "ALTER TABLE IF EXISTS \"{}\" ADD COLUMN IF NOT EXISTS \"{}\" {};\n",
                        table.sql_table_name, col.sql_name, col_clause
                    ));
                }
            }
        }

        // Indexes
        for idx in &table.indexes {
            let mut cols_vec = idx.columns.clone();
            if self.strategy == StorageStrategyIR::Partitioned && idx.is_unique && !cols_vec.contains(&"_tenant_id".to_string()) {
                cols_vec.insert(0, "_tenant_id".to_string());
            }
            let cols = cols_vec.iter().map(|c| format!("\"{}\"", c)).collect::<Vec<_>>().join(", ");
            let unique = if idx.is_unique { "UNIQUE " } else { "" };
            let include_clause = if !idx.include_columns.is_empty() {
                let inc = idx.include_columns.iter().map(|c| format!("\"{}\"", c)).collect::<Vec<_>>().join(", ");
                format!(" INCLUDE ({})", inc)
            } else {
                String::new()
            };
            ddl.push_str(&format!(
                "CREATE {}INDEX IF NOT EXISTS \"{}\" ON \"{}\" ({}){};\n",
                unique, idx.name, table.sql_table_name, cols, include_clause
            ));
        }

        // Custom Primary Key Unique Index (ensures ON CONFLICT and FK references work on user-declared primaryKey)
        let custom_pk_cols: Vec<String> = table
            .primary_key
            .iter()
            .filter(|pk| *pk != "_id" && table.columns.iter().any(|c| c.sql_name == **pk || c.name.eq_ignore_ascii_case(pk)))
            .cloned()
            .collect();
        if !custom_pk_cols.is_empty() {
            let mut pk_idx_cols = custom_pk_cols.clone();
            if self.strategy == StorageStrategyIR::Partitioned && !pk_idx_cols.contains(&"_tenant_id".to_string()) {
                pk_idx_cols.insert(0, "_tenant_id".to_string());
            }
            let pk_cols_sql = pk_idx_cols.iter().map(|c| format!("\"{}\"", c)).collect::<Vec<_>>().join(", ");
            let pk_idx_name = crate::sanitize::truncate_pg_ident(&format!(
                "uq_pk_{}_{}",
                table.sql_table_name,
                custom_pk_cols.join("_")
            ));
            ddl.push_str(&format!(
                "CREATE UNIQUE INDEX IF NOT EXISTS \"{}\" ON \"{}\" ({});\n",
                pk_idx_name, table.sql_table_name, pk_cols_sql
            ));
        }

        // Multi-tenant and foreign key indexing (D08 / L2-2, DBI-04)
        if self.strategy == StorageStrategyIR::SharedRLS || self.strategy == StorageStrategyIR::Partitioned {
            if table.data_per_company {
                ddl.push_str(&format!(
                    "CREATE INDEX IF NOT EXISTS \"idx_{}_tenant_comp\" ON \"{}\" (\"_tenant_id\", \"_company_id\");\n",
                    table.sql_table_name, table.sql_table_name
                ));
            } else {
                ddl.push_str(&format!(
                    "CREATE INDEX IF NOT EXISTS \"idx_{}_tenant\" ON \"{}\" (\"_tenant_id\");\n",
                    table.sql_table_name, table.sql_table_name
                ));
            }
        }
        for col in &table.columns {
            if col.foreign_key.is_some() {
                let fk_idx_name = crate::sanitize::truncate_pg_ident(&format!(
                    "idx_fk_{}_{}",
                    table.sql_table_name, col.sql_name
                ));
                if (self.strategy == StorageStrategyIR::SharedRLS || self.strategy == StorageStrategyIR::Partitioned) && !col.sql_name.starts_with('_') {
                    ddl.push_str(&format!(
                        "CREATE INDEX IF NOT EXISTS \"{}\" ON \"{}\" (\"_tenant_id\", \"{}\");\n",
                        fk_idx_name, table.sql_table_name, col.sql_name
                    ));
                } else {
                    ddl.push_str(&format!(
                        "CREATE INDEX IF NOT EXISTS \"{}\" ON \"{}\" (\"{}\");\n",
                        fk_idx_name, table.sql_table_name, col.sql_name
                    ));
                }
            }
        }

        // Row-Level Security: Multi-tenant and Company-Only isolation
        if self.strategy == StorageStrategyIR::SharedRLS || self.strategy == StorageStrategyIR::Partitioned {
            ddl.push_str(&format!("ALTER TABLE \"{}\" ENABLE ROW LEVEL SECURITY;\n", table.sql_table_name));
            ddl.push_str(&format!("ALTER TABLE \"{}\" FORCE ROW LEVEL SECURITY;\n", table.sql_table_name));
            ddl.push_str(&format!("DROP POLICY IF EXISTS \"tenant_isolation_{}\" ON \"{}\";\n", table.sql_table_name, table.sql_table_name));
            ddl.push_str(&format!("DROP POLICY IF EXISTS \"bos_isolation_{}\" ON \"{}\";\n", table.sql_table_name, table.sql_table_name));
            ddl.push_str(&format!("DROP POLICY IF EXISTS \"bos_base_{}\" ON \"{}\";\n", table.sql_table_name, table.sql_table_name));

            // Base permissive policy allowing operations subjected to restrictive isolation
            ddl.push_str(&format!(
                "CREATE POLICY \"bos_base_{}\" ON \"{}\"\n    FOR ALL\n    USING (true)\n    WITH CHECK (true);\n",
                table.sql_table_name, table.sql_table_name
            ));

            ddl.push_str(&rls_isolation_policy_ddl(&table.sql_table_name, table.data_per_company, false));
        }

        // Temporal History Table & Archival Trigger
        if table.table_type == TableTypeIR::Temporal {
            ddl.push_str(&format!(
                r#"
CREATE TABLE IF NOT EXISTS "{table_name}_history" (
    "_history_id" UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    "_record_id" UUID NOT NULL,
    "_tenant_id" UUID,
    "_system_version" BIGINT NOT NULL,
    "_operation" VARCHAR(16) NOT NULL,
    "_valid_from" TIMESTAMPTZ NOT NULL,
    "_valid_to" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "_snapshot" JSONB NOT NULL
);
CREATE INDEX IF NOT EXISTS "idx_{table_name}_history_rec" ON "{table_name}_history" ("_tenant_id", "_record_id", "_valid_to");

CREATE OR REPLACE FUNCTION "archive_temporal_{table_name}"()
RETURNS TRIGGER AS $$
BEGIN
    INSERT INTO "{table_name}_history" (
        "_record_id", "_tenant_id", "_system_version", "_operation", "_valid_from", "_valid_to", "_snapshot"
    ) VALUES (
        OLD."_id",
        OLD."_tenant_id",
        OLD."_system_version",
        TG_OP,
        OLD."_updated_at",
        NOW(),
        to_jsonb(OLD)
    );
    IF TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

DROP TRIGGER IF EXISTS "trg_temporal_{table_name}" ON "{table_name}";
CREATE TRIGGER "trg_temporal_{table_name}"
    BEFORE UPDATE OR DELETE ON "{table_name}"
    FOR EACH ROW EXECUTE FUNCTION "archive_temporal_{table_name}"();
"#,
                table_name = table.sql_table_name
            ));
        }

        // Setup Singleton Auto-Seed
        if table.table_type == TableTypeIR::Setup {
            let pk_col = table
                .primary_key
                .first()
                .map(|pk| {
                    table
                        .columns
                        .iter()
                        .find(|c| c.name.eq_ignore_ascii_case(pk) || c.sql_name.eq_ignore_ascii_case(pk))
                        .map(|c| c.sql_name.clone())
                        .unwrap_or_else(|| to_snake_case(pk))
                })
                .unwrap_or_else(|| "primary_key_code".to_string());
            let (company_col, company_val) = if table.data_per_company {
                (
                    ", \"_company_id\"",
                    ", current_setting('bos.current_company_id')::uuid",
                )
            } else {
                ("", "")
            };
            // Row security is forced and rejects a row whose tenant differs from the session's, so
            // the placeholder ids are published as the session identity for this one insert. Without
            // that, a role that cannot bypass row security loses the whole install to a rollback.
            ddl.push_str(&format!(
                r#"
-- Setup Singleton Auto-Seed for "{tbl}"
DO $$
DECLARE
    v_tenant text := COALESCE(current_setting('bos.current_tenant_id', true), '');
    v_company text := COALESCE(current_setting('bos.current_company_id', true), '');
BEGIN
    PERFORM set_config('bos.current_tenant_id', COALESCE(NULLIF(v_tenant, ''), '{NIL_UUID}'), true);
    PERFORM set_config('bos.current_company_id', COALESCE(NULLIF(v_company, ''), '{NIL_UUID}'), true);
    INSERT INTO "{tbl}" ("{pk_col}", "_tenant_id"{company_col}) VALUES ('PRIMARY', current_setting('bos.current_tenant_id')::uuid{company_val}) ON CONFLICT DO NOTHING;
    PERFORM set_config('bos.current_tenant_id', v_tenant, true);
    PERFORM set_config('bos.current_company_id', v_company, true);
END $$;
"#,
                tbl = table.sql_table_name,
            ));
        }

        // Ledger Protection Triggers
        if table.table_type == TableTypeIR::Ledger {
            ddl.push_str(&format!(
                r#"
CREATE OR REPLACE FUNCTION "guard_immutable_{table_name}"()
RETURNS TRIGGER AS $$
BEGIN
    IF current_setting('bos.privileged_override', true) = 'true' THEN
        INSERT INTO "_system_privileged_audit_log" (
            "table_name", "record_id", "action", "reason", "ticket_ref", "authorized_by", "old_values", "new_values"
        ) VALUES (
            '{table_name}',
            OLD."_id"::text,
            TG_OP,
            COALESCE(current_setting('bos.privileged_reason', true), 'MANUAL_PRIVILEGED_OVERRIDE'),
            COALESCE(current_setting('bos.privileged_ticket', true), 'N/A'),
            COALESCE(current_setting('bos.privileged_authorizer', true), 'SUPERUSER'),
            to_jsonb(OLD),
            CASE WHEN TG_OP = 'DELETE' THEN NULL ELSE to_jsonb(NEW) END
        );
        IF TG_OP = 'DELETE' THEN
            RETURN OLD;
        END IF;
        RETURN NEW;
    END IF;

    RAISE EXCEPTION 'CANNOT % IMMUTABLE LEDGER TABLE: % (Requires Privileged Override)', TG_OP, '{table_name}';
END;
$$ LANGUAGE plpgsql;

DROP TRIGGER IF EXISTS "trg_immutable_{table_name}" ON "{table_name}";
CREATE TRIGGER "trg_immutable_{table_name}"
    BEFORE UPDATE OR DELETE ON "{table_name}"
    FOR EACH ROW EXECUTE FUNCTION "guard_immutable_{table_name}"();
"#,
                table_name = table.sql_table_name
            ));
        }

        // Referential Deletion Protection Trigger (Dynamics NAV OnDelete / RestrictIfLedgerExists Pattern)
        let should_protect_delete = table.on_delete.as_deref() == Some("RestrictIfLedgerExists")
            || table.on_delete.as_deref() == Some("Restrict");

        if !should_protect_delete {
            ddl.push_str(&format!(
                "DROP TRIGGER IF EXISTS \"trg_guard_delete_{table_name}\" ON \"{table_name}\";\n",
                table_name = table.sql_table_name
            ));
        } else {
            let mut check_statements = Vec::new();
            for ff in &table.flow_fields {
                let target_tbl = to_snake_case(&ff.target_table);
                if target_tbl.is_empty() {
                    continue;
                }
                if let Some(pk) = table.primary_key.first() {
                    let pk_col = table
                        .columns
                        .iter()
                        .find(|c| c.name.eq_ignore_ascii_case(pk) || c.sql_name.eq_ignore_ascii_case(pk))
                        .map(|c| c.sql_name.clone())
                        .unwrap_or_else(|| to_snake_case(pk));
                    let fk_candidate = ff
                        .index_columns
                        .first()
                        .map(|c| to_snake_case(c))
                        .filter(|c| !c.is_empty())
                        .unwrap_or_else(|| format!("{}_{}", table.sql_table_name, pk_col));
                    let company_clause = if table.data_per_company {
                        " AND \"_company_id\" IS NOT DISTINCT FROM OLD.\"_company_id\""
                    } else {
                        ""
                    };
                    check_statements.push(format!(
                        "    BEGIN\n        IF EXISTS (SELECT 1 FROM \"{target}\" WHERE \"{fk}\" = OLD.\"{pk}\" AND \"_tenant_id\" IS NOT DISTINCT FROM OLD.\"_tenant_id\"{company_clause}) THEN\n            RAISE EXCEPTION 'CANNOT DELETE RECORD IN %: Linked ledger entries exist in {target} (Referential Integrity Violation)', '{src}';\n        END IF;\n    EXCEPTION WHEN undefined_table OR undefined_column THEN\n        NULL;\n    END;\n",
                        target = target_tbl,
                        fk = fk_candidate,
                        pk = pk_col,
                        company_clause = company_clause,
                        src = table.sql_table_name
                    ));
                }
            }

            if !check_statements.is_empty() {
                ddl.push_str(&format!(
                    r#"
CREATE OR REPLACE FUNCTION "guard_delete_{table_name}"()
RETURNS TRIGGER AS $$
BEGIN
{checks}    RETURN OLD;
END;
$$ LANGUAGE plpgsql;

DROP TRIGGER IF EXISTS "trg_guard_delete_{table_name}" ON "{table_name}";
CREATE TRIGGER "trg_guard_delete_{table_name}"
    BEFORE DELETE ON "{table_name}"
    FOR EACH ROW EXECUTE FUNCTION "guard_delete_{table_name}"();
"#,
                    table_name = table.sql_table_name,
                    checks = check_statements.join("")
                ));
            }
        }

        // Dual-Tier Defensive Architecture: Native PostgreSQL Check Constraints
        for col in &table.columns {
            if let Some(chk) = &col.check_constraint {
                let chk_name = crate::sanitize::truncate_pg_ident(&format!(
                    "chk_{}_{}",
                    table.sql_table_name, col.sql_name
                ));
                ddl.push_str(&format!(
                    "ALTER TABLE \"{}\" DROP CONSTRAINT IF EXISTS \"{}\";\nALTER TABLE \"{}\" ADD CONSTRAINT \"{}\" CHECK ({});\n",
                    table.sql_table_name, chk_name, table.sql_table_name, chk_name, chk
                ));
            }
        }
        for chk in &table.check_constraints {
            ddl.push_str(&format!(
                "ALTER TABLE \"{}\" DROP CONSTRAINT IF EXISTS \"{}\";\nALTER TABLE \"{}\" ADD CONSTRAINT \"{}\" CHECK ({});\n",
                table.sql_table_name, chk.name, table.sql_table_name, chk.name, chk.condition
            ));
        }

        ddl
    }


    pub fn generate_table_extension_ddl(&self, ext: &bosc_ir::TableExtensionIR, companies: &[String]) -> String {
        let mut ddl = String::new();
        ddl.push_str(&format!("-- Table Extension: {} on Table {}\n", ext.name, ext.target_table));

        let lower_table = to_snake_case(&ext.target_table);
        let mut target_tables = vec![format!("\"public\".\"{}\"", lower_table)];
        match self.strategy {
            bosc_ir::StorageStrategyIR::SchemaPerCompany => {
                for comp in companies {
                    let schema = format!("comp_{}", comp.to_lowercase().replace('-', "_"));
                    target_tables.push(format!("\"{}\".\"{}\"", schema, lower_table));
                }
            }
            bosc_ir::StorageStrategyIR::TablePerCompany => {
                for comp in companies {
                    let tbl = format!("{}${}", comp.to_lowercase(), lower_table);
                    target_tables.push(format!("\"public\".\"{}\"", tbl));
                }
            }
            _ => {}
        }

        for target in &target_tables {
            for col in &ext.added_columns {
                let nullable_clause = if col.is_nullable { "" } else { " NOT NULL" };
                let default_clause = col
                    .default_val
                    .as_ref()
                    .map(|d| format!(" DEFAULT {}", d))
                    .unwrap_or_default();
                ddl.push_str(&format!(
                    "ALTER TABLE IF EXISTS {} ADD COLUMN IF NOT EXISTS \"{}\" {}{}{};\n",
                    target, col.sql_name, col.sql_type, default_clause, nullable_clause
                ));
            }

            for idx in &ext.added_indexes {
                let unique_clause = if idx.is_unique { "UNIQUE " } else { "" };
                let cols_joined = idx
                    .columns
                    .iter()
                    .map(|c| format!("\"{}\"", c))
                    .collect::<Vec<_>>()
                    .join(", ");
                let idx_name = crate::sanitize::truncate_pg_ident(&format!(
                    "{}_{}_{}",
                    ext.target_table,
                    ext.name.to_lowercase(),
                    idx.name
                ));
                ddl.push_str(&format!(
                    "CREATE {}INDEX IF NOT EXISTS \"{}\" ON {} ({});\n",
                    unique_clause, idx_name, target, cols_joined
                ));
            }
        }

        let relation_holder = TableIR {
            name: ext.target_table.clone(),
            sql_table_name: lower_table,
            caption: ext.target_table.clone(),
            table_type: TableTypeIR::Normal,
            data_per_company: false,
            columns: ext.added_columns.iter().filter(|c| c.foreign_key.is_some()).cloned().collect(),
            primary_key: Vec::new(),
            indexes: Vec::new(),
            flow_fields: Vec::new(),
            triggers: Vec::new(),
            check_constraints: Vec::new(),
            on_delete: None,
            renamed_from: None,
            data_classification: None,
            field_groups: Vec::new(),
        };
        ddl.push_str(&self.generate_relations(&relation_holder));

        ddl
    }
}

fn sift_index_ddl(ff: &bosc_ir::FlowFieldIR, data_per_company: bool) -> String {
    let target = to_snake_case(&ff.target_table);
    if target.is_empty() {
        return String::new();
    }
    let mut keys = vec!["\"_tenant_id\"".to_string()];
    if data_per_company {
        keys.push("\"_company_id\"".to_string());
    }
    for column in &ff.index_columns {
        let snake = to_snake_case(column);
        if snake.is_empty() {
            continue;
        }
        let quoted = format!("\"{}\"", snake);
        if !keys.contains(&quoted) {
            keys.push(quoted);
        }
    }
    let include = ff
        .target_column
        .as_ref()
        .map(|column| format!(" INCLUDE (\"{}\")", to_snake_case(column)))
        .unwrap_or_default();
    let idx_name = crate::sanitize::truncate_pg_ident(&format!(
        "idx_sift_{}_{}",
        target,
        to_snake_case(&ff.name)
    ));
    format!(
        "CREATE INDEX IF NOT EXISTS \"{}\" ON \"{}\" ({}){};\n",
        idx_name,
        target,
        keys.join(", "),
        include
    )
}

