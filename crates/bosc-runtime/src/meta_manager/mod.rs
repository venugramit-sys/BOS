use bosc_analyzer::SemanticAnalyzer;
use bosc_codegen_db::PostgresGenerator;
use bosc_ir::{DataClassificationIR, IndexIR, StateMachineIR, TableIR, TableTypeIR, sql_type_to_bos_type};
use bosc_syntax::{Lexer, Parser};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::RuntimeError;
use crate::schema_sync::{SchemaSync, SchemaSyncOptions, SchemaSyncReport, SchemaSyncRequest};


mod types;
pub use types::*;

pub struct MetaManager;

impl MetaManager {
    /// Provision the BOS System Kernel into the target PostgreSQL pool
    pub async fn provision_system_kernel(
        pool: &PgPool,
        strategy_str: Option<&str>,
    ) -> Result<SystemProvisionStatus, RuntimeError> {
        let strategy =
            bosc_ir::StorageStrategyIR::from_str_loose(strategy_str.unwrap_or("shared_rls"));
        let generator = PostgresGenerator::with_strategy(strategy);
        let ddl = generator.generate_system_kernel_ddl();

        sqlx::raw_sql(&ddl).execute(pool).await?;

        Self::get_system_status(pool).await
    }

    /// Check system provisioning status of the database
    pub async fn get_system_status(pool: &PgPool) -> Result<SystemProvisionStatus, RuntimeError> {
        // 1. Check if _bos_sys_info table exists
        let check_sys_table = r#"
            SELECT EXISTS (
                SELECT FROM information_schema.tables 
                WHERE table_schema = 'public' 
                AND table_name = '_bos_sys_info'
            ) as exists;
        "#;

        let row = sqlx::query(check_sys_table).fetch_one(pool).await?;
        let exists: bool = row.try_get("exists").unwrap_or(false);

        if !exists {
            return Ok(SystemProvisionStatus {
                is_provisioned: false,
                kernel_version: None,
                schema_version: None,
                status: None,
                storage_strategy: None,
                provisioned_at: None,
                meta_objects_count: 0,
                tenants_count: 0,
                companies_count: 0,
            });
        }

        // Check if storage_strategy column exists in _bos_sys_info
        let has_strategy_col: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = '_bos_sys_info' AND column_name = 'storage_strategy')"
        )
        .fetch_one(pool)
        .await
        .unwrap_or(false);

        let query = if has_strategy_col {
            "SELECT kernel_version, schema_version, status, COALESCE(storage_strategy, 'shared_rls') as storage_strategy, provisioned_at FROM \"_bos_sys_info\" WHERE \"id\" = 'core' LIMIT 1"
        } else {
            "SELECT kernel_version, schema_version, status, 'shared_rls' as storage_strategy, provisioned_at FROM \"_bos_sys_info\" WHERE \"id\" = 'core' LIMIT 1"
        };

        // 2. Fetch kernel info
        let sys_info_row = sqlx::query(query).fetch_optional(pool).await?;

        let (kernel_version, schema_version, status, storage_strategy, provisioned_at) =
            match sys_info_row {
                Some(r) => (
                    Some(r.try_get("kernel_version")?),
                    Some(r.try_get("schema_version")?),
                    Some(r.try_get("status")?),
                    Some(
                        r.try_get("storage_strategy")
                            .unwrap_or_else(|_| "shared_rls".to_string()),
                    ),
                    Some(r.try_get("provisioned_at")?),
                ),
                None => (None, None, None, None, None),
            };

        // 3. Count meta objects, tenants, companies
        let meta_objs_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM \"_bos_meta_objects\"")
            .fetch_one(pool)
            .await
            .unwrap_or(0);

        let tenants_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM \"_bos_tenants\"")
            .fetch_one(pool)
            .await
            .unwrap_or(0);

        let companies_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM \"_bos_companies\"")
            .fetch_one(pool)
            .await
            .unwrap_or(0);

        Ok(SystemProvisionStatus {
            is_provisioned: true,
            kernel_version,
            schema_version,
            status,
            storage_strategy,
            provisioned_at,
            meta_objects_count: meta_objs_cnt,
            tenants_count: tenants_cnt,
            companies_count: companies_cnt,
        })
    }

    /// Register a meta-object into the BOS catalog and execute its DDL if it is a table or state machine
    pub async fn register_meta_object(
        pool: &PgPool,
        req: RegisterMetaObjectRequest,
    ) -> Result<MetaObjectSummary, RuntimeError> {
        let object_type = req.object_type.to_lowercase();
        let object_name = req.name.trim().to_string();
        let package_name = req.package_name.unwrap_or_else(|| "bos.core".to_string());
        let version = req.version.unwrap_or_else(|| "1.0.0".to_string());
        let caption = req.caption.clone().unwrap_or_else(|| object_name.clone());
        let data_per_company = req.data_per_company.unwrap_or(true);

        let sub_type_str = req.sub_type.clone().unwrap_or_else(|| "Normal".to_string());
        let sql_table_name = crate::to_snake_case(&object_name);

        // 1. If object is a table, build IR and execute live DDL
        let mut ddl_to_exec = String::new();
        let strategy_str: String = sqlx::query_scalar(
            "SELECT COALESCE(storage_strategy, 'shared_rls') FROM \"_bos_sys_info\" WHERE \"id\" = 'core' LIMIT 1"
        )
        .fetch_optional(pool)
        .await
        .unwrap_or(None)
        .unwrap_or_else(|| "shared_rls".to_string());

        let strategy_ir = bosc_ir::StorageStrategyIR::from_str_loose(&strategy_str);
        let generator = PostgresGenerator::with_strategy(strategy_ir);

        if object_type == "table" {
            let table_type_ir = match sub_type_str.to_lowercase().as_str() {
                "document" => TableTypeIR::Document,
                "ledger" => TableTypeIR::Ledger,
                "temporal" => TableTypeIR::Temporal,
                "virtual" => TableTypeIR::Virtual,
                "temporary" => TableTypeIR::Temporary,
                _ => TableTypeIR::Normal,
            };

            let col_irs = req
                .columns
                .as_deref()
                .unwrap_or_default()
                .iter()
                .map(ColumnDefinition::to_column_ir)
                .collect::<Result<Vec<_>, _>>()?;

            let primary_key: Vec<String> = req
                .primary_key
                .as_ref()
                .map(|pk| pk.iter().map(|k| crate::to_snake_case(k)).collect())
                .unwrap_or_default();
            let mut indexes = Vec::new();

            // Create index for unique columns
            for col in &col_irs {
                if col.is_unique {
                    let mut cols = vec![col.sql_name.clone()];
                    if strategy_ir == bosc_ir::StorageStrategyIR::Partitioned {
                        cols.insert(0, "_tenant_id".to_string());
                    }
                    indexes.push(IndexIR {
                        name: format!("idx_{}_{}_unique", sql_table_name, col.sql_name),
                        columns: cols,
                        include_columns: Vec::new(),
                        is_unique: true,
                    });
                }
            }

            let table_ir = if let Some(ref def_val) = req.definition {
                if let Ok(mut t_ir) = serde_json::from_value::<TableIR>(def_val.clone()) {
                    t_ir.sql_table_name = sql_table_name.clone();
                    t_ir
                } else {
                    TableIR {
                        name: object_name.clone(),
                        sql_table_name: sql_table_name.clone(),
                        caption: caption.clone(),
                        table_type: table_type_ir,
                        data_per_company,
                        columns: col_irs,
                        primary_key,
                        indexes,
                        flow_fields: vec![],
                        triggers: vec![],
                        check_constraints: req.check_constraints.clone().unwrap_or_default(),
                        on_delete: None,
                        renamed_from: None,
                        data_classification: None,
                        field_groups: vec![],
                    }
                }
            } else {
                TableIR {
                    name: object_name.clone(),
                    sql_table_name: sql_table_name.clone(),
                    caption: caption.clone(),
                    table_type: table_type_ir,
                    data_per_company,
                    columns: col_irs,
                    primary_key,
                    indexes,
                    flow_fields: vec![],
                    triggers: vec![],
                    check_constraints: req.check_constraints.clone().unwrap_or_default(),
                    on_delete: None,
                    renamed_from: None,
                    data_classification: None,
                    field_groups: vec![],
                }
            };

            ddl_to_exec.push_str(&generator.generate_table_structure(&table_ir));
            ddl_to_exec.push('\n');

            // If state machine is specified alongside table
            if let Some(sm_def) = &req.state_machine {
                let sm_ir = StateMachineIR {
                    name: sm_def.name.clone(),
                    target_table: sql_table_name.clone(),
                    status_field: "status".to_string(),
                    initial_state: sm_def.initial_state.clone(),
                    states: vec![],
                    transitions: vec![],
                };
                ddl_to_exec.push_str(&generator.generate_state_machine_infrastructure(&sm_ir));
                ddl_to_exec.push('\n');
            }

            SchemaSync::sync(
                pool,
                &SchemaSyncRequest {
                    package_name: package_name.clone(),
                    source: "register".to_string(),
                    tables: vec![table_ir],
                    extensions: Vec::new(),
                    ddl: ddl_to_exec.clone(),
                    applied_by: None,
                },
                &SchemaSyncOptions {
                    allow_destructive: req.allow_destructive,
                    dry_run: false,
                },
            )
            .await?;

            // Multi-Strategy Topology Post-Processing
            if strategy_ir == bosc_ir::StorageStrategyIR::Partitioned {
                let tenant_rows = sqlx::query(
                    "SELECT tenant_id, code FROM \"_bos_tenants\" WHERE is_active = true",
                )
                .fetch_all(pool)
                .await
                .unwrap_or_default();
                for t_row in tenant_rows {
                    if let (Ok(t_id), Ok(code)) = (
                        t_row.try_get::<Uuid, _>("tenant_id"),
                        t_row.try_get::<String, _>("code"),
                    ) {
                        let clean_code = code.to_lowercase().replace('-', "_");
                        let part_ddl = format!(
                            "CREATE TABLE IF NOT EXISTS \"{table}_tenant_{code}\" PARTITION OF \"{table}\" FOR VALUES IN ('{t_id}');",
                            table = sql_table_name,
                            code = clean_code,
                            t_id = t_id
                        );
                        let _ = sqlx::raw_sql(&part_ddl).execute(pool).await;
                    }
                }
            } else if strategy_ir == bosc_ir::StorageStrategyIR::SchemaPerCompany
                && data_per_company
            {
                let comp_rows =
                    sqlx::query("SELECT code FROM \"_bos_companies\" WHERE is_active = true")
                        .fetch_all(pool)
                        .await
                        .unwrap_or_default();
                for c_row in comp_rows {
                    if let Ok(code) = c_row.try_get::<String, _>("code") {
                        let schema_name = format!("comp_{}", code.to_lowercase().replace('-', "_"));
                        let sch_ddl = format!(
                            "CREATE SCHEMA IF NOT EXISTS \"{schema}\"; CREATE TABLE IF NOT EXISTS \"{schema}\".\"{table}\" (LIKE \"public\".\"{table}\" INCLUDING ALL);",
                            schema = schema_name,
                            table = sql_table_name
                        );
                        let _ = sqlx::raw_sql(&sch_ddl).execute(pool).await;
                    }
                }
            } else if strategy_ir == bosc_ir::StorageStrategyIR::TablePerCompany && data_per_company
            {
                let comp_rows =
                    sqlx::query("SELECT code FROM \"_bos_companies\" WHERE is_active = true")
                        .fetch_all(pool)
                        .await
                        .unwrap_or_default();
                for c_row in comp_rows {
                    if let Ok(code) = c_row.try_get::<String, _>("code") {
                        let tbl_name = format!("{}${}", code.to_lowercase(), sql_table_name);
                        let tbl_ddl = format!(
                            "CREATE TABLE IF NOT EXISTS \"{tbl_name}\" (LIKE \"public\".\"{table}\" INCLUDING ALL);",
                            tbl_name = tbl_name,
                            table = sql_table_name
                        );
                        let _ = sqlx::raw_sql(&tbl_ddl).execute(pool).await;
                    }
                }
            }
        }

        // 2. Prepare definition JSON
        let mut definition = req.definition.unwrap_or_else(|| {
            serde_json::json!({
                "name": object_name,
                "type": object_type,
                "sub_type": sub_type_str,
                "data_per_company": data_per_company,
                "sql_table_name": sql_table_name,
                "columns": req.columns,
                "state_machine": req.state_machine,
            })
        });
        if let Some(obj) = definition.as_object_mut() {
            obj.entry("data_per_company")
                .or_insert_with(|| serde_json::json!(data_per_company));
            obj.entry("sql_table_name")
                .or_insert_with(|| serde_json::json!(sql_table_name));
            obj.entry("sub_type")
                .or_insert_with(|| serde_json::json!(sub_type_str));
        }

        // 3. Compute checksum
        let checksum = crate::json_sha256_checksum(&definition);

        // 4. Upsert into _bos_meta_objects
        let upsert_query = r#"
            INSERT INTO "_bos_meta_objects" (
                "object_type", "object_name", "package_name", "version", "caption",
                "sub_type", "definition", "checksum", "status", "updated_at"
            ) VALUES (
                $1, $2, $3, $4, $5, $6, $7, $8, 'active', NOW()
            )
            ON CONFLICT ("object_type", "object_name", "package_name") DO UPDATE
            SET "version" = EXCLUDED."version",
                "caption" = EXCLUDED."caption",
                "sub_type" = EXCLUDED."sub_type",
                "definition" = EXCLUDED."definition",
                "checksum" = EXCLUDED."checksum",
                "updated_at" = NOW()
            RETURNING "object_id", "created_at";
        "#;

        let row = sqlx::query(upsert_query)
            .bind(&object_type)
            .bind(&object_name)
            .bind(&package_name)
            .bind(&version)
            .bind(&caption)
            .bind(&sub_type_str)
            .bind(&definition)
            .bind(&checksum)
            .fetch_one(pool)
            .await?;

        let object_id: Uuid = row.try_get("object_id")?;
        let created_at: chrono::DateTime<chrono::Utc> = row.try_get("created_at")?;

        // ADR 12: Zero Table Sprawl. Columns, relations, and state machines are
        // stored authoritatively inside _bos_meta_objects.definition (JSONB).
        // No auxiliary dictionary table writes are required.

        let feat = definition.get("feature").and_then(|f| f.as_str()).map(|s| s.to_string());
        Ok(MetaObjectSummary {
            object_id,
            object_type,
            object_name,
            package_name,
            version,
            caption: Some(caption),
            sub_type: Some(sub_type_str),
            status: "active".to_string(),
            created_at,
            feature: feat,
            definition: Some(definition),
        })
    }

    /// Register a Table Extension (AL/BC non-invasive schema augmentation)
    pub async fn register_table_extension(
        pool: &PgPool,
        req: RegisterTableExtensionRequest,
    ) -> Result<MetaObjectSummary, RuntimeError> {
        let pkg = req.package_name.unwrap_or_else(|| "bos.custom".to_string());
        let target_table = req.target_table.trim().to_string();

        // 1. Verify target table exists
        let target_row = sqlx::query(
            "SELECT object_id, definition FROM \"_bos_meta_objects\" WHERE LOWER(object_name) = LOWER($1) OR LOWER(definition->>'sql_table_name') = LOWER($1) LIMIT 1"
        )
        .bind(&target_table)
        .fetch_optional(pool)
        .await?;

        let (target_id, mut target_ir) = match target_row {
            Some(r) => (
                r.try_get::<Uuid, _>("object_id")?,
                r.try_get::<serde_json::Value, _>("definition")?,
            ),
            None => {
                return Err(RuntimeError::NotFound(
                    "Table".to_string(),
                    target_table.clone(),
                ));
            }
        };

        // 2. Fetch strategy and companies
        let strat_str: Option<String> = sqlx::query_scalar(
            "SELECT storage_strategy FROM \"_bos_sys_info\" WHERE \"id\" = 'core' LIMIT 1",
        )
        .fetch_optional(pool)
        .await
        .unwrap_or(None);
        let strategy = bosc_ir::StorageStrategyIR::from_str_loose(
            strat_str.as_deref().unwrap_or("shared_rls"),
        );

        let comp_rows = sqlx::query("SELECT code FROM \"_bos_companies\" WHERE is_active = true")
            .fetch_all(pool)
            .await
            .unwrap_or_default();
        let companies: Vec<String> = comp_rows
            .iter()
            .filter_map(|r| r.try_get::<String, _>("code").ok())
            .collect();

        // 3. Build TableExtensionIR and generate DDL
        let ir_columns = req
            .added_columns
            .iter()
            .map(ColumnDefinition::to_column_ir)
            .collect::<Result<Vec<_>, _>>()?;

        let ext_ir = bosc_ir::TableExtensionIR {
            name: req.name.clone(),
            package_name: pkg.clone(),
            target_table: target_table.clone(),
            added_columns: ir_columns,
            added_indexes: req.added_indexes.unwrap_or_default(),
        };

        let generator = PostgresGenerator::with_strategy(strategy);
        let ddl = generator.generate_table_extension_ddl(&ext_ir, &companies);

        SchemaSync::sync(
            pool,
            &SchemaSyncRequest {
                package_name: pkg.clone(),
                source: "extension".to_string(),
                tables: Vec::new(),
                extensions: vec![ext_ir.clone()],
                ddl,
                applied_by: None,
            },
            &SchemaSyncOptions::default(),
        )
        .await?;

        // 4. Save TableExtension meta-object
        let ext_def_ir = serde_json::to_value(&ext_ir).unwrap_or_default();
        let checksum = crate::json_sha256_checksum(&ext_def_ir);

        let upsert_query = r#"
            INSERT INTO "_bos_meta_objects" (
                "object_type", "object_name", "package_name", "version", "caption",
                "sub_type", "definition", "checksum", "status", "updated_at"
            ) VALUES (
                'tableextension', $1, $2, '1.0.0', $3, 'Extension', $4, $5, 'active', NOW()
            )
            ON CONFLICT ("object_type", "object_name", "package_name") DO UPDATE
            SET "definition" = EXCLUDED."definition",
                "checksum" = EXCLUDED."checksum",
                "updated_at" = NOW()
            RETURNING "object_id", "created_at";
        "#;

        let caption = format!("Extension {} on {}", req.name, target_table);
        let row = sqlx::query(upsert_query)
            .bind(&req.name)
            .bind(&pkg)
            .bind(&caption)
            .bind(&ext_def_ir)
            .bind(&checksum)
            .fetch_one(pool)
            .await?;

        let object_id: Uuid = row.try_get("object_id")?;
        let created_at: chrono::DateTime<chrono::Utc> = row.try_get("created_at")?;

        // 5. Merge extension columns into base table's definition in _bos_meta_objects
        if let Some(cols) = target_ir.get_mut("columns").and_then(|c| c.as_array_mut()) {
            for new_col in &req.added_columns {
                let col_json = serde_json::json!({
                    "name": new_col.name,
                    "sql_type": new_col.sql_type,
                    "is_nullable": new_col.is_nullable.unwrap_or(true),
                    "is_unique": new_col.is_unique.unwrap_or(false),
                    "default_val": new_col.default_val,
                    "caption": new_col.caption.clone().unwrap_or_else(|| new_col.name.clone()),
                    "extension": req.name,
                });
                if !cols.iter().any(|existing| {
                    existing.get("name").and_then(|n| n.as_str()) == Some(&new_col.name)
                }) {
                    cols.push(col_json);
                }
            }

            let update_base_ir = "UPDATE \"_bos_meta_objects\" SET \"definition\" = $1, \"updated_at\" = NOW() WHERE \"object_id\" = $2;";
            sqlx::query(update_base_ir)
                .bind(&target_ir)
                .bind(target_id)
                .execute(pool)
                .await?;
        }

        Ok(MetaObjectSummary {
            object_id,
            object_type: "tableextension".to_string(),
            object_name: req.name,
            package_name: pkg,
            version: "1.0.0".to_string(),
            caption: Some(caption),
            sub_type: Some("Extension".to_string()),
            status: "active".to_string(),
            created_at,
            feature: None,
            definition: None,
        })
    }

    /// List all meta-objects in catalog with optional type filter
    pub async fn list_meta_objects(
        pool: &PgPool,
        object_type: Option<&str>,
    ) -> Result<Vec<MetaObjectSummary>, RuntimeError> {
        // Auto-seed core features if feature objects are missing OR if any non-feature objects in bos.core lack a feature tag
        let needs_seeding: bool = sqlx::query_scalar(
            "SELECT NOT EXISTS(SELECT 1 FROM \"_bos_meta_objects\" WHERE package_name = 'bos.core' AND object_type = 'feature')
             OR EXISTS(SELECT 1 FROM \"_bos_meta_objects\" WHERE package_name = 'bos.core' AND object_type != 'feature' AND (definition IS NULL OR definition->>'feature' IS NULL OR definition->>'feature' = ''))"
        )
        .fetch_one(pool)
        .await
        .unwrap_or(false);

        if needs_seeding {
            Self::seed_core_features(pool).await?;
        }

        let query = match object_type {
            Some(t) => {
                format!(
                    "SELECT object_id, object_type, object_name, package_name, version, caption, sub_type, status, created_at, COALESCE(definition->>'feature', '') as feature, definition FROM \"_bos_meta_objects\" WHERE LOWER(object_type) = '{}' ORDER BY object_type, object_name;",
                    t.to_lowercase().replace('\'', "''")
                )
            }
            None => {
                "SELECT object_id, object_type, object_name, package_name, version, caption, sub_type, status, created_at, COALESCE(definition->>'feature', '') as feature, definition FROM \"_bos_meta_objects\" ORDER BY object_type, object_name;".to_string()
            }
        };

        let rows = sqlx::query(&query).fetch_all(pool).await?;
        let mut list = Vec::new();

        for r in rows {
            let feat_str: String = r.try_get("feature").unwrap_or_default();
            let feat_opt = if feat_str.trim().is_empty() { None } else { Some(feat_str) };
            let def_val: Option<serde_json::Value> = r.try_get("definition").ok();

            list.push(MetaObjectSummary {
                object_id: r.try_get("object_id")?,
                object_type: r.try_get("object_type")?,
                object_name: r.try_get("object_name")?,
                package_name: r.try_get("package_name")?,
                version: r.try_get("version")?,
                caption: r.try_get("caption").ok(),
                sub_type: r.try_get("sub_type").ok(),
                status: r.try_get("status")?,
                created_at: r.try_get("created_at")?,
                feature: feat_opt,
                definition: def_val,
            });
        }

        Ok(list)
    }

    /// Fetch details for a specific meta-object by name

    /// Assign or remove an object's feature tag in PostgreSQL _bos_meta_objects
    pub async fn assign_meta_object_feature(
        pool: &PgPool,
        name: &str,
        feature: Option<&str>,
    ) -> Result<(), RuntimeError> {
        let obj_name = name.trim();
        if let Some(feat) = feature {
            if !feat.trim().is_empty() {
                let query = r#"UPDATE "_bos_meta_objects" SET definition = jsonb_set(COALESCE(definition, '{}'::jsonb), '{feature}', to_jsonb($1::text)), updated_at = NOW() WHERE LOWER(object_name) = LOWER($2);"#;
                sqlx::query(query).bind(feat.trim()).bind(obj_name).execute(pool).await?;
                return Ok(());
            }
        }
        let query = r#"UPDATE "_bos_meta_objects" SET definition = definition - 'feature', updated_at = NOW() WHERE LOWER(object_name) = LOWER($1);"#;
        sqlx::query(query).bind(obj_name).execute(pool).await?;
        Ok(())
    }

    /// Idempotently seed the 8 core features of bos.core and tag existing objects
    pub async fn seed_core_features(pool: &PgPool) -> Result<(), RuntimeError> {
        let features = vec![
            ("AppManagement", "App & Environment Management", "Multi-Tenant, Multi-Company, Regional localization & Theming"),
            ("UserManagement", "User & Profile Management", "User Master, Roles, User Groups & Personalization"),
            ("UserAuth", "Identity & Authentication", "Sessions, Lockout, Argon2id, TOTP MFA, Passkeys & OIDC SSO"),
            ("Integration", "Third-Party Integrations", "Scoped API Keys, OAuth IdP Providers & Service Accounts"),
            ("SecurityAndRbac", "Security, RBAC & Menus", "Role Centers, Permissionsets & Navigation Trees"),
            ("NumberSeries", "Number Series", "Sequential auto-numbering engines, lines & relationships"),
            ("Dimensions", "Financial Dimensions", "Global & shortcut dimensions, dimension sets & combinations"),
            ("EmailCommunication", "Enterprise Email Communication", "Configurable SMTP/API accounts, scenario assignments, templates, and transactional outbox"),
        ];

        for (feat_id, caption, desc) in features {
            let def_json = serde_json::json!({
                "type": "feature",
                "description": desc,
                "status": "active"
            });
            let insert_sql = r#"
                INSERT INTO "_bos_meta_objects" (
                    "object_type", "object_name", "package_name", "version", "caption",
                    "sub_type", "definition", "checksum", "status", "updated_at"
                ) VALUES (
                    'feature', $1, 'bos.core', '1.0.0', $2, 'Feature', $3, '', 'active', NOW()
                )
                ON CONFLICT ("object_type", "object_name", "package_name") DO UPDATE
                SET "caption" = EXCLUDED."caption",
                    "definition" = EXCLUDED."definition",
                    "updated_at" = NOW();
            "#;
            sqlx::query(insert_sql)
                .bind(feat_id)
                .bind(caption)
                .bind(&def_json)
                .execute(pool)
                .await?;
        }

        let mappings: Vec<(&str, Vec<&str>)> = vec![
            ("AppManagement", vec![
                // Tables & Table Logic
                "CoreSetup", "Tenant", "Company", "Currency", "CountryRegion",
                "CoreSetupLogic", "TenantLogic", "CompanyLogic", "CurrencyLogic", "CountryRegionLogic",
                // Codeunits
                "CoreManager",
                // Enums
                "TenantTier", "TenantStatus", "CompanyStatus", "ColorTheme", "ThemeMode",
                "DateFormatEnum", "TimeFormatEnum", "NumberFormatEnum", "CurrencyPosition",
                // Pages
                "CoreSetupCard", "TenantList", "TenantCard", "CompanyList", "CompanyCard",
                "CurrencyList", "CurrencyCard", "CountryRegionList", "CountryRegionCard",
                // Reports
                "CompanyOverviewReport",
            ]),
            ("UserManagement", vec![
                // Tables & Table Logic
                "User", "Role", "UserRole", "UserGroup", "UserGroupMember", "UserPersonalization",
                "UserSecuritySetting", "UserCompanyAccess",
                "UserLogic", "RoleLogic", "UserRoleLogic", "UserGroupLogic", "UserGroupMemberLogic",
                "UserPersonalizationLogic", "UserSecuritySettingLogic",
                // Codeunits
                "UserManager",
                // Enums
                "UserStatus", "UserType",
                // Pages
                "UserList", "UserCard", "RoleList", "RoleCard",
                "UserGroupList", "UserGroupCard", "UserRoleList", "UserPersonalizationList",
                "UserPersonalizationCard", "UserSecuritySettingList", "UserCompanyAccessList",
            ]),
            ("UserAuth", vec![
                // Tables & Table Logic
                "UserSession", "UserPin", "MagicLinkCode", "UserClaimToken",
                "SecurityAuditChainHead", "SecurityAuditLog", "UserMfaChallenge",
                "UserRecoveryCode", "UserTrustedDevice", "UserPasswordHistory",
                "UserPasskey", "AuthSetup", "AuthConfiguration",
                "UserSessionLogic", "SecurityAuditLogLogic", "AuthSetupLogic", "AuthConfigurationLogic",
                // Codeunits
                "AuthManager",
                // Enums
                "SessionState", "AuditAction", "MfaMethod", "MfaPolicy",
                // Pages
                "LoginPage", "AuthSetupCard", "SessionList", "UserPasskeyList",
                "SecurityAuditLogList", "AuthConfigurationCard",
            ]),
            ("Integration", vec![
                // Tables & Table Logic
                "ApiKey", "ExternalAuthProvider", "ServiceAccount",
                "ApiKeyLogic", "ExternalAuthProviderLogic", "ServiceAccountLogic",
                // Codeunits
                "IntegrationManager",
                // Enums
                "ApiKeyStatus", "AuthProviderType",
                // Pages
                "ApiKeyList", "ApiKeyCard", "ExternalAuthProviderList", "ExternalAuthProviderCard",
                "ServiceAccountList", "ServiceAccountCard",
            ]),
            ("SecurityAndRbac", vec![
                // Tables & Table Logic
                "SecurityPolicy", "SecurityPolicyRule", "SecurityBinding",
                "SecurityPolicyLogic", "SecurityPolicyRuleLogic", "SecurityBindingLogic",
                // Codeunits
                "SecurityManager",
                // Enums
                "SecObjectType", "SecSubjectType", "SecurityOrigin",
                // Navmenus
                "BusinessUserMenu", "SuperAdminMenu", "SystemAdminMenu",
                // Permissionsets
                "CoreAdmin", "SecurityAdmin", "CoreUser", "DevStudio", "ProcurementBuyer",
                // Pages
                "SecurityPolicyList", "SecurityPolicyCard", "SecurityPolicyRuleList",
                "SecurityBindingList", "SecurityBindingCard", "EffectiveRightsInspector",
                // Reports
                "SecurityAuditTrailReport", "UserSecurityAuditReport",
            ]),
            ("NumberSeries", vec![
                // Tables & Table Logic
                "NoSeries", "NoSeriesLine", "NoSeriesRelationship", "NoSeriesSetup",
                "NoSeriesLogic", "NoSeriesLineLogic", "NoSeriesSetupLogic",
                // Codeunits
                "NoSeriesManagement", "NumberSeriesManagement",
                // Enums
                "NoSeriesType",
                // Pages
                "NoSeriesList", "NoSeriesCard", "NoSeriesSetupCard",
                // Reports
                "NumberSeriesStatusReport",
            ]),
            ("Dimensions", vec![
                // Tables & Table Logic
                "Dimension", "DimensionValue", "DimensionSet", "DimensionSetEntry", "DimensionSetup",
                "DimensionCombination",
                "DimensionLogic", "DimensionValueLogic", "DimensionSetupLogic",
                // Codeunits
                "DimensionManagement",
                // Enums
                "DimensionValueType",
                // Pages
                "DimensionList", "DimensionCard", "DimensionValueList", "DimensionSetupCard",
                // Reports
                "DimensionDirectoryReport",
            ]),
            ("EmailCommunication", vec![
                // Tables & Table Logic
                "EmailSetup", "EmailAccount", "EmailScenarioAssignment", "EmailTemplate", "EmailOutbox",
                "EmailSetupLogic", "EmailAccountLogic", "EmailScenarioAssignmentLogic", "EmailTemplateLogic", "EmailOutboxLogic",
                // Codeunits
                "EmailManager",
                // Enums
                "EmailConnectorType", "EmailTlsMode", "EmailScenarioType", "EmailMessageStatus", "EmailPriority",
                // Pages
                "EmailSetupCard", "EmailAccountList", "EmailAccountCard", "EmailScenarioList",
                "EmailTemplateList", "EmailTemplateCard", "EmailOutboxList", "EmailOutboxCard",
            ]),
        ];

        let mut values_tuples = Vec::new();
        for (feat_id, obj_names) in mappings {
            for obj in obj_names {
                values_tuples.push(format!("('{}', '{}')", feat_id, obj.to_lowercase()));
            }
        }
        if !values_tuples.is_empty() {
            let tag_sql = format!(
                r#"
                UPDATE "_bos_meta_objects" AS m
                SET "definition" = jsonb_set(COALESCE(m."definition", '{{}}'::jsonb), '{{feature}}', to_jsonb(v.feat_id::text)),
                    "updated_at" = NOW()
                FROM (VALUES {}) AS v(feat_id, obj_name)
                WHERE LOWER(m."object_name") = v.obj_name
                  AND m."package_name" = 'bos.core'
                  AND m."object_type" != 'feature';
                "#,
                values_tuples.join(", ")
            );
            sqlx::query(&tag_sql).execute(pool).await?;
        }

        Ok(())
    }

    pub async fn get_meta_object(
        pool: &PgPool,
        name: &str,
    ) -> Result<Option<MetaObjectDetails>, RuntimeError> {
        let obj_query = r#"
            SELECT object_id, object_type, object_name, package_name, version, caption, sub_type, definition, status, created_at
            FROM "_bos_meta_objects"
            WHERE LOWER(object_name) = LOWER($1) OR LOWER(definition->>'sql_table_name') = LOWER($1)
            ORDER BY 
                CASE 
                    WHEN LOWER(object_name) = LOWER($1) AND object_type = 'table' THEN 0
                    WHEN LOWER(object_name) = LOWER($1) THEN 1
                    WHEN object_type = 'table' THEN 2
                    ELSE 3
                END,
                updated_at DESC
            LIMIT 1;
        "#;

        let row_opt = sqlx::query(obj_query)
            .bind(name)
            .fetch_optional(pool)
            .await?;
        let row = match row_opt {
            Some(r) => r,
            None => return Ok(None),
        };

        let def_val: Option<serde_json::Value> = row.try_get("definition").ok();
        let feat_opt = def_val.as_ref().and_then(|d| d.get("feature")).and_then(|f| f.as_str()).map(|s| s.to_string());
        let summary = MetaObjectSummary {
            object_id: row.try_get("object_id")?,
            object_type: row.try_get("object_type")?,
            object_name: row.try_get("object_name")?,
            package_name: row.try_get("package_name")?,
            version: row.try_get("version")?,
            caption: row.try_get("caption").ok(),
            sub_type: row.try_get("sub_type").ok(),
            status: row.try_get("status")?,
            created_at: row.try_get("created_at")?,
            feature: feat_opt,
            definition: def_val,
        };

        let definition: serde_json::Value = row.try_get("definition").unwrap_or_default();

        // ADR 12: Project fields directly from definition JSONB (Single Source of Truth)
        let mut fields = Vec::new();
        let mut relations = Vec::new();

        if let Some(cols) = definition.get("columns").and_then(|c| c.as_array()) {
            for (idx, c) in cols.iter().enumerate() {
                let name = c
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                if name.is_empty() {
                    continue;
                }

                let sql_type = c
                    .get("sql_type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("TEXT")
                    .to_string();

                let field_type = if let Some(dt) = c.get("data_type") {
                    if let Some(prim) = dt.get("Primitive").and_then(|p| p.as_str()) {
                        prim.to_string()
                    } else if let Some(s) = dt.as_str() {
                        s.to_string()
                    } else {
                        sql_type_to_bos_type(&sql_type)
                    }
                } else {
                    sql_type_to_bos_type(&sql_type)
                };

                let is_pk = c
                    .get("is_primary_key")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let is_nullable = c
                    .get("is_nullable")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(!is_pk);
                let is_unique = c
                    .get("is_unique")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let is_flowfield = c
                    .get("is_flowfield")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let default_val = c
                    .get("default_val")
                    .or_else(|| c.get("default_value"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let caption = c
                    .get("caption")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| Some(name.clone()));

                let field_id = Uuid::new_v4();

                fields.push(MetaFieldInfo {
                    field_id,
                    field_name: name.clone(),
                    field_type,
                    sql_type,
                    is_primary_key: is_pk,
                    is_nullable,
                    is_unique,
                    is_flowfield,
                    default_val,
                    caption,
                    ordinal_position: (idx + 1) as i32,
                });

                // Foreign keys from column definition (foreign_key_table / foreign_key_column)
                if let (Some(fk_tbl), Some(fk_col)) = (
                    c.get("foreign_key_table").and_then(|v| v.as_str()),
                    c.get("foreign_key_column").and_then(|v| v.as_str()),
                ) {
                    let from_tbl = definition
                        .get("sql_table_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or(&summary.object_name)
                        .to_string();
                    let rel_id = Uuid::new_v4();
                    relations.push(MetaRelationInfo {
                        relation_id: rel_id,
                        from_table: from_tbl,
                        from_column: name.clone(),
                        to_table: fk_tbl.to_string(),
                        to_column: fk_col.to_string(),
                        cardinality: "ManyToOne".to_string(),
                        on_delete: "Restrict".to_string(),
                    });
                } else if let Some(fk) = c.get("foreign_key").and_then(|f| f.as_object()) {
                    if let (Some(fk_tbl), Some(fk_col)) = (
                        fk.get("target_table").and_then(|v| v.as_str()),
                        fk.get("target_column").and_then(|v| v.as_str()),
                    ) {
                        let from_tbl = definition
                            .get("sql_table_name")
                            .and_then(|v| v.as_str())
                            .unwrap_or(&summary.object_name)
                            .to_string();
                        let rel_id = Uuid::new_v4();
                        let on_delete = fk
                            .get("on_delete")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Restrict")
                            .to_string();
                        relations.push(MetaRelationInfo {
                            relation_id: rel_id,
                            from_table: from_tbl,
                            from_column: name.clone(),
                            to_table: fk_tbl.to_string(),
                            to_column: fk_col.to_string(),
                            cardinality: "ManyToOne".to_string(),
                            on_delete,
                        });
                    }
                }
            }
        }

        // Additional relations from top-level foreign_keys if present
        if let Some(fks) = definition.get("foreign_keys").and_then(|f| f.as_array()) {
            for fk in fks {
                if let (Some(tbl), Some(col)) = (
                    fk.get("target_table").and_then(|v| v.as_str()),
                    fk.get("target_column").and_then(|v| v.as_str()),
                ) {
                    let from_tbl = definition
                        .get("sql_table_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or(&summary.object_name)
                        .to_string();
                    let from_col = fk
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    let rel_id = Uuid::new_v4();
                    relations.push(MetaRelationInfo {
                        relation_id: rel_id,
                        from_table: from_tbl,
                        from_column: from_col,
                        to_table: tbl.to_string(),
                        to_column: col.to_string(),
                        cardinality: "ManyToOne".to_string(),
                        on_delete: fk
                            .get("on_delete")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Restrict")
                            .to_string(),
                    });
                }
            }
        }

        let object_type = summary.object_type.clone();
        let source_script = Self::extract_or_reconstruct_source(
            &summary.object_type,
            &summary.object_name,
            &definition,
        );

        Ok(Some(MetaObjectDetails {
            summary,
            object_type,
            fields,
            relations,
            definition,
            source_script: Some(source_script),
        }))
    }

    fn reconstruct_navmenu_item(
        item: &serde_json::Value,
        indent_level: usize,
        is_top_level: bool,
    ) -> Vec<String> {
        let mut lines = Vec::new();
        let indent = "    ".repeat(indent_level);
        let inner_indent = "    ".repeat(indent_level + 1);

        let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("Item");
        let label = item
            .get("label")
            .or_else(|| item.get("caption"))
            .and_then(|v| v.as_str());
        let icon = item.get("icon").and_then(|v| v.as_str());
        let target_type = item.get("target_type").or_else(|| item.get("targetType")).and_then(|v| v.as_str());
        let page = item.get("page").and_then(|v| v.as_str());
        let codeunit = item.get("codeunit").and_then(|v| v.as_str());
        let method = item.get("method").and_then(|v| v.as_str());
        let action_script = item.get("action_script").or_else(|| item.get("actionScript")).and_then(|v| v.as_str());
        let action = item.get("action").and_then(|v| v.as_str());
        let shortcut = item.get("shortcut").and_then(|v| v.as_str());

        let badge_type = item.get("badge_type").or_else(|| item.get("badgeType")).and_then(|v| v.as_str());
        let badge = item
            .get("badge_field")
            .or_else(|| item.get("badge"))
            .and_then(|v| v.as_str());
        let badge_codeunit = item.get("badge_codeunit").or_else(|| item.get("badgeCodeunit")).and_then(|v| v.as_str());
        let badge_method = item.get("badge_method").or_else(|| item.get("badgeMethod")).and_then(|v| v.as_str());
        let badge_script = item.get("badge_script").or_else(|| item.get("badgeScript")).and_then(|v| v.as_str());

        let style = item.get("style").and_then(|v| v.as_str());
        let style_hover = item.get("style_hover").or_else(|| item.get("styleHover")).and_then(|v| v.as_str());
        let style_active = item.get("style_active").or_else(|| item.get("styleActive")).and_then(|v| v.as_str());
        let badge_style = item.get("badge_style").or_else(|| item.get("badgeStyle")).and_then(|v| v.as_str());
        let icon_color = item.get("icon_color").or_else(|| item.get("iconColor")).and_then(|v| v.as_str());
        let icon_size = item.get("icon_size").or_else(|| item.get("iconSize")).and_then(|v| v.as_str());
        let icon_effect = item.get("icon_effect").or_else(|| item.get("iconEffect")).and_then(|v| v.as_str());

        let children = item.get("items").and_then(|v| v.as_array());

        let has_children = children.map_or(false, |c| !c.is_empty());
        let keyword = if is_top_level && has_children && page.is_none() && action.is_none() && codeunit.is_none() && action_script.is_none() {
            "group"
        } else {
            "item"
        };

        lines.push(format!("{}{}({}) {{", indent, keyword, name));

        if let Some(lbl) = label {
            if !lbl.is_empty() {
                lines.push(format!("{}caption = \"{}\";", inner_indent, lbl.replace('"', "\\\"")));
            }
        }
        if let Some(ic) = icon {
            if !ic.is_empty() {
                lines.push(format!("{}icon = \"{}\";", inner_indent, ic));
            }
        }
        if let Some(tt) = target_type {
            if !tt.is_empty() {
                lines.push(format!("{}targetType = \"{}\";", inner_indent, tt));
            }
        }
        if let Some(pg) = page {
            if !pg.is_empty() {
                lines.push(format!("{}page = \"{}\";", inner_indent, pg));
            }
        }
        if let Some(cu) = codeunit {
            if !cu.is_empty() {
                lines.push(format!("{}codeunit = \"{}\";", inner_indent, cu));
            }
        }
        if let Some(m) = method {
            if !m.is_empty() {
                lines.push(format!("{}method = \"{}\";", inner_indent, m));
            }
        }
        if let Some(sc) = action_script {
            if !sc.is_empty() {
                lines.push(format!("{}actionScript = \"{}\";", inner_indent, sc.replace('"', "\\\"")));
            }
        }
        if let Some(act) = action {
            if !act.is_empty() {
                lines.push(format!("{}action = \"{}\";", inner_indent, act));
            }
        }
        if let Some(sc) = shortcut {
            if !sc.is_empty() {
                lines.push(format!("{}shortcut = \"{}\";", inner_indent, sc));
            }
        }

        if let Some(bt) = badge_type {
            if !bt.is_empty() {
                lines.push(format!("{}badgeType = \"{}\";", inner_indent, bt));
            }
        }
        if let Some(bdg) = badge {
            if !bdg.is_empty() {
                lines.push(format!("{}badge = \"{}\";", inner_indent, bdg));
            }
        }
        if let Some(bcu) = badge_codeunit {
            if !bcu.is_empty() {
                lines.push(format!("{}badgeCodeunit = \"{}\";", inner_indent, bcu));
            }
        }
        if let Some(bm) = badge_method {
            if !bm.is_empty() {
                lines.push(format!("{}badgeMethod = \"{}\";", inner_indent, bm));
            }
        }
        if let Some(bsc) = badge_script {
            if !bsc.is_empty() {
                lines.push(format!("{}badgeScript = \"{}\";", inner_indent, bsc.replace('"', "\\\"")));
            }
        }

        if let Some(s) = style {
            if !s.is_empty() {
                lines.push(format!("{}style = \"{}\";", inner_indent, s.replace('"', "\\\"")));
            }
        }
        if let Some(sh) = style_hover {
            if !sh.is_empty() {
                lines.push(format!("{}styleHover = \"{}\";", inner_indent, sh.replace('"', "\\\"")));
            }
        }
        if let Some(sa) = style_active {
            if !sa.is_empty() {
                lines.push(format!("{}styleActive = \"{}\";", inner_indent, sa.replace('"', "\\\"")));
            }
        }
        if let Some(bs) = badge_style {
            if !bs.is_empty() {
                lines.push(format!("{}badgeStyle = \"{}\";", inner_indent, bs.replace('"', "\\\"")));
            }
        }
        if let Some(ic) = icon_color {
            if !ic.is_empty() {
                lines.push(format!("{}iconColor = \"{}\";", inner_indent, ic));
            }
        }
        if let Some(is) = icon_size {
            if !is.is_empty() {
                lines.push(format!("{}iconSize = \"{}\";", inner_indent, is));
            }
        }
        if let Some(ie) = icon_effect {
            if !ie.is_empty() {
                lines.push(format!("{}iconEffect = \"{}\";", inner_indent, ie));
            }
        }

        if let Some(subitems) = children {
            for sub in subitems {
                lines.extend(Self::reconstruct_navmenu_item(sub, indent_level + 1, false));
            }
        }

        lines.push(format!("{}}}", indent));
        lines
    }

    /// Rebuild authored-style `.bos` for a table from persisted IR when `source_script` is missing.
    /// Preserves captions, uniqueness, defaults, relations, FlowFields, keys, and table properties
    /// so Studio Design/Code hydrate is not lossy for package-installed tables.
    fn reconstruct_table_source(object_name: &str, definition: &serde_json::Value) -> String {
        if let Ok(table) = serde_json::from_value::<TableIR>(definition.clone()) {
            return Self::emit_table_ir_as_bos(&table);
        }

        let mut lines = vec![format!("table {} {{", object_name)];
        if let Some(caption) = definition.get("caption").and_then(|v| v.as_str()) {
            if !caption.is_empty() && caption != object_name {
                lines.push(format!("    caption = \"{}\";", caption.replace('"', "\\\"")));
            }
        }
        if let Some(tt) = definition.get("table_type").and_then(|v| v.as_str()) {
            lines.push(format!("    tableType = {};", tt));
        }
        if let Some(dpc) = definition.get("data_per_company").and_then(|v| v.as_bool()) {
            lines.push(format!("    dataPerCompany = {};", dpc));
        }
        if let Some(dc) = definition
            .get("data_classification")
            .and_then(|v| v.as_str())
            .and_then(DataClassificationIR::parse)
        {
            lines.push(format!("    dataClassification = {};", dc.as_str()));
        }

        let pk: std::collections::HashSet<String> = definition
            .get("primary_key")
            .and_then(|p| p.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();

        if let Some(cols) = definition.get("columns").and_then(|c| c.as_array()) {
            for col in cols {
                lines.push(Self::emit_column_bos_line(col, &pk));
            }
        }

        let parent_cols: std::collections::HashSet<String> = definition
            .get("columns")
            .and_then(|c| c.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|col| col.get("name").and_then(|v| v.as_str()).map(|s| s.to_lowercase()))
                    .collect()
            })
            .unwrap_or_default();

        if let Some(flows) = definition.get("flow_fields").and_then(|f| f.as_array()) {
            for flow in flows {
                lines.push(Self::emit_flowfield_bos_line(flow, &parent_cols));
            }
        }

        if let Some(pks) = definition.get("primary_key").and_then(|p| p.as_array()) {
            let pk_list: Vec<&str> = pks.iter().filter_map(|v| v.as_str()).collect();
            if !pk_list.is_empty() {
                lines.push(format!("    primaryKey({});", pk_list.join(", ")));
            }
        }

        if let Some(indexes) = definition.get("indexes").and_then(|i| i.as_array()) {
            for index in indexes {
                let cols: Vec<&str> = index
                    .get("columns")
                    .and_then(|c| c.as_array())
                    .map(|arr| arr.iter().filter_map(|v| v.as_str()).collect())
                    .unwrap_or_default();
                if cols.is_empty() {
                    continue;
                }
                let same_as_pk = cols.len() == pk.len() && cols.iter().all(|c| pk.contains(*c));
                if same_as_pk {
                    continue;
                }
                lines.push(format!("    key({});", cols.join(", ")));
            }
        }

        lines.push("}".to_string());
        lines.join("\n")
    }

    fn emit_table_ir_as_bos(table: &TableIR) -> String {
        let mut lines = vec![format!("table {} {{", table.name)];
        if !table.caption.is_empty() && table.caption != table.name {
            lines.push(format!(
                "    caption = \"{}\";",
                table.caption.replace('"', "\\\"")
            ));
        }
        let tt = match table.table_type {
            TableTypeIR::Normal => "Normal",
            TableTypeIR::Document => "Document",
            TableTypeIR::Ledger => "Ledger",
            TableTypeIR::Temporal => "Temporal",
            TableTypeIR::Temporary => "Temporary",
            TableTypeIR::Virtual => "Virtual",
            TableTypeIR::Setup => "Setup",
        };
        lines.push(format!("    tableType = {};", tt));
        lines.push(format!("    dataPerCompany = {};", table.data_per_company));
        if let Some(dc) = table.data_classification {
            lines.push(format!("    dataClassification = {};", dc.as_str()));
        }

        let pk: std::collections::HashSet<&str> =
            table.primary_key.iter().map(|s| s.as_str()).collect();

        for col in &table.columns {
            let mut props = Vec::new();
            if !col.caption.is_empty() && col.caption != col.name {
                props.push(format!("caption = \"{}\"", col.caption.replace('"', "\\\"")));
            }
            if !col.is_nullable || pk.contains(col.name.as_str()) {
                props.push("notNull = true".to_string());
            }
            if col.is_unique {
                props.push("unique = true".to_string());
            }
            if let Some(dc) = col.data_classification {
                props.push(format!("dataClassification = {}", dc.as_str()));
            }
            if let Some(def) = &col.default_val {
                if !def.is_empty() {
                    let lit = if def.parse::<f64>().is_ok()
                        || def.eq_ignore_ascii_case("true")
                        || def.eq_ignore_ascii_case("false")
                    {
                        def.clone()
                    } else if def.starts_with('"') {
                        def.clone()
                    } else {
                        format!("\"{}\"", def.replace('"', "\\\""))
                    };
                    props.push(format!("default = {}", lit));
                }
            }
            if let Some(fk) = &col.foreign_key {
                props.push(format!(
                    "relation = {}.{}",
                    fk.target_table, fk.target_column
                ));
                if !fk.on_delete.is_empty() {
                    let od = match fk.on_delete.to_ascii_uppercase().as_str() {
                        "CASCADE" => "cascade",
                        "SET NULL" => "setNull",
                        "NO ACTION" => "noAction",
                        _ => "restrict",
                    };
                    props.push(format!("onDelete = {}", od));
                }
            } else if !col.conditional_relation.is_empty() {
                let mut b_lines = Vec::new();
                b_lines.push("relation = [".to_string());
                for (idx, b) in col.conditional_relation.iter().enumerate() {
                    let is_last = idx + 1 == col.conditional_relation.len();
                    let comma = if is_last { "" } else { "," };
                    let filter_str = match &b.table_filter {
                        Some(f) if !f.trim().is_empty() => format!(" where ({})", f),
                        _ => String::new(),
                    };
                    if let Some(ref cond) = b.condition {
                        b_lines.push(format!(
                            "            when ({}) => {}.{}{}{}",
                            cond, b.target_table, b.target_column, filter_str, comma
                        ));
                    } else {
                        b_lines.push(format!(
                            "            default => {}.{}{}{}",
                            b.target_table, b.target_column, filter_str, comma
                        ));
                    }
                }
                b_lines.push("        ]".to_string());
                props.push(b_lines.join("\n"));
            }
            let ty = col
                .data_type
                .clone()
                .unwrap_or_else(|| sql_type_to_bos_type(&col.sql_type));
            if props.is_empty() {
                lines.push(format!("    {}: {};", col.name, ty));
            } else {
                lines.push(format!("    {}: {} {{", col.name, ty));
                for p in props {
                    lines.push(format!("        {};", p));
                }
                lines.push("    };".to_string());
            }
        }

        for flow in &table.flow_fields {
            let func = match flow.func {
                bosc_ir::FlowFieldFuncIR::Sum => "sum",
                bosc_ir::FlowFieldFuncIR::Average => "avg",
                bosc_ir::FlowFieldFuncIR::Count => "count",
                bosc_ir::FlowFieldFuncIR::Min => "min",
                bosc_ir::FlowFieldFuncIR::Max => "max",
                bosc_ir::FlowFieldFuncIR::Lookup => "lookup",
                bosc_ir::FlowFieldFuncIR::Exist => "exist",
            };
            let target = match &flow.target_column {
                Some(c) if !c.is_empty() => format!("{}.{}", flow.target_table, c),
                _ => flow.target_table.clone(),
            };
            let filter = if !flow.filter_dsl.trim().is_empty() {
                normalize_flowfield_filter_dsl(&flow.filter_dsl)
            } else if flow.index_columns.is_empty() {
                "1 == 1".to_string()
            } else {
                let parent_cols: std::collections::HashSet<String> = table
                    .columns
                    .iter()
                    .map(|c| c.name.to_lowercase())
                    .collect();
                let valid_cols: Vec<String> = flow
                    .index_columns
                    .iter()
                    .filter(|c| parent_cols.contains(&c.to_lowercase()))
                    .map(|c| format!("{} == {}", c, c))
                    .collect();
                if valid_cols.is_empty() {
                    "1 == 1".to_string()
                } else {
                    valid_cols.join(" && ")
                }
            };
            lines.push(format!("    {}: Integer {{", flow.name));
            lines.push(format!(
                "        computed = {}({} where {{ {} }});",
                func, target, filter
            ));
            lines.push("    };".to_string());
        }

        if !table.primary_key.is_empty() {
            lines.push(format!("    primaryKey({});", table.primary_key.join(", ")));
        }
        for index in &table.indexes {
            let same_as_pk = index.columns.len() == table.primary_key.len()
                && index
                    .columns
                    .iter()
                    .zip(table.primary_key.iter())
                    .all(|(a, b)| a == b);
            if same_as_pk || index.columns.is_empty() {
                continue;
            }
            lines.push(format!("    key({});", index.columns.join(", ")));
        }

        lines.push("}".to_string());
        lines.join("\n")
    }

    fn emit_column_bos_line(col: &serde_json::Value, pk: &std::collections::HashSet<String>) -> String {
        let name = col.get("name").and_then(|v| v.as_str()).unwrap_or("field");
        let ty = col
            .get("data_type")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                let sql_ty = col
                    .get("sql_type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("TEXT");
                sql_type_to_bos_type(sql_ty)
            });
        let mut props = Vec::new();
        if let Some(caption) = col.get("caption").and_then(|v| v.as_str()) {
            if !caption.is_empty() && caption != name {
                props.push(format!("caption = \"{}\"", caption.replace('"', "\\\"")));
            }
        }
        let not_null = col
            .get("is_nullable")
            .and_then(|v| v.as_bool())
            .map(|n| !n)
            .unwrap_or(false)
            || pk.contains(name);
        if not_null {
            props.push("notNull = true".to_string());
        }
        if col.get("is_unique").and_then(|v| v.as_bool()).unwrap_or(false) {
            props.push("unique = true".to_string());
        }
        if let Some(dc) = col
            .get("data_classification")
            .and_then(|v| v.as_str())
            .and_then(DataClassificationIR::parse)
        {
            props.push(format!("dataClassification = {}", dc.as_str()));
        }
        if let Some(def) = col
            .get("default_val")
            .or_else(|| col.get("default_value"))
            .and_then(|v| v.as_str())
        {
            if !def.is_empty() {
                let lit = if def.parse::<f64>().is_ok()
                    || def.eq_ignore_ascii_case("true")
                    || def.eq_ignore_ascii_case("false")
                {
                    def.to_string()
                } else if def.starts_with('"') {
                    def.to_string()
                } else {
                    format!("\"{}\"", def.replace('"', "\\\""))
                };
                props.push(format!("default = {}", lit));
            }
        }
        if let Some(fk) = col.get("foreign_key") {
            if let (Some(t), Some(c)) = (
                fk.get("table").or_else(|| fk.get("target_table")).and_then(|v| v.as_str()),
                fk.get("column")
                    .or_else(|| fk.get("target_column"))
                    .and_then(|v| v.as_str()),
            ) {
                props.push(format!("relation = {}.{}", t, c));
            }
        }
        if props.is_empty() {
            format!("    {}: {};", name, ty)
        } else {
            let mut out = format!("    {}: {} {{\n", name, ty);
            for p in props {
                out.push_str(&format!("        {};\n", p));
            }
            out.push_str("    };");
            out
        }
    }

    fn emit_flowfield_bos_line(flow: &serde_json::Value, parent_cols: &std::collections::HashSet<String>) -> String {
        let name = flow.get("name").and_then(|v| v.as_str()).unwrap_or("flow");
        let func_raw = flow
            .get("func")
            .and_then(|v| v.as_str())
            .unwrap_or("Count");
        let func = match func_raw.to_ascii_lowercase().as_str() {
            "sum" => "sum",
            "average" | "avg" => "avg",
            "min" => "min",
            "max" => "max",
            "lookup" => "lookup",
            "exist" | "exists" => "exist",
            _ => "count",
        };
        let target_table = flow
            .get("target_table")
            .and_then(|v| v.as_str())
            .unwrap_or("Record");
        let target = match flow.get("target_column").and_then(|v| v.as_str()) {
            Some(c) if !c.is_empty() => format!("{}.{}", target_table, c),
            _ => target_table.to_string(),
        };
        let filter = flow
            .get("filter_dsl")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                flow.get("index_columns").and_then(|v| v.as_array()).map(|arr| {
                    let parts: Vec<String> = arr
                        .iter()
                        .filter_map(|v| v.as_str())
                        .filter(|c| parent_cols.is_empty() || parent_cols.contains(&c.to_lowercase()))
                        .map(|c| format!("{} == {}", c, c))
                        .collect();
                    if parts.is_empty() {
                        "1 == 1".to_string()
                    } else {
                        parts.join(" && ")
                    }
                })
            })
            .unwrap_or_else(|| "1 == 1".to_string());
        // Authored filter_dsl may still contain single `=` from older emitters; normalize
        // bare field equality so Studio Code view parses (TokenKind::Eq requires `==`).
        let filter = normalize_flowfield_filter_dsl(&filter);
        format!(
            "    {}: Integer {{\n        computed = {}({} where {{ {} }});\n    }};",
            name, func, target, filter
        )
    }

    fn reconstruct_tablelogic_source(
        object_type: &str,
        object_name: &str,
        definition: &serde_json::Value,
    ) -> String {
        let keyword = if object_type == "tablelogicextension" {
            "tablelogicextension"
        } else {
            "tablelogic"
        };
        let target = definition
            .get("target_table")
            .and_then(|v| v.as_str())
            .unwrap_or("Record");
        let mut lines = vec![format!("{} {} for {} {{", keyword, object_name, target)];

        if let Some(validations) = definition
            .get("field_validations")
            .and_then(|v| v.as_array())
        {
            for v in validations {
                let field = v
                    .get("field_name")
                    .and_then(|x| x.as_str())
                    .unwrap_or("field");
                let param = v
                    .get("param_name")
                    .and_then(|x| x.as_str())
                    .unwrap_or("val");
                let old = v
                    .get("old_param_name")
                    .and_then(|x| x.as_str())
                    .map(|s| format!(", {}", s))
                    .unwrap_or_default();
                let body = v.get("script").and_then(|x| x.as_str()).unwrap_or("");
                lines.push(format!("    validate {}({}{}) {{", field, param, old));
                for b in body.lines() {
                    lines.push(format!("        {}", b));
                }
                lines.push("    }".to_string());
            }
        }

        if let Some(triggers) = definition.get("triggers").and_then(|v| v.as_array()) {
            for t in triggers {
                let name = t.get("name").and_then(|x| x.as_str()).unwrap_or("onInsert");
                let params = t
                    .get("params")
                    .and_then(|p| p.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "rec".to_string());
                let body = t
                    .get("script")
                    .and_then(|x| x.as_str())
                    .unwrap_or("");
                lines.push(format!("    {}({}) {{", name, params));
                for b in body.lines() {
                    lines.push(format!("        {}", b));
                }
                lines.push("    }".to_string());
            }
        }

        if let Some(methods) = definition.get("methods").and_then(|v| v.as_array()) {
            for m in methods {
                let name = m.get("name").and_then(|x| x.as_str()).unwrap_or("run");
                let is_public = m.get("is_public").and_then(|x| x.as_bool()).unwrap_or(true);
                let vis = if is_public { "public " } else { "private " };
                let params = m
                    .get("params")
                    .and_then(|p| p.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|item| {
                                if let Some(pair) = item.as_array() {
                                    let p_name = pair.first().and_then(|v| v.as_str())?;
                                    let p_type = pair
                                        .get(1)
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("any");
                                    Some(format!("{}: {}", p_name, p_type))
                                } else {
                                    None
                                }
                            })
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default();
                let body = m
                    .get("script")
                    .and_then(|x| x.as_str())
                    .unwrap_or("");
                lines.push(format!("    {}{}({}) {{", vis, name, params));
                for b in body.lines() {
                    lines.push(format!("        {}", b));
                }
                lines.push("    }".to_string());
            }
        }

        lines.push("}".to_string());
        lines.join("\n")
    }

    fn extract_single_object_source(
        object_type: &str,
        object_name: &str,
        full_source: &str,
    ) -> Option<String> {
        let mut lexer = Lexer::new(full_source);
        let tokens = lexer.tokenize_for_parser().ok()?;
        let mut parser = Parser::with_source(tokens, full_source.to_string());
        let program = parser.parse_program().ok()?;

        for item in &program.items {
            let (item_type, item_name, span) = match item {
                bosc_syntax::Item::Table(d) => ("table", &d.name, &d.span),
                bosc_syntax::Item::TableLogic(d) => ("tablelogic", &d.name, &d.span),
                bosc_syntax::Item::TableExtension(d) => ("tableextension", &d.name, &d.span),
                bosc_syntax::Item::TableLogicExtension(d) => ("tablelogicextension", &d.name, &d.span),
                bosc_syntax::Item::StateMachine(d) => ("statemachine", &d.name, &d.span),
                bosc_syntax::Item::StateMachineExtension(d) => ("statemachineextension", &d.name, &d.span),
                bosc_syntax::Item::Codeunit(d) => ("codeunit", &d.name, &d.span),
                bosc_syntax::Item::Interface(d) => ("interface", &d.name, &d.span),
                bosc_syntax::Item::Enum(d) => ("enum", &d.name, &d.span),
                bosc_syntax::Item::EnumExtension(d) => ("enumextension", &d.name, &d.span),
                bosc_syntax::Item::PermissionSet(d) => ("permissionset", &d.name, &d.span),
                bosc_syntax::Item::View(d) => ("view", &d.name, &d.span),
                bosc_syntax::Item::Query(d) => ("query", &d.name, &d.span),
                bosc_syntax::Item::Page(d) => ("page", &d.name, &d.span),
                bosc_syntax::Item::PageExtension(d) => ("pageextension", &d.name, &d.span),
                bosc_syntax::Item::Menu(d) => ("menu", &d.name, &d.span),
                bosc_syntax::Item::Report(d) => ("report", &d.name, &d.span),
                bosc_syntax::Item::ReportExtension(d) => ("reportextension", &d.name, &d.span),
                bosc_syntax::Item::CustomMetadata(d) => ("custommetadata", &d.name, &d.span),
                bosc_syntax::Item::Job(d) => ("job", &d.name, &d.span),
                bosc_syntax::Item::WasmPlugin(d) => ("wasmplugin", &d.name, &d.span),
            };

            let is_type_match = item_type.eq_ignore_ascii_case(object_type)
                || (matches!(item_type, "menu" | "navmenu") && matches!(object_type, "menu" | "navmenu"));
            if is_type_match && item_name.eq_ignore_ascii_case(object_name) {
                if span.start <= span.end && (span.end as usize) <= full_source.len() {
                    let slice = &full_source[span.byte_range()];
                    return Some(slice.trim().to_string());
                }
            }
        }
        None
    }

    fn extract_or_reconstruct_source(
        object_type: &str,
        object_name: &str,
        definition: &serde_json::Value,
    ) -> String {
        if let Some(src) = definition.get("source_script").and_then(|v| v.as_str()) {
            if !src.trim().is_empty() {
                if let Some(isolated) = Self::extract_single_object_source(object_type, object_name, src) {
                    return isolated;
                }
                // Combined package scripts can fail to parse (e.g. legacy FlowField `=`).
                // Prefer IR reconstruct for tablelogic rather than returning empty / a stub.
                if object_type == "tablelogic" || object_type == "tablelogicextension" {
                    let rebuilt =
                        Self::reconstruct_tablelogic_source(object_type, object_name, definition);
                    if rebuilt.contains('{') {
                        return rebuilt;
                    }
                }
            }
        }
        let reconstructed = match object_type {
            "table" => Self::reconstruct_table_source(object_name, definition),
            "tablelogic" | "tablelogicextension" => {
                Self::reconstruct_tablelogic_source(object_type, object_name, definition)
            }
            "codeunit" => {
                let mut lines = vec![format!("codeunit {} {{", object_name)];
                if let Some(methods) = definition.get("methods").and_then(|m| m.as_array()) {
                    for m in methods {
                        let m_name = m.get("name").and_then(|v| v.as_str()).unwrap_or("execute");
                        let params = m
                            .get("params")
                            .and_then(|p| p.as_array())
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|item| {
                                        if let Some(pair) = item.as_array() {
                                            let p_name = pair.first().and_then(|v| v.as_str())?;
                                            let p_type = pair
                                                .get(1)
                                                .and_then(|v| v.as_str())
                                                .unwrap_or("any");
                                            Some(format!("{}: {}", p_name, p_type))
                                        } else {
                                            None
                                        }
                                    })
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            })
                            .unwrap_or_default();
                        let ret = m
                            .get("return_type")
                            .and_then(|v| v.as_str())
                            .map(|r| format!(": {}", r))
                            .unwrap_or_default();
                        let body = m.get("script").and_then(|v| v.as_str()).unwrap_or("");
                        lines.push(format!("    function {}({}){} {{", m_name, params, ret));
                        for b_line in body.lines() {
                            lines.push(format!("        {}", b_line));
                        }
                        lines.push("    }".to_string());
                    }
                }
                lines.push("}".to_string());
                lines.join("\n")
            }
            "statemachine" => {
                let target = definition
                    .get("target_table")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Document");
                let status_field = definition
                    .get("status_field")
                    .and_then(|v| v.as_str())
                    .unwrap_or("status");
                let initial = definition
                    .get("initial_state")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Draft");
                let mut lines = vec![
                    format!(
                        "statemachine {} for {}.{} {{",
                        object_name, target, status_field
                    ),
                    format!("    initialState = \"{}\";", initial),
                ];
                if let Some(states) = definition.get("states").and_then(|s| s.as_array()) {
                    for st in states {
                        let st_name = st.get("name").and_then(|v| v.as_str()).unwrap_or("Draft");
                        let caption = st
                            .get("caption")
                            .and_then(|v| v.as_str())
                            .unwrap_or(st_name);
                        lines.push(format!(
                            "    state {} {{ caption = \"{}\"; }}",
                            st_name, caption
                        ));
                    }
                }
                if let Some(transitions) = definition.get("transitions").and_then(|t| t.as_array())
                {
                    for tr in transitions {
                        let tr_name = tr.get("name").and_then(|v| v.as_str()).unwrap_or("submit");
                        let to_st = tr
                            .get("to_state")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Approved");
                        let from_str = tr
                            .get("from_states")
                            .and_then(|f| f.as_array())
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|v| v.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            })
                            .unwrap_or_else(|| "Draft".to_string());
                        lines.push(format!("    transition {} {{", tr_name));
                        lines.push(format!("        from = [{}];", from_str));
                        lines.push(format!("        to = {};", to_st));
                        lines.push("    }".to_string());
                    }
                }
                lines.push("}".to_string());
                lines.join("\n")
            }
            "enum" => {
                let mut lines = vec![format!("enum {} {{", object_name)];
                if let Some(members) = definition.get("members").and_then(|m| m.as_array()) {
                    for mem in members {
                        if let Some(m_name) = mem.get("name").and_then(|v| v.as_str()) {
                            lines.push(format!("    {};", m_name));
                        } else if let Some(m_name) = mem.as_str() {
                            lines.push(format!("    {};", m_name));
                        }
                    }
                }
                lines.push("}".to_string());
                lines.join("\n")
            }
            "interface" => {
                let mut lines = vec![format!("interface {} {{", object_name)];
                if let Some(methods) = definition.get("methods").and_then(|m| m.as_array()) {
                    for m in methods {
                        let m_name = m.get("name").and_then(|v| v.as_str()).unwrap_or("execute");
                        let params = m
                            .get("params")
                            .and_then(|p| p.as_array())
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|item| {
                                        let pair = item.as_array()?;
                                        Some(format!(
                                            "{}: {}",
                                            pair.first()?.as_str()?,
                                            pair.get(1)?.as_str()?
                                        ))
                                    })
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            })
                            .unwrap_or_default();
                        let ret = m
                            .get("return_type")
                            .and_then(|v| v.as_str())
                            .unwrap_or("void");
                        lines.push(format!("    {}({}): {};", m_name, params, ret));
                    }
                }
                lines.push("}".to_string());
                lines.join("\n")
            }
            "permissionset" => {
                let mut lines = vec![format!("permissionset {} {{", object_name)];
                if let Some(cap) = definition.get("caption").and_then(|v| v.as_str()) {
                    lines.push(format!("    caption = \"{}\";", cap));
                }
                if let Some(perms) = definition.get("permissions").and_then(|p| p.as_array()) {
                    lines.push("    permissions = {".to_string());
                    for p in perms {
                        let Some(tbl) = p
                            .get("table_name")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                        else {
                            continue;
                        };
                        let mut rights = String::new();
                        if p.get("can_read").and_then(|v| v.as_bool()).unwrap_or(true) {
                            rights.push('R');
                        }
                        if p.get("can_insert")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false)
                        {
                            rights.push('I');
                        }
                        if p.get("can_modify")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false)
                        {
                            rights.push('M');
                        }
                        if p.get("can_delete")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false)
                        {
                            rights.push('D');
                        }
                        if rights.is_empty() {
                            rights.push('R');
                        }
                        lines.push(format!("        {} = {};", tbl, rights));
                    }
                    lines.push("    };".to_string());
                }
                lines.push("}".to_string());
                lines.join("\n")
            }
            "view" => {
                let src_tbl = definition
                    .get("source_table")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(object_name);
                let cols: Vec<String> = definition
                    .get("columns")
                    .and_then(|c| c.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|col| {
                                let name = col.get("name").and_then(|v| v.as_str())?;
                                let expr = col
                                    .get("source_expr")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or(name);
                                if expr == name {
                                    Some(format!("        {}", name))
                                } else {
                                    Some(format!("        {}: {}", name, expr))
                                }
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let select_body = if cols.is_empty() {
                    "        _id".to_string()
                } else {
                    cols.join(",\n")
                };
                format!(
                    "view {} {{\n    select {{\n{}\n    }}\n    from {};\n}}",
                    object_name, select_body, src_tbl
                )
            }
            "query" => {
                let mut elem_lines = Vec::new();
                if let Some(elements) = definition.get("elements").and_then(|e| e.as_array()) {
                    for el in elements {
                        let el_name = el.get("name").and_then(|v| v.as_str()).unwrap_or("row");
                        let tbl_name = el
                            .get("table_name")
                            .and_then(|v| v.as_str())
                            .unwrap_or(object_name);
                        elem_lines.push(format!("        dataitem({}; {}) {{", el_name, tbl_name));
                        if let Some(cols) = el.get("columns").and_then(|c| c.as_array()) {
                            for col in cols {
                                let c_name =
                                    col.get("name").and_then(|v| v.as_str()).unwrap_or("id");
                                let c_field = col
                                    .get("source_field")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or(c_name);
                                elem_lines.push(format!(
                                    "            column({}; {}) {{}}",
                                    c_name, c_field
                                ));
                            }
                        }
                        elem_lines.push("        }".to_string());
                    }
                }
                if elem_lines.is_empty() {
                    let src_tbl = definition
                        .get("source_table")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or(object_name);
                    elem_lines.push(format!("        dataitem(row; {}) {{}}", src_tbl));
                }
                format!(
                    "query {} {{\n    elements {{\n{}\n    }}\n}}",
                    object_name,
                    elem_lines.join("\n")
                )
            }
            // Pages and page extensions (IR v2) print through the analyzer's printer, which is the exact
            // inverse of lowering: the designer and the code editor get source that parses back to the same IR.
            "pageextension" => match serde_json::from_value::<bosc_ir::PageExtensionIR>(definition.clone()) {
                Ok(ext) => bosc_designer::page_print::print_page_extension(&ext),
                Err(_) => String::new(),
            },
            "page" => {
                if let Ok(page) = serde_json::from_value::<bosc_ir::PageIR>(definition.clone()) {
                    return bosc_designer::page_print::print_page(&page);
                }
                // Legacy v1 page rows (`layout` areas instead of `controls`).
                let src_tbl = definition
                    .get("source_table")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty());
                let header = match src_tbl {
                    Some(t) => format!("page {} for {} {{", object_name, t),
                    None => format!("page {} {{", object_name),
                };
                let mut lines = vec![header];
                if let Some(pt) = definition
                    .get("page_type")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                {
                    lines.push(format!("    pageType = {};", pt));
                }
                if let Some(cap) = definition
                    .get("caption")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                {
                    lines.push(format!("    caption = \"{}\";", cap));
                }

                if let Some(areas) = definition.get("layout").and_then(|l| l.as_array()) {
                    lines.push("    layout {".to_string());
                    for area in areas {
                        let a_name = area
                            .get("area_type")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Content");
                        lines.push(format!("        area({}) {{", a_name));
                        if let Some(groups) = area.get("groups").and_then(|g| g.as_array()) {
                            for grp in groups {
                                let g_name = grp
                                    .get("name")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("General");
                                let g_type = grp
                                    .get("group_type")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("group");
                                lines.push(format!("            {}({}) {{", g_type, g_name));
                                if let Some(ctrls) = grp.get("controls").and_then(|c| c.as_array())
                                {
                                    for ctrl in ctrls {
                                        let f_name = ctrl
                                            .get("field_name")
                                            .and_then(|v| v.as_str())
                                            .unwrap_or("id");
                                        lines.push(format!("                field({});", f_name));
                                    }
                                }
                                lines.push("            }".to_string());
                            }
                        }
                        lines.push("        }".to_string());
                    }
                    lines.push("    }".to_string());
                }

                if let Some(actions) = definition.get("actions").and_then(|a| a.as_array()) {
                    if !actions.is_empty() {
                        lines.push("    actions {".to_string());
                        for act in actions {
                            let a_name = act.get("name").and_then(|v| v.as_str()).unwrap_or("Action");
                            lines.push(format!("        action({}) {{", a_name));
                            if let Some(cap) = act.get("caption").and_then(|v| v.as_str()) {
                                lines.push(format!("            caption = \"{}\";", cap));
                            }
                            if let Some(icon) = act.get("icon").and_then(|v| v.as_str()) {
                                lines.push(format!("            icon = \"{}\";", icon));
                            }
                            if let Some(script) = act.get("script").and_then(|v| v.as_str()) {
                                lines.push("            onAction(rec, ctx) {".to_string());
                                for s_line in script.lines() {
                                    lines.push(format!("                {}", s_line));
                                }
                                lines.push("            }".to_string());
                            }
                            lines.push("        }".to_string());
                        }
                        lines.push("    }".to_string());
                    }
                }

                lines.push("}".to_string());
                lines.join("\n")
            }
            "menu" | "navmenu" => {
                let mut lines = vec![format!("navmenu {} {{", object_name)];
                if let Some(cap) = definition
                    .get("caption")
                    .or_else(|| definition.get("label"))
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                {
                    lines.push(format!("    caption = \"{}\";", cap.replace('"', "\"")));
                }
                if let Some(role) = definition
                    .get("role")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                {
                    lines.push(format!("    role = \"{}\";", role));
                }
                if let Some(items) = definition.get("items").and_then(|i| i.as_array()) {
                    for item in items {
                        lines.extend(Self::reconstruct_navmenu_item(item, 1, true));
                    }
                }
                lines.push("}".to_string());
                lines.join("\n")
            }
            _ => String::new(),
        };
        if !reconstructed.is_empty() {
            return reconstructed;
        }
        if let Some(src) = definition.get("source_script").and_then(|v| v.as_str()) {
            if !src.trim().is_empty() {
                return src.to_string();
            }
        }
        String::new()
    }

    /// Retrieve installed packages from catalog (_bos_meta_packages)
    pub async fn list_packages(pool: &PgPool) -> Result<Vec<PackageSummary>, RuntimeError> {
        let rows = sqlx::query(
            "SELECT package_id, name, version, publisher, status, installed_at FROM \"_bos_meta_packages\" ORDER BY package_id"
        )
        .fetch_all(pool)
        .await?;

        let mut pkgs = Vec::new();
        for r in rows {
            pkgs.push(PackageSummary {
                package_id: r.try_get("package_id")?,
                name: r.try_get("name")?,
                version: r.try_get("version")?,
                publisher: r.try_get("publisher")?,
                status: r.try_get("status")?,
                installed_at: r.try_get("installed_at")?,
            });
        }
        Ok(pkgs)
    }

    /// Register or update a package in the catalog (_bos_meta_packages)
    pub async fn register_package(
        pool: &PgPool,
        req: RegisterPackageRequest,
    ) -> Result<PackageSummary, RuntimeError> {
        let pkg_id = req.package_id.trim();
        if pkg_id.is_empty() {
            return Err(RuntimeError::Internal("Package ID cannot be empty".to_string()));
        }
        let name = req.name.unwrap_or_else(|| pkg_id.to_string());
        let version = req.version.unwrap_or_else(|| "1.0.0".to_string());
        let publisher = req.publisher.unwrap_or_else(|| "Workspace".to_string());
        let status = req.status.unwrap_or_else(|| "active".to_string());

        let row = sqlx::query(
            r#"
            INSERT INTO "_bos_meta_packages" ("package_id", "name", "version", "publisher", "status", "checksum", "installed_at")
            VALUES ($1, $2, $3, $4, $5, '', NOW())
            ON CONFLICT ("package_id") DO UPDATE
            SET "name" = EXCLUDED."name",
                "version" = EXCLUDED."version",
                "publisher" = EXCLUDED."publisher",
                "status" = EXCLUDED."status"
            RETURNING package_id, name, version, publisher, status, installed_at
            "#
        )
        .bind(pkg_id)
        .bind(&name)
        .bind(&version)
        .bind(&publisher)
        .bind(&status)
        .fetch_one(pool)
        .await?;

        Ok(PackageSummary {
            package_id: row.try_get("package_id")?,
            name: row.try_get("name")?,
            version: row.try_get("version")?,
            publisher: row.try_get("publisher")?,
            status: row.try_get("status")?,
            installed_at: row.try_get("installed_at")?,
        })
    }

    /// Compile and apply BOS-Script to an already created table
    pub async fn apply_table_script(
        pool: &PgPool,
        table_name: &str,
        req: ApplyTableScriptRequest,
    ) -> Result<ApplyTableScriptResponse, RuntimeError> {
        let trimmed_table = table_name.trim();

        // 1. Verify target table exists in _bos_meta_objects or PostgreSQL
        let target_row = sqlx::query(
            "SELECT object_id, definition FROM \"_bos_meta_objects\" WHERE LOWER(object_name) = LOWER($1) OR LOWER(definition->>'sql_table_name') = LOWER($1) LIMIT 1"
        )
        .bind(trimmed_table)
        .fetch_optional(pool)
        .await?;

        let (target_id, mut target_ir) = match target_row {
            Some(r) => (
                Some(r.try_get::<Uuid, _>("object_id")?),
                r.try_get::<serde_json::Value, _>("definition")?,
            ),
            None => {
                // Check if physical table exists in PostgreSQL
                let exists: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_schema = 'public' AND LOWER(table_name) = LOWER($1))"
                )
                .bind(trimmed_table)
                .fetch_one(pool)
                .await
                .unwrap_or(false);

                if !exists {
                    return Err(RuntimeError::NotFound(
                        "Table".to_string(),
                        trimmed_table.to_string(),
                    ));
                }

                (
                    None,
                    serde_json::json!({
                        "name": trimmed_table,
                        "columns": []
                    }),
                )
            }
        };

        let pkg = req.package_name.as_deref().unwrap_or("bos.custom");
        let ext_name = req
            .extension_name
            .clone()
            .unwrap_or_else(|| format!("{}Ext", trimmed_table));

        // 2. Normalize script if needed
        let raw_script = req.script.trim();
        let normalized_script =
            if raw_script.contains("tableextension ") || raw_script.contains("table ") {
                raw_script.to_string()
            } else if let Some(cu_pos) = raw_script.find("codeunit ") {
                let (fields_part, cu_part) = raw_script.split_at(cu_pos);
                format!(
                    "tableextension {} extends {} {{\n{}\n}}\n\n{}",
                    ext_name,
                    trimmed_table,
                    fields_part.trim(),
                    cu_part.trim()
                )
            } else {
                format!(
                    "tableextension {} extends {} {{\n{}\n}}",
                    ext_name, trimmed_table, raw_script
                )
            };

        // 3. Tokenize, parse, and analyze
        let mut lexer = Lexer::new(&normalized_script);
        let tokens = lexer
            .tokenize()
            .map_err(|e| RuntimeError::Execution(format!("Lexer error: {:?}", e)))?;
        let mut parser = Parser::with_source(tokens, normalized_script.clone());
        let program = parser
            .parse_program()
            .map_err(|e| RuntimeError::Execution(format!("Parser syntax error: {:?}", e)))?;
        let analyzer = SemanticAnalyzer::new(pkg);
        let model_ir = analyzer
            .analyze_and_lower(&program)
            .map_err(|e| RuntimeError::Execution(format!("Analyzer error: {:?}", e)))?;

        // 4. Determine storage strategy and active companies for adaptive DDL
        let strat_str: Option<String> = sqlx::query_scalar(
            "SELECT storage_strategy FROM \"_bos_sys_info\" WHERE \"id\" = 'core' LIMIT 1",
        )
        .fetch_optional(pool)
        .await
        .unwrap_or(None);
        let strategy = bosc_ir::StorageStrategyIR::from_str_loose(
            strat_str.as_deref().unwrap_or("shared_rls"),
        );

        let comp_rows = sqlx::query("SELECT code FROM \"_bos_companies\" WHERE is_active = true")
            .fetch_all(pool)
            .await
            .unwrap_or_default();
        let companies: Vec<String> = comp_rows
            .iter()
            .filter_map(|r| r.try_get::<String, _>("code").ok())
            .collect();

        let generator = PostgresGenerator::with_strategy(strategy);

        let mut compiled_ddl = String::new();
        let mut added_columns_list = Vec::new();
        let mut actual_ext_name = ext_name.clone();

        for ext in &model_ir.table_extensions {
            actual_ext_name = ext.name.clone();
            let ddl = generator.generate_table_extension_ddl(ext, &companies);
            compiled_ddl.push_str(&ddl);
            compiled_ddl.push('\n');
            for col in &ext.added_columns {
                added_columns_list.push(format!("{} ({})", col.name, col.sql_type));
            }
        }

        compiled_ddl.push_str(&generator.generate_tables(&model_ir.tables));

        // BOS-AMDP: Generate PL/pgSQL stored procedures for pushdown Codeunit methods
        for cu in &model_ir.codeunits {
            for m in &cu.methods {
                if (m.is_pushdown || cu.is_pushdown) && bosc_codegen_db::pushdown::body(m).is_ok() {
                    let proc_ddl = generator.generate_plpgsql_procedure(&cu.name, m);
                    compiled_ddl.push_str(&proc_ddl);
                    compiled_ddl.push('\n');
                }
            }
        }

        let compiled_ir = serde_json::to_value(&model_ir).unwrap_or_default();
        let mut registered_codeunits = Vec::new();
        let mut schema_report = None;

        // 5. Apply changes if not dry_run
        if !req.dry_run {
            schema_report = Some(
                SchemaSync::sync(
                    pool,
                    &SchemaSyncRequest {
                        package_name: pkg.to_string(),
                        source: "table_script".to_string(),
                        tables: model_ir.tables.clone(),
                        extensions: model_ir.table_extensions.clone(),
                        ddl: compiled_ddl.clone(),
                        applied_by: None,
                    },
                    &SchemaSyncOptions {
                        allow_destructive: req.allow_destructive,
                        dry_run: false,
                    },
                )
                .await?,
            );

            // Register table extensions & augment target table metadata
            for ext in &model_ir.table_extensions {
                let ext_def_ir = serde_json::to_value(ext).unwrap_or_default();
                let checksum = crate::json_sha256_checksum(&ext_def_ir);

                let upsert_query = r#"
                    INSERT INTO "_bos_meta_objects" (
                        "object_type", "object_name", "package_name", "version", "caption",
                        "sub_type", "definition", "checksum", "status", "updated_at"
                    ) VALUES (
                        'tableextension', $1, $2, '1.0.0', $3, 'Extension', $4, $5, 'active', NOW()
                    )
                    ON CONFLICT ("object_type", "object_name", "package_name") DO UPDATE
                    SET "definition" = EXCLUDED."definition",
                        "checksum" = EXCLUDED."checksum",
                        "updated_at" = NOW();
                "#;
                let caption = format!("Extension {} on {}", ext.name, ext.target_table);
                sqlx::query(upsert_query)
                    .bind(&ext.name)
                    .bind(pkg)
                    .bind(&caption)
                    .bind(&ext_def_ir)
                    .bind(&checksum)
                    .execute(pool)
                    .await?;

                // Merge columns into target table definition
                if let Some(cols) = target_ir.get_mut("columns").and_then(|c| c.as_array_mut()) {
                    for new_col in &ext.added_columns {
                        let col_json = serde_json::json!({
                            "name": new_col.name,
                            "sql_type": new_col.sql_type,
                            "is_nullable": new_col.is_nullable,
                            "is_unique": new_col.is_unique,
                            "default_val": new_col.default_val,
                            "caption": new_col.caption,
                            "extension": ext.name,
                        });
                        if !cols.iter().any(|existing| {
                            existing.get("name").and_then(|n| n.as_str()) == Some(&new_col.name)
                        }) {
                            cols.push(col_json);
                        }
                    }

                    if let Some(t_id) = target_id {
                        sqlx::query(
                            "UPDATE \"_bos_meta_objects\" SET \"definition\" = $1, \"updated_at\" = NOW() WHERE \"object_id\" = $2"
                        )
                        .bind(&target_ir)
                        .bind(t_id)
                        .execute(pool)
                        .await?;
                    } else {
                        let base_checksum = format!("{:016x}", 0u64);
                        sqlx::query(
                            r#"INSERT INTO "_bos_meta_objects" (
                                "object_type", "object_name", "package_name", "version", "caption",
                                "sub_type", "definition", "checksum", "status", "updated_at"
                            ) VALUES ('table', $1, $2, '1.0.0', $1, 'Normal', $3, $4, 'active', NOW())
                            ON CONFLICT ("object_type", "object_name", "package_name") DO NOTHING"#
                        )
                        .bind(trimmed_table)
                        .bind(pkg)
                        .bind(&target_ir)
                        .bind(&base_checksum)
                        .execute(pool)
                        .await?;
                    }
                }
            }

            // Register Codeunits
            for cu in &model_ir.codeunits {
                crate::execution_engine::ExecutionEngine::register_codeunit(pool, cu.clone())
                    .await?;
                registered_codeunits.push(cu.name.clone());
            }
        }

        Ok(ApplyTableScriptResponse {
            success: true,
            table_name: trimmed_table.to_string(),
            extension_name: actual_ext_name,
            compiled_ddl: compiled_ddl.trim().to_string(),
            compiled_ir,
            added_columns: added_columns_list,
            registered_codeunits,
            applied: !req.dry_run,
            message: if req.dry_run {
                format!(
                    "Successfully compiled BOS-Script for table '{}' (dry run preview)",
                    trimmed_table
                )
            } else {
                format!(
                    "Successfully compiled and applied BOS-Script to table '{}'",
                    trimmed_table
                )
            },
            schema_sync: schema_report,
        })
    }

    /// Compile any arbitrary BOS-Script, returning compiled DDL and IR, with optional live execution
    pub async fn compile_script(
        pool: &PgPool,
        req: CompileScriptRequest,
    ) -> Result<CompileScriptResponse, RuntimeError> {
        let pkg = req.package_name.as_deref().unwrap_or("bos.custom");
        let joined = if req.scripts.is_empty() {
            req.script.clone()
        } else {
            let mut parts = Vec::with_capacity(req.scripts.len() + 1);
            if !req.script.trim().is_empty() {
                parts.push(req.script.clone());
            }
            parts.extend(req.scripts.iter().cloned());
            parts.join("\n\n")
        };
        let script = joined.trim();

        let mut lexer = Lexer::new(script);
        let tokens = match lexer.tokenize() {
            Ok(t) => t,
            Err(e) => {
                let line = e.line();
                let col = e.column();
                let msg = format!("line {}, column {}: {}", line, col, e);
                if req.apply {
                    return Err(RuntimeError::Execution(msg));
                }
                let diag = bosc_ir::CompilerDiagnosticIR {
                    severity: bosc_ir::DiagnosticSeverity::Error,
                    code: bosc_ir::diag_codes::LEX_ERROR.to_string(),
                    message: e.to_string(),
                    line,
                    column: col,
                    end_line: line,
                    end_column: col + 1,
                    hint: e.hint(),
                    ..Default::default()
                };
                return Ok(CompileScriptResponse {
                    success: false,
                    compiled_ddl: String::new(),
                    compiled_ir: serde_json::json!({}),
                    tables_extended: Vec::new(),
                    tables_created: Vec::new(),
                    codeunits_registered: Vec::new(),
                    applied: false,
                    message: msg,
                    diagnostics: vec![diag],
                    schema_sync: None,
                });
            }
        };

        let mut parser = Parser::with_source(tokens, script.to_string());
        let program = match parser.parse_program() {
            Ok(p) => p,
            Err(e) => {
                let line = e.line();
                let col = e.column();
                let msg = format!("line {}, column {}: {}", line, col, e);
                if req.apply {
                    return Err(RuntimeError::Execution(msg));
                }
                let diag = bosc_ir::CompilerDiagnosticIR {
                    severity: bosc_ir::DiagnosticSeverity::Error,
                    code: bosc_ir::diag_codes::PARSE_ERROR.to_string(),
                    message: e.to_string(),
                    line,
                    column: col,
                    end_line: line,
                    end_column: col + 1,
                    hint: e.hint(),
                    ..Default::default()
                };
                return Ok(CompileScriptResponse {
                    success: false,
                    compiled_ddl: String::new(),
                    compiled_ir: serde_json::json!({}),
                    tables_extended: Vec::new(),
                    tables_created: Vec::new(),
                    codeunits_registered: Vec::new(),
                    applied: false,
                    message: msg,
                    diagnostics: vec![diag],
                    schema_sync: None,
                });
            }
        };

        let analyzer = SemanticAnalyzer::new(pkg);
        let mut model_ir = match analyzer.analyze_and_lower(&program) {
            Ok(m) => m,
            Err(e) => {
                let msg = format!("line 1, column 1: {}", e);
                if req.apply {
                    return Err(RuntimeError::Execution(msg));
                }
                let diag = bosc_ir::CompilerDiagnosticIR {
                    severity: bosc_ir::DiagnosticSeverity::Error,
                    code: bosc_ir::diag_codes::LOWER_ERROR.to_string(),
                    message: e.to_string(),
                    line: 1,
                    column: 1,
                    end_line: 1,
                    end_column: 10,
                    hint: None,
                    ..Default::default()
                };
                return Ok(CompileScriptResponse {
                    success: false,
                    compiled_ddl: String::new(),
                    compiled_ir: serde_json::json!({}),
                    tables_extended: Vec::new(),
                    tables_created: Vec::new(),
                    codeunits_registered: Vec::new(),
                    applied: false,
                    message: msg,
                    diagnostics: vec![diag],
                    schema_sync: None,
                });
            }
        };

        if !model_ir.pages.is_empty() || !model_ir.page_extensions.is_empty() {
            if let Ok(snapshot) = crate::page_artifacts::load_catalog(pool).await {
                let single_file_page_diags =
                    bosc_analyzer::check_pages_with_catalog(&program, &model_ir, &[]);
                model_ir.diagnostics.retain(|d| {
                    !single_file_page_diags.iter().any(|pd| {
                        pd.code == d.code
                            && pd.line == d.line
                            && pd.column == d.column
                            && pd.message == d.message
                    })
                });
                model_ir.diagnostics.extend(bosc_analyzer::check_pages_with_catalog(
                    &program,
                    &model_ir,
                    &[&snapshot.model],
                ));
            }
        }

        let mut diagnostics = model_ir.diagnostics.clone();

        // Cross-check referenced tables, `models.<Table>`, and field accesses against the active database catalog
        if let Ok(cat_rows) = sqlx::query(
            r#"SELECT object_name, definition FROM "_bos_meta_objects" WHERE object_type = 'table' AND status = 'active'"#
        )
        .fetch_all(pool)
        .await
        {
            let mut active_tables: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut table_columns: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();

            for r in &cat_rows {
                if let Ok(obj_name) = r.try_get::<String, _>("object_name") {
                    let key = obj_name.to_lowercase();
                    active_tables.insert(key.clone());
                    let mut cols = Vec::new();
                    if let Ok(def) = r.try_get::<serde_json::Value, _>("definition") {
                        if let Some(c_arr) = def.get("columns").and_then(|v| v.as_array()) {
                            for c in c_arr {
                                if let Some(cn) = c.get("name").and_then(|v| v.as_str()) {
                                    cols.push(cn.to_string());
                                }
                            }
                        }
                        if let Some(ff_arr) = def.get("flow_fields").and_then(|v| v.as_array()) {
                            for ff in ff_arr {
                                if let Some(fnm) = ff.get("name").and_then(|v| v.as_str()) {
                                    cols.push(fnm.to_string());
                                }
                            }
                        }
                    }
                    if !cols.is_empty() {
                        table_columns.insert(key, cols);
                    }
                }
            }

            for t in &model_ir.tables {
                let key = t.name.to_lowercase();
                active_tables.insert(key.clone());
                let entry = table_columns.entry(key).or_default();
                for col in &t.columns {
                    if !entry.iter().any(|c| c.eq_ignore_ascii_case(&col.name)) {
                        entry.push(col.name.clone());
                    }
                }
                for ff in &t.flow_fields {
                    if !entry.iter().any(|c| c.eq_ignore_ascii_case(&ff.name)) {
                        entry.push(ff.name.clone());
                    }
                }
            }
            for ext in &model_ir.table_extensions {
                let key = ext.target_table.to_lowercase();
                if let Some(entry) = table_columns.get_mut(&key) {
                    for col in &ext.added_columns {
                        if !entry.iter().any(|c| c.eq_ignore_ascii_case(&col.name)) {
                            entry.push(col.name.clone());
                        }
                    }
                }
            }

            let find_token_pos = |needle: &str| -> (usize, usize) {
                for (idx, line_str) in script.lines().enumerate() {
                    if let Some(col_idx) = line_str.find(needle) {
                        return (idx + 1, col_idx + 1);
                    }
                }
                (1, 1)
            };

            let pages_with_bos3001: std::collections::HashSet<String> = model_ir
                .pages
                .iter()
                .filter(|pg| {
                    diagnostics.iter().any(|d| d.code == "BOS3001" && d.message.contains(&pg.name))
                })
                .map(|pg| pg.name.to_ascii_lowercase())
                .collect();

            let mut check_table_ref = |target: &str, context_desc: &str| {
                let clean = target.trim();
                if clean.is_empty() || active_tables.contains(&clean.to_lowercase()) {
                    return;
                }
                let (line, col) = find_token_pos(clean);
                diagnostics.push(bosc_ir::CompilerDiagnosticIR {
                    severity: bosc_ir::DiagnosticSeverity::Warning,
                    code: "BOS2012".to_string(),
                    message: format!(
                        "{} references table `{}` which does not exist in the active database catalog.",
                        context_desc, clean
                    ),
                    line,
                    column: col,
                    end_line: line,
                    end_column: col + clean.len(),
                    hint: Some(format!(
                        "Create or apply `table {}` in the active database before referencing it.",
                        clean
                    )),
                    ..Default::default()
                });
            };

            for ext in &model_ir.table_extensions {
                check_table_ref(&ext.target_table, &format!("tableextension `{}`", ext.name));
            }
            for sm in &model_ir.state_machines {
                if !sm.target_table.is_empty() {
                    check_table_ref(&sm.target_table, &format!("statemachine `{}`", sm.name));
                }
            }
            for pg in &model_ir.pages {
                if !pages_with_bos3001.contains(&pg.name.to_ascii_lowercase()) {
                    if let Some(ref src) = pg.source_table {
                        check_table_ref(src, &format!("page `{}`", pg.name));
                    }
                }
            }
            for rp in &model_ir.reports {
                if let Some(ref src) = rp.source_table {
                    check_table_ref(src, &format!("report `{}`", rp.name));
                }
            }
            for vw in &model_ir.views {
                check_table_ref(&vw.source_table, &format!("view `{}`", vw.name));
            }
            for tbl in &model_ir.tables {
                for ff in &tbl.flow_fields {
                    check_table_ref(&ff.target_table, &format!("FlowField `{}.{}`", tbl.name, ff.name));
                }
            }

            // Determine primary target table for `rec.` / `xRec.` validation if in a table, tableextension, or statemachine
            let mut primary_target_table: Option<String> = None;
            if let Some(first_tbl) = model_ir.tables.first() {
                primary_target_table = Some(first_tbl.name.clone());
            } else if let Some(first_ext) = model_ir.table_extensions.first() {
                primary_target_table = Some(first_ext.target_table.clone());
            } else if let Some(first_sm) = model_ir.state_machines.first() {
                if !first_sm.target_table.is_empty() {
                    primary_target_table = Some(first_sm.target_table.clone());
                }
            }
            if primary_target_table.is_none() {
                for line_str in script.lines() {
                    let trimmed = line_str.trim();
                    if trimmed.starts_with("tablelogic ") {
                        if let Some(for_idx) = trimmed.find(" for ") {
                            let rest = &trimmed[for_idx + 5..];
                            let target: String = rest
                                .trim_start()
                                .chars()
                                .take_while(|c| c.is_alphanumeric() || *c == '_')
                                .collect();
                            if !target.is_empty() {
                                primary_target_table = Some(target);
                                break;
                            }
                        }
                    }
                }
            }

            let built_in_record_members = [
                "testfield", "calcfields", "validate", "save", "modify", "insert", "delete",
                "get", "find", "findset", "next", "reset", "init", "setrange", "setfilter",
                "_id", "id", "_version", "created_at", "updated_at",
            ];

            let suggest_closest_col = |typo: &str, cols: &[String]| -> Option<String> {
                let typo_low = typo.to_lowercase();
                let mut best: Option<(usize, &String)> = None;
                for c in cols {
                    let c_low = c.to_lowercase();
                    if c_low.starts_with(&typo_low) || typo_low.starts_with(&c_low) {
                        return Some(c.clone());
                    }
                    // Simple character diff distance
                    let len_diff = (c_low.len() as isize - typo_low.len() as isize).unsigned_abs();
                    if len_diff <= 3 {
                        let common = c_low.chars().zip(typo_low.chars()).filter(|(a, b)| a == b).count();
                        let dist = c_low.len().max(typo_low.len()) - common;
                        if dist <= 3 {
                            if best.map_or(true, |(b_dist, _)| dist < b_dist) {
                                best = Some((dist, c));
                            }
                        }
                    }
                }
                best.map(|(_, s)| s.clone())
            };

            // Also scan procedural lines for `models.<TableName>` references and `rec.<field>` / `xRec.<field>` accesses
            for (idx, line_str) in script.lines().enumerate() {
                let mut search_from = 0;
                while let Some(pos) = line_str[search_from..].find("models.") {
                    let abs_pos = search_from + pos;
                    let after = &line_str[abs_pos + 7..];
                    let ident: String = after
                        .chars()
                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                        .collect();
                    if !ident.is_empty() && !active_tables.contains(&ident.to_lowercase()) {
                        let col = abs_pos + 8;
                        diagnostics.push(bosc_ir::CompilerDiagnosticIR {
                            severity: bosc_ir::DiagnosticSeverity::Warning,
                            code: "BOS2013".to_string(),
                            message: format!(
                                "Model `models.{}` does not exist in the active database catalog.",
                                ident
                            ),
                            line: idx + 1,
                            column: col,
                            end_line: idx + 1,
                            end_column: col + ident.len(),
                            hint: Some(
                                "Only tables deployed to the active database are available on `models.*`.".to_string()
                            ),
                            ..Default::default()
                        });
                    }
                    search_from = abs_pos + 7 + ident.len().max(1);
                }

                // Validate `rec.<field>` and `xRec.<field>` when primary_target_table has known columns
                if let Some(ref target_tbl) = primary_target_table {
                    if let Some(known_cols) = table_columns.get(&target_tbl.to_lowercase()) {
                        if !known_cols.is_empty() {
                            for prefix in ["rec.", "xRec."] {
                                let mut p_from = 0;
                                while let Some(pos) = line_str[p_from..].find(prefix) {
                                    let abs_pos = p_from + pos;
                                    // Ensure `rec.` is preceded by non-identifier char
                                    let valid_start = if abs_pos == 0 {
                                        true
                                    } else {
                                        line_str[..abs_pos]
                                            .chars()
                                            .last()
                                            .map_or(true, |ch| !ch.is_alphanumeric() && ch != '_')
                                    };
                                    let after = &line_str[abs_pos + prefix.len()..];
                                    let field_ident: String = after
                                        .chars()
                                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                                        .collect();
                                    if valid_start && !field_ident.is_empty() {
                                        let fl = field_ident.to_lowercase();
                                        let is_known = built_in_record_members.contains(&fl.as_str())
                                            || known_cols.iter().any(|c| c.eq_ignore_ascii_case(&field_ident));
                                        if !is_known {
                                            let col = abs_pos + prefix.len() + 1;
                                            let suggestion = suggest_closest_col(&field_ident, known_cols);
                                            let hint_msg = if let Some(sug) = suggestion {
                                                format!("Did you mean `{}`? Available fields on `{}`: {}", sug, target_tbl, known_cols.join(", "))
                                            } else {
                                                format!("Available fields on `{}`: {}", target_tbl, known_cols.join(", "))
                                            };
                                            diagnostics.push(bosc_ir::CompilerDiagnosticIR {
                                                severity: bosc_ir::DiagnosticSeverity::Warning,
                                                code: "BOS2014".to_string(),
                                                message: format!(
                                                    "Field `{}` does not exist on table `{}`.",
                                                    field_ident, target_tbl
                                                ),
                                                line: idx + 1,
                                                column: col,
                                                end_line: idx + 1,
                                                end_column: col + field_ident.len(),
                                                hint: Some(hint_msg),
                                                ..Default::default()
                                            });
                                        }
                                    }
                                    p_from = abs_pos + prefix.len() + field_ident.len().max(1);
                                }
                            }
                        }
                    }
                }
            }
        }

        let has_semantic_errors = diagnostics.iter().any(|d| d.severity == "error");
        if req.apply && has_semantic_errors {
            if let Some(first_err) = diagnostics.iter().find(|d| d.severity == "error") {
                return Err(RuntimeError::Execution(format!(
                    "line {}, column {}: {}",
                    first_err.line, first_err.column, first_err.message
                )));
            }
        }

        let strat_str: Option<String> = sqlx::query_scalar(
            "SELECT storage_strategy FROM \"_bos_sys_info\" WHERE \"id\" = 'core' LIMIT 1",
        )
        .fetch_optional(pool)
        .await
        .unwrap_or(None);
        let strategy = bosc_ir::StorageStrategyIR::from_str_loose(
            strat_str.as_deref().unwrap_or("shared_rls"),
        );

        let comp_rows = sqlx::query("SELECT code FROM \"_bos_companies\" WHERE is_active = true")
            .fetch_all(pool)
            .await
            .unwrap_or_default();
        let companies: Vec<String> = comp_rows
            .iter()
            .filter_map(|r| r.try_get::<String, _>("code").ok())
            .collect();

        let generator = PostgresGenerator::with_strategy(strategy);

        let mut compiled_ddl = String::new();
        let mut tables_extended = Vec::new();
        let mut tables_created = Vec::new();
        let mut codeunits_registered = Vec::new();

        for ext in &model_ir.table_extensions {
            let ddl = generator.generate_table_extension_ddl(ext, &companies);
            compiled_ddl.push_str(&ddl);
            compiled_ddl.push('\n');
            tables_extended.push(format!("{} (extends {})", ext.name, ext.target_table));
        }

        compiled_ddl.push_str(&generator.generate_tables(&model_ir.tables));
        tables_created.extend(model_ir.tables.iter().map(|tbl| tbl.name.clone()));

        for sm in &model_ir.state_machines {
            let ddl = generator.generate_state_machine_infrastructure(sm);
            compiled_ddl.push_str(&ddl);
            compiled_ddl.push('\n');
        }

        // BOS-AMDP: Generate PL/pgSQL stored procedures for pushdown Codeunit methods
        for cu in &model_ir.codeunits {
            for m in &cu.methods {
                if (m.is_pushdown || cu.is_pushdown) && bosc_codegen_db::pushdown::body(m).is_ok() {
                    let proc_ddl = generator.generate_plpgsql_procedure(&cu.name, m);
                    compiled_ddl.push_str(&proc_ddl);
                    compiled_ddl.push('\n');
                }
            }
        }

        for v in &model_ir.views {
            let v_ddl = generator.generate_view_ddl(v);
            compiled_ddl.push_str(&v_ddl);
            compiled_ddl.push('\n');
        }

        for ps in &model_ir.permission_sets {
            let ps_ddl = generator.generate_permission_set_ddl(ps, pkg);
            compiled_ddl.push_str(&ps_ddl);
            compiled_ddl.push('\n');
        }

        for q in &model_ir.queries {
            let q_ddl = generator.generate_query_catalog_ddl(q, pkg);
            compiled_ddl.push_str(&q_ddl);
            compiled_ddl.push('\n');
        }

        let mut schema_report = None;
        let mut structure_warning: Option<String> = None;
        let mut structure_failed = false;
        if req.apply {
            for plugin in &model_ir.wasm_plugins {
                let path = std::path::Path::new(plugin.path.trim());
                if plugin.path.contains("..") || plugin.path.trim().is_empty() {
                    return Err(RuntimeError::Execution(format!(
                        "Wasm plugin '{}' has an unsafe path",
                        plugin.name
                    )));
                }
                let bytes = std::fs::read(path).map_err(|_| {
                    RuntimeError::Execution(format!(
                        "Wasm plugin '{}' file was not found at {}",
                        plugin.name, plugin.path
                    ))
                })?;
                let checker = crate::wasm_engine::WasmEngine::new()?;
                checker.load_module_with_limit(&plugin.name, &bytes, plugin.memory_limit_mb)?;
            }
            // A deployment that would delete or truncate data without `allow_destructive` is refused before
            // anything is written: the catalog must never describe a structure the database does not have.
            if !model_ir.tables.is_empty() || !model_ir.table_extensions.is_empty() {
                let preview = SchemaSync::sync(
                    pool,
                    &SchemaSyncRequest {
                        package_name: pkg.to_string(),
                        source: "compile".to_string(),
                        tables: model_ir.tables.clone(),
                        extensions: model_ir.table_extensions.clone(),
                        ddl: compiled_ddl.clone(),
                        applied_by: None,
                    },
                    &SchemaSyncOptions { allow_destructive: req.allow_destructive, dry_run: true },
                )
                .await?;
                if !preview.blocked.is_empty() {
                    let list = preview
                        .blocked
                        .iter()
                        .map(|s| format!("{}: {}", s.table, s.description))
                        .collect::<Vec<_>>()
                        .join("; ");
                    return Err(RuntimeError::SchemaSyncBlocked(format!(
                        "these changes would delete or truncate data and need an explicit allow-destructive deployment: {list}"
                    )));
                }
            }
            for ext in &model_ir.table_extensions {
                let mut ext_def_ir = serde_json::to_value(ext).unwrap_or_default();
                if let Some(m) = ext_def_ir.as_object_mut() {
                    m.insert(
                        "source_script".to_string(),
                        serde_json::Value::String(script.to_string()),
                    );
                }
                let checksum = crate::json_sha256_checksum(&ext_def_ir);

                let upsert_query = r#"
                    INSERT INTO "_bos_meta_objects" (
                        "object_type", "object_name", "package_name", "version", "caption",
                        "sub_type", "definition", "checksum", "status", "updated_at"
                    ) VALUES (
                        'tableextension', $1, $2, '1.0.0', $3, 'Extension', $4, $5, 'active', NOW()
                    )
                    ON CONFLICT ("object_type", "object_name", "package_name") DO UPDATE
                    SET "definition" = EXCLUDED."definition",
                        "checksum" = EXCLUDED."checksum",
                        "updated_at" = NOW();
                "#;
                let caption = format!("Extension {} on {}", ext.name, ext.target_table);
                sqlx::query(upsert_query)
                    .bind(&ext.name)
                    .bind(pkg)
                    .bind(&caption)
                    .bind(&ext_def_ir)
                    .bind(&checksum)
                    .execute(pool)
                    .await?;

                if let Some(row) = sqlx::query(
                    "SELECT object_id, definition FROM \"_bos_meta_objects\" WHERE object_type = 'table' AND LOWER(object_name) = LOWER($1) LIMIT 1",
                )
                .bind(&ext.target_table)
                .fetch_optional(pool)
                .await?
                {
                    let table_id: Uuid = row.try_get("object_id")?;
                    let mut target_ir: serde_json::Value = row.try_get("definition")?;
                    if let Some(cols) = target_ir.get_mut("columns").and_then(|c| c.as_array_mut()) {
                        for new_col in &ext.added_columns {
                            if cols.iter().any(|existing| {
                                existing.get("name").and_then(|n| n.as_str()) == Some(new_col.name.as_str())
                            }) {
                                continue;
                            }
                            cols.push(serde_json::json!({
                                "name": new_col.name,
                                "sql_name": new_col.sql_name,
                                "sql_type": new_col.sql_type,
                                "is_nullable": new_col.is_nullable,
                                "is_unique": new_col.is_unique,
                                "default_val": new_col.default_val,
                                "caption": new_col.caption,
                                "extension": ext.name,
                            }));
                        }
                    }
                    sqlx::query(
                        "UPDATE \"_bos_meta_objects\" SET \"definition\" = $1, \"updated_at\" = NOW() WHERE \"object_id\" = $2",
                    )
                    .bind(&target_ir)
                    .bind(table_id)
                    .execute(pool)
                    .await?;
                }
            }

            for tbl in &model_ir.tables {
                let mut stored = tbl.clone();
                let companion_triggers: std::collections::HashSet<String> = model_ir
                    .table_logics
                    .iter()
                    .filter(|logic| logic.target_table.eq_ignore_ascii_case(&tbl.name))
                    .flat_map(|logic| {
                        logic
                            .triggers
                            .iter()
                            .map(|trigger| trigger.name.to_ascii_lowercase())
                    })
                    .chain(
                        model_ir
                            .table_logic_extensions
                            .iter()
                            .filter(|logic| logic.target_table.eq_ignore_ascii_case(&tbl.name))
                            .flat_map(|logic| {
                                logic
                                    .triggers
                                    .iter()
                                    .map(|trigger| trigger.name.to_ascii_lowercase())
                            }),
                    )
                    .collect();
                stored.triggers.retain(|trigger| {
                    !companion_triggers.contains(&trigger.name.to_ascii_lowercase())
                        && !trigger.name.to_ascii_lowercase().starts_with("onvalidate_")
                });

                let mut tbl_def_ir = serde_json::to_value(&stored).unwrap_or_default();
                if let Some(m) = tbl_def_ir.as_object_mut() {
                    m.insert(
                        "source_script".to_string(),
                        serde_json::Value::String(script.to_string()),
                    );
                }
                let checksum = crate::json_sha256_checksum(&tbl_def_ir);
                let sub_type = tbl_def_ir
                    .get("table_type")
                    .and_then(|value| value.as_str())
                    .unwrap_or("Normal")
                    .to_string();
                let caption = if tbl.caption.trim().is_empty() {
                    tbl.name.clone()
                } else {
                    tbl.caption.clone()
                };

                let upsert_query = r#"
                    INSERT INTO "_bos_meta_objects" (
                        "object_type", "object_name", "package_name", "version", "caption",
                        "sub_type", "definition", "checksum", "status", "updated_at"
                    ) VALUES (
                        'table', $1, $2, '1.0.0', $3, $4, $5, $6, 'active', NOW()
                    )
                    ON CONFLICT ("object_type", "object_name", "package_name") DO UPDATE
                    SET "caption" = EXCLUDED."caption",
                        "sub_type" = EXCLUDED."sub_type",
                        "definition" = EXCLUDED."definition",
                        "checksum" = EXCLUDED."checksum",
                        "updated_at" = NOW();
                "#;
                sqlx::query(upsert_query)
                    .bind(&tbl.name)
                    .bind(pkg)
                    .bind(&caption)
                    .bind(&sub_type)
                    .bind(&tbl_def_ir)
                    .bind(&checksum)
                    .execute(pool)
                    .await?;
            }

            for tl in &model_ir.table_logics {
                let mut tl_def_ir = serde_json::to_value(tl).unwrap_or_default();
                if let Some(m) = tl_def_ir.as_object_mut() {
                    m.insert(
                        "source_script".to_string(),
                        serde_json::Value::String(script.to_string()),
                    );
                }
                let checksum = crate::json_sha256_checksum(&tl_def_ir);

                let upsert_query = r#"
                    INSERT INTO "_bos_meta_objects" (
                        "object_type", "object_name", "package_name", "version", "caption",
                        "sub_type", "definition", "checksum", "status", "updated_at"
                    ) VALUES (
                        'tablelogic', $1, $2, '1.0.0', $3, 'Logic', $4, $5, 'active', NOW()
                    )
                    ON CONFLICT ("object_type", "object_name", "package_name") DO UPDATE
                    SET "definition" = EXCLUDED."definition",
                        "checksum" = EXCLUDED."checksum",
                        "updated_at" = NOW();
                "#;
                let caption = format!("Logic for table {}", tl.target_table);
                sqlx::query(upsert_query)
                    .bind(&tl.name)
                    .bind(pkg)
                    .bind(&caption)
                    .bind(&tl_def_ir)
                    .bind(&checksum)
                    .execute(pool)
                    .await?;
            }

            for tle in &model_ir.table_logic_extensions {
                let mut tle_def_ir = serde_json::to_value(tle).unwrap_or_default();
                if let Some(m) = tle_def_ir.as_object_mut() {
                    m.insert(
                        "source_script".to_string(),
                        serde_json::Value::String(script.to_string()),
                    );
                }
                let checksum = crate::json_sha256_checksum(&tle_def_ir);

                let upsert_query = r#"
                    INSERT INTO "_bos_meta_objects" (
                        "object_type", "object_name", "package_name", "version", "caption",
                        "sub_type", "definition", "checksum", "status", "updated_at"
                    ) VALUES (
                        'tablelogicextension', $1, $2, '1.0.0', $3, 'LogicExtension', $4, $5, 'active', NOW()
                    )
                    ON CONFLICT ("object_type", "object_name", "package_name") DO UPDATE
                    SET "definition" = EXCLUDED."definition",
                        "checksum" = EXCLUDED."checksum",
                        "updated_at" = NOW();
                "#;
                let caption = format!("Logic Extension {} for {}", tle.name, tle.target_table);
                sqlx::query(upsert_query)
                    .bind(&tle.name)
                    .bind(pkg)
                    .bind(&caption)
                    .bind(&tle_def_ir)
                    .bind(&checksum)
                    .execute(pool)
                    .await?;
            }

            for cu in &model_ir.codeunits {
                let obj_id =
                    crate::execution_engine::ExecutionEngine::register_codeunit(pool, cu.clone())
                        .await?;
                sqlx::query(
                    "UPDATE \"_bos_meta_objects\" SET \"definition\" = jsonb_set(\"definition\", '{source_script}', to_jsonb($1::text)) WHERE \"object_id\" = $2"
                )
                .bind(script)
                .bind(obj_id)
                .execute(pool)
                .await?;
                codeunits_registered.push(cu.name.clone());
            }

            // Persist StateMachines, StateMachineExtensions, Enums, EnumExtensions, Interfaces, PermissionSets, Views, Queries, Pages, PageExtensions, Reports, CustomMetadata
            let mut extra_objects: Vec<(&str, String, String, String, serde_json::Value)> =
                Vec::new();
            for sm in &model_ir.state_machines {
                extra_objects.push((
                    "statemachine",
                    sm.name.clone(),
                    format!("State Machine {} for {}", sm.name, sm.target_table),
                    "Workflow".to_string(),
                    serde_json::to_value(sm).unwrap_or_default(),
                ));
            }
            for sme in &model_ir.state_machine_extensions {
                extra_objects.push((
                    "statemachineextension",
                    sme.name.clone(),
                    format!(
                        "State Machine Extension {} extends {}",
                        sme.name, sme.target_state_machine
                    ),
                    "WorkflowExtension".to_string(),
                    serde_json::to_value(sme).unwrap_or_default(),
                ));
                // Also merge states and transitions into the target statemachine in _bos_meta_objects if it exists
                if let Ok(Some(row)) = sqlx::query(
                    "SELECT object_id, definition FROM \"_bos_meta_objects\" WHERE object_type = 'statemachine' AND LOWER(object_name) = LOWER($1) LIMIT 1"
                )
                .bind(&sme.target_state_machine)
                .fetch_optional(pool)
                .await
                {
                    if let (Ok(sm_id), Ok(mut sm_def)) = (row.try_get::<Uuid, _>("object_id"), row.try_get::<serde_json::Value, _>("definition")) {
                        if let Some(states) = sm_def.get_mut("states").and_then(|v| v.as_array_mut()) {
                            for st in &sme.states {
                                if !states.iter().any(|ex| ex.get("name").and_then(|n| n.as_str()) == Some(&st.name)) {
                                    states.push(serde_json::to_value(st).unwrap_or_default());
                                }
                            }
                        }
                        if let Some(transitions) = sm_def.get_mut("transitions").and_then(|v| v.as_array_mut()) {
                            for tr in &sme.transitions {
                                if !transitions.iter().any(|ex| ex.get("name").and_then(|n| n.as_str()) == Some(&tr.name)) {
                                    transitions.push(serde_json::to_value(tr).unwrap_or_default());
                                }
                            }
                        }
                        sqlx::query("UPDATE \"_bos_meta_objects\" SET \"definition\" = $1, \"updated_at\" = NOW() WHERE \"object_id\" = $2")
                            .bind(&sm_def)
                            .bind(sm_id)
                            .execute(pool)
                            .await?;
                    }
                }
            }
            for en in &model_ir.enums {
                extra_objects.push((
                    "enum",
                    en.name.clone(),
                    en.name.clone(),
                    "Enum".to_string(),
                    serde_json::to_value(en).unwrap_or_default(),
                ));
            }
            for ene in &model_ir.enum_extensions {
                extra_objects.push((
                    "enumextension",
                    ene.name.clone(),
                    format!("Enum Extension {} extends {}", ene.name, ene.target_enum),
                    "EnumExtension".to_string(),
                    serde_json::to_value(ene).unwrap_or_default(),
                ));
                if let Ok(Some(row)) = sqlx::query(
                    "SELECT object_id, definition FROM \"_bos_meta_objects\" WHERE object_type = 'enum' AND LOWER(object_name) = LOWER($1) LIMIT 1"
                )
                .bind(&ene.target_enum)
                .fetch_optional(pool)
                .await
                {
                    if let (Ok(en_id), Ok(mut en_def)) = (row.try_get::<Uuid, _>("object_id"), row.try_get::<serde_json::Value, _>("definition")) {
                        if let Some(members) = en_def.get_mut("members").and_then(|v| v.as_array_mut()) {
                            for m in &ene.members {
                                if !members.iter().any(|ex| ex.get("name").and_then(|n| n.as_str()) == Some(&m.name)) {
                                    members.push(serde_json::to_value(m).unwrap_or_default());
                                }
                            }
                        }
                        sqlx::query("UPDATE \"_bos_meta_objects\" SET \"definition\" = $1, \"updated_at\" = NOW() WHERE \"object_id\" = $2")
                            .bind(&en_def)
                            .bind(en_id)
                            .execute(pool)
                            .await?;
                    }
                }
            }
            for iface in &model_ir.interfaces {
                extra_objects.push((
                    "interface",
                    iface.name.clone(),
                    iface.name.clone(),
                    "Interface".to_string(),
                    serde_json::to_value(iface).unwrap_or_default(),
                ));
            }
            for ps in &model_ir.permission_sets {
                extra_objects.push((
                    "permissionset",
                    ps.name.clone(),
                    ps.caption.clone().unwrap_or_else(|| ps.name.clone()),
                    "Security".to_string(),
                    serde_json::to_value(ps).unwrap_or_default(),
                ));
            }
            for vw in &model_ir.views {
                extra_objects.push((
                    "view",
                    vw.name.clone(),
                    vw.name.clone(),
                    if vw.is_materialized {
                        "Materialized".to_string()
                    } else {
                        "Standard".to_string()
                    },
                    serde_json::to_value(vw).unwrap_or_default(),
                ));
            }
            for qr in &model_ir.queries {
                extra_objects.push((
                    "query",
                    qr.name.clone(),
                    qr.caption.clone().unwrap_or_else(|| qr.name.clone()),
                    "Analytical".to_string(),
                    serde_json::to_value(qr).unwrap_or_default(),
                ));
            }
            for pg in &model_ir.pages {
                extra_objects.push((
                    "page",
                    pg.name.clone(),
                    pg.caption.clone().unwrap_or_else(|| pg.name.clone()),
                    pg.page_type.clone(),
                    serde_json::to_value(pg).unwrap_or_default(),
                ));
            }
            for pge in &model_ir.page_extensions {
                extra_objects.push((
                    "pageextension",
                    pge.name.clone(),
                    format!("Page Extension {} on {}", pge.name, pge.target_page),
                    "PageExtension".to_string(),
                    serde_json::to_value(pge).unwrap_or_default(),
                ));
            }
            for rp in &model_ir.reports {
                extra_objects.push((
                    "report",
                    rp.name.clone(),
                    rp.caption.clone().unwrap_or_else(|| rp.name.clone()),
                    "Report".to_string(),
                    serde_json::to_value(rp).unwrap_or_default(),
                ));
            }
            for rpe in &model_ir.report_extensions {
                extra_objects.push((
                    "reportextension",
                    rpe.name.clone(),
                    format!("Report Extension {} on {}", rpe.name, rpe.target_report),
                    "ReportExtension".to_string(),
                    serde_json::to_value(rpe).unwrap_or_default(),
                ));
            }
            for cm in &model_ir.custom_metadata {
                extra_objects.push((
                    "custommetadata",
                    cm.name.clone(),
                    cm.caption.clone().unwrap_or_else(|| cm.name.clone()),
                    "Metadata".to_string(),
                    serde_json::to_value(cm).unwrap_or_default(),
                ));
            }
            for mn in &model_ir.menus {
                extra_objects.push((
                    "navmenu",
                    mn.name.clone(),
                    mn.label.clone().unwrap_or_else(|| mn.name.clone()),
                    "NavMenu".to_string(),
                    serde_json::to_value(mn).unwrap_or_default(),
                ));
            }
            for job in &model_ir.jobs {
                extra_objects.push((
                    "job",
                    job.name.clone(),
                    job.description.clone().unwrap_or_else(|| job.name.clone()),
                    "Job".to_string(),
                    serde_json::to_value(job).unwrap_or_default(),
                ));
            }
            for plugin in &model_ir.wasm_plugins {
                extra_objects.push((
                    "wasmplugin",
                    plugin.name.clone(),
                    plugin.description.clone().unwrap_or_else(|| plugin.name.clone()),
                    "WasmPlugin".to_string(),
                    serde_json::to_value(plugin).unwrap_or_default(),
                ));
            }

            for (obj_type, obj_name, caption, sub_type, mut def_ir) in extra_objects {
                if let Some(obj_map) = def_ir.as_object_mut() {
                    obj_map.insert(
                        "source_script".to_string(),
                        serde_json::Value::String(script.to_string()),
                    );
                }
                let checksum = crate::json_sha256_checksum(&def_ir);

                let upsert_query = r#"
                    INSERT INTO "_bos_meta_objects" (
                        "object_type", "object_name", "package_name", "version", "caption",
                        "sub_type", "definition", "checksum", "status", "updated_at"
                    ) VALUES (
                        $1, $2, $3, '1.0.0', $4, $5, $6, $7, 'active', NOW()
                    )
                    ON CONFLICT ("object_type", "object_name", "package_name") DO UPDATE
                    SET "caption" = EXCLUDED."caption",
                        "sub_type" = EXCLUDED."sub_type",
                        "definition" = EXCLUDED."definition",
                        "checksum" = EXCLUDED."checksum",
                        "updated_at" = NOW();
                "#;
                sqlx::query(upsert_query)
                    .bind(obj_type)
                    .bind(&obj_name)
                    .bind(pkg)
                    .bind(&caption)
                    .bind(&sub_type)
                    .bind(&def_ir)
                    .bind(&checksum)
                    .execute(pool)
                    .await?;
            }

            match SchemaSync::sync(
                pool,
                &SchemaSyncRequest {
                    package_name: pkg.to_string(),
                    source: "compile".to_string(),
                    tables: model_ir.tables.clone(),
                    extensions: model_ir.table_extensions.clone(),
                    ddl: compiled_ddl.clone(),
                    applied_by: None,
                },
                &SchemaSyncOptions {
                    allow_destructive: req.allow_destructive,
                    dry_run: false,
                },
            )
            .await
            {
                Ok(report) => schema_report = Some(report),
                Err(err) => {
                    structure_failed = true;
                    structure_warning = Some(format!(
                        "The script was saved, but the database structure was not updated: {err}"
                    ));
                }
            }
        }

        if !req.apply
            && !has_semantic_errors
            && (!model_ir.tables.is_empty() || !model_ir.table_extensions.is_empty())
        {
            match SchemaSync::sync(
                pool,
                &SchemaSyncRequest {
                    package_name: pkg.to_string(),
                    source: "compile-preview".to_string(),
                    tables: model_ir.tables.clone(),
                    extensions: model_ir.table_extensions.clone(),
                    ddl: compiled_ddl.clone(),
                    applied_by: None,
                },
                &SchemaSyncOptions {
                    allow_destructive: false,
                    dry_run: true,
                },
            )
            .await
            {
                Ok(preview) => schema_report = Some(preview),
                Err(err) => {
                    structure_warning = Some(format!("Schema preview was not produced: {err}"));
                }
            }
        }

        let compiled_ir = serde_json::to_value(&model_ir).unwrap_or_default();
        let message = if has_semantic_errors {
            if let Some(first_err) = diagnostics.iter().find(|d| d.severity == "error") {
                format!(
                    "line {}, column {}: {}",
                    first_err.line, first_err.column, first_err.message
                )
            } else {
                "Semantic validation errors detected".to_string()
            }
        } else if let Some(warning) = structure_warning {
            warning
        } else if req.apply {
            "Successfully compiled and applied BOS-Script to database".to_string()
        } else {
            "Successfully compiled BOS-Script (preview)".to_string()
        };

        Ok(CompileScriptResponse {
            success: !has_semantic_errors && !structure_failed,
            compiled_ddl: compiled_ddl.trim().to_string(),
            compiled_ir,
            tables_extended,
            tables_created,
            codeunits_registered,
            applied: req.apply && !has_semantic_errors && !structure_failed,
            message,
            diagnostics,
            schema_sync: schema_report,
        })
    }

    /// Generate live catalog-aware TypeScript ambient declarations (.d.ts) for Monaco IntelliSense
    pub async fn generate_live_ambient_dts(pool: &PgPool) -> String {
        let mut dts = String::from(crate::quickjs_engine::QuickJsEngine::generate_ambient_dts());
        dts.push_str(
            "\n// ============================================================================\n",
        );
        dts.push_str(
            "// Live Catalog Schema Declarations (Auto-Generated from _bos_meta_objects)\n",
        );
        dts.push_str(
            "// ============================================================================\n\n",
        );

        let rows = sqlx::query(
            r#"SELECT object_type, object_name, caption, definition FROM "_bos_meta_objects" WHERE status = 'active' ORDER BY object_type, object_name"#
        )
        .fetch_all(pool)
        .await
        .unwrap_or_default();

        let mut table_names: Vec<String> = Vec::new();
        let mut codeunit_names: Vec<String> = Vec::new();
        let mut seen_tables: std::collections::HashSet<String> = std::collections::HashSet::new();
        let active_enums: std::collections::HashSet<String> = rows
            .iter()
            .filter_map(|r| {
                let ot: String = r.try_get("object_type").unwrap_or_default();
                let on: String = r.try_get("object_name").unwrap_or_default();
                if ot == "enum" && !on.is_empty() {
                    Some(on)
                } else {
                    None
                }
            })
            .collect();

        for row in &rows {
            let obj_type: String = row.try_get("object_type").unwrap_or_default();
            let obj_name: String = row.try_get("object_name").unwrap_or_default();
            let caption: Option<String> = row.try_get("caption").ok();
            let def: serde_json::Value = row.try_get("definition").unwrap_or_default();

            if obj_name.is_empty() || !obj_name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                continue;
            }

            if obj_type == "table" {
                if !seen_tables.insert(obj_name.clone()) {
                    continue;
                }
                table_names.push(obj_name.clone());
                let pk_cols: std::collections::HashSet<String> = def
                    .get("primary_key")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_ascii_lowercase()))
                            .collect()
                    })
                    .unwrap_or_default();
                if let Some(cap) = caption {
                    dts.push_str(&format!("/** Table `{}`: {} */\n", obj_name, cap));
                }
                dts.push_str(&format!("declare interface {}Record {{\n", obj_name));
                if let Some(cols) = def.get("columns").and_then(|c| c.as_array()) {
                    for col in cols {
                        let col_name = col.get("name").and_then(|v| v.as_str()).unwrap_or_default();
                        if col_name.is_empty()
                            || !col_name.chars().all(|c| c.is_alphanumeric() || c == '_')
                        {
                            continue;
                        }
                        let sql_name = col
                            .get("sql_name")
                            .and_then(|v| v.as_str())
                            .unwrap_or(col_name);
                        let sql_type = col
                            .get("sql_type")
                            .and_then(|v| v.as_str())
                            .unwrap_or("TEXT");
                        let bos_data_type = col
                            .get("data_type")
                            .and_then(|v| v.as_str())
                            .unwrap_or(sql_type);
                        let is_nullable = col
                            .get("is_nullable")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(true);
                        let is_pk = pk_cols.contains(&col_name.to_ascii_lowercase())
                            || pk_cols.contains(&sql_name.to_ascii_lowercase());
                        let col_cap = col
                            .get("caption")
                            .and_then(|v| v.as_str())
                            .unwrap_or(col_name);

                        let enum_ref = bos_data_type
                            .strip_prefix("Enum(")
                            .and_then(|s| s.strip_suffix(')'))
                            .map(str::trim)
                            .filter(|s| !s.is_empty() && active_enums.contains(*s))
                            .or_else(|| {
                                active_enums
                                    .contains(bos_data_type)
                                    .then_some(bos_data_type)
                            });

                        let ts_type = match enum_ref {
                            Some(enum_name) => format!("{}Enum | string", enum_name),
                            None => Self::sql_type_to_ts(sql_type).to_string(),
                        };
                        let opt = if is_nullable { "?" } else { "" };
                        let pk_tag = if is_pk { " @primaryKey" } else { "" };
                        dts.push_str(&format!(
                            "    /** {} ({}) @bosType {}{} */\n",
                            col_cap, sql_type, bos_data_type, pk_tag
                        ));
                        dts.push_str(&format!("    {}{}: {};\n", col_name, opt, ts_type));
                    }
                }
                if let Some(ffs) = def.get("flow_fields").and_then(|f| f.as_array()) {
                    for ff in ffs {
                        let ff_name = ff.get("name").and_then(|v| v.as_str()).unwrap_or_default();
                        if !ff_name.is_empty()
                            && ff_name.chars().all(|c| c.is_alphanumeric() || c == '_')
                        {
                            dts.push_str(&format!("    /** FlowField `{}` */\n", ff_name));
                            dts.push_str(&format!("    readonly {}?: number;\n", ff_name));
                        }
                    }
                }
                dts.push_str("    testField(field: string, expectedValue?: any, customMessage?: string): boolean;\n");
                dts.push_str("    testNotEmpty(field: string, customMessage?: string): boolean;\n");
                dts.push_str("    testPositive(field: string, customMessage?: string): boolean;\n");
                dts.push_str("    testRange(field: string, min: number, max: number, customMessage?: string): boolean;\n");
                dts.push_str("    testEmail(field: string, customMessage?: string): boolean;\n");
                dts.push_str("    transferFields(source: Record<string, any>, options?: { except?: string[]; only?: string[]; includePks?: boolean }): this;\n");
                dts.push_str("    setFlowFilter(filters: Record<string, any>): this;\n");
                dts.push_str("    resetFlowFilters(): this;\n");
                dts.push_str("    calcFields(...fields: string[]): this;\n");
                dts.push_str("    validate(field: string, newValue?: any): this;\n");
                dts.push_str("    orError(customMessage?: string): this;\n");
                dts.push_str("    delete(): boolean;\n");
                dts.push_str("    save(): this;\n");
                dts.push_str("    insert(): this;\n");
                dts.push_str("    modify(): this;\n");
                dts.push_str("    [field: string]: any;\n");
                dts.push_str("}\n\n");

                dts.push_str(&format!(
                    "declare type {} = {}Record;\n",
                    obj_name, obj_name
                ));
                dts.push_str(&format!(
                    "declare const {}: TableModel<{}Record>;\n\n",
                    obj_name, obj_name
                ));
            } else if obj_type == "enum" {
                if let Some(members) = def.get("members").and_then(|m| m.as_array()) {
                    let literals: Vec<String> = members
                        .iter()
                        .filter_map(|m| {
                            m.get("name")
                                .and_then(|v| v.as_str())
                                .or_else(|| m.as_str())
                        })
                        .map(|s| format!("\"{}\"", s))
                        .collect();
                    if !literals.is_empty() {
                        dts.push_str(&format!(
                            "declare type {}Enum = {};\n\n",
                            obj_name,
                            literals.join(" | ")
                        ));
                    }
                }
            } else if obj_type == "codeunit" {
                let mut cu_methods = Vec::new();
                if let Some(methods) = def.get("methods").and_then(|m| m.as_array()) {
                    for m in methods {
                        let m_name = m.get("name").and_then(|v| v.as_str()).unwrap_or_default();
                        if m_name.is_empty()
                            || !m_name.chars().all(|c| c.is_alphanumeric() || c == '_')
                        {
                            continue;
                        }
                        let is_public = m.get("is_public").and_then(|v| v.as_bool()).unwrap_or(true);
                        if !is_public {
                            continue;
                        }
                        let mut param_strs = Vec::new();
                        if let Some(params) = m.get("params").and_then(|p| p.as_array()) {
                            for p in params {
                                if let Some(arr) = p.as_array() {
                                    if let Some(p_name) = arr.get(0).and_then(|v| v.as_str()) {
                                        let p_type = arr
                                            .get(1)
                                            .and_then(|v| v.as_str())
                                            .unwrap_or("any");
                                        let ts_t = Self::sql_type_to_ts(p_type);
                                        param_strs.push(format!("{}: {}", p_name, ts_t));
                                    }
                                } else if let Some(p_name) = p.get("name").and_then(|v| v.as_str()) {
                                    let p_type = p
                                        .get("type")
                                        .or_else(|| p.get("sql_type"))
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("any");
                                    let ts_t = Self::sql_type_to_ts(p_type);
                                    param_strs.push(format!("{}: {}", p_name, ts_t));
                                }
                            }
                        }
                        let ret_type = m
                            .get("return_type")
                            .and_then(|v| v.as_str())
                            .unwrap_or("any");
                        let ts_ret = if ret_type == "void" || ret_type.is_empty() {
                            "void"
                        } else {
                            Self::sql_type_to_ts(ret_type)
                        };
                        cu_methods.push(format!(
                            "    {}({}): {};\n",
                            m_name,
                            param_strs.join(", "),
                            ts_ret
                        ));
                    }
                }
                dts.push_str(&format!("declare interface {}Codeunit {{\n", obj_name));
                for sig in &cu_methods {
                    dts.push_str(sig);
                }
                dts.push_str("    [method: string]: (...args: any[]) => any;\n");
                dts.push_str("}\n\n");
                dts.push_str(&format!(
                    "declare const {}: {}Codeunit;\n\n",
                    obj_name, obj_name
                ));
                codeunit_names.push(obj_name.clone());
            }
        }

        dts.push_str("declare interface BosModelsRegistry {\n");
        for tbl in &table_names {
            dts.push_str(&format!("    {}: TableModel<{}Record>;\n", tbl, tbl));
        }
        dts.push_str("    [tableName: string]: TableModel<any>;\n");
        dts.push_str("}\n\n");
        dts.push_str("declare const models: BosModelsRegistry;\n\n");

        if !codeunit_names.is_empty() {
            dts.push_str("declare interface BosCodeunitsRegistry {\n");
            for cu in &codeunit_names {
                dts.push_str(&format!("    {}: {}Codeunit;\n", cu, cu));
            }
            dts.push_str("    [name: string]: any;\n");
            dts.push_str("}\n\n");
            dts.push_str("declare const codeunits: BosCodeunitsRegistry;\n");
        }
        dts
    }

    fn sql_type_to_ts(sql_type: &str) -> &'static str {
        let up = sql_type.to_ascii_uppercase();
        if up.contains("UUID") {
            "UUID"
        } else if up.contains("INT")
            || up.contains("NUMERIC")
            || up.contains("DECIMAL")
            || up.contains("FLOAT")
            || up.contains("DOUBLE")
        {
            "number"
        } else if up.contains("BOOL") {
            "boolean"
        } else if up.contains("JSON") {
            "Record<string, any>"
        } else {
            "string"
        }
    }

    /// Delete one catalog object. `bos.core` is refused. A table or view drop is a destructive
    /// schema step and is not executed until `allow_destructive` is set.
    pub async fn delete_meta_object(
        pool: &PgPool,
        name: &str,
        allow_destructive: bool,
        dry_run: bool,
        package: Option<&str>,
    ) -> Result<DeleteObjectResponse, RuntimeError> {
        let mut tx = pool.begin().await?;
        let result = delete_one(
            &mut tx,
            name,
            package,
            allow_destructive,
            dry_run,
            None,
            &[],
        )
        .await?;
        if result.deleted {
            tx.commit().await?;
        } else {
            tx.rollback().await?;
        }
        Ok(result)
    }

    /// Delete every object in a package, extensions and pages before tables.
    /// Stops without deleting anything when an object outside the package still depends on one of them.
    pub async fn uninstall_package(
        pool: &PgPool,
        package_id: &str,
        allow_destructive: bool,
        dry_run: bool,
    ) -> Result<UninstallPackageResponse, RuntimeError> {
        let package_id = package_id.trim();
        if package_id.eq_ignore_ascii_case("bos.core") {
            return Err(RuntimeError::SecurityError(
                "bos.core cannot be uninstalled".to_string(),
            ));
        }
        let mut names = vec![package_id.to_string()];
        if let Some(row) = sqlx::query(
            r#"SELECT package_id, name FROM "_bos_meta_packages" WHERE package_id = $1 OR name = $1 LIMIT 1"#,
        )
        .bind(package_id)
        .fetch_optional(pool)
        .await?
        {
            let id: String = row.try_get("package_id")?;
            let name: String = row.try_get("name")?;
            if id.eq_ignore_ascii_case("bos.core") || name.eq_ignore_ascii_case("bos.core") {
                return Err(RuntimeError::SecurityError(
                    "bos.core cannot be uninstalled".to_string(),
                ));
            }
            if !names.iter().any(|n| n.eq_ignore_ascii_case(&id)) {
                names.push(id);
            }
            if !names.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
                names.push(name);
            }
        }

        sqlx::query(
            r#"ALTER TABLE IF EXISTS "_bos_meta_packages" ADD COLUMN IF NOT EXISTS "dependencies" JSONB NOT NULL DEFAULT '[]'::jsonb"#,
        )
        .execute(pool)
        .await?;
        let blocking: Vec<String> = sqlx::query_scalar(
            r#"SELECT package_id FROM "_bos_meta_packages"
               WHERE status = 'active'
                 AND NOT (lower(package_id) = ANY(SELECT lower(unnest($1::text[]))))
                 AND EXISTS (
                     SELECT 1
                     FROM jsonb_array_elements_text(COALESCE("dependencies", '[]'::jsonb)) AS dep
                     WHERE lower(dep) = ANY(SELECT lower(unnest($1::text[])))
                 )
               ORDER BY package_id"#,
        )
        .bind(&names)
        .fetch_all(pool)
        .await?;
        if !blocking.is_empty() {
            return Ok(UninstallPackageResponse {
                deleted: false,
                dry_run,
                package_id: package_id.to_string(),
                deleted_objects: Vec::new(),
                dependents: blocking
                    .into_iter()
                    .map(|id| format!("package {id}"))
                    .collect(),
                schema_sync: None,
            });
        }

        let rows = sqlx::query(
            r#"SELECT object_id, object_type, object_name, package_name, COALESCE(definition, '{}'::jsonb) AS definition
               FROM "_bos_meta_objects"
               WHERE lower(package_name) = ANY(SELECT lower(unnest($1::text[])))
               ORDER BY object_name"#,
        )
        .bind(&names)
        .fetch_all(pool)
        .await?;
        if rows.is_empty() {
            return Err(RuntimeError::NotFound("package".to_string(), package_id.to_string()));
        }

        let mut objects: Vec<(String, String, String, serde_json::Value)> = rows
            .iter()
            .map(|row| {
                Ok((
                    row.try_get::<String, _>("object_type")?,
                    row.try_get::<String, _>("object_name")?,
                    row.try_get::<String, _>("package_name")?,
                    row.try_get::<serde_json::Value, _>("definition")?,
                ))
            })
            .collect::<Result<Vec<_>, sqlx::Error>>()?;
        let dropping: Vec<String> = objects
            .iter()
            .filter(|(ty, _, _, _)| ty.eq_ignore_ascii_case("table"))
            .map(|(_, name, _, def)| physical_name(def, name, "sql_table_name"))
            .collect();
        objects.sort_by(|a, b| delete_rank(&a.0).cmp(&delete_rank(&b.0)).then(a.1.cmp(&b.1)));

        let mut tx = pool.begin().await?;
        let mut deleted_objects = Vec::new();
        let mut dependents = Vec::new();
        let mut steps = Vec::new();
        let mut blocked = Vec::new();
        for (_, name, package_name, _) in &objects {
            let one = delete_one(
                &mut tx,
                name,
                Some(package_name),
                allow_destructive,
                dry_run,
                Some(&names),
                &dropping,
            )
            .await?;
            if !one.dependents.is_empty() {
                dependents.extend(one.dependents);
                break;
            }
            if let Some(report) = one.schema_sync {
                steps.extend(report.steps);
                blocked.extend(report.blocked);
            }
            if !blocked.is_empty() && !dry_run {
                break;
            }
            if one.deleted || dry_run {
                deleted_objects.push(format!("{} {}", one.object_type, one.object_name));
            }
        }
        let deleted = dependents.is_empty() && blocked.is_empty() && !dry_run;
        if deleted {
            sqlx::query(r#"DELETE FROM "_bos_meta_packages" WHERE package_id = ANY($1) OR name = ANY($1)"#)
                .bind(&names)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
        } else {
            tx.rollback().await?;
            if !dry_run {
                deleted_objects.clear();
            }
        }
        Ok(UninstallPackageResponse {
            deleted,
            dry_run,
            package_id: package_id.to_string(),
            deleted_objects,
            dependents,
            schema_sync: Some(SchemaSyncReport {
                package_name: package_id.to_string(),
                applied: deleted,
                dry_run,
                steps,
                blocked,
                ..Default::default()
            }),
        })
    }
}

