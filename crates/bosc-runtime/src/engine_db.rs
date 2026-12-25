use crate::{
    db_manager, pipelined_pg, BosEngine, ConnectionTestResult, DatabaseDetails, DatabaseInfo,
    DatabaseManager, DbClusterState, IdempotencyCheck, ManageDatabaseRequest, PgCapabilities,
    RuntimeError, UpdateDatabaseRequest,
};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::sync::Arc;
use uuid::Uuid;

impl BosEngine {
    pub async fn list_databases(&self) -> Result<Vec<DatabaseInfo>, RuntimeError> {
        let pool = self.pool().await;

        let current_db = self.active_db_name().await;

        DatabaseManager::list_databases(&pool, &current_db).await
    }

    /// List all databases on a specified PostgreSQL server URL

    pub async fn list_databases_for_url(
        &self,
        url: &str,
    ) -> Result<Vec<DatabaseInfo>, RuntimeError> {
        let connect_opts = Self::configure_pg_connect_options(url)?;
        let pool = PgPoolOptions::new()
            .acquire_timeout(std::time::Duration::from_secs(5))
            .max_connections(2)
            .connect_with(connect_opts)
            .await?;

        let current_db = DatabaseManager::extract_database_name(url);

        let res = DatabaseManager::list_databases(&pool, &current_db).await;

        pool.close().await;

        res
    }

    /// Create a new PostgreSQL database with optional extensions and user-specified tenant/company

    pub async fn create_database(
        &self,

        req: &db_manager::CreateDatabaseRequest,
    ) -> Result<serde_json::Value, RuntimeError> {
        let current_url = self.active_url().await;

        DatabaseManager::create_database(&current_url, req).await
    }

    /// List all tenants registered in active or specified database

    pub async fn list_tenants(&self) -> Result<Vec<db_manager::TenantInfo>, RuntimeError> {
        self.list_tenants_for_db(None).await
    }

    pub async fn list_tenants_for_db(
        &self,
        database: Option<&str>,
    ) -> Result<Vec<db_manager::TenantInfo>, RuntimeError> {
        let active_db = self.active_db_name().await;

        if let Some(target_db) = database.filter(|d| *d != active_db.as_str()) {
            DatabaseManager::validate_db_name(target_db)?;

            let current_url = self.active_url().await;

            let target_url = DatabaseManager::replace_database_name(&current_url, target_db);

            let target_pool = DatabaseManager::connect_admin_pool(&target_url, 2).await?;

            let res = DatabaseManager::list_tenants(&target_pool).await;

            target_pool.close().await;

            res
        } else {
            let pool = self.pool().await;

            DatabaseManager::list_tenants(&pool).await
        }
    }

    /// Create a new tenant in active or specified database

    pub async fn create_tenant(
        &self,
        req: db_manager::CreateTenantRequest,
    ) -> Result<db_manager::TenantInfo, RuntimeError> {
        self.create_tenant_for_db(None, req).await
    }

    pub async fn create_tenant_for_db(
        &self,
        database: Option<&str>,
        req: db_manager::CreateTenantRequest,
    ) -> Result<db_manager::TenantInfo, RuntimeError> {
        let target_db = req.database.as_deref().or(database);

        let active_db = self.active_db_name().await;

        if let Some(db_name) = target_db.filter(|d| *d != active_db.as_str()) {
            DatabaseManager::validate_db_name(db_name)?;

            let current_url = self.active_url().await;

            let target_url = DatabaseManager::replace_database_name(&current_url, db_name);

            let target_pool = DatabaseManager::connect_admin_pool(&target_url, 2).await?;

            let res = DatabaseManager::create_tenant(&target_pool, req).await;

            target_pool.close().await;

            res
        } else {
            let pool = self.pool().await;

            DatabaseManager::create_tenant(&pool, req).await
        }
    }

    /// List companies registered in active or specified database

    pub async fn list_companies(
        &self,
        tenant_id: Option<Uuid>,
    ) -> Result<Vec<db_manager::CompanyInfo>, RuntimeError> {
        self.list_companies_for_db(None, tenant_id).await
    }

