use crate::*;
use sqlx::Row;
use uuid::Uuid;

impl BosEngine {
    pub async fn register_table_extension(
        &self,
        req: meta_manager::RegisterTableExtensionRequest,
    ) -> Result<meta_manager::MetaObjectSummary, RuntimeError> {
        let target = req.target_table.clone();

        let pool = self.pool().await;

        let res = meta_manager::MetaManager::register_table_extension(&pool, req).await?;

        self.invalidate_meta_cache(&target).await;

        self.republish_pages().await;

        Ok(res)
    }

    /// Compile and apply BOS-Script to an already created table

    pub async fn apply_table_script(
        &self,
        table_name: &str,
        req: meta_manager::ApplyTableScriptRequest,
    ) -> Result<meta_manager::ApplyTableScriptResponse, RuntimeError> {
        let pool = self.pool().await;

        let res = meta_manager::MetaManager::apply_table_script(&pool, table_name, req).await?;

        if res.applied {
            self.invalidate_meta_cache(table_name).await;
            self.republish_pages().await;
        }

        Ok(res)
    }

    /// Compile any arbitrary BOS-Script (preview or apply)

    pub async fn compile_script(
        &self,
        req: meta_manager::CompileScriptRequest,
    ) -> Result<meta_manager::CompileScriptResponse, RuntimeError> {
        let apply = req.apply;

        let pool = self.pool().await;

        let result = meta_manager::MetaManager::compile_script(&pool, req).await;

        if apply {
            self.meta_cache.invalidate_all();
            self.bytecode_cache.clear();
            crate::execution_engine::invalidate_execution_caches().await;
            if let Ok(ref response) = result {
                if response.applied {
                    if let Err(err) = self.load_applied_wasm(&response.compiled_ir) {
                        return Err(err);
                    }
                }
                self.republish_pages().await;
            }
        }

        result
    }

    fn load_applied_wasm(&self, ir: &serde_json::Value) -> Result<(), RuntimeError> {
        let Some(plugins) = ir.get("wasm_plugins").and_then(|v| v.as_array()) else {
            return Ok(());
        };
        for plugin in plugins {
            let name = plugin.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let path = plugin.get("path").and_then(|v| v.as_str()).unwrap_or("");
            if name.is_empty() || path.is_empty() {
                continue;
            }
            let limit = plugin.get("memory_limit_mb").and_then(|v| v.as_u64()).map(|n| n as u32);
            let bytes = std::fs::read(path).map_err(|_| {
                RuntimeError::Execution(format!("Wasm plugin '{name}' file was not found at {path}"))
            })?;
            self.wasm_engine.load_module_with_limit(name, &bytes, limit)?;
        }
        Ok(())
    }

    pub async fn delete_meta_object(
        &self,
        name: &str,
        allow_destructive: bool,
        dry_run: bool,
        package: Option<&str>,
    ) -> Result<meta_manager::DeleteObjectResponse, RuntimeError> {
        let pool = self.pool().await;
        let result = meta_manager::MetaManager::delete_meta_object(&pool, name, allow_destructive, dry_run, package).await?;
        if result.deleted {
            self.after_catalog_delete(&[format!("{} {}", result.object_type, result.object_name)]).await;
        }
        Ok(result)
    }

    pub async fn uninstall_package(
        &self,
        package_id: &str,
        allow_destructive: bool,
        dry_run: bool,
    ) -> Result<meta_manager::UninstallPackageResponse, RuntimeError> {
        let pool = self.pool().await;
        let result = meta_manager::MetaManager::uninstall_package(&pool, package_id, allow_destructive, dry_run).await?;
        if result.deleted {
            self.after_catalog_delete(&result.deleted_objects).await;
        }
        Ok(result)
    }

    async fn after_catalog_delete(&self, deleted: &[String]) {
        self.meta_cache.invalidate_all();
        self.bytecode_cache.clear();
        self.wasm_engine.clear();
        crate::execution_engine::invalidate_execution_caches().await;
        if let Some(service) = self.page_service() {
            for item in deleted {
                if let Some(name) = item.strip_prefix("page ") {
                    service.remove_page_artifact(name);
                }
            }
        }
        self.republish_pages().await;
    }

    pub async fn execute_wasm(
        &self,
        name: &str,
        export_name: &str,
        params: &[serde_json::Value],
        fuel: Option<u64>,
    ) -> Result<Vec<serde_json::Value>, RuntimeError> {
        self.ensure_wasm_resident(name).await?;
        let wasm_eng = self.wasm_engine.clone();
        let mod_name = name.to_string();
        let fn_name = export_name.to_string();
        let owned_params = params.to_vec();
        let (results, _fuel_used) = tokio::task::spawn_blocking(move || {
            wasm_eng.execute_json(&mod_name, &fn_name, &owned_params, fuel)
        })
        .await
        .map_err(|e| RuntimeError::Internal(format!("WASM worker join error: {e}")))??;
        Ok(results)
    }