fn delete_rank(object_type: &str) -> u8 {
    match object_type.to_ascii_lowercase().as_str() {
        "pageextension" | "tableextension" | "tablelogicextension" | "enumextension"
        | "reportextension" | "statemachineextension" => 0,
        "table" => 3,
        "tablelogic" | "enum" | "statemachine" => 2,
        _ => 1,
    }
}

fn physical_name(definition: &serde_json::Value, object_name: &str, key: &str) -> String {
    let raw = definition
        .get(key)
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(object_name);
    crate::to_snake_case(raw)
}

fn snake_name(name: &str) -> String {
    crate::to_snake_case(name)
}

struct ObjectRow {
    object_id: Uuid,
    object_type: String,
    object_name: String,
    package_name: String,
    definition: serde_json::Value,
}

fn row_to_object(row: &sqlx::postgres::PgRow) -> Result<ObjectRow, sqlx::Error> {
    Ok(ObjectRow {
        object_id: row.try_get("object_id")?,
        object_type: row.try_get("object_type")?,
        object_name: row.try_get("object_name")?,
        package_name: row.try_get("package_name")?,
        definition: row.try_get("definition")?,
    })
}

async fn load_object(
    conn: &mut sqlx::PgConnection,
    name: &str,
    package: Option<&str>,
) -> Result<ObjectRow, RuntimeError> {
    if package.is_some_and(|p| p.eq_ignore_ascii_case("bos.core")) {
        return Err(RuntimeError::SecurityError(
            "bos.core cannot be deleted".to_string(),
        ));
    }
    let rows = sqlx::query(
        r#"SELECT object_id, object_type, object_name, package_name, COALESCE(definition, '{}'::jsonb) AS definition
           FROM "_bos_meta_objects"
           WHERE lower(object_name) = lower($1)
             AND ($2::text IS NULL OR lower(package_name) = lower($2))
             AND lower(package_name) <> 'bos.core'
           ORDER BY updated_at DESC"#,
    )
    .bind(name)
    .bind(package)
    .fetch_all(&mut *conn)
    .await?;
    if rows.len() > 1 && package.is_none() {
        let packages: Vec<String> = rows
            .iter()
            .filter_map(|row| row.try_get::<String, _>("package_name").ok())
            .collect();
        return Err(RuntimeError::Execution(format!(
            "object '{name}' is in more than one package: {}",
            packages.join(", ")
        )));
    }
    if let Some(row) = rows.first() {
        return Ok(row_to_object(row)?);
    }
    let core: bool = sqlx::query_scalar(
        r#"SELECT EXISTS(
               SELECT 1 FROM "_bos_meta_objects"
               WHERE lower(object_name) = lower($1) AND lower(package_name) = 'bos.core'
           )"#,
    )
    .bind(name)
    .fetch_one(&mut *conn)
    .await?;
    if core && package.is_none() {
        return Err(RuntimeError::SecurityError(
            "bos.core cannot be deleted".to_string(),
        ));
    }
    Err(RuntimeError::NotFound("meta_object".to_string(), name.to_string()))
}