    pub async fn list_companies_for_db(
        &self,
        database: Option<&str>,
        tenant_id: Option<Uuid>,
    ) -> Result<Vec<db_manager::CompanyInfo>, RuntimeError> {
        let active_db = self.active_db_name().await;

        if let Some(target_db) = database.filter(|d| *d != active_db.as_str()) {
            DatabaseManager::validate_db_name(target_db)?;

            let current_url = self.active_url().await;

            let target_url = DatabaseManager::replace_database_name(&current_url, target_db);

            let target_pool = DatabaseManager::connect_admin_pool(&target_url, 2).await?;

            let res = DatabaseManager::list_companies(&target_pool, tenant_id).await;

            target_pool.close().await;

            res
        } else {
            let pool = self.pool().await;

            DatabaseManager::list_companies(&pool, tenant_id).await
        }
    }

    /// Create a new company under a tenant in active or specified database

    pub async fn create_company(
        &self,
        req: db_manager::CreateCompanyRequest,
    ) -> Result<db_manager::CompanyInfo, RuntimeError> {
        self.create_company_for_db(None, req).await
    }

    pub async fn create_company_for_db(
        &self,
        database: Option<&str>,
        req: db_manager::CreateCompanyRequest,
    ) -> Result<db_manager::CompanyInfo, RuntimeError> {
        let target_db = req.database.as_deref().or(database);

        let active_db = self.active_db_name().await;

        if let Some(db_name) = target_db.filter(|d| *d != active_db.as_str()) {
            DatabaseManager::validate_db_name(db_name)?;

            let current_url = self.active_url().await;

            let target_url = DatabaseManager::replace_database_name(&current_url, db_name);

            let target_pool = DatabaseManager::connect_admin_pool(&target_url, 2).await?;

            let strat: Option<String> = sqlx::query_scalar(
                "SELECT storage_strategy FROM \"_bos_sys_info\" WHERE \"id\" = 'core' LIMIT 1",
            )
            .fetch_optional(&target_pool)
            .await
            .unwrap_or(None);

            let res = DatabaseManager::create_company(&target_pool, req, strat.as_deref()).await;

            target_pool.close().await;

            res
        } else {
            let pool = self.pool().await;
            let strat = self.get_storage_strategy().await;
            DatabaseManager::create_company(&pool, req, Some(&strat)).await
        }
    }

    /// Clone an existing company with optional ledger history
    pub async fn clone_company(
        &self,
        req: db_manager::CloneCompanyRequest,
    ) -> Result<db_manager::CompanyInfo, RuntimeError> {
        let pool = self.pool().await;
        let strat_str = self.get_storage_strategy().await;
        let strat = Some(strat_str);

        DatabaseManager::clone_company(&pool, req, strat.as_deref()).await
    }

    /// Archive a company as read-only inactive
    pub async fn archive_company(&self, code: &str) -> Result<serde_json::Value, RuntimeError> {
        let pool = self.pool().await;
        DatabaseManager::archive_company(&pool, code).await
    }

    /// Drop a company and its underlying isolated storage (with Smart Accounting Lock)
    pub async fn drop_company(&self, code: &str) -> Result<(), RuntimeError> {
        let pool = self.pool().await;
        let strat_str = self.get_storage_strategy().await;
        DatabaseManager::drop_company_checked(&pool, code, Some(&strat_str), None, false).await
    }

    pub async fn drop_company_checked(
        &self,
        code: &str,
        force_code: Option<&str>,
        is_platform_super: bool,
    ) -> Result<(), RuntimeError> {
        let pool = self.pool().await;
        let strat_str = self.get_storage_strategy().await;
        DatabaseManager::drop_company_checked(
            &pool,
            code,
            Some(&strat_str),
            force_code,
            is_platform_super,
        )
        .await
    }