    async fn ensure_wasm_resident(&self, name: &str) -> Result<(), RuntimeError> {
        if self.wasm_engine.has_module(name) {
            return Ok(());
        }
        let pool = self.pool().await;
        let row = sqlx::query(
            r#"SELECT definition FROM "_bos_meta_objects"
               WHERE object_type = 'wasmplugin' AND lower(object_name) = lower($1)
               LIMIT 1"#,
        )
        .bind(name)
        .fetch_optional(&pool)
        .await?;
        let Some(row) = row else {
            return Err(RuntimeError::NotFound("WasmPlugin".to_string(), name.to_string()));
        };
        let definition: serde_json::Value = row.try_get("definition")?;
        let path = definition.get("path").and_then(|v| v.as_str()).unwrap_or("");
        let limit = definition.get("memory_limit_mb").and_then(|v| v.as_u64()).map(|n| n as u32);
        let bytes = std::fs::read(path).map_err(|_| {
            RuntimeError::Execution(format!("Wasm plugin '{name}' file was not found at {path}"))
        })?;
        self.wasm_engine.load_module_with_limit(name, &bytes, limit)
    }

    /// Generate live catalog-aware ambient TypeScript declarations (.d.ts)

    pub async fn generate_ambient_dts(&self) -> String {
        let pool = self.pool().await;

        meta_manager::MetaManager::generate_live_ambient_dts(&pool).await
    }

    /// Register a Codeunit in catalog

    pub async fn register_codeunit(&self, cu: bosc_ir::CodeunitIR) -> Result<Uuid, RuntimeError> {
        let pool = self.pool().await;

        execution_engine::ExecutionEngine::register_codeunit(&pool, cu).await
    }

    /// Host services (WASM, sidecars, event registry) exposed to BOS-Script.

    pub fn script_services(&self) -> ScriptServices {
        ScriptServices {
            wasm: Some(self.wasm_engine.clone()),

            sidecars: Some(self.sidecar_host.clone()),

            events: Some(self.event_registry.clone()),

            bytecode_cache: Some(self.bytecode_cache.clone()),

            meta_cache: Some(self.meta_cache.clone()),

            prepared_statements: Some(self.prepared_statements.clone()),

            rules_engine: Some(self.rules_engine.clone()),

            email_config: Some(self.email_config.clone()),
        }
    }