async fn delete_one(
    conn: &mut sqlx::PgConnection,
    name: &str,
    package: Option<&str>,
    allow_destructive: bool,
    dry_run: bool,
    internal_packages: Option<&[String]>,
    also_dropping: &[String],
) -> Result<DeleteObjectResponse, RuntimeError> {
    if package.is_none() {
        let packages: Vec<String> = sqlx::query_scalar(
            r#"SELECT package_name FROM "_bos_meta_objects"
               WHERE lower(object_name) = lower($1) AND lower(package_name) <> 'bos.core'
               ORDER BY package_name"#,
        )
        .bind(name)
        .fetch_all(&mut *conn)
        .await?;
        if packages.len() > 1 {
            return Ok(DeleteObjectResponse {
                deleted: false,
                dry_run,
                object_name: name.to_string(),
                object_type: String::new(),
                package_name: String::new(),
                dependents: Vec::new(),
                matches: packages,
                schema_sync: None,
            });
        }
    }
    let object = load_object(conn, name, package).await?;
    let mut dependents = catalog_dependents(conn, &object, internal_packages).await?;
    let physical = match object.object_type.to_ascii_lowercase().as_str() {
        "table" => snake_name(&physical_name(&object.definition, &object.object_name, "sql_table_name")),
        "view" => snake_name(&physical_name(&object.definition, &object.object_name, "sql_view_name")),
        _ => String::new(),
    };
    let mut constraint_steps = Vec::new();
    if object.object_type.eq_ignore_ascii_case("table") && !physical.is_empty() {
        let fks = sqlx::query(
            r#"SELECT tc.constraint_name::text AS constraint_name, tc.table_name::text AS table_name
               FROM information_schema.table_constraints tc
               JOIN information_schema.constraint_column_usage ccu
                 ON ccu.constraint_name = tc.constraint_name
                AND ccu.constraint_schema = tc.table_schema
               WHERE tc.constraint_type = 'FOREIGN KEY'
                 AND lower(ccu.table_name) = lower($1)
                 AND tc.table_schema = current_schema()
                 AND lower(tc.table_name) <> lower($1)"#,
        )
        .bind(&physical)
        .fetch_all(&mut *conn)
        .await?;
        for fk in fks {
            let constraint: String = fk.try_get("constraint_name")?;
            let table: String = fk.try_get("table_name")?;
            let internal = also_dropping.iter().any(|n| n.eq_ignore_ascii_case(&table));
            if internal {
                constraint_steps.push(bosc_codegen_db::migration::MigrationStep {
                    table: format!("public.{table}"),
                    action: "drop_constraint".to_string(),
                    description: format!("Drop foreign key {constraint} on {table} before dropping {physical}"),
                    sql: format!(
                        "ALTER TABLE {} DROP CONSTRAINT {};",
                        quote_ident(&table),
                        quote_ident(&constraint)
                    ),
                    risk: bosc_codegen_db::migration::StepRisk::Destructive,
                });
            } else {
                dependents.push(format!("foreign key {constraint} on {table}"));
            }
        }
    }

    let mut schema_sync = None;
    if dependents.is_empty() {
        let kind = match object.object_type.to_ascii_lowercase().as_str() {
            "table" => Some(("table", physical.clone(), Vec::new())),
            "view" => {
                let materialized = object.definition.get("is_materialized").and_then(|v| v.as_bool()).unwrap_or(false);
                Some((
                    if materialized { "materialized_view" } else { "view" },
                    physical.clone(),
                    Vec::new(),
                ))
            }
            "tableextension" => {
                let columns = extension_sql_columns(&object.definition);
                let target = object
                    .definition
                    .get("target_table")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let target_physical = target_table_physical(conn, &target).await?;
                Some(("columns", target_physical, columns))
            }
            _ => None,
        };
        if let Some((kind, relation, columns)) = kind {
            let present = kind == "columns" || relation_exists(conn, &relation).await?;
            if present && !relation.is_empty() && (kind != "columns" || !columns.is_empty()) {
                if allow_destructive && !dry_run {
                    for step in &constraint_steps {
                        let sql = step.sql.trim().trim_end_matches(';');
                        sqlx::query(sql).execute(&mut *conn).await?;
                    }
                }
                let mut report = SchemaSync::drop_objects(
                    conn,
                    &object.package_name,
                    &relation,
                    kind,
                    &columns,
                    &SchemaSyncOptions { allow_destructive, dry_run },
                )
                .await?;
                if !(allow_destructive && !dry_run) {
                    let mut blocked = constraint_steps;
                    blocked.append(&mut report.blocked);
                    report.blocked = blocked;
                }
                schema_sync = Some(report);
            }
        }
        for history in history_tables(&object, &physical) {
            if !relation_exists(conn, &history).await? {
                continue;
            }
            let extra = SchemaSync::drop_objects(
                conn,
                &object.package_name,
                &history,
                "table",
                &[],
                &SchemaSyncOptions { allow_destructive, dry_run },
            )
            .await?;
            merge_sync(&mut schema_sync, extra);
        }
    }

    let blocked = schema_sync.as_ref().is_some_and(|r| !r.blocked.is_empty());
    let deleted = dependents.is_empty() && !blocked && !dry_run;
    if deleted {
        unmerge_extension(conn, &object).await?;
        sqlx::query(r#"DELETE FROM "_bos_meta_objects" WHERE object_id = $1"#)
            .bind(object.object_id)
            .execute(&mut *conn)
            .await?;
    }

    Ok(DeleteObjectResponse {
        deleted,
        dry_run,
        object_name: object.object_name,
        object_type: object.object_type,
        package_name: object.package_name,
        dependents,
        matches: Vec::new(),
        schema_sync,
    })
}

fn quote_ident(ident: &str) -> String {
    format!("\"{}\"", ident.replace('"', "\"\""))
}

fn history_tables(object: &ObjectRow, physical: &str) -> Vec<String> {
    let mut names = Vec::new();
    if object.object_type.eq_ignore_ascii_case("table") && !physical.is_empty() {
        names.push(format!("{physical}_state_history"));
    }
    if object.object_type.eq_ignore_ascii_case("statemachine") {
        if let Some(target) = object
            .definition
            .get("target_table")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            names.push(format!("{}_state_history", snake_name(target)));
        }
    }
    names
}