    /// Copy the caller's user, roles, company access, and active session token into a newly created dev DB
    /// so creating & switching test databases in Developer Studio never locks out the developer.
    pub async fn carry_over_dev_session(
        &self,
        target_db: &str,
        session_token: Option<&str>,
        source_ctx: &crate::SessionContext,
    ) -> Result<(), RuntimeError> {
        let current_pool = self.pool().await;
        let mut username: Option<String> = None;
        if let Some(tok) = session_token {
            let token_hash = crate::sha256_hex(tok);
            username = sqlx::query_scalar::<_, String>(
                "SELECT username FROM \"user_session\" WHERE token_hash = $1 AND session_state = 'Active' LIMIT 1",
            )
            .bind(&token_hash)
            .fetch_optional(&current_pool)
            .await
            .ok()
            .flatten();
        }
        if username.is_none() && !source_ctx.user_id.is_nil() {
            username = sqlx::query_scalar::<_, String>(
                "SELECT username FROM \"user\" WHERE _id = $1 LIMIT 1",
            )
            .bind(source_ctx.user_id)
            .fetch_optional(&current_pool)
            .await
            .ok()
            .flatten();
        }
        let Some(uname) = username else {
            return Ok(());
        };
        let user_row = sqlx::query(
            "SELECT password_hash, email, full_name FROM \"user\" WHERE username = $1 LIMIT 1",
        )
        .bind(&uname)
        .fetch_optional(&current_pool)
        .await?;
        let Some(urow) = user_row else {
            return Ok(());
        };
        use sqlx::Row;
        let password_hash: String = urow.try_get("password_hash")?;
        let email: String = urow.try_get("email")?;
        let full_name: Option<String> = urow.try_get("full_name").ok();

        let current_url = self.active_url().await;
        let target_url = DatabaseManager::replace_database_name(&current_url, target_db);
        let opts = Self::configure_pg_connect_options(&target_url)?;
        let target_pool = PgPoolOptions::new()
            .max_connections(2)
            .connect_with(opts)
            .await?;

        let target_tenant = crate::auth_guard::preferred_active_tenant(&target_pool).await;
        let target_comp = if target_tenant.is_nil() {
            sqlx::query_scalar::<_, String>(
                r#"SELECT code FROM "_bos_companies" WHERE is_active = true ORDER BY created_at DESC LIMIT 1"#,
            )
            .fetch_optional(&target_pool)
            .await?
            .unwrap_or_else(|| "MAIN".to_string())
        } else {
            sqlx::query_scalar::<_, String>(
                r#"SELECT code FROM "_bos_companies" WHERE is_active = true AND tenant_id = $1 ORDER BY created_at DESC LIMIT 1"#,
            )
            .bind(target_tenant)
            .fetch_optional(&target_pool)
            .await?
            .unwrap_or_else(|| "MAIN".to_string())
        };

        if let Err(e) = sqlx::query(
            r#"
            INSERT INTO "user" ("_id", "_tenant_id", "username", "password_hash", "email", "full_name", "user_type", "status", "is_active", "failed_attempts", "password_changed_at", "_created_at", "_updated_at")
            VALUES (gen_random_uuid(), $1, $2, $3, $4, $5, 'Internal', 'Active', true, 0, NOW(), NOW(), NOW())
            ON CONFLICT ("username") DO NOTHING
            "#,
        )
        .bind(target_tenant)
        .bind(&uname)
        .bind(&password_hash)
        .bind(&email)
        .bind(full_name.as_deref().unwrap_or(&uname))
        .execute(&target_pool)
        .await
        {
            tracing::debug!(error = %e, "dev session carryover user insert skipped");
        }

        for rc in ["PLATFORM_SUPER", "SUPER", "ADMIN", "DEV_STUDIO"] {
            if let Err(e) = sqlx::query(
                r#"
                INSERT INTO "user_role" ("_id", "_tenant_id", "username", "role_code", "assigned_by", "_created_at", "_updated_at")
                SELECT gen_random_uuid(), $1, $2, $3, 'DEV_CARRYOVER', NOW(), NOW()
                WHERE NOT EXISTS (SELECT 1 FROM "user_role" WHERE "username" = $2 AND "role_code" = $3)
                "#,
            )
            .bind(target_tenant)
            .bind(&uname)
            .bind(rc)
            .execute(&target_pool)
            .await
            {
                tracing::debug!(error = %e, role = rc, "dev session carryover user_role insert skipped");
            }
        }
        if let Err(e) = sqlx::query(
            r#"
            INSERT INTO "user_company_access" ("_id", "_tenant_id", "username", "company_code", "role_id", "is_default", "_created_at", "_updated_at")
            SELECT gen_random_uuid(), $1, $2, $3, 'SUPER', true, NOW(), NOW()
            WHERE NOT EXISTS (SELECT 1 FROM "user_company_access" WHERE "username" = $2 AND "company_code" = $3)
            "#,
        )
        .bind(target_tenant)
        .bind(&uname)
        .bind(&target_comp)
        .execute(&target_pool)
        .await
        {
            tracing::debug!(error = %e, "dev session carryover company access insert skipped");
        }
        if let Err(e) = sqlx::query(
            r#"
            INSERT INTO "user_security_setting" ("_id", "_tenant_id", "username", "mfa_method", "mfa_enabled", "max_concurrent_sessions", "must_change_password", "password_expiry_days", "_created_at", "_updated_at")
            SELECT gen_random_uuid(), $1, $2, 'None', false, 10, false, 90, NOW(), NOW()
            WHERE NOT EXISTS (SELECT 1 FROM "user_security_setting" WHERE "username" = $2)
            "#,
        )
        .bind(target_tenant)
        .bind(&uname)
        .execute(&target_pool)
        .await
        {
            tracing::debug!(error = %e, "dev session carryover security setting insert skipped");
        }

        if let Some(tok) = session_token {
            let exp_dt = chrono::Utc::now() + chrono::Duration::hours(2);
            let token_hash = crate::sha256_hex(tok);
            let token_prefix: String = tok.chars().take(12).collect();
            if let Err(e) = sqlx::query(
                r#"
                INSERT INTO "user_session" ("_id", "_tenant_id", "session_id", "token_hash", "token_prefix", "user_id", "username", "auth_method", "ip_address", "user_agent", "session_state", "expires_at", "last_activity_at", "_created_at", "_updated_at")
                VALUES (
                    gen_random_uuid(), $1, gen_random_uuid(), $2, $3,
                    COALESCE((SELECT "_id" FROM "user" WHERE "username" = $4 AND "_tenant_id" = $1 LIMIT 1), gen_random_uuid()),
                    $4, 'dev_carryover', '127.0.0.1', 'BOS-Dev-Carryover', 'Active', $5, NOW(), NOW(), NOW()
                )
                ON CONFLICT ("token_hash") DO NOTHING
                "#,
            )
            .bind(target_tenant)
            .bind(&token_hash)
            .bind(&token_prefix)
            .bind(&uname)
            .bind(exp_dt)
            .execute(&target_pool)
            .await
            {
                tracing::debug!(error = %e, "dev session carryover session insert skipped");
            }
        }

        target_pool.close().await;
        Ok(())
    }