    /// First-ever load provisioning routine (ADR 29).
    /// Atomically provisions the database, storage strategy, single Tenant/Company,
    /// installs base packages (`bos.core`), seeds the chosen company archetype,
    /// creates the initial Superuser account, refreshes PageService, and returns an active session.
    pub async fn first_run_provision(
        &self,
        req: FirstRunProvisionRequest,
    ) -> Result<serde_json::Value, RuntimeError> {
        let strat_raw = req
            .storage_strategy
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("shared_rls");
        let strat = match bosc_ir::StorageStrategyIR::try_from_str(strat_raw) {
            Some(s) => s.as_str(),
            None => {
                return Err(RuntimeError::Execution(format!(
                    "Unsupported storage_strategy '{strat_raw}'. Allowed: shared_rls, partitioned, schema_per_company, table_per_company."
                )));
            }
        };
        if !req.storage_strategy_confirmed {
            return Err(RuntimeError::Execution(
                "storage_strategy_confirmed must be true before first-run provision seals isolation.".to_string(),
            ));
        }
        let country = req
            .country_code
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .to_ascii_uppercase();
        if country == "IN"
            && (!req.india_residency_confirmed || !req.india_backup_checklist_confirmed)
        {
            return Err(RuntimeError::Execution(
                "India workspaces require india_residency_confirmed and india_backup_checklist_confirmed.".to_string(),
            ));
        }
        let is_prod = std::env::var("BOS_ENV")
            .map(|v| v.eq_ignore_ascii_case("production"))
            .unwrap_or(false)
            || std::env::var("NODE_ENV")
                .map(|v| v.eq_ignore_ascii_case("production"))
                .unwrap_or(false);

        let admin_username = req
            .admin_username
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("admin")
            .to_string();
        if admin_username.len() < 3 || admin_username.len() > 50 {
            return Err(RuntimeError::Execution(
                "Administrator username must be between 3 and 50 characters.".to_string(),
            ));
        }
        if !admin_username
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '@'))
        {
            return Err(RuntimeError::Execution(
                "Administrator username contains unsupported characters.".to_string(),
            ));
        }

        let admin_email = req
            .admin_email
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("admin@bos.local")
            .to_ascii_lowercase();
        if !admin_email.contains('@') || !admin_email.contains('.') {
            return Err(RuntimeError::Execution(
                "Please provide a valid administrator email address.".to_string(),
            ));
        }

        let admin_display_name = req
            .admin_display_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("System Super Administrator")
            .to_string();

        let admin_password = req
            .admin_password
            .as_deref()
            .unwrap_or("")
            .to_string();
        if admin_password.len() < 8 {
            return Err(RuntimeError::Execution(
                "Administrator password must be at least 8 characters long.".to_string(),
            ));
        }

        let target_db = req.database.as_deref().unwrap_or("").trim();
        let current_db = self.active_db_name().await;

        if !target_db.is_empty() && !target_db.eq_ignore_ascii_case(&current_db) {
            if is_prod {
                return Err(RuntimeError::SecurityError(
                    "Switching or creating a separate database during setup is disabled in production."
                        .to_string(),
                ));
            }
            let current_url = self.active_url().await;
            let dbs = self.list_databases().await.unwrap_or_default();
            let db_exists = dbs.iter().any(|d| d.name.eq_ignore_ascii_case(target_db));
            if !db_exists {
                let create_req = CreateDatabaseRequest {
                    name: target_db.to_string(),
                    init_extensions: true,
                    provision_system: true,
                    storage_strategy: Some(strat.to_string()),
                    tenant_id: None,
                    tenant_code: None,
                    tenant_name: None,
                    company_id: None,
                    company_code: None,
                    company_name: None,
                    import_base_packages: false,
                    packages: Vec::new(),
                    template: None,
                    base_currency: None,
                    country_code: None,
                    fiscal_year_start_month: None,
                };
                let _ = DatabaseManager::create_database(&current_url, &create_req).await?;
            } else {
                let target_url = DatabaseManager::replace_database_name(&current_url, target_db);
                let opts = Self::configure_pg_connect_options(&target_url)?;
                let target_pool = sqlx::postgres::PgPoolOptions::new()
                    .max_connections(2)
                    .connect_with(opts)
                    .await?;
                let _ = MetaManager::provision_system_kernel(&target_pool, Some(strat)).await?;
                target_pool.close().await;
            }
            self.switch_database(target_db).await?;
        } else {
            let _ = self.provision_system(Some(strat)).await?;
        }

        let pool = self.get_owner_pool().await;
        let existing_tenants: i64 =
            sqlx::query_scalar("SELECT COUNT(*)::bigint FROM \"_bos_tenants\"")
                .fetch_one(&pool)
                .await
                .unwrap_or(0);
        let id_state = crate::auth_guard::identity_state(self).await;
        if existing_tenants > 0 && !id_state.needs_bootstrap() {
            return Err(RuntimeError::ConcurrencyConflict(
                "Workspace is already provisioned and sealed.".to_string(),
            ));
        }

        let t_code = req
            .tenant_code
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("DEFAULT")
            .to_ascii_uppercase();
        let t_name = req
            .tenant_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Default Organization")
            .to_string();

        let existing_tenant_id: Option<Uuid> = sqlx::query_scalar(
            "SELECT tenant_id FROM \"_bos_tenants\" WHERE UPPER(code) = UPPER($1) ORDER BY created_at LIMIT 1",
        )
        .bind(&t_code)
        .fetch_optional(&pool)
        .await
        .unwrap_or(None);

        let tenant_id = match existing_tenant_id {
            Some(tid) => tid,
            None => {
                let tid = Uuid::now_v7();
                sqlx::query(
                    "INSERT INTO \"_bos_tenants\" (\"tenant_id\", \"code\", \"name\", \"is_active\", \"created_at\") VALUES ($1, $2, $3, true, NOW())",
                )
                .bind(tid)
                .bind(&t_code)
                .bind(&t_name)
                .execute(&pool)
                .await?;
                tid
            }
        };

        let c_code = req
            .company_code
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("MAIN")
            .to_ascii_uppercase();
        let c_name = req
            .company_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Main Company")
            .to_string();

        let existing_company_id: Option<Uuid> = sqlx::query_scalar(
            "SELECT company_id FROM \"_bos_companies\" WHERE tenant_id = $1 AND UPPER(code) = UPPER($2) LIMIT 1",
        )
        .bind(tenant_id)
        .bind(&c_code)
        .fetch_optional(&pool)
        .await
        .unwrap_or(None);

        let company_id = match existing_company_id {
            Some(cid) => cid,
            None => {
                let cid = Uuid::now_v7();
                sqlx::query(
                    "INSERT INTO \"_bos_companies\" (\"company_id\", \"tenant_id\", \"code\", \"name\", \"is_active\", \"created_at\") VALUES ($1, $2, $3, $4, true, NOW())",
                )
                .bind(cid)
                .bind(tenant_id)
                .bind(&c_code)
                .bind(&c_name)
                .execute(&pool)
                .await?;
                if strat == "schema_per_company" {
                    let schema = format!("comp_{}", c_code.to_lowercase().replace('-', "_"));
                    let safe_schema = sanitize_identifier(&schema)?;
                    sqlx::raw_sql(&format!(
                        "CREATE SCHEMA IF NOT EXISTS \"{}\";",
                        safe_schema
                    ))
                    .execute(&pool)
                    .await
                    .map_err(|e| {
                        RuntimeError::Execution(format!(
                            "CREATE SCHEMA for company '{c_code}' failed: {e}"
                        ))
                    })?;
                }
                cid
            }
        };

        let pool = crate::first_run_scope::provisioning_pool(&pool, tenant_id, company_id).await?;

        // Install bos.core + requested packages without legacy auto-seeding
        if req.import_base_packages {
            let mut pkgs = vec!["bos.core".to_string()];
            for p in &req.packages {
                let pt = p.trim().to_string();
                if !pt.is_empty() && !pkgs.iter().any(|x| x.eq_ignore_ascii_case(&pt)) {
                    pkgs.push(pt);
                }
            }
            for pkg_id in &pkgs {
                if let Some(bundle) = DatabaseManager::load_base_package_bundle(pkg_id).await {
                    crate::package_manager::PackageManager::install_package_unseeded(
                        &pool,
                        bundle,
                        Some(strat),
                        false,
                    )
                    .await?;
                } else {
                    return Err(RuntimeError::Execution(format!(
                        "Failed to load required base package '{}' during provisioning",
                        pkg_id
                    )));
                }
            }
        }

        // Sync tenant record into bos.core tenant table
        if let Err(e) = DatabaseManager::mirror_tenant(&pool, tenant_id, &t_code, &t_name, 250).await {
            tracing::warn!(error = %e, tenant = %t_code, "tenant record was not created");
        }

        let base_currency = req
            .base_currency
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("INR")
            .to_ascii_uppercase();
        let country_code = req
            .country_code
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(match base_currency.as_str() {
                "INR" => "IN",
                "GBP" => "GB",
                "EUR" => "EU",
                _ => "US",
            })
            .to_ascii_uppercase();
        let fiscal_month = req.fiscal_year_start_month.unwrap_or_else(|| {
            if base_currency == "INR" || country_code == "IN" {
                4
            } else {
                1
            }
        });
        let template = req
            .company_template
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("business_ready");

        crate::package_manager::PackageManager::seed_company_archetype(
            &pool,
            tenant_id,
            company_id,
            &c_code,
            &c_name,
            template,
            &base_currency,
            &country_code,
            fiscal_month,
            true,
        )
        .await?;

        // Single source of truth for Day-0 admin credentials: the password chosen here.
        let password_hash = crate::hash_password_argon2(&admin_password);
        let partitioned = strat.eq_ignore_ascii_case("partitioned");
        let admin_upsert = if partitioned {
            r#"
            INSERT INTO "user" ("_id", "_tenant_id", "username", "password_hash", "email", "full_name", "user_type", "status", "is_active", "failed_attempts", "lockout_until", "password_changed_at", "_created_at", "_updated_at")
            VALUES (gen_random_uuid(), $1, $2, $3, $4, $5, 'Internal', 'Active', true, 0, NULL, NOW(), NOW(), NOW())
            ON CONFLICT ("_tenant_id", "username") DO UPDATE SET
                "password_hash" = EXCLUDED."password_hash",
                "email" = EXCLUDED."email",
                "full_name" = EXCLUDED."full_name",
                "status" = 'Active',
                "is_active" = true,
                "failed_attempts" = 0,
                "lockout_until" = NULL,
                "password_changed_at" = NOW(),
                "_updated_at" = NOW();
            "#
        } else {
            r#"
            INSERT INTO "user" ("_id", "_tenant_id", "username", "password_hash", "email", "full_name", "user_type", "status", "is_active", "failed_attempts", "lockout_until", "password_changed_at", "_created_at", "_updated_at")
            VALUES (gen_random_uuid(), $1, $2, $3, $4, $5, 'Internal', 'Active', true, 0, NULL, NOW(), NOW(), NOW())
            ON CONFLICT ("username") DO UPDATE SET
                "password_hash" = EXCLUDED."password_hash",
                "email" = EXCLUDED."email",
                "full_name" = EXCLUDED."full_name",
                "_tenant_id" = EXCLUDED."_tenant_id",
                "status" = 'Active',
                "is_active" = true,
                "failed_attempts" = 0,
                "lockout_until" = NULL,
                "password_changed_at" = NOW(),
                "_updated_at" = NOW();
            "#
        };
        sqlx::query(admin_upsert)
            .bind(tenant_id)
            .bind(&admin_username)
            .bind(&password_hash)
            .bind(&admin_email)
            .bind(&admin_display_name)
            .execute(&pool)
            .await
            .map_err(|e| {
                RuntimeError::Execution(format!(
                    "Failed to create administrator account '{admin_username}': {e}"
                ))
            })?;

        for role_code in ["PLATFORM_SUPER", "SUPER", "ADMIN", "DEV_STUDIO"] {
            sqlx::query(
                r#"
                INSERT INTO "user_role" ("_id", "_tenant_id", "username", "role_code", "assigned_by", "_created_at", "_updated_at")
                SELECT gen_random_uuid(), $1, $2, $3, 'SYSTEM_SETUP', NOW(), NOW()
                WHERE NOT EXISTS (SELECT 1 FROM "user_role" WHERE "username" = $2 AND "role_code" = $3);
                "#,
            )
            .bind(tenant_id)
            .bind(&admin_username)
            .bind(role_code)
            .execute(&pool)
            .await
            .map_err(|e| {
                RuntimeError::Execution(format!(
                    "Failed to assign role '{role_code}' to administrator '{admin_username}': {e}"
                ))
            })?;
        }

        sqlx::query(
            r#"
            INSERT INTO "user_company_access" ("_id", "_tenant_id", "username", "company_code", "role_id", "is_default", "_created_at", "_updated_at")
            SELECT gen_random_uuid(), $1, $2, $3, 'SUPER', true, NOW(), NOW()
            WHERE NOT EXISTS (
                SELECT 1 FROM "user_company_access" WHERE "username" = $2 AND "company_code" = $3 AND "role_id" = 'SUPER'
            );
            "#,
        )
        .bind(tenant_id)
        .bind(&admin_username)
        .bind(&c_code)
        .execute(&pool)
        .await
        .map_err(|e| {
            RuntimeError::Execution(format!(
                "Failed to grant company access to administrator '{admin_username}': {e}"
            ))
        })?;

        sqlx::query(
            r#"
            INSERT INTO "user_security_setting" ("_id", "_tenant_id", "username", "mfa_method", "mfa_enabled", "max_concurrent_sessions", "must_change_password", "password_expiry_days", "_created_at", "_updated_at")
            SELECT gen_random_uuid(), $1, $2, 'None', false, 10, false, 90, NOW(), NOW()
            WHERE NOT EXISTS (SELECT 1 FROM "user_security_setting" WHERE "username" = $2);
            "#,
        )
        .bind(tenant_id)
        .bind(&admin_username)
        .execute(&pool)
        .await
        .map_err(|e| {
            RuntimeError::Execution(format!(
                "Failed to create security settings for administrator '{admin_username}': {e}"
            ))
        })?;

        if let Err(e) = sqlx::query(
            r#"
            INSERT INTO "user_personalization" ("_id", "_tenant_id", "username", "locale", "timezone", "color_theme", "theme_mode", "default_company_code", "compact_density", "_created_at", "_updated_at")
            SELECT gen_random_uuid(), $1, $2, $3, 'UTC', 'CorporateBlue', 'SystemAuto', $4, false, NOW(), NOW()
            WHERE NOT EXISTS (SELECT 1 FROM "user_personalization" WHERE "username" = $2);
            "#,
        )
        .bind(tenant_id)
        .bind(&admin_username)
        .bind(if country_code == "IN" { "en-IN" } else { "en-US" })
        .bind(&c_code)
        .execute(&pool)
        .await
        {
            tracing::debug!(error = %e, "optional user_personalization insert skipped");
        }

        if let Err(e) = sqlx::query(
            r#"
            INSERT INTO "security_audit_log" ("id", "_id", "_tenant_id", "username", "action", "details", "is_success", "_created_at", "_updated_at")
            VALUES (gen_random_uuid(), gen_random_uuid(), $1, $2, 'UserCreated', 'Initial Platform Super Administrator created during first-run setup.', true, NOW(), NOW());
            "#,
        )
        .bind(tenant_id)
        .bind(&admin_username)
        .execute(&pool)
        .await
        {
            tracing::debug!(error = %e, "optional security_audit_log insert skipped");
        }

        // Persist outbound EmailAccount in DB (wizard → node [email] → inactive placeholder).
        let email_status = crate::package_manager::PackageManager::provision_primary_email_account(
            &pool,
            tenant_id,
            &req,
            self.email_config().as_ref(),
            is_prod,
        )
        .await?;

        self.invalidate_security_and_lookup_caches().await;
        self.refresh_pages().await;
        self.seal_setup_claim().await;

        // Issue a live authenticated session — must succeed with the chosen password.
        let roles_vec = vec![
            "PLATFORM_SUPER".to_string(),
            "SUPER".to_string(),
            "ADMIN".to_string(),
            "DEV_STUDIO".to_string(),
        ];
        let auth_ctx = SessionContext {
            tenant_id,
            company_id,
            user_id: Uuid::nil(),
            roles: roles_vec.clone(),
        };
        if let Err(e) = self
            .execute_procedure_with(
                "OnboardingManager",
                "SeedChecklist",
                serde_json::json!({}),
                &auth_ctx,
                std::collections::HashMap::new(),
            )
            .await
        {
            tracing::debug!(error = %e, "OnboardingManager.SeedChecklist skipped");
        }

        // Persist wizard India / storage confirms into OnboardingSetup (fail closed if table exists).
        {
            let has_onboarding: bool = sqlx::query_scalar(
                r#"SELECT to_regclass('public."onboarding_setup"') IS NOT NULL"#,
            )
            .fetch_one(&pool)
            .await
            .unwrap_or(false);
            if has_onboarding {
                if let Err(e) = sqlx::query(
                    r#"
                    INSERT INTO "onboarding_setup" (
                        "_id", "_tenant_id", "primary_key_code",
                        "require_backup_attestation", "backup_attested",
                        "india_residency_confirmed", "storage_strategy_confirmed",
                        "confirmed_storage_strategy", "invites_unlocked",
                        "checklist_version", "_created_at", "_updated_at"
                    )
                    VALUES (
                        gen_random_uuid(), $1, 'PRIMARY',
                        true, false,
                        $2, true,
                        $3, false,
                        1, NOW(), NOW()
                    )
                    ON CONFLICT ("primary_key_code") DO UPDATE SET
                        "india_residency_confirmed" = EXCLUDED."india_residency_confirmed",
                        "storage_strategy_confirmed" = true,
                        "confirmed_storage_strategy" = EXCLUDED."confirmed_storage_strategy",
                        "_updated_at" = NOW()
                    "#,
                )
                .bind(tenant_id)
                .bind(country == "IN" && req.india_residency_confirmed)
                .bind(strat)
                .execute(&pool)
                .await
                {
                    return Err(RuntimeError::Execution(format!(
                        "Failed to persist onboarding confirmations: {e}"
                    )));
                }
            }
        }

        let exec_res = self
            .execute_procedure_with(
                "AuthManager",
                "Authenticate",
                serde_json::json!({
                    "username": admin_username,
                    "password": admin_password,
                    "ipAddress": "127.0.0.1",
                    "userAgent": "BOS-FirstRun-Setup"
                }),
                &auth_ctx,
                std::collections::HashMap::new(),
            )
            .await
            .map_err(|e| {
                RuntimeError::Execution(format!(
                    "Administrator account was created but sign-in verification failed: {}",
                    e.detail_message()
                ))
            })?;
        let authenticated = exec_res
            .mutated_data
            .get("authenticated")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let session_token = exec_res
            .mutated_data
            .get("token")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if !authenticated || session_token.is_empty() {
            let reason = exec_res
                .mutated_data
                .get("reason")
                .or_else(|| exec_res.mutated_data.get("message"))
                .and_then(|v| v.as_str())
                .unwrap_or("INVALID_CREDENTIALS");
            return Err(RuntimeError::Execution(format!(
                "Administrator password was stored but AuthManager.Authenticate rejected it ({reason}). Provision aborted — fix credentials and retry setup."
            )));
        }
        let expires_at = exec_res
            .mutated_data
            .get("expiresAt")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| (chrono::Utc::now() + chrono::Duration::hours(1)).to_rfc3339());

        let authorized_companies = serde_json::json!([{
            "code": c_code,
            "name": c_name,
            "roleId": "SUPER",
            "isDefault": true
        }]);
        let companies_list = serde_json::json!([{
            "company_id": company_id,
            "code": c_code,
            "name": c_name,
            "is_active": true
        }]);
        let active_db = self.active_db_name().await;

        Ok(serde_json::json!({
            "success": true,
            "provisioned": true,
            "authenticated": true,
            "token": session_token,
            "user": {
                "id": admin_username,
                "username": admin_username,
                "name": admin_display_name,
                "email": admin_email,
                "roles": roles_vec,
                "authorizedCompanies": authorized_companies
            },
            "companies": companies_list,
            "authorizedCompanies": authorized_companies,
            "activeCompany": c_name,
            "expiresAt": expires_at,
            "mustChangePassword": false,
            "database": active_db,
            "tenant_code": t_code,
            "company_code": c_code,
            "company_template": template,
            "base_currency": base_currency,
            "storage_strategy": strat,
            "packages_imported": req.import_base_packages,
            "emailAccount": email_status,
            "message": "System provisioned successfully."
        }))
    }

    /// Operator recovery: set (or repair) a local user's password hash by username or email.
    /// Intended for Day-0 / sealed workspaces where the setup wizard password was lost to the
    /// seed-user `ON CONFLICT DO NOTHING` race. Clears lockout counters.
    pub async fn reset_local_user_password(
        &self,
        username_or_email: &str,
        new_password: &str,
    ) -> Result<serde_json::Value, RuntimeError> {
        let ident = username_or_email.trim();
        if ident.is_empty() {
            return Err(RuntimeError::Execution(
                "Username or email is required.".to_string(),
            ));
        }
        if new_password.len() < 8 {
            return Err(RuntimeError::Execution(
                "Password must be at least 8 characters long.".to_string(),
            ));
        }
        let password_hash = crate::hash_password_argon2(new_password);
        let pool = self.pool().await;
        let updated = sqlx::query(
            r#"
            UPDATE "user"
            SET "password_hash" = $1,
                "status" = 'Active',
                "is_active" = true,
                "failed_attempts" = 0,
                "lockout_until" = NULL,
                "password_changed_at" = NOW(),
                "_updated_at" = NOW()
            WHERE LOWER("username") = LOWER($2) OR LOWER("email") = LOWER($2)
            "#,
        )
        .bind(&password_hash)
        .bind(ident)
        .execute(&pool)
        .await?
        .rows_affected();
        if updated == 0 {
            return Err(RuntimeError::Execution(format!(
                "No user found matching '{ident}'."
            )));
        }
        self.invalidate_security_and_lookup_caches().await;
        // Failed UI attempts may still hold an IP rate-limit row — clear so the new
        // password can be tried immediately.
        crate::auth_guard::clear_shared_rate_limits(self).await;
        Ok(serde_json::json!({
            "success": true,
            "updated": updated,
            "identifier": ident,
            "message": "Password updated. Sign in with the new password."
        }))
    }

    /// Begin a unit of work: one transaction carrying the caller identity (for RLS) and,

    /// under `schema_per_company`, the company schema search path.

    pub async fn begin_scope(&self, ctx: &SessionContext) -> Result<ExecScope, RuntimeError> {
        let pool = self.pool().await;

        let db = DbSession::begin_with_context(&pool, ctx).await?;

        {
            let mut conn = db.conn().await?;
            if let Some(schema) = self.company_schema_on(&mut conn, ctx).await? {
                let res = sqlx::query(&format!(
                    "SET LOCAL search_path = \"{}\", \"public\"",
                    schema
                ))
                .execute(&mut *conn)
                .await;
                db.track(res)?;
            }
        }

        Ok(ExecScope::new(db, ctx.clone(), self.script_services()))
    }

    pub(crate) async fn company_schema_on(
        &self,
        conn: &mut sqlx::PgConnection,
        ctx: &SessionContext,
    ) -> Result<Option<String>, RuntimeError> {
        let strat = self.get_storage_strategy().await;
        if strat != "schema_per_company" {
            return Ok(None);
        }

        let comp_code: Option<String> =
            sqlx::query_scalar("SELECT code FROM \"_bos_companies\" WHERE company_id = $1 LIMIT 1")
                .bind(ctx.company_id)
                .fetch_optional(&mut *conn)
                .await?;

        let schema = format!(
            "comp_{}",
            comp_code
                .unwrap_or_else(|| "default".to_string())
                .to_lowercase()
                .replace('-', "_")
        );

        Ok(Some(sanitize_identifier(&schema)?))
    }

    /// Company schema name when the `schema_per_company` storage strategy is active.
    #[allow(dead_code)]
    async fn company_schema(
        &self,
        pool: &PgPool,
        ctx: &SessionContext,
    ) -> Result<Option<String>, RuntimeError> {
        let mut conn = pool.acquire().await.map_err(RuntimeError::DatabaseError)?;
        self.company_schema_on(&mut conn, ctx).await
    }

    /// Execute a Codeunit procedure as one unit of work: the method, every record it touches,

    /// nested codeunit calls, triggers and event subscribers commit together or roll back together.

    pub async fn execute_procedure(
        &self,
        codeunit: &str,
        method: &str,
        params: serde_json::Value,
        ctx: &SessionContext,
    ) -> Result<execution_engine::ExecutionResult, RuntimeError> {
        self.execute_procedure_with(
            codeunit,
            method,
            params,
            ctx,
            std::collections::HashMap::new(),
        )
        .await
    }

    /// Same as [`Self::execute_procedure`], with answers for `ctx.ui.confirm`.

    /// A confirm whose message is absent from `ui_answers` throws `ConfirmRequired`.

    pub async fn execute_procedure_with(
        &self,

        codeunit: &str,

        method: &str,

        params: serde_json::Value,

        ctx: &SessionContext,

        ui_answers: std::collections::HashMap<String, bool>,
    ) -> Result<execution_engine::ExecutionResult, RuntimeError> {
        let mut scope = self.begin_scope(ctx).await?;

        scope.ui_answers = ui_answers;

        let outcome = ExecutionEngine::execute_procedure_in(&scope, codeunit, method, params).await;

        scope.db.finish(outcome).await
    }