async fn relation_exists(conn: &mut sqlx::PgConnection, name: &str) -> Result<bool, RuntimeError> {
    if name.is_empty() || name.chars().any(|c| !(c.is_ascii_alphanumeric() || c == '_')) {
        return Ok(false);
    }
    let exists: bool = sqlx::query_scalar(
        "SELECT to_regclass(format('%I.%I', current_schema(), $1::text)) IS NOT NULL",
    )
    .bind(name)
    .fetch_one(&mut *conn)
    .await?;
    Ok(exists)
}

fn merge_sync(base: &mut Option<SchemaSyncReport>, extra: SchemaSyncReport) {
    match base {
        Some(report) => {
            report.applied = report.applied && extra.applied;
            report.steps.extend(extra.steps);
            report.blocked.extend(extra.blocked);
        }
        None => *base = Some(extra),
    }
}

fn extension_column_values(definition: &serde_json::Value) -> Vec<serde_json::Value> {
    definition
        .get("added_columns")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default()
}

fn extension_sql_columns(definition: &serde_json::Value) -> Vec<String> {
    extension_column_values(definition)
        .iter()
        .filter_map(|c| {
            c.get("sql_name")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .or_else(|| c.get("name").and_then(|v| v.as_str()).map(|s| crate::to_snake_case(s)))
        })
        .collect()
}