    /// Run the schema drift sentinel report
    pub async fn check_schema_drift(&self) -> Result<db_manager::SchemaDriftReport, RuntimeError> {
        let pool = self.pool().await;
        DatabaseManager::check_schema_drift(&pool).await
    }

    /// Dynamically switch active database or connect to another URL.
    pub async fn switch_database(&self, target: &str) -> Result<String, RuntimeError> {
        let current_url = self.active_url().await;

        let new_url = if target.starts_with("postgres://") || target.starts_with("postgresql://") {
            target.to_string()
        } else {
            DatabaseManager::validate_db_name(target)?;
            DatabaseManager::replace_database_name(&current_url, target)
        };

        let connect_opts = Self::configure_pg_connect_options(&new_url)?;
        let new_pool = PgPoolOptions::new()
            .acquire_timeout(std::time::Duration::from_secs(10))
            .max_connections(15)
            .connect_with(connect_opts)
            .await?;

        let has_bos_schema: bool = sqlx::query_scalar(
            "SELECT to_regclass('public.\"_bos_meta_objects\"') IS NOT NULL \
             OR to_regclass('public.\"_bos_sys_info\"') IS NOT NULL",
        )
        .fetch_one(&new_pool)
        .await
        .unwrap_or(false);
        if !has_bos_schema {
            new_pool.close().await;
            return Err(RuntimeError::DatabaseError(sqlx::Error::Configuration(
                format!(
                    "Database '{}' has no BOS schema (_bos_meta_objects / _bos_sys_info). Switch aborted.",
                    DatabaseManager::extract_database_name(&new_url)
                )
                .into(),
            )));
        }

        sqlx::query(
            "ALTER TABLE IF EXISTS \"_bos_sys_info\" ADD COLUMN IF NOT EXISTS \"storage_strategy\" VARCHAR(50) NOT NULL DEFAULT 'shared_rls';"
        )
        .execute(&new_pool)
        .await?;

        if let Err(err) = Self::run_kernel_migrations(&new_pool).await {
            new_pool.close().await;
            return Err(err);
        }

        let new_pipelined = match pipelined_pg::PipelinedPgPool::new(&new_url, 5) {
            Ok(p) => Some(Arc::new(p)),
            Err(err) => {
                tracing::warn!("Failed to initialize pipelined pool on database switch: {err}");
                None
            }
        };
        let new_caps = PgCapabilities::probe(&new_pool).await;
        let next_state = Arc::new(DbClusterState {
            pool: new_pool,
            owner_pool: None,
            replica_pool: None,
            pipelined_pool: new_pipelined,
            listen_url: None,
            active_url: new_url.clone(),
            pg_capabilities: new_caps,
        });
        let old_state = self.db_state.swap(next_state);

        self.prepared_statements.clear();
        self.meta_cache.invalidate_all();
        self.permission_sets_cache.store(None);
        self.storage_strategy_cache.store(None);
        self.invalidate_security_and_lookup_caches().await;
        crate::execution_engine::invalidate_execution_caches().await;

        tokio::spawn(async move {
            old_state.pool.close().await;
            if let Some(ref op) = old_state.owner_pool {
                op.close().await;
            }
            if let Some(ref rp) = old_state.replica_pool {
                rp.close().await;
            }
        });

        self.refresh_pages().await;

        Ok(DatabaseManager::extract_database_name(&new_url))
    }