fn strip_comments_for_analysis(s: &str) -> String {
    let mut res = String::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if i + 1 < chars.len() && chars[i] == '/' && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i += 2;
        } else if i + 1 < chars.len() && chars[i] == '/' && chars[i + 1] == '/' {
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else {
            res.push(chars[i]);
            i += 1;
        }
    }
    res
}

fn prepare_navmenu_badge_script(s: &str) -> String {
    let clean = bosc_analyzer::strip_typescript(s);
    let mut without_export = String::new();
    for line in clean.lines() {
        let trimmed_line = line.trim_start();
        if trimmed_line.starts_with("export default ") {
            without_export.push_str(&line.replacen("export default ", "", 1));
        } else if trimmed_line.starts_with("export ") {
            without_export.push_str(&line.replacen("export ", "", 1));
        } else {
            without_export.push_str(line);
        }
        without_export.push('\n');
    }

    let trimmed = without_export.trim();
    if trimmed.is_empty() {
        return "return 0;".to_string();
    }

    let non_comment = Self::strip_comments_for_analysis(trimmed);
    let non_comment_trimmed = non_comment.trim();

    if (non_comment_trimmed.starts_with('(') || non_comment_trimmed.starts_with("ctx")) && non_comment_trimmed.contains("=>") {
        return format!(
            "let __fn = ({});\nlet __val = (typeof __fn === 'function') ? __fn(ctx) : __fn;\nreturn __val;",
            trimmed
        );
    }

    if let Some(fn_pos) = non_comment.find("function") {
        let after = &non_comment[fn_pos + "function".len()..].trim_start();
        let fn_name: String = after.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        if !fn_name.is_empty() {
            return format!(
                "{}\nlet __val = (typeof {} === 'function') ? {}(ctx) : undefined;\nreturn __val;",
                without_export, fn_name, fn_name
            );
        } else {
            return format!(
                "let __fn = ({});\nlet __val = (typeof __fn === 'function') ? __fn(ctx) : __fn;\nreturn __val;",
                trimmed
            );
        }
    }

    if without_export.contains("return ") || without_export.trim_start().starts_with("return") {
        return without_export;
    }

    format!("return ({});", trimmed)
}