fn extension_column_aliases(definition: &serde_json::Value) -> Vec<String> {
    extension_column_values(definition)
        .iter()
        .flat_map(|c| {
            ["name", "sql_name"]
                .into_iter()
                .filter_map(|key| c.get(key).and_then(|v| v.as_str()).map(|s| s.to_string()))
        })
        .collect()
}

async fn target_table_physical(
    conn: &mut sqlx::PgConnection,
    target: &str,
) -> Result<String, RuntimeError> {
    if target.is_empty() {
        return Ok(String::new());
    }
    let sql_name: Option<String> = sqlx::query_scalar(
        r#"SELECT definition->>'sql_table_name' FROM "_bos_meta_objects"
           WHERE object_type = 'table' AND lower(object_name) = lower($1)
           LIMIT 1"#,
    )
    .bind(target)
    .fetch_optional(&mut *conn)
    .await?;
    Ok(snake_name(&sql_name.filter(|s| !s.is_empty()).unwrap_or_else(|| target.to_string())))
}

async fn catalog_dependents(
    conn: &mut sqlx::PgConnection,
    object: &ObjectRow,
    internal_packages: Option<&[String]>,
) -> Result<Vec<String>, RuntimeError> {
    let relational = matches!(
        object.object_type.to_ascii_lowercase().as_str(),
        "table" | "page" | "enum" | "report" | "statemachine"
    );
    if !relational {
        return Ok(Vec::new());
    }
    let physical = snake_name(&physical_name(
        &object.definition,
        &object.object_name,
        "sql_table_name",
    ));
    let rows = sqlx::query(
        r#"SELECT object_type, object_name, package_name
           FROM "_bos_meta_objects"
           WHERE object_id <> $1
             AND (
               lower(definition->>'source_table') IN (lower($2), lower($3))
               OR lower(definition->>'target_table') IN (lower($2), lower($3))
               OR lower(definition->>'target_page') = lower($2)
               OR lower(definition->>'target_enum') = lower($2)
               OR lower(definition->>'target_report') = lower($2)
               OR lower(definition->>'target_state_machine') = lower($2)
             )"#,
    )
    .bind(object.object_id)
    .bind(&object.object_name)
    .bind(&physical)
    .fetch_all(&mut *conn)
    .await?;
    let mut dependents = Vec::new();
    for row in rows {
        let package: String = row.try_get("package_name")?;
        if internal_packages.is_some_and(|packages| packages.iter().any(|p| p.eq_ignore_ascii_case(&package))) {
            continue;
        }
        let ty: String = row.try_get("object_type")?;
        let name: String = row.try_get("object_name")?;
        dependents.push(format!("{ty} {name}"));
    }
    Ok(dependents)
}