    /// Apply pending versioned kernel migrations (see [crate::kernel_migrations]). A failure
    /// (lock timeout, SQL error, checksum drift) is returned and also recorded so
    /// [BosEngine::kernel_ready] reports the node as not ready.
    pub async fn run_kernel_migrations(
        pool: &PgPool,
    ) -> Result<crate::kernel_migrations::KernelStatus, RuntimeError> {
        crate::kernel_migrations::run(pool).await
    }

    /// alse when the last kernel migration run against the active database failed; the
    /// readiness probe must then answer 503 so no traffic reaches a half-upgraded kernel.
    pub fn kernel_ready(&self) -> bool {
        self.kernel_not_ready_reason().is_none()
    }

    /// Why the kernel is not ready, if it is not.
    pub fn kernel_not_ready_reason(&self) -> Option<String> {
        let state = self.db_state.load();
        crate::kernel_migrations::readiness_error(&state.pool).or_else(|| {
            state
                .owner_pool
                .as_ref()
                .and_then(crate::kernel_migrations::readiness_error)
        })
    }

    pub async fn get_database_details(&self, name: &str) -> Result<DatabaseDetails, RuntimeError> {
        let current_url = self.active_url().await;
        let current_db = self.active_db_name().await;
        let existing_pool = if name == current_db {
            Some(self.pool_fast())
        } else {
            None
        };

        DatabaseManager::get_database_details(&current_url, name, &current_db, existing_pool.as_ref()).await
    }

    pub async fn get_current_database_details(&self) -> Result<DatabaseDetails, RuntimeError> {
        let current_db = self.active_db_name().await;
        self.get_database_details(&current_db).await
    }

    pub async fn drop_database(&self, name: &str, force: bool) -> Result<(), RuntimeError> {
        let current_db = self.active_db_name().await;
        if name == current_db {
            self.switch_database("postgres").await?;
        }
        let updated_url = self.active_url().await;
        DatabaseManager::drop_database(&updated_url, name, force).await
    }

    pub async fn delete_current_database(
        &self,
        force: bool,
    ) -> Result<serde_json::Value, RuntimeError> {
        let current_db = self.active_db_name().await;
        if current_db.to_lowercase() == "postgres" {
            return Err(RuntimeError::SecurityError(
                "Cannot drop the primary system maintenance database 'postgres'".into(),
            ));
        }
        self.drop_database(&current_db, force).await?;
        let active_db = self.active_db_name().await;
        Ok(serde_json::json!({
            "success": true,
            "deleted_database": current_db,
            "active_database": active_db,
            "message": format!("Current database '{}' dropped successfully. Active database is now '{}'.", current_db, active_db)
        }))
    }

    pub async fn test_connection(&self, url: &str) -> ConnectionTestResult {
        DatabaseManager::test_connection(url).await
    }

    pub async fn manage_database(
        &self,
        name: &str,
        req: ManageDatabaseRequest,
    ) -> Result<serde_json::Value, RuntimeError> {
        let current_db = self.active_db_name().await;
        let is_current = name == current_db;

        if req.action == "rename" {
            if let Some(ref new_name) = req.new_name {
                let target_new = new_name.clone();
                if is_current {
                    self.switch_database("postgres").await?;
                    let maint_url = self.active_url().await;
                    let res = DatabaseManager::manage_database(&maint_url, name, req).await?;
                    self.switch_database(&target_new).await?;
                    return Ok(res);
                }
            }
        }

        let current_url = self.active_url().await;
        DatabaseManager::manage_database(&current_url, name, req).await
    }