fn prepare_navmenu_action_script(s: &str) -> String {
    let clean = bosc_analyzer::strip_typescript(s);
    let mut without_export = String::new();
    for line in clean.lines() {
        let trimmed_line = line.trim_start();
        if trimmed_line.starts_with("export default ") {
            without_export.push_str(&line.replacen("export default ", "", 1));
        } else if trimmed_line.starts_with("export ") {
            without_export.push_str(&line.replacen("export ", "", 1));
        } else {
            without_export.push_str(line);
        }
        without_export.push('\n');
    }

    let trimmed = without_export.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let non_comment = Self::strip_comments_for_analysis(trimmed);
    let non_comment_trimmed = non_comment.trim();

    if (non_comment_trimmed.starts_with('(') || non_comment_trimmed.starts_with("ctx")) && non_comment_trimmed.contains("=>") {
        return format!(
            "let __fn = ({});\nif (typeof __fn === 'function') {{ __fn(ctx); }}",
            trimmed
        );
    }

    if let Some(fn_pos) = non_comment.find("function") {
        let after = &non_comment[fn_pos + "function".len()..].trim_start();
        let fn_name: String = after.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        if !fn_name.is_empty() {
            return format!(
                "{}\nif (typeof {} === 'function') {{ {}(ctx); }}",
                without_export, fn_name, fn_name
            );
        } else {
            return format!(
                "let __fn = ({});\nif (typeof __fn === 'function') {{ __fn(ctx); }}",
                trimmed
            );
        }
    }

    without_export
}

    /// Loads one item from a stored navmenu or menu. The request body is not a script source.
    pub async fn find_stored_nav_item(
        &self,
        menu_name: &str,
        item_id: &str,
    ) -> Result<serde_json::Value, RuntimeError> {
        let item_id = item_id.trim();
        if item_id.is_empty() {
            return Err(RuntimeError::Execution(
                "A stored menu item id is required.".to_string(),
            ));
        }
        let mut names = Vec::new();
        if !menu_name.trim().is_empty() {
            names.push(menu_name.trim().to_string());
        } else {
            for kind in ["navmenu", "menu"] {
                for summary in self.list_meta_objects(Some(kind)).await? {
                    names.push(summary.object_name);
                }
            }
        }
        let mut found = Vec::new();
        for name in names {
            let Some(object) = self.get_meta_object(&name).await? else {
                continue;
            };
            if let Some(item) = find_menu_item(&object.definition, item_id) {
                found.push(item);
                if !menu_name.trim().is_empty() {
                    break;
                }
            }
        }
        match found.len() {
            1 => Ok(found.remove(0)),
            0 => Err(RuntimeError::NotFound(
                "NavMenuItem".to_string(),
                item_id.to_string(),
            )),
            _ => Err(RuntimeError::Execution(
                "More than one stored menu item matches that id.".to_string(),
            )),
        }
    }

    /// Execute a navigation menu item action (codeunit method or custom BOS-Script)
    pub async fn execute_navmenu_action(
        &self,
        target_type: &str,
        codeunit: Option<&str>,
        method: Option<&str>,
        script: Option<&str>,
        params: serde_json::Value,
        ctx: &SessionContext,
    ) -> Result<serde_json::Value, RuntimeError> {
        match target_type {
            "codeunit" => {
                let cu = codeunit.ok_or_else(|| RuntimeError::Internal("Codeunit name required".to_string()))?;
                let m = method.ok_or_else(|| RuntimeError::Internal("Method name required".to_string()))?;
                let res = self.execute_procedure(cu, m, params, ctx).await?;
                Ok(serde_json::to_value(&res).map_err(|e| RuntimeError::Internal(e.to_string()))?)
            }
            "script" => {
                let s = script.ok_or_else(|| RuntimeError::Internal("Script body required".to_string()))?;
                let scope = self.begin_scope(ctx).await?;
                let wrapped = Self::prepare_navmenu_action_script(s);
                let outcome = QuickJsEngine::run_script(
                    &scope,
                    ScriptCall {
                        table_name: "navmenu".to_string(),
                        trigger_name: "NavMenuAction".to_string(),
                        script: wrapped,
                        bytecode: None,
                        data: serde_json::json!({}),
                        x_rec: None,
                        limits: quickjs_engine::ExecutionLimits::with_fuel(None),
                        ui_answers: std::collections::HashMap::new(),
                    },
                ).await;
                let run = scope.db.finish(outcome).await?;
                Ok(serde_json::json!({
                    "success": true,
                    "return_value": run.return_value,
                    "logs": run.logs,
                    "notifications": run.notifications,
                }))
            }
            _ => Ok(serde_json::json!({ "success": true })),
        }
    }

    /// Evaluate a dynamic navigation badge or counter, strictly returning an integer.
    pub async fn eval_navmenu_badge(
        &self,
        badge_type: &str,
        codeunit: Option<&str>,
        method: Option<&str>,
        script: Option<&str>,
        ctx: &SessionContext,
    ) -> Result<i64, RuntimeError> {
        match badge_type {
            "codeunit" => {
                let cu = codeunit.ok_or_else(|| RuntimeError::Internal("Codeunit name required for dynamic badge".to_string()))?;
                let m = method.ok_or_else(|| RuntimeError::Internal("Method name required for dynamic badge".to_string()))?;
                let res = self.execute_procedure(cu, m, serde_json::json!({}), ctx).await?;
                let val = &res.mutated_data;
                if let Some(n) = val.as_i64() {
                    Ok(n)
                } else if let Some(s) = val.as_str() {
                    s.parse::<i64>().map_err(|_| RuntimeError::Internal(format!("Codeunit {}.{} returned string '{}', expected integer", cu, m, s)))
                } else if let Some(obj) = val.as_object() {
                    if let Some(n) = obj.get("count").or_else(|| obj.get("value")).or_else(|| obj.get("return_value")).and_then(|v| v.as_i64()) {
                        Ok(n)
                    } else {
                        Err(RuntimeError::Internal(format!("Codeunit {}.{} must return an integer", cu, m)))
                    }
                } else {
                    Err(RuntimeError::Internal(format!("Codeunit {}.{} must return an integer", cu, m)))
                }
            }
            "script" => {
                let s = script.ok_or_else(|| RuntimeError::Internal("Badge script required".to_string()))?;
                let scope = self.begin_scope(ctx).await?;
                let wrapped = Self::prepare_navmenu_badge_script(s);
                let outcome = QuickJsEngine::run_script(
                    &scope,
                    ScriptCall {
                        table_name: "navmenu".to_string(),
                        trigger_name: "NavMenuBadge".to_string(),
                        script: wrapped,
                        bytecode: None,
                        data: serde_json::json!({}),
                        x_rec: None,
                        limits: quickjs_engine::ExecutionLimits::with_fuel(None),
                        ui_answers: std::collections::HashMap::new(),
                    },
                ).await;
                let run = scope.db.finish(outcome).await?;
                if let Some(val) = run.return_value {
                    if let Some(n) = val.as_i64() {
                        Ok(n)
                    } else if let Some(s) = val.as_str() {
                        s.parse::<i64>().map_err(|_| RuntimeError::Internal(format!("Badge script returned string '{}', expected integer", s)))
                    } else if let Some(obj) = val.as_object() {
                        if let Some(n) = obj.get("count").or_else(|| obj.get("value")).or_else(|| obj.get("return_value")).and_then(|v| v.as_i64()) {
                            Ok(n)
                        } else {
                            Err(RuntimeError::Internal("Badge script must return an integer".to_string()))
                        }
                    } else {
                        Err(RuntimeError::Internal("Badge script must return an integer".to_string()))
                    }
                } else {
                    Err(RuntimeError::Internal("Badge script must return an integer (no return value received)".to_string()))
                }
            }
            _ => Err(RuntimeError::Internal(format!("Unsupported dynamic badge type: {}", badge_type))),
        }
    }

}