async fn unmerge_extension(
    conn: &mut sqlx::PgConnection,
    object: &ObjectRow,
) -> Result<(), RuntimeError> {
    match object.object_type.to_ascii_lowercase().as_str() {
        "tableextension" => {
            let target = object.definition.get("target_table").and_then(|v| v.as_str()).unwrap_or("");
            let columns = extension_column_aliases(&object.definition);
            strip_named_items(conn, "table", target, &["columns"], &columns, Some(&object.object_name)).await?;
        }
        "enumextension" => {
            let target = object.definition.get("target_enum").and_then(|v| v.as_str()).unwrap_or("");
            let names = json_names(&object.definition, "members");
            strip_named_items(conn, "enum", target, &["members"], &names, None).await?;
        }
        "statemachineextension" => {
            let target = object.definition.get("target_state_machine").and_then(|v| v.as_str()).unwrap_or("");
            let states = json_names(&object.definition, "states");
            let transitions = json_names(&object.definition, "transitions");
            strip_named_items(conn, "statemachine", target, &["states"], &states, None).await?;
            strip_named_items(conn, "statemachine", target, &["transitions"], &transitions, None).await?;
        }
        _ => {}
    }
    Ok(())
}

fn json_names(definition: &serde_json::Value, key: &str) -> Vec<String> {
    definition
        .get(key)
        .and_then(|v| v.as_array())
        .map(|items| {
            items.iter().filter_map(|item| item.get("name").and_then(|n| n.as_str()).map(|s| s.to_string())).collect()
        })
        .unwrap_or_default()
}