    pub async fn manage_current_database(
        &self,
        req: ManageDatabaseRequest,
    ) -> Result<serde_json::Value, RuntimeError> {
        let current_db = self.active_db_name().await;
        self.manage_database(&current_db, req).await
    }

    pub async fn update_database(
        &self,
        name: &str,
        req: UpdateDatabaseRequest,
    ) -> Result<serde_json::Value, RuntimeError> {
        let current_db = self.active_db_name().await;
        let is_current = name == current_db;

        if let Some(ref new_name) = req.new_name {
            if new_name != name {
                if is_current {
                    self.switch_database("postgres").await?;
                    let maint_url = self.active_url().await;
                    DatabaseManager::manage_database(
                        &maint_url,
                        name,
                        ManageDatabaseRequest {
                            action: "rename".to_string(),
                            new_name: Some(new_name.clone()),
                            table: None,
                            sql: None,
                            storage_strategy: None,
                            full: None,
                        },
                    )
                    .await?;
                    self.switch_database(new_name).await?;
                } else {
                    let current_url = self.active_url().await;
                    DatabaseManager::manage_database(
                        &current_url,
                        name,
                        ManageDatabaseRequest {
                            action: "rename".to_string(),
                            new_name: Some(new_name.clone()),
                            table: None,
                            sql: None,
                            storage_strategy: None,
                            full: None,
                        },
                    )
                    .await?;
                }
            }
        }

        let target_db = req.new_name.as_deref().unwrap_or(name);

        if req.storage_strategy.is_some() || req.status.is_some() {
            let target_url =
                DatabaseManager::replace_database_name(&self.active_url().await, target_db);
            let pool = DatabaseManager::connect_admin_pool(&target_url, 2).await?;

            sqlx::query(
                r#"
                UPDATE "_bos_sys_info"
                SET "storage_strategy" = COALESCE($1, "storage_strategy"),
                    "status" = COALESCE($2, "status")
                WHERE "id" = 'core';
                "#,
            )
            .bind(req.storage_strategy.as_deref())
            .bind(req.status.as_deref())
            .execute(&pool)
            .await?;

            pool.close().await;
            self.invalidate_storage_strategy_cache().await;
            let pool_ref = self.pool_fast();
            sqlx::query("SELECT pg_notify('bos_meta_channel', '*');")
                .execute(&pool_ref)
                .await?;
        }

        Ok(serde_json::json!({
            "success": true,
            "database": target_db,
            "old_name": name,
            "new_name": req.new_name,
            "storage_strategy": req.storage_strategy,
            "status": req.status,
            "message": format!("Database '{}' updated successfully", target_db)
        }))
    }

    pub async fn update_current_database(
        &self,
        req: UpdateDatabaseRequest,
    ) -> Result<serde_json::Value, RuntimeError> {
        let current_db = self.active_db_name().await;
        self.update_database(&current_db, req).await
    }

    /// Retrieve active storage strategy cached in RAM (invalidated via bos_meta_channel LISTEN/NOTIFY).
    pub async fn get_storage_strategy(&self) -> String {
        if let Some(s) = self.storage_strategy_cache.load_full() {
            return (*s).clone();
        }
        let pool = self.pool_fast();
        let strat: String = sqlx::query_scalar(
            "SELECT storage_strategy FROM \"_bos_sys_info\" WHERE \"id\" = 'core' LIMIT 1",
        )
        .fetch_optional(&pool)
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| "shared_rls".to_string());