async fn strip_named_items(
    conn: &mut sqlx::PgConnection,
    object_type: &str,
    target_name: &str,
    keys: &[&str],
    names: &[String],
    extension_name: Option<&str>,
) -> Result<(), RuntimeError> {
    if target_name.is_empty() || (names.is_empty() && extension_name.is_none()) {
        return Ok(());
    }
    let row = sqlx::query(
        r#"SELECT object_id, definition FROM "_bos_meta_objects"
           WHERE object_type = $1 AND lower(object_name) = lower($2)
           LIMIT 1"#,
    )
    .bind(object_type)
    .bind(target_name)
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row else { return Ok(()) };
    let id: Uuid = row.try_get("object_id")?;
    let mut definition: serde_json::Value = row.try_get("definition")?;
    for key in keys {
        if let Some(items) = definition.get_mut(*key).and_then(|v| v.as_array_mut()) {
            items.retain(|item| {
                let item_name = item.get("name").and_then(|n| n.as_str()).unwrap_or("");
                let from_extension = extension_name.is_some_and(|ext| {
                    item.get("extension").and_then(|v| v.as_str()).is_some_and(|v| v.eq_ignore_ascii_case(ext))
                });
                let named = names.iter().any(|n| n.eq_ignore_ascii_case(item_name));
                !from_extension && !named
            });
        }
    }
    sqlx::query(r#"UPDATE "_bos_meta_objects" SET definition = $1, updated_at = NOW() WHERE object_id = $2"#)
        .bind(&definition)
        .bind(id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}