        self.storage_strategy_cache
            .store(Some(Arc::new(strat.clone())));
        strat
    }

    pub async fn invalidate_storage_strategy_cache(&self) {
        self.storage_strategy_cache.store(None);
    }

    /// Check if a previous response was cached for the given tenant and idempotency key.
    pub async fn check_idempotency(
        &self,
        tenant_id: Uuid,
        idempotency_key: &str,
    ) -> Result<Option<(axum::http::StatusCode, serde_json::Value)>, RuntimeError> {
        let pool = self.pool_fast();
        let row: Option<(i32, serde_json::Value)> = sqlx::query_as(
            r#"SELECT "response_status", "response_body"
               FROM "_bos_idempotency"
               WHERE "tenant_id" = $1
                 AND "idempotency_key" = $2
                 AND "created_at" >= NOW() - INTERVAL '24 hours'
               LIMIT 1"#,
        )
        .bind(tenant_id)
        .bind(idempotency_key)
        .fetch_optional(&pool)
        .await?;

        if let Some((status_code, body)) = row {
            let status = axum::http::StatusCode::from_u16(status_code as u16)
                .unwrap_or(axum::http::StatusCode::OK);
            return Ok(Some((status, body)));
        }
        Ok(None)
    }

    /// Check cached response for an idempotency key within a 24h TTL and verify payload hash consistency.
    pub async fn check_idempotency_with_hash(
        &self,
        tenant_id: Uuid,
        idempotency_key: &str,
        request_hash: &str,
    ) -> Result<IdempotencyCheck, RuntimeError> {
        let pool = self.pool_fast();
        sqlx::query(
            r#"DELETE FROM "_bos_idempotency"
               WHERE "tenant_id" = $1
                 AND "idempotency_key" = $2
                 AND "created_at" < NOW() - INTERVAL '24 hours'"#,
        )
        .bind(tenant_id)
        .bind(idempotency_key)
        .execute(&pool)
        .await?;

        let row: Option<(String, i32, serde_json::Value)> = sqlx::query_as(
            r#"SELECT "request_hash", "response_status", "response_body"
               FROM "_bos_idempotency"
               WHERE "tenant_id" = $1 AND "idempotency_key" = $2
               LIMIT 1"#,
        )
        .bind(tenant_id)
        .bind(idempotency_key)
        .fetch_optional(&pool)
        .await?;

        if let Some((stored_hash, status_code, body)) = row {
            if !stored_hash.is_empty() && stored_hash != request_hash {
                return Ok(IdempotencyCheck::Conflict);
            }
            if status_code == 102 {
                return Ok(IdempotencyCheck::InProgress);
            }
            let status = axum::http::StatusCode::from_u16(status_code as u16)
                .unwrap_or(axum::http::StatusCode::OK);
            return Ok(IdempotencyCheck::Replay(status, body));
        }
        Ok(IdempotencyCheck::Miss)
    }

    /// Claim an idempotency key inside the caller's own transaction.
    ///
    /// The placeholder row is only visible to other sessions once the business write and the
    /// stored response commit together; a concurrent request with the same key blocks on the
    /// primary key until then (bounded by the session `lock_timeout`) and replays the committed
    /// response, or claims the key itself when the first transaction rolled back.
    pub async fn claim_idempotency_in(
        &self,
        db: &crate::DbSession,
        tenant_id: Uuid,
        idempotency_key: &str,
        request_hash: &str,
    ) -> Result<IdempotencyCheck, RuntimeError> {
        let mut conn = db.conn().await?;
        let res = sqlx::query(
            r#"DELETE FROM "_bos_idempotency"
               WHERE "tenant_id" = $1
                 AND "idempotency_key" = $2
                 AND "created_at" < NOW() - INTERVAL '24 hours'"#,
        )
        .bind(tenant_id)
        .bind(idempotency_key)
        .execute(&mut *conn)
        .await;
        db.track(res)?;

        let res = sqlx::query(
            r#"INSERT INTO "_bos_idempotency" (
                   "tenant_id", "idempotency_key", "request_hash", "response_status", "response_body", "created_at"
               ) VALUES ($1, $2, $3, 102, '{"status":"in_progress"}'::jsonb, NOW())
               ON CONFLICT ("tenant_id", "idempotency_key") DO NOTHING"#,
        )
        .bind(tenant_id)
        .bind(idempotency_key)
        .bind(request_hash)
        .execute(&mut *conn)
        .await;
        if db.track(res)?.rows_affected() > 0 {
            return Ok(IdempotencyCheck::Miss);
        }

        let res: Result<Option<(String, i32, serde_json::Value)>, sqlx::Error> = sqlx::query_as(
            r#"SELECT "request_hash", "response_status", "response_body"
               FROM "_bos_idempotency"
               WHERE "tenant_id" = $1 AND "idempotency_key" = $2"#,
        )
        .bind(tenant_id)
        .bind(idempotency_key)
        .fetch_optional(&mut *conn)
        .await;
        let Some((stored_hash, status_code, body)) = db.track(res)? else {
            return Err(RuntimeError::Internal(format!(
                "Idempotency key '{}' conflicted but no committed row is visible",
                idempotency_key
            )));
        };
        if !stored_hash.is_empty() && stored_hash != request_hash {
            return Ok(IdempotencyCheck::Conflict);
        }
        if status_code == 102 {
            return Ok(IdempotencyCheck::InProgress);
        }
        let status = axum::http::StatusCode::from_u16(status_code as u16).map_err(|_| {
            RuntimeError::Internal(format!(
                "Stored idempotency response for '{}' has invalid status {}",
                idempotency_key, status_code
            ))
        })?;
        Ok(IdempotencyCheck::Replay(status, body))
    }

    /// Store the final response for a key claimed with [`Self::claim_idempotency_in`] in the
    /// same transaction as the business write.
    pub async fn store_idempotency_in(
        &self,
        db: &crate::DbSession,
        tenant_id: Uuid,
        idempotency_key: &str,
        status: axum::http::StatusCode,
        body: &serde_json::Value,
    ) -> Result<(), RuntimeError> {
        let mut conn = db.conn().await?;
        let res = sqlx::query(
            r#"UPDATE "_bos_idempotency"
               SET "response_status" = $3, "response_body" = $4, "created_at" = NOW()
               WHERE "tenant_id" = $1 AND "idempotency_key" = $2 AND "response_status" = 102"#,
        )
        .bind(tenant_id)
        .bind(idempotency_key)
        .bind(status.as_u16() as i32)
        .bind(body)
        .execute(&mut *conn)
        .await;
        if db.track(res)?.rows_affected() != 1 {
            let msg = format!(
                "Idempotency claim for '{}' disappeared before the response was stored",
                idempotency_key
            );
            db.mark_failed(&msg);
            return Err(RuntimeError::Internal(msg));
        }
        Ok(())
    }

    /// Atomically claim an in-flight idempotency key (`response_status = 102`) for 24h.
    pub async fn claim_idempotency_key(
        &self,
        tenant_id: Uuid,
        idempotency_key: &str,
        request_hash: &str,
    ) -> Result<bool, RuntimeError> {
        let pool = self.pool_fast();
        sqlx::query(
            r#"DELETE FROM "_bos_idempotency"
               WHERE "tenant_id" = $1
                 AND "idempotency_key" = $2
                 AND "created_at" < NOW() - INTERVAL '24 hours'"#,
        )
        .bind(tenant_id)
        .bind(idempotency_key)
        .execute(&pool)
        .await?;

        let res = sqlx::query(
            r#"INSERT INTO "_bos_idempotency" (
                   "tenant_id", "idempotency_key", "request_hash", "response_status", "response_body", "created_at"
               ) VALUES ($1, $2, $3, 102, '{"status":"in_progress"}'::jsonb, NOW())
               ON CONFLICT ("tenant_id", "idempotency_key") DO NOTHING"#,
        )
        .bind(tenant_id)
        .bind(idempotency_key)
        .bind(request_hash)
        .execute(&pool)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Release an in-flight (`response_status = 102`) idempotency reservation when a request fails.
    pub async fn release_idempotency_claim(
        &self,
        tenant_id: Uuid,
        idempotency_key: &str,
    ) -> Result<(), RuntimeError> {
        let pool = self.pool_fast();
        sqlx::query(
            r#"DELETE FROM "_bos_idempotency"
               WHERE "tenant_id" = $1
                 AND "idempotency_key" = $2
                 AND "response_status" = 102"#,
        )
        .bind(tenant_id)
        .bind(idempotency_key)
        .execute(&pool)
        .await?;
        Ok(())
    }

    /// Cache a mutation response under the tenant's idempotency key.
    pub async fn save_idempotency(
        &self,
        tenant_id: Uuid,
        idempotency_key: &str,
        request_hash: &str,
        status: axum::http::StatusCode,
        body: &serde_json::Value,
    ) -> Result<(), RuntimeError> {
        let pool = self.pool_fast();
        sqlx::query(
            r#"INSERT INTO "_bos_idempotency" (
                   "tenant_id", "idempotency_key", "request_hash", "response_status", "response_body", "created_at"
               ) VALUES ($1, $2, $3, $4, $5, NOW())
               ON CONFLICT ("tenant_id", "idempotency_key") DO UPDATE SET
                   "request_hash" = EXCLUDED."request_hash",
                   "response_status" = EXCLUDED."response_status",
                   "response_body" = EXCLUDED."response_body",
                   "created_at" = EXCLUDED."created_at"
               WHERE "_bos_idempotency"."response_status" = 102"#,
        )
        .bind(tenant_id)
        .bind(idempotency_key)
        .bind(request_hash)
        .bind(status.as_u16() as i32)
        .bind(body)
        .execute(&pool)
        .await?;
        Ok(())
    }
}
