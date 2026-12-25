#![recursion_limit = "256"]

use sqlx::{PgPool, Row, postgres::PgPoolOptions};

use std::sync::Arc;

use uuid::Uuid;

pub mod detector;

pub mod db_manager;

pub mod db_session;

pub mod schema_sync;

pub mod meta_manager;

pub mod pipelined_pg;

pub mod package_manager;
pub mod package_vault;
pub mod bytecode_cache;
pub mod prepared_statement_registry;
pub mod page_compiler;
pub mod page_artifacts;
mod page_routes;
pub mod page_designer;
pub mod object_designer;

pub mod execution_engine;

pub mod quickjs_engine;

pub mod server;

pub mod auth_guard;

pub mod capability;

pub mod event_engine;

#[cfg(feature = "wasm")]
pub mod wasm_engine;
#[cfg(not(feature = "wasm"))]
#[path = "wasm_engine_stub.rs"]
pub mod wasm_engine;

pub mod procedure_metrics;

pub mod sidecar_host;

pub mod node_config;

pub mod nas_worker;
pub mod audit_log;
pub mod pg_capabilities;
pub mod rules_engine;
mod job_schedule;
pub mod leader;
pub use leader::{LeaderElection, BACKGROUND_LEADER_LOCK, DEFAULT_RENEW_INTERVAL};
pub mod sql_guard;

pub use audit_log::{
    AuditEvent, AuditEventInput, AuditManager, AuditVerificationReport, compute_audit_hash,
};
pub use pg_capabilities::{PgCapabilities, analytical_session_prefix, generate_sift_view_ddl};
pub use rules_engine::{DecisionTable, RulesEngine};

pub mod notification;
pub mod setup_token;
pub mod totp;
pub mod auth_outbox;
pub mod email_client;

pub use notification::{
    Notification, NotificationAction, NotificationHub, NotificationSeverity, NotificationTarget,
};

pub use detector::{DatabaseDetector, DetectedDatabase, ProviderKind};

pub use node_config::{
    break_glass_stamp_path, DatabaseSection, DefaultsSection, EmailSection, NasWorkerSection,
    NetworkSection, NodeConfig, NodeConfigError, NodeRole, NodeSection, SecuritySection, UiSection,
};
pub use email_client::{
    EmailAttachment, EmailConnector, EmailDeliveryReceipt, EmailTlsMode, OutboundEmailRequest,
    ProcessEmailOutboxSummary,
};

pub use nas_worker::{NasWorkerDaemon, NasWorkerHandle};

pub use db_manager::{
    CompanyInfo, ConnectionTestResult, CreateCompanyRequest, CreateDatabaseRequest,
    CreateTenantRequest, DatabaseDetails, DatabaseInfo, DatabaseManager, DropDatabaseQuery,
    ManageDatabaseRequest, SwitchDatabaseRequest, TableStats, TenantInfo, TestConnectionRequest,
    UpdateDatabaseRequest,
};

pub use meta_manager::{
    ApplyTableScriptRequest, ApplyTableScriptResponse, ColumnDefinition, CompileScriptRequest,
    CompileScriptResponse, MetaFieldInfo, MetaManager, MetaObjectDetails, MetaObjectSummary,
    MetaRelationInfo, PackageSummary, RegisterMetaObjectRequest, RegisterPackageRequest,
    RegisterTableExtensionRequest, StateMachineDefinition, SystemProvisionStatus,
};

pub use package_manager::{PackageInstallResult, PackageManager};
pub use bytecode_cache::{BytecodeCache, BytecodePayload};
pub use prepared_statement_registry::PreparedStatementRegistry;
pub use page_artifacts::{PageManifest, PageService, PageServiceConfig, PageServiceError, RefreshReport};
pub use page_compiler::{PageCompilerError, SvelteCompiler};
pub use node_config::PagesSection;

pub mod report_engine;
pub mod report_designer;
pub mod report_routes;
pub mod report_pagination;
pub mod report_renderer;
pub mod report_expr;
pub mod report_pdf_font;

pub use report_engine::{amount_to_words, ReportDataset, ReportEngine, ReportExecutionRequest};
pub use report_pagination::{
    PaginatedDocument, PaginatedPage, PlacedElement, ReportPaginationError, ReportPaginator,
};
pub use report_renderer::{render_excel, render_pdf, render_word};

/// Outcome of a server-side page trigger (`POST /api/v1/pages/{page}/triggers/{trigger}`).
pub use execution_engine::{
    select_procedure_path, ExecScope, ExecutionEngine, ExecutionResult,
};
pub use procedure_metrics::{ProcedurePath, record as record_procedure_path, snapshot as procedure_path_snapshot};
pub use event_engine::{EventRegistry, EventSubscriber};
pub use quickjs_engine::{
    ExecutionLimits, QuickJsEngine, ScriptServices, effective_codeunit_fuel,
};
use quickjs_engine::ScriptCall;
pub use wasm_engine::WasmEngine;
pub use sidecar_host::{SidecarDescriptor, SidecarHost, SidecarStatus};
pub use server::{
    clear_login_rate_limits, create_api_router, create_node_router, get_concurrency_semaphore,
    AppError,
};
pub use db_session::DbSession;
pub use schema_sync::{
    RelationStatus, SchemaSync, SchemaSyncOptions, SchemaSyncReport, SchemaSyncRequest,
};

mod runtime_types;
mod sql_helpers;
mod password;
pub use runtime_types::*;
pub use sql_helpers::{sanitize_identifier, to_snake_case};
#[allow(unused_imports)]
pub(crate) use sql_helpers::{
    bind_json_arg, bind_named_query, cast_literal, evaluate_policy_rule_rows, is_privileged_role,
    named_object_permitted, permission_granted, quote_physical, sql_literal, typed_sql_literal,
    SYSTEM_WRITE_PROTECTED,
};
pub use password::*;
mod engine_session;
mod engine_db;
pub mod kernel_migrations;
pub mod replica_freshness;
mod engine_meta;
mod engine_scripts;
mod first_run_scope;
pub mod engine_security;
pub mod engine_state_machine;
pub mod engine_crud;
pub mod engine_query;
#[cfg(test)]
pub(crate) use engine_query::list_select_projection;

#[derive(Clone, Copy, Default)]
pub(crate) struct PerEntryExpiry;

impl<K, V> moka::Expiry<K, (std::time::Duration, V)> for PerEntryExpiry {
    fn expire_after_create(
        &self,
        _key: &K,
        value: &(std::time::Duration, V),
        _created_at: std::time::Instant,
    ) -> Option<std::time::Duration> {
        Some(value.0)
    }

    fn expire_after_update(
        &self,
        _key: &K,
        value: &(std::time::Duration, V),
        _updated_at: std::time::Instant,
        _duration_until_expiry: Option<std::time::Duration>,
    ) -> Option<std::time::Duration> {
        Some(value.0)
    }
}

pub(crate) fn build_default_meta_cache() -> moka::sync::Cache<String, MetaObjectDetails> {
    moka::sync::Cache::builder().max_capacity(4_096).build()
}

pub(crate) fn build_emergency_sessions_cache()
-> moka::sync::Cache<String, (std::time::Duration, Vec<String>)> {
    moka::sync::Cache::builder()
        .max_capacity(100)
        .expire_after(PerEntryExpiry)
        .build()
}

pub(crate) fn build_session_cache()
-> moka::sync::Cache<String, (std::time::Duration, SessionContext)> {
    moka::sync::Cache::builder()
        .max_capacity(10_000)
        .expire_after(PerEntryExpiry)
        .build()
}

pub(crate) fn build_passkey_challenges_cache() -> moka::sync::Cache<String, String> {
    moka::sync::Cache::builder()
        .max_capacity(2_000)
        .time_to_live(std::time::Duration::from_secs(60))
        .build()
}

pub(crate) fn build_dynamic_policy_cache() -> moka::sync::Cache<String, (Option<bool>, Vec<String>)> {
    moka::sync::Cache::builder()
        .max_capacity(4_096)
        .time_to_live(std::time::Duration::from_secs(15))
        .build()
}

pub(crate) fn build_company_lookup_cache() -> moka::sync::Cache<(Uuid, String), Uuid> {
    moka::sync::Cache::builder()
        .max_capacity(1_024)
        .time_to_live(std::time::Duration::from_secs(60))
        .build()
}

pub(crate) fn build_table_info_cache() -> moka::sync::Cache<String, (String, bool)> {
    moka::sync::Cache::builder()
        .max_capacity(4_096)
        .time_to_live(std::time::Duration::from_secs(120))
        .build()
}

pub(crate) fn build_company_code_cache() -> moka::sync::Cache<Uuid, String> {
    moka::sync::Cache::builder()
        .max_capacity(2_048)
        .time_to_live(std::time::Duration::from_secs(120))
        .build()
}

/// Wait-free snapshot of the active PostgreSQL cluster pools, URLs, and capabilities.
#[derive(Clone)]
pub struct DbClusterState {
    pub pool: PgPool,
    pub owner_pool: Option<PgPool>,
    pub replica_pool: Option<PgPool>,
    pub pipelined_pool: Option<Arc<pipelined_pg::PipelinedPgPool>>,
    pub listen_url: Option<String>,
    pub active_url: String,
    pub pg_capabilities: PgCapabilities,
}

#[derive(Clone)]
pub struct BosEngine {
    pub(crate) db_state: Arc<arc_swap::ArcSwap<DbClusterState>>,
    pub(crate) meta_cache: moka::sync::Cache<String, MetaObjectDetails>,
    pub event_registry: Arc<EventRegistry>,
    pub wasm_engine: Arc<WasmEngine>,
    pub sidecar_host: Arc<SidecarHost>,
    pub notification_hub: Arc<NotificationHub>,
    pub bytecode_cache: Arc<BytecodeCache>,
    pub prepared_statements: Arc<PreparedStatementRegistry>,
    pub(crate) emergency_sessions: moka::sync::Cache<String, (std::time::Duration, Vec<String>)>,
    pub(crate) session_cache: moka::sync::Cache<String, (std::time::Duration, SessionContext)>,
    pub(crate) permission_sets_cache: Arc<arc_swap::ArcSwapOption<Vec<bosc_ir::PermissionSetIR>>>,
    pub(crate) storage_strategy_cache: Arc<arc_swap::ArcSwapOption<String>>,
    pub(crate) dynamic_policy_cache: moka::sync::Cache<String, (Option<bool>, Vec<String>)>,
    pub(crate) security_tables_ready: Arc<std::sync::atomic::AtomicU8>,
    pub(crate) job_tables_ready: Arc<std::sync::atomic::AtomicU8>,
    pub(crate) company_lookup_cache: moka::sync::Cache<(Uuid, String), Uuid>,
    pub(crate) table_info_cache: moka::sync::Cache<String, (String, bool)>,
    pub(crate) company_code_cache: moka::sync::Cache<Uuid, String>,
    pub(crate) default_tenant_cache: Arc<arc_swap::ArcSwapOption<(std::time::Instant, Uuid)>>,
    pub(crate) passkey_challenges: moka::sync::Cache<String, String>,
    pub(crate) pages: Arc<arc_swap::ArcSwapOption<page_artifacts::PageService>>,
    pub audit_manager: Arc<audit_log::AuditManager>,
    pub rules_engine: Arc<RulesEngine>,
    pub(crate) setup_guard: Arc<setup_token::SetupTokenGuard>,
    pub(crate) must_change_pwd_tokens: Arc<dashmap::DashSet<String>>,
    pub(crate) email_config: Arc<arc_swap::ArcSwap<node_config::EmailSection>>,
}

/// Outcome of checking an idempotency key with its request payload digest.
#[derive(Debug)]
pub enum IdempotencyCheck {
    Miss,
    Replay(axum::http::StatusCode, serde_json::Value),
    Conflict,
    InProgress,
}

fn is_missing_database_error(err: &sqlx::Error) -> bool {
    if let Some(pg_err) = err.as_database_error() {
        if pg_err.code().as_deref() == Some("3D000") {
            return true;
        }
    }
    let msg = err.to_string().to_ascii_lowercase();
    msg.contains("3d000") || (msg.contains("database") && msg.contains("does not exist"))
}

impl BosEngine {
    pub(crate) fn configure_pg_connect_options(database_url: &str) -> Result<sqlx::postgres::PgConnectOptions, RuntimeError> {
        use std::str::FromStr;
        use sqlx::ConnectOptions;
        let normalized = database_url
            .replace("@localhost:", "@127.0.0.1:")
            .replace("@localhost/", "@127.0.0.1/");
        let opts = sqlx::postgres::PgConnectOptions::from_str(&normalized)
            .map_err(RuntimeError::DatabaseError)?
            .log_statements(tracing::log::LevelFilter::Debug)
            .log_slow_statements(tracing::log::LevelFilter::Warn, std::time::Duration::from_secs(3));
        Ok(opts)
    }

    pub async fn connect(database_url: &str) -> Result<Self, RuntimeError> {
        let db_cfg = node_config::DatabaseSection {
            url: database_url.to_string(),
            ..Default::default()
        };
        Self::connect_with_config(&db_cfg).await
    }

    pub async fn connect_or_create_db(
        db_config: &node_config::DatabaseSection,
    ) -> Result<Self, RuntimeError> {
        match Self::connect_with_config(db_config).await {
            Ok(engine) => Ok(engine),
            Err(RuntimeError::DatabaseError(ref db_err)) if is_missing_database_error(db_err) => {
                let owner_url = db_config.get_owner_url();
                let db_name = DatabaseManager::extract_database_name(owner_url);
                DatabaseManager::validate_db_name(&db_name)?;
                let maint_url = DatabaseManager::replace_database_name(owner_url, "postgres");
                let maint_opts = Self::configure_pg_connect_options(&maint_url)?;
                let maint_pool = PgPoolOptions::new()
                    .acquire_timeout(std::time::Duration::from_secs(
                        db_config.connection_timeout_seconds.max(5),
                    ))
                    .max_connections(2)
                    .connect_with(maint_opts)
                    .await?;
                let create_sql = format!("CREATE DATABASE \"{}\";", db_name);
                match sqlx::query(&create_sql).execute(&maint_pool).await {
                    Ok(_) => {
                        tracing::info!("Auto-created PostgreSQL database '{}'", db_name);
                    }
                    Err(sqlx::Error::Database(ref pg_err))
                        if pg_err.code().as_deref() == Some("42P04") =>
                    {
                        // Concurrent startup already created the database.
                    }
                    Err(e) => {
                        maint_pool.close().await;
                        return Err(RuntimeError::DatabaseError(e));
                    }
                }
                maint_pool.close().await;

                let target_opts = Self::configure_pg_connect_options(owner_url)?;
                let init_pool = PgPoolOptions::new()
                    .acquire_timeout(std::time::Duration::from_secs(
                        db_config.connection_timeout_seconds.max(5),
                    ))
                    .max_connections(2)
                    .connect_with(target_opts)
                    .await?;
                let _ = sqlx::query("CREATE EXTENSION IF NOT EXISTS \"uuid-ossp\";")
                    .execute(&init_pool)
                    .await;
                let _ = sqlx::query("CREATE EXTENSION IF NOT EXISTS \"pgcrypto\";")
                    .execute(&init_pool)
                    .await;
                let _ = MetaManager::provision_system_kernel(
                    &init_pool,
                    Some(&db_config.storage_strategy),
                )
                .await?;
                init_pool.close().await;

                Self::connect_with_config(db_config).await
            }
            Err(e) => Err(e),
        }
    }

    pub async fn connect_with_config(
        db_config: &node_config::DatabaseSection,
    ) -> Result<Self, RuntimeError> {
        let app_url = db_config.get_app_url();
        let owner_url = db_config.get_owner_url();
        let is_distinct_owner = owner_url != app_url;

        let owner_pool = if is_distinct_owner {
            let owner_opts = Self::configure_pg_connect_options(owner_url)?;
            let opool = PgPoolOptions::new()
                .acquire_timeout(std::time::Duration::from_secs(db_config.connection_timeout_seconds))
                .min_connections(1)
                .max_connections(5)
                .idle_timeout(std::time::Duration::from_secs(db_config.idle_timeout_seconds))
                .connect_with(owner_opts)
                .await?;
            Some(opool)
        } else {
            None
        };

        let replica_url = db_config.replica_url.as_deref();
        let replica_pool = if let Some(r_url) = replica_url {
            let r_url = r_url.trim();
            if !r_url.is_empty() && r_url != app_url {
                let r_opts = Self::configure_pg_connect_options(r_url)?;
                let rpool = PgPoolOptions::new()
                    .acquire_timeout(std::time::Duration::from_secs(db_config.connection_timeout_seconds))
                    .min_connections(db_config.min_pool_size)
                    .max_connections(db_config.max_pool_size)
                    .idle_timeout(std::time::Duration::from_secs(db_config.idle_timeout_seconds))
                    .max_lifetime(std::time::Duration::from_secs(db_config.max_lifetime_seconds))
                    .connect_with(r_opts)
                    .await?;
                Some(rpool)
            } else {
                None
            }
        } else {
            None
        };

        // Migrations and role management run via migration pool
        if let Some(ref opool) = owner_pool {
            let has_storage_col: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM information_schema.columns WHERE table_name = '_bos_sys_info' AND column_name = 'storage_strategy')"
            )
            .fetch_one(opool)
            .await
            .unwrap_or(true);

            if !has_storage_col {
                sqlx::query(
                    "ALTER TABLE IF EXISTS \"_bos_sys_info\" ADD COLUMN IF NOT EXISTS \"storage_strategy\" VARCHAR(50) NOT NULL DEFAULT 'shared_rls';"
                )
                .execute(opool)
                .await?;
            }

            let _ = Self::run_kernel_migrations(opool).await?;

            // Ensure app role permissions on schema public
            sqlx::query(r#"
                DO $$
                BEGIN
                    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'bos_app') THEN
                        GRANT USAGE, CREATE ON SCHEMA public TO bos_app;
                        GRANT ALL PRIVILEGES ON ALL TABLES IN SCHEMA public TO bos_app;
                        GRANT ALL PRIVILEGES ON ALL SEQUENCES IN SCHEMA public TO bos_app;
                        ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT ALL ON TABLES TO bos_app;
                        ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT ALL ON SEQUENCES TO bos_app;
                    END IF;
                EXCEPTION WHEN OTHERS THEN
                    NULL;
                END $$;
            "#).execute(opool).await?;
        }

        let connect_opts = Self::configure_pg_connect_options(app_url)?;
        let pool = {
            let mut connected = None;
            let mut last_err = None;
            for attempt in 0..5 {
                match PgPoolOptions::new()
                    .acquire_timeout(std::time::Duration::from_secs(db_config.connection_timeout_seconds))
                    .min_connections(db_config.min_pool_size)
                    .max_connections(db_config.max_pool_size)
                    .idle_timeout(std::time::Duration::from_secs(db_config.idle_timeout_seconds))
                    .max_lifetime(std::time::Duration::from_secs(db_config.max_lifetime_seconds))
                    .connect_with(connect_opts.clone())
                    .await
                {
                    Ok(pool) => {
                        connected = Some(pool);
                        break;
                    }
                    Err(err) => {
                        last_err = Some(err);
                        if attempt < 4 {
                            tokio::time::sleep(std::time::Duration::from_millis(200 * (attempt as u64 + 1))).await;
                        }
                    }
                }
            }
            connected.ok_or_else(|| match last_err {
                Some(err) => RuntimeError::DatabaseError(err),
                None => RuntimeError::Internal(
                    "database connect failed without a recorded sqlx error".to_string(),
                ),
            })?
        };

        if owner_pool.is_none() {
            let has_storage_col: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM information_schema.columns WHERE table_name = '_bos_sys_info' AND column_name = 'storage_strategy')"
            )
            .fetch_one(&pool)
            .await
            .unwrap_or(true);

            if !has_storage_col {
                sqlx::query(
                    "ALTER TABLE IF EXISTS \"_bos_sys_info\" ADD COLUMN IF NOT EXISTS \"storage_strategy\" VARCHAR(50) NOT NULL DEFAULT 'shared_rls';"
                )
                .execute(&pool)
                .await?;
            }

            let _ = Self::run_kernel_migrations(&pool).await?;
        }

        let is_prod = std::env::var("BOS_ENV").map(|v| v.eq_ignore_ascii_case("production")).unwrap_or(false)
            || std::env::var("NODE_ENV").map(|v| v.eq_ignore_ascii_case("production")).unwrap_or(false);
        if is_prod {
            let is_super: bool = sqlx::query_scalar("SELECT rolsuper FROM pg_roles WHERE rolname = current_user")
                .fetch_one(&pool)
                .await
                .unwrap_or(false);
            if is_super {
                return Err(RuntimeError::SecurityError(
                    "Production profile (BOS_ENV=production) refuses connecting application request pool with a PostgreSQL superuser role. Current role has rolsuper=true. Connect using a dedicated non-superuser role (e.g. 'bos_app' with NOSUPERUSER and NOBYPASSRLS).".to_string()
                ));
            }
        }

        let meta_cache = build_default_meta_cache();
        let permission_sets_cache = Arc::new(arc_swap::ArcSwapOption::empty());
        let storage_strategy_cache = Arc::new(arc_swap::ArcSwapOption::empty());

        let configured_listen_url = db_config
            .listen_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                std::env::var("BOS_DATABASE_LISTEN_URL")
                    .or_else(|_| std::env::var("DATABASE_LISTEN_URL"))
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            });

        let event_pool = owner_pool.as_ref().unwrap_or(&pool);
        let event_registry = Arc::new(
            EventRegistry::load_from_db(event_pool)
                .await?,
        );

        let wasm_engine = Arc::new(WasmEngine::new()?);

        let sidecar_host = Arc::new(SidecarHost::new());

        let bytecode_cache = Arc::new(BytecodeCache::new());
        let _ = bytecode_cache.load_from_dir(std::path::Path::new("dist/packages"));
        let _ = bytecode_cache.load_from_dir(std::path::Path::new("../../dist/packages"));

        let prepared_statements = Arc::new(PreparedStatementRegistry::new());
        let _ = prepared_statements.load_from_dir(std::path::Path::new("dist/packages"));
        let _ = prepared_statements.load_from_dir(std::path::Path::new("../../dist/packages"));

        let pipelined_pool = match pipelined_pg::PipelinedPgPool::new(app_url, db_config.max_pool_size.max(4) as usize) {
            Ok(p) => Some(Arc::new(p)),
            Err(err) => {
                tracing::warn!("Failed to initialize pipelined PostgreSQL pool: {err}");
                None
            }
        };

        let pg_capabilities = PgCapabilities::probe(&pool).await;
        let rules_engine = Arc::new(RulesEngine::new());
        let db_state = Arc::new(arc_swap::ArcSwap::from_pointee(DbClusterState {
            pool,
            owner_pool,
            replica_pool,
            pipelined_pool,
            listen_url: configured_listen_url,
            active_url: app_url.to_string(),
            pg_capabilities,
        }));

        let engine = Self {
            db_state,
            meta_cache,
            event_registry,
            wasm_engine,
            sidecar_host,
            notification_hub: Arc::new(NotificationHub::default_hub()),
            bytecode_cache,
            prepared_statements,
            emergency_sessions: build_emergency_sessions_cache(),
            session_cache: build_session_cache(),
            permission_sets_cache,
            storage_strategy_cache,
            dynamic_policy_cache: build_dynamic_policy_cache(),
            security_tables_ready: Arc::new(std::sync::atomic::AtomicU8::new(0)),
            job_tables_ready: Arc::new(std::sync::atomic::AtomicU8::new(0)),
            company_lookup_cache: build_company_lookup_cache(),
            table_info_cache: build_table_info_cache(),
            company_code_cache: build_company_code_cache(),
            default_tenant_cache: Arc::new(arc_swap::ArcSwapOption::empty()),
            passkey_challenges: build_passkey_challenges_cache(),
            pages: Arc::new(arc_swap::ArcSwapOption::empty()),
            audit_manager: Arc::new(audit_log::AuditManager::new()),
            rules_engine,
            setup_guard: Arc::new(setup_token::SetupTokenGuard::new()),
            must_change_pwd_tokens: Arc::new(dashmap::DashSet::new()),
            email_config: Arc::new(arc_swap::ArcSwap::from_pointee({
                let mut cfg = node_config::EmailSection::default();
                let mut node = node_config::NodeConfig::default();
                node.email = cfg;
                node.apply_email_env_overrides();
                cfg = node.email;
                cfg
            })),
        };

        // Single consolidated PostgreSQL LISTEN/NOTIFY multiplexer per BosEngine.
        let listener_engine = engine.clone();
        tokio::spawn(async move {
            listener_engine.listen_for_runtime_events().await;
        });

        // Background Wasmtime epoch preemption ticker (100ms) and out-of-band sidecar health refresher (15s).
        engine
            .wasm_engine
            .start_epoch_ticker(std::time::Duration::from_millis(100));
        engine
            .sidecar_host
            .start_health_monitor(std::time::Duration::from_secs(15));

        Ok(engine)
    }

    /// Create a detached BosEngine instance for testing offline runtime capabilities.
    pub fn test_engine() -> Result<Self, RuntimeError> {
        use std::str::FromStr;
        let opts = sqlx::postgres::PgConnectOptions::from_str("postgres://127.0.0.1:5432/bos_detached")
            .map_err(RuntimeError::DatabaseError)?;
        let pool = sqlx::postgres::PgPoolOptions::new().connect_lazy_with(opts);
        let meta_cache = build_default_meta_cache();
        let event_registry = Arc::new(EventRegistry::new());
        let wasm_engine = Arc::new(WasmEngine::new()?);
        let sidecar_host = Arc::new(SidecarHost::new());
        let bytecode_cache = Arc::new(BytecodeCache::new());
        let prepared_statements = Arc::new(PreparedStatementRegistry::new());
        Ok(Self {
            db_state: Arc::new(arc_swap::ArcSwap::from_pointee(DbClusterState {
                pool,
                owner_pool: None,
                replica_pool: None,
                pipelined_pool: None,
                listen_url: None,
                active_url: "postgres://127.0.0.1:5432/bos_detached".to_string(),
                pg_capabilities: PgCapabilities::default(),
            })),
            meta_cache,
            event_registry,
            wasm_engine,
            sidecar_host,
            notification_hub: Arc::new(NotificationHub::default_hub()),
            bytecode_cache,
            prepared_statements,
            emergency_sessions: build_emergency_sessions_cache(),
            session_cache: build_session_cache(),
            permission_sets_cache: Arc::new(arc_swap::ArcSwapOption::empty()),
            storage_strategy_cache: Arc::new(arc_swap::ArcSwapOption::empty()),
            dynamic_policy_cache: build_dynamic_policy_cache(),
            security_tables_ready: Arc::new(std::sync::atomic::AtomicU8::new(0)),
            job_tables_ready: Arc::new(std::sync::atomic::AtomicU8::new(0)),
            company_lookup_cache: build_company_lookup_cache(),
            table_info_cache: build_table_info_cache(),
            company_code_cache: build_company_code_cache(),
            default_tenant_cache: Arc::new(arc_swap::ArcSwapOption::empty()),
            passkey_challenges: build_passkey_challenges_cache(),
            pages: Arc::new(arc_swap::ArcSwapOption::empty()),
            audit_manager: Arc::new(audit_log::AuditManager::new()),
            rules_engine: Arc::new(RulesEngine::new()),
            setup_guard: Arc::new(setup_token::SetupTokenGuard::new()),
            must_change_pwd_tokens: Arc::new(dashmap::DashSet::new()),
            email_config: Arc::new(arc_swap::ArcSwap::from_pointee(node_config::EmailSection::default())),
        })
    }

    pub fn set_email_config(&self, cfg: node_config::EmailSection) {
        self.email_config.store(Arc::new(cfg));
    }

    pub fn email_config(&self) -> Arc<node_config::EmailSection> {
        self.email_config.load_full()
    }

    pub async fn process_email_outbox_batch(
        &self,
        batch_size: i64,
        tenant_filter: Option<Uuid>,
    ) -> Result<email_client::ProcessEmailOutboxSummary, RuntimeError> {
        let pool = self.get_owner_pool().await;
        let cfg = self.email_config();
        email_client::process_outbox_batch(&pool, batch_size, tenant_filter, &cfg).await
    }

    pub async fn send_test_email(
        &self,
        ctx: &SessionContext,
        account_id: Option<&str>,
        recipient: &str,
    ) -> Result<email_client::EmailDeliveryReceipt, RuntimeError> {
        let clean_to = email_client::validate_email_address(recipient)?.to_string();
        let pool = self.get_owner_pool().await;
        let cfg = self.email_config();
        let account = email_client::resolve_account_for_delivery(
            &pool,
            ctx.tenant_id,
            account_id,
            "Default",
            &cfg,
        )
        .await?;

        let req = email_client::OutboundEmailRequest {
            to: vec![clean_to],
            cc: Vec::new(),
            bcc: Vec::new(),
            reply_to: None,
            from_name: None,
            subject: "BOS Enterprise Email Configuration Test".to_string(),
            text_body: Some(format!(
                "This is a verification email from BOS Enterprise using account '{}' ({}).",
                account.account_id,
                account.connector.as_str()
            )),
            html_body: Some(format!(
                "<p>This is a verification email from <strong>BOS Enterprise</strong> using account <code>{}</code> (<code>{}</code>).</p>",
                account.account_id,
                account.connector.as_str()
            )),
            scenario: "SystemNotification".to_string(),
            account_id: Some(account.account_id.clone()),
            template_code: None,
            priority: "High".to_string(),
            attachments: Vec::new(),
            headers: std::collections::BTreeMap::new(),
            idempotency_key: None,
            correlation_id: None,
            queued_by: Some(ctx.user_id.to_string()),
        };

        let result = email_client::deliver_message(&account, &req, ctx.tenant_id, Uuid::now_v7()).await;
        let status_text = match &result {
            Ok(receipt) => format!("OK ({}, {}ms)", receipt.transport, receipt.latency_ms),
            Err(err) => {
                let mut msg = err.to_string();
                if let Some(ref pwd) = account.smtp_password {
                    if !pwd.is_empty() {
                        msg = msg.replace(pwd, "[REDACTED]");
                    }
                }
                if let Some(ref key) = account.api_key {
                    if !key.is_empty() {
                        msg = msg.replace(key, "[REDACTED]");
                    }
                }
                let truncated: String = msg.chars().take(240).collect();
                format!("FAILED: {truncated}")
            }
        };

        let has_account_table: bool =
            sqlx::query_scalar(r#"SELECT to_regclass('public."email_account"') IS NOT NULL"#)
                .fetch_one(&pool)
                .await
                .unwrap_or(false);
        if has_account_table && account.account_id != "NODE_DEFAULT" {
            sqlx::query(
                r#"
                UPDATE "email_account"
                SET "last_tested_at" = NOW(), "last_test_status" = $2, "_updated_at" = NOW()
                WHERE LOWER("account_id") = LOWER($1)
                  AND ("_tenant_id" = $3 OR $3 = '00000000-0000-0000-0000-000000000000'::uuid)
                "#,
            )
            .bind(&account.account_id)
            .bind(&status_text)
            .bind(ctx.tenant_id)
            .execute(&pool)
            .await
            .map_err(RuntimeError::DatabaseError)?;
        }

        result
    }

    pub fn setup_guard(&self) -> &setup_token::SetupTokenGuard {
        &self.setup_guard
    }

    /// Issue a one-time setup token and persist its hash when `_bos_sys_info` exists.
    pub async fn issue_setup_token(
        &self,
        ttl: std::time::Duration,
    ) -> Result<String, RuntimeError> {
        let pool = self.get_owner_pool().await;
        if setup_token::is_claimed_in_db(&pool).await {
            self.setup_guard.seal();
            return Err(RuntimeError::SecurityError(
                "Workspace setup is already claimed; refusing to issue a new setup token."
                    .to_string(),
            ));
        }
        let _ = setup_token::hydrate_from_db(&pool, &self.setup_guard).await;
        if !self.setup_guard.requires_token() {
            return Err(RuntimeError::SecurityError(
                "Workspace setup is already sealed; refusing to issue a new setup token."
                    .to_string(),
            ));
        }
        let token = self.setup_guard.issue(ttl);
        if let Err(e) = setup_token::persist_issued_token(&pool, &self.setup_guard, ttl).await {
            tracing::warn!("setup token durable persist failed (in-memory token still valid): {e}");
        }
        Ok(token)
    }

    /// Reload durable setup claim / token hash from `_bos_sys_info` into the in-memory guard.
    pub async fn hydrate_setup_guard_from_db(&self) {
        let pool = self.get_owner_pool().await;
        if let Err(e) = setup_token::hydrate_from_db(&pool, &self.setup_guard).await {
            tracing::debug!("setup guard hydrate skipped: {e}");
        }
    }

    /// Authorize a setup token after hydrating durable state (multi-process / restart safe).
    pub async fn authorize_setup_token(
        &self,
        candidate: &str,
    ) -> Result<(), setup_token::SetupDenial> {
        self.hydrate_setup_guard_from_db().await;
        self.setup_guard.authorize(candidate)
    }

    /// Consume setup token in memory and mark claimed in `_bos_sys_info`.
    pub async fn consume_setup_token(&self, candidate: &str) -> bool {
        self.hydrate_setup_guard_from_db().await;
        if !self.setup_guard.consume(candidate) {
            // Token may already be valid only in DB after another process issued it —
            // verify via authorize then force seal+persist if hash matches memory after hydrate.
            return false;
        }
        let pool = self.get_owner_pool().await;
        if let Err(e) = setup_token::persist_claim(&pool).await {
            tracing::warn!("setup claim durable persist failed after consume: {e}");
        }
        true
    }

    /// Seal setup after headless `bosc setup` (no token consume).
    pub async fn seal_setup_claim(&self) {
        self.setup_guard.seal();
        let pool = self.get_owner_pool().await;
        if let Err(e) = setup_token::persist_claim(&pool).await {
            tracing::warn!("setup claim durable persist failed after seal: {e}");
        }
    }

    pub(crate) async fn invalidate_security_and_lookup_caches(&self) {
        self.dynamic_policy_cache.invalidate_all();
        self.security_tables_ready
            .store(0, std::sync::atomic::Ordering::Release);
        self.job_tables_ready
            .store(0, std::sync::atomic::Ordering::Release);
        self.company_lookup_cache.invalidate_all();
        self.table_info_cache.invalidate_all();
        self.company_code_cache.invalidate_all();
        self.default_tenant_cache.store(None);
    }

    pub fn db_state(&self) -> arc_swap::Guard<Arc<DbClusterState>> {
        self.db_state.load()
    }

    pub fn pool_fast(&self) -> PgPool {
        self.db_state.load().pool.clone()
    }

    /// Replica pool when its replay lag is within `replica_max_lag_ms`, otherwise the primary.
    pub fn read_pool_fast(&self) -> PgPool {
        let state = self.db_state.load();
        match state.replica_pool.as_ref() {
            Some(replica) if replica_freshness::replica_is_fresh(replica) => replica.clone(),
            _ => state.pool.clone(),
        }
    }

    pub async fn pool(&self) -> PgPool {
        self.pool_fast()
    }

    pub async fn get_owner_pool(&self) -> PgPool {
        let state = self.db_state.load();
        state.owner_pool.as_ref().unwrap_or(&state.pool).clone()
    }

    /// True when a separate owner connection is configured. That connection is the one
    /// that can update a session row hidden by row security.
    pub async fn has_owner_pool(&self) -> bool {
        self.db_state.load().owner_pool.is_some()
    }

    /// Access the pipelined PostgreSQL connection pool
    pub async fn pipelined_pool(&self) -> Option<Arc<pipelined_pg::PipelinedPgPool>> {
        self.db_state.load().pipelined_pool.clone()
    }

    /// Execute a batch of queries in a single pipelined transaction
    pub async fn execute_pipelined_batch(
        &self,
        ctx: &SessionContext,
        queries: &[pipelined_pg::PipelinedQuery],
    ) -> Result<Vec<serde_json::Value>, RuntimeError> {
        if let Some(pool) = self.pipelined_pool().await {
            pool.execute_pipelined_batch(ctx, queries).await
        } else {
            Err(RuntimeError::Internal("Pipelined pool unavailable".to_string()))
        }
    }

    /// Access detected PostgreSQL cluster capabilities (PG 18 Async I/O, pg_ivm, pg_duckdb).
    pub async fn pg_capabilities(&self) -> PgCapabilities {
        self.db_state.load().pg_capabilities.clone()
    }

    /// Execute a raw query and stream JSON directly from PostgreSQL
    pub async fn query_json_raw(
        &self,
        ctx: &SessionContext,
        inner_sql: &str,
        params: &[pipelined_pg::SqlParam],
    ) -> Result<String, RuntimeError> {
        if let Some(pool) = self.pipelined_pool().await {
            pool.query_json_raw(ctx, inner_sql, params).await
        } else {
            Err(RuntimeError::Internal("Pipelined pool unavailable".to_string()))
        }
    }

    pub async fn replica_pool(&self) -> Option<PgPool> {
        self.db_state.load().replica_pool.clone()
    }

    /// Read pool: routes list and report queries to the read replica pool if configured,
    /// otherwise falls back to the application primary pool.
    pub async fn read_pool(&self) -> PgPool {
        self.read_pool_fast()
    }

    pub async fn active_url(&self) -> String {
        self.db_state.load().active_url.clone()
    }

    pub async fn active_db_name(&self) -> String {
        let url = self.active_url().await;

        DatabaseManager::extract_database_name(&url)
    }

    /// Register an active emergency Super Admin session with a TTL.
    /// Broadcast a notification locally and publish to PostgreSQL NOTIFY for multi-node scale (I03).
    pub async fn broadcast_notification(&self, notification: crate::Notification) {
        self.notification_hub.broadcast_local(notification.clone()).await;
        let pool = self.pool_fast();
        if let Ok(json) = serde_json::to_string(&notification) {
            if let Err(e) = sqlx::query("SELECT pg_notify('bos_notifications', $1)")
                .bind(&json)
                .execute(&pool)
                .await {
                tracing::debug!("Could not publish notification to pg_notify: {e}");
            }
        }
    }

    /// Retrieve parsed permission sets cached in RAM (invalidated via bos_meta_channel LISTEN/NOTIFY)
    pub async fn get_cached_permission_sets(&self) -> Result<Vec<bosc_ir::PermissionSetIR>, RuntimeError> {
        if let Some(sets) = self.permission_sets_cache.load_full() {
            return Ok((*sets).clone());
        }
        let psets = self.list_meta_objects(Some("permissionset")).await?;
        let mut parsed_sets = Vec::new();
        for ps_summary in psets {
            // A permission set may share a name with a table (USER and the User table).
            // get_meta_object prefers tables, so parse the permission-set row itself.
            let definition = match ps_summary.definition {
                Some(definition) => definition,
                None => match self.get_meta_object(&ps_summary.object_name).await? {
                    Some(details) => details.definition,
                    None => continue,
                },
            };
            if let Ok(ps_ir) = serde_json::from_value::<bosc_ir::PermissionSetIR>(definition) {
                parsed_sets.push(ps_ir);
            }
        }
        self.permission_sets_cache
            .store(Some(Arc::new(parsed_sets.clone())));
        Ok(parsed_sets)
    }

    /// Enqueue a job into the background asynchronous job queue
    pub async fn enqueue_job(
        &self,
        ctx: &SessionContext,
        job_type: &str,
        codeunit_name: &str,
        method_name: &str,
        payload: serde_json::Value,
        chunk_size: usize,
        idempotency_key: Option<String>,
    ) -> Result<Uuid, RuntimeError> {
        // Enforce tenant context for non-platform jobs
        if ctx.tenant_id.is_nil() && job_type != "outbox" && job_type != "system" {
            return Err(RuntimeError::SecurityError(
                "Background jobs must be associated with an authenticated tenant context.".to_string(),
            ));
        }

        if codeunit_name.eq_ignore_ascii_case("AuthManager")
            && matches!(
                method_name.trim().to_ascii_lowercase().as_str(),
                "authenticate"
                    | "passkeyauthenticate"
                    | "completepasskeylogin"
                    | "completeoidclogin"
                    | "mintverifiedsession"
            )
        {
            return Err(RuntimeError::SecurityError(
                "This authentication procedure cannot be queued.".to_string(),
            ));
        }

        // Verify permission: non-superusers cannot enqueue privileged admin codeunits (e.g. AuthManager)
        let is_super = crate::capability::is_superuser_roles(&ctx.roles)
            || ctx.roles.iter().any(|r| r.trim().eq_ignore_ascii_case("admin"));
        if !is_super && (codeunit_name.eq_ignore_ascii_case("AuthManager") || codeunit_name.starts_with('_')) {
            return Err(RuntimeError::SecurityError(format!(
                "Forbidden: role '{:?}' cannot enqueue execution of privileged codeunit '{}'.",
                ctx.roles, codeunit_name
            )));
        }
        match self.check_permission(ctx, codeunit_name, "Execute").await? {
            true => {}
            false => {
                return Err(RuntimeError::SecurityError(format!(
                    "Missing Execute permission on {codeunit_name}"
                )));
            }
        }

        let pool = self.pool().await;
        let job_id = Uuid::now_v7();
        let roles_val = serde_json::to_value(&ctx.roles).unwrap_or(serde_json::json!([]));

        let insert_query = r#"
            INSERT INTO "_bos_job_queue" (
                "job_id", "tenant_id", "company_id", "user_id", "roles", "idempotency_key",
                "job_type", "codeunit_name", "method_name", "payload", "chunk_size", "status"
            ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, 'ready');
        "#;

        sqlx::query(insert_query)
            .bind(job_id)
            .bind(ctx.tenant_id)
            .bind(ctx.company_id)
            .bind(ctx.user_id)
            .bind(roles_val)
            .bind(idempotency_key)
            .bind(job_type)
            .bind(codeunit_name)
            .bind(method_name)
            .bind(payload)
            .bind(chunk_size as i32)
            .execute(&pool)
            .await?;

        Ok(job_id)
    }

    /// Process next ready job from the background job queue
    pub async fn execute_next_job(
        &self,
        _worker_ctx: Option<&SessionContext>,
    ) -> Result<Option<Uuid>, RuntimeError> {
        let pool = self.pool().await;
        let lease_secs: i64 = std::env::var("BOS_JOB_LEASE_SECS")
            .ok()
            .and_then(|v| v.parse().ok())
            .filter(|v| *v > 0)
            .unwrap_or(300);
        let worker_id = format!(
            "{}:{}",
            std::env::var("BOS_NODE_NAME")
                .or_else(|_| std::env::var("HOSTNAME"))
                .unwrap_or_else(|_| "bos".to_string()),
            std::process::id()
        );

        let tenant_filter = match _worker_ctx {
            Some(ctx) if !is_privileged_role(&ctx.roles) => Some(ctx.tenant_id),
            _ => None,
        };

        let claim_query = r#"
            UPDATE "_bos_job_queue"
            SET "status" = 'running',
                "started_at" = NOW(),
                "attempts" = "attempts" + 1,
                "lease_until" = NOW() + ($2::text || ' seconds')::interval,
                "leased_by" = $3
            WHERE "job_id" = (
                SELECT "job_id" FROM "_bos_job_queue"
                WHERE "status" = 'ready'
                  AND ($1::uuid IS NULL OR "tenant_id" = $1)
                  AND "attempts" < COALESCE("max_attempts", 3)
                ORDER BY "created_at" ASC
                FOR UPDATE SKIP LOCKED
                LIMIT 1
            )
            RETURNING "job_id", "tenant_id", "company_id", "user_id", "roles", "job_type",
                      "codeunit_name", "method_name", "payload", "attempts", "max_attempts";
        "#;

        let row_opt = sqlx::query(claim_query)
            .bind(tenant_filter)
            .bind(lease_secs.to_string())
            .bind(&worker_id)
            .fetch_optional(&pool)
            .await?;
        let row = match row_opt {
            Some(r) => r,
            None => return Ok(None),
        };

        let job_id: Uuid = row.try_get("job_id")?;
        let cu_name: String = row.try_get("codeunit_name")?;
        let method: String = row.try_get("method_name")?;
        let payload: serde_json::Value = row.try_get("payload")?;
        let job_type: String = row.try_get("job_type")?;
        let attempts: i32 = row.try_get("attempts").unwrap_or(1);
        let max_attempts: i32 = row.try_get("max_attempts").unwrap_or(3);

        let tenant_id = row.try_get::<Option<Uuid>, _>("tenant_id")?.unwrap_or_else(Uuid::nil);
        let company_id = row.try_get::<Option<Uuid>, _>("company_id")?.unwrap_or_else(Uuid::nil);
        let user_id = row.try_get::<Option<Uuid>, _>("user_id")?.unwrap_or_else(Uuid::nil);
        let roles: Vec<String> = row
            .try_get::<Option<serde_json::Value>, _>("roles")?
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();

        if tenant_id.is_nil()
            && job_type != "outbox"
            && job_type != "system"
            && job_type != "scheduled"
        {
            let err_msg = "Background job rejected: non-platform job missing required tenant context.";
            self.fail_job(&pool, job_id, err_msg, attempts, max_attempts).await?;
            return Err(RuntimeError::SecurityError(err_msg.to_string()));
        }

        let job_ctx = SessionContext {
            tenant_id,
            company_id,
            user_id,
            roles,
        };

        match self.check_permission(&job_ctx, &cu_name, "Execute").await {
            Ok(true) => {}
            Ok(false) => {
                let err_msg = format!("Missing Execute permission on {cu_name}");
                self.fail_job(&pool, job_id, &err_msg, attempts, max_attempts)
                    .await?;
                return Ok(Some(job_id));
            }
            Err(e) => {
                self.fail_job(
                    &pool,
                    job_id,
                    "The request could not be completed.",
                    attempts,
                    max_attempts,
                )
                .await?;
                return Err(e);
            }
        }

        let scope = self.begin_scope(&job_ctx).await?;

        let work = async {
            ExecutionEngine::execute_procedure_in(&scope, &cu_name, &method, payload).await?;

            let mut conn = scope.db.conn().await?;

            let res = sqlx::query(
                r#"UPDATE "_bos_job_queue"
                   SET "status" = 'completed', "completed_at" = NOW(),
                       "error_message" = NULL, "lease_until" = NULL, "leased_by" = NULL
                   WHERE "job_id" = $1"#,
            )
            .bind(job_id)
            .execute(&mut *conn)
            .await;

            scope.db.track(res).map(|_| ())
        }
        .await;

        if let Err(e) = scope.db.finish(work).await {
            self.fail_job(&pool, job_id, &e.to_string(), attempts, max_attempts)
                .await?;
        }

        Ok(Some(job_id))
    }

    async fn fail_job(
        &self,
        pool: &PgPool,
        job_id: Uuid,
        err_msg: &str,
        attempts: i32,
        max_attempts: i32,
    ) -> Result<(), RuntimeError> {
        // Retryable failures go back to `ready`; exhausted attempts land in the `dead` DLQ.
        let (status, completed) = if attempts >= max_attempts {
            ("dead", true)
        } else {
            ("ready", false)
        };
        sqlx::query(
            r#"UPDATE "_bos_job_queue"
               SET "status" = $1, "error_message" = $2,
                   "completed_at" = CASE WHEN $4 THEN NOW() ELSE NULL END,
                   "lease_until" = NULL, "leased_by" = NULL
               WHERE "job_id" = $3"#,
        )
        .bind(status)
        .bind(err_msg)
        .bind(job_id)
        .bind(completed)
        .execute(pool)
        .await?;
        Ok(())
    }

    /// Reclaim jobs whose lease expired so another worker can retry them.
    /// Leader-only; returns the number of rows reset to `ready` (or moved to `dead`).
    pub async fn reap_expired_job_leases(&self) -> Result<u64, RuntimeError> {
        if !crate::leader::is_background_leader() {
            return Ok(0);
        }
        let pool = self.pool().await;
        let result = sqlx::query(
            r#"
            WITH expired AS (
                SELECT "job_id", "attempts", COALESCE("max_attempts", 3) AS "max_attempts"
                FROM "_bos_job_queue"
                WHERE "status" = 'running'
                  AND "lease_until" IS NOT NULL
                  AND "lease_until" < NOW()
                FOR UPDATE SKIP LOCKED
            )
            UPDATE "_bos_job_queue" q
            SET "status" = CASE
                    WHEN e."attempts" >= e."max_attempts" THEN 'dead'
                    ELSE 'ready'
                END,
                "error_message" = CASE
                    WHEN e."attempts" >= e."max_attempts" THEN 'lease expired; max attempts reached'
                    ELSE COALESCE(q."error_message", 'lease expired; requeued')
                END,
                "lease_until" = NULL,
                "leased_by" = NULL,
                "completed_at" = CASE
                    WHEN e."attempts" >= e."max_attempts" THEN NOW()
                    ELSE NULL
                END
            FROM expired e
            WHERE q."job_id" = e."job_id"
            "#,
        )
        .execute(&pool)
        .await?;
        Ok(result.rows_affected())
    }

    /// Leader-only scheduled verification of every audit stream head.
    pub async fn verify_audit_chains_tick(&self) -> Result<(), RuntimeError> {
        if !crate::leader::is_background_leader() {
            return Ok(());
        }
        let pool = self.pool().await;
        let streams: Vec<(Option<Uuid>,)> = sqlx::query_as(
            r#"SELECT DISTINCT "tenant_id" FROM "_bos_audit_log"
               UNION
               SELECT CASE WHEN "stream_id" = '00000000-0000-0000-0000-000000000000'::uuid
                           THEN NULL ELSE "stream_id" END
               FROM "_bos_audit_chain_head""#,
        )
        .fetch_all(&pool)
        .await
        .unwrap_or_default();
        for (tenant_id,) in streams {
            let report = self.audit_manager.verify_chain(&pool, tenant_id).await?;
            if !report.is_valid {
                tracing::error!(
                    target: "bos::audit",
                    tenant = ?tenant_id,
                    total = report.total_events,
                    valid = report.valid_events,
                    error = ?report.error,
                    "audit chain verification failed"
                );
                continue;
            }
            if let Err(e) = self
                .audit_manager
                .publish_external_anchor(&pool, tenant_id)
                .await
            {
                tracing::warn!(target: "bos::audit", error = %e, "external audit anchor publish failed");
            }
        }
        Ok(())
    }

    /// Execute the business logic test suite. Everything the tests write is rolled back:

    /// each test to its own savepoint, and the whole run's transaction at the end.

    pub async fn run_tests(
        &self,

        codeunit_filter: Option<&str>,

        ctx: &SessionContext,
    ) -> Result<serde_json::Value, RuntimeError> {
        let scope = self.begin_scope(ctx).await?;

        let outcome = ExecutionEngine::execute_tests(&scope, codeunit_filter).await;

        scope.db.rollback().await?;

        outcome
    }
}

fn menu_item_matches(node: &serde_json::Value, item_id: &str) -> bool {
    ["id", "name", "key"].iter().any(|key| {
        node.get(*key)
            .and_then(|value| value.as_str())
            .is_some_and(|text| text.eq_ignore_ascii_case(item_id))
    })
}

fn find_menu_item(node: &serde_json::Value, item_id: &str) -> Option<serde_json::Value> {
    let mut lists = Vec::new();
    if let Some(items) = node.get("items").and_then(|value| value.as_array()) {
        lists.push(items);
    }
    if let Some(children) = node.get("children").and_then(|value| value.as_array()) {
        lists.push(children);
    }
    if let Some(items) = node.as_array() {
        lists.push(items);
    }
    for list in lists {
        for child in list {
            if menu_item_matches(child, item_id) {
                return Some(child.clone());
            }
            if let Some(found) = find_menu_item(child, item_id) {
                return Some(found);
            }
        }
    }
    None
}

#[cfg(test)]

mod tests {

    use super::*;

    #[test]
    fn numeric_string_is_an_unquoted_literal() {
        let literal = cast_literal("'10'", &serde_json::json!("10"), "NUMERIC(18, 2)");
        assert_eq!(literal, "10");
        let integer = cast_literal("'3'", &serde_json::json!("3"), "INTEGER");
        assert_eq!(integer, "3");
        let text = cast_literal("'kept'", &serde_json::json!("kept"), "VARCHAR(20)");
        assert_eq!(text, "'kept'");
    }

    #[test]
    fn test_company_only_mode_and_uuid_v7() {
        // 1. UUIDv7 generation
        let id1 = Uuid::now_v7();
        let id2 = Uuid::now_v7();
        assert!(id2 >= id1, "UUIDv7 must be time-ordered");

        // 2. CompanyInfo in company-only mode (tenant_id: None)
        let company = CompanyInfo {
            company_id: id1,
            tenant_id: None,
            code: "CRONUS".to_string(),
            name: "Cronus Enterprise".to_string(),
            is_active: true,
            created_at: chrono::Utc::now(),
        };
        let serialized = serde_json::to_string(&company).expect("serializes");
        let deserialized: CompanyInfo = serde_json::from_str(&serialized).expect("deserializes");
        assert_eq!(deserialized.company_id, id1);
        assert_eq!(deserialized.tenant_id, None);
        assert_eq!(deserialized.code, "CRONUS");

        // 3. insert_tuple in company-only mode emits NULL for _tenant_id and UUID for _company_id
        let ctx = SessionContext {
            tenant_id: Uuid::nil(),
            company_id: id1,
            user_id: id2,
            roles: vec!["admin".to_string()],
        };
        let mut obj = serde_json::Map::new();
        obj.insert("code".to_string(), serde_json::json!("CUST001"));
        obj.insert("name".to_string(), serde_json::json!("Acme Corp"));

        let (cols, vals) = BosEngine::insert_tuple(&obj, id2, &ctx, true, &std::collections::HashMap::new()).expect("insert_tuple");
        assert!(cols.contains(&"\"_tenant_id\"".to_string()));
        assert!(cols.contains(&"\"_company_id\"".to_string()));

        let tenant_val_idx = cols.iter().position(|c| c == "\"_tenant_id\"").unwrap();
        assert_eq!(vals[tenant_val_idx], "NULL");

        let comp_val_idx = cols.iter().position(|c| c == "\"_company_id\"").unwrap();
        assert_eq!(vals[comp_val_idx], format!("'{}'::uuid", id1));
    }

    #[test]
    fn flowfield_list_is_one_select() {
        let mut flow_fields = std::collections::HashMap::new();
        flow_fields.insert(
            "balance".to_string(),
            "(SELECT COALESCE(SUM(\"amount\"), 0) FROM \"cust_ledger_entry\" WHERE \"customer_no\" = \"customer\".\"no\")".to_string(),
        );
        let fields = vec!["no".to_string(), "balance".to_string()];
        let projection = list_select_projection(Some(&fields), &flow_fields, "customer", "Customer");
        let statement = format!("SELECT {projection} AS row FROM \"customer\" t");

        assert!(!statement.contains(';'));
        assert_eq!(statement.matches("SELECT").count(), 2, "one statement plus the single FlowField subquery");
        assert_eq!(statement.matches("cust_ledger_entry").count(), 1);
        assert!(statement.contains("jsonb_build_object"));
        assert!(statement.contains("t.\"no\""));
        assert!(!statement.contains("\"customer\"."));
    }

    #[test]
    fn test_sanitize_identifier() {
        assert!(sanitize_identifier("code").is_ok());

        assert!(sanitize_identifier("customer_ledger_entry").is_ok());

        assert!(sanitize_identifier("comp$table").is_ok());

        assert!(sanitize_identifier("").is_err());

        assert!(sanitize_identifier("drop table users").is_err());

        assert!(sanitize_identifier("col\" = 1; --").is_err());

        assert!(sanitize_identifier("name' OR '1'='1").is_err());
    }

    #[test]
    fn permission_granted_fail_closed_without_matching_set() {
        let roles = vec!["Clerk".to_string()];
        assert!(!permission_granted(&[], &roles, "Customer", "read"));
        assert!(!permission_granted(&[], &roles, "Customer", "insert"));

        let set = bosc_ir::PermissionSetIR {
            name: "Clerk".to_string(),
            caption: None,
            execute: vec!["CoreManager".to_string()],
            permissions: vec![bosc_ir::TablePermissionIR {
                table_name: "Customer".to_string(),
                sql_table_name: "customer".to_string(),
                can_read: true,
                can_insert: false,
                can_modify: false,
                can_delete: false,
                row_filter: None,
                exclude_fields: Vec::new(),
            }],
            span: Default::default(),
        };
        assert!(permission_granted(std::slice::from_ref(&set), &roles, "Customer", "Execute"));
        assert!(permission_granted(std::slice::from_ref(&set), &roles, "customer", "execute"));
        assert!(permission_granted(std::slice::from_ref(&set), &roles, "CoreManager", "execute"));
        assert!(!permission_granted(std::slice::from_ref(&set), &roles, "SalesPost", "execute"));
    }

    #[test]
    fn permission_granted_user_can_read_and_insert_clerk_cannot() {
        let set = bosc_ir::PermissionSetIR {
            name: "USER".to_string(),
            caption: None,
            execute: Vec::new(),
            permissions: vec![bosc_ir::TablePermissionIR {
                table_name: "ProofDoc".to_string(),
                sql_table_name: "proof_doc".to_string(),
                can_read: true,
                can_insert: true,
                can_modify: false,
                can_delete: false,
                row_filter: None,
                exclude_fields: Vec::new(),
            }],
            span: Default::default(),
        };
        let user = vec!["USER".to_string()];
        let clerk = vec!["CLERK".to_string()];
        let sets = std::slice::from_ref(&set);
        assert!(permission_granted(sets, &user, "ProofDoc", "read"));
        assert!(permission_granted(sets, &user, "ProofDoc", "insert"));
        assert!(!permission_granted(sets, &clerk, "ProofDoc", "read"));
        assert!(!permission_granted(sets, &clerk, "ProofDoc", "insert"));
    }

    #[test]
    fn dynamic_security_policy_muting_overrides_grants_and_collects_excluded_fields() {
        let grant_only = vec![(false, "RM".to_string(), "salary, ssn ".to_string())];
        let (dec, ex) = evaluate_policy_rule_rows(&grant_only, "read");
        assert_eq!(dec, Some(true));
        assert_eq!(ex, vec!["salary".to_string(), "ssn".to_string()]);

        let (dec_del, _) = evaluate_policy_rule_rows(&grant_only, "delete");
        assert_eq!(dec_del, None);

        let with_muting = vec![
            (false, "RIMD".to_string(), "cost".to_string()),
            (true, "D".to_string(), "".to_string()),
        ];
        assert_eq!(evaluate_policy_rule_rows(&with_muting, "read").0, Some(true));
        assert_eq!(evaluate_policy_rule_rows(&with_muting, "delete").0, Some(false));
    }

    #[test]
    fn query_and_view_without_proofdoc_read_are_denied() {
        assert!(!named_object_permitted(false, &[]));
        assert!(!named_object_permitted(false, &[false]));
        assert!(named_object_permitted(false, &[true]));
        assert!(named_object_permitted(true, &[]));
    }

    #[test]
    fn list_without_fields_omits_flowfield_subqueries() {
        let mut flow = std::collections::HashMap::new();
        flow.insert("balance".to_string(), "(SELECT SUM(amount) FROM \"line\")".to_string());
        let unnamed = list_select_projection(None, &flow, "proof_doc", "ProofDoc");
        assert_eq!(unnamed, "to_jsonb(t.*)");
        assert!(!unnamed.contains("SELECT"));
        let named = list_select_projection(
            Some(&["balance".to_string()]),
            &flow,
            "proof_doc",
            "ProofDoc",
        );
        assert!(named.contains("SELECT SUM(amount)"));
    }

    #[test]
    fn entry_point_objects_have_default_execute_permission_without_login() {
        let no_roles: Vec<String> = Vec::new();

        // 1. Public entry-point pages
        assert!(permission_granted(&[], &no_roles, "LoginPage", "Execute"));
        assert!(permission_granted(&[], &no_roles, "loginpage", "execute"));
        assert!(permission_granted(&[], &no_roles, "SignIn", "Execute"));
        assert!(!permission_granted(&[], &no_roles, "ForgotPasswordPage", "Execute"));
        assert!(!permission_granted(&[], &no_roles, "ResetPasswordPage", "Execute"));

        // 2. Core entry-point codeunits
        assert!(permission_granted(&[], &no_roles, "AuthManager", "Execute"));
        assert!(permission_granted(&[], &no_roles, "authmanager", "execute"));
        assert!(permission_granted(&[], &no_roles, "AuthSetupLogic", "Execute"));

        // 3. Public authentication configuration and provider tables
        assert!(permission_granted(&[], &no_roles, "auth_configuration", "Read"));
        assert!(permission_granted(&[], &no_roles, "AuthConfiguration", "read"));
        assert!(permission_granted(&[], &no_roles, "external_auth_provider", "Read"));
        assert!(permission_granted(&[], &no_roles, "_bos_tenants", "Read"));
        assert!(permission_granted(&[], &no_roles, "_bos_companies", "Read"));

        // 4. Non-entry-point business objects MUST NOT be granted without matching roles
        assert!(!permission_granted(&[], &no_roles, "Customer", "Read"));
        assert!(!permission_granted(&[], &no_roles, "CustomerCard", "Execute"));
        assert!(!permission_granted(&[], &no_roles, "SalesPost", "Execute"));
        assert!(!permission_granted(&[], &no_roles, "VendorLedgerEntry", "Read"));
    }

    #[test]

    fn test_validate_db_name() {
        assert!(DatabaseManager::validate_db_name("bos_dev").is_ok());

        assert!(DatabaseManager::validate_db_name("crm-db_2").is_ok());

        assert!(DatabaseManager::validate_db_name("").is_err());

        assert!(DatabaseManager::validate_db_name("template0").is_err());

        assert!(DatabaseManager::validate_db_name("template1").is_err());

        assert!(DatabaseManager::validate_db_name("db; DROP DATABASE x;").is_err());
    }

    #[test]

    fn test_replace_database_name() {
        let url = "postgres://postgres:postgres@localhost:5432/bos_dev?sslmode=disable";

        let replaced = DatabaseManager::replace_database_name(url, "bos_prod");

        assert_eq!(
            replaced,
            "postgres://postgres:postgres@localhost:5432/bos_prod?sslmode=disable"
        );

        let url2 = "postgres://postgres:postgres@localhost:5432/bos_dev";

        let replaced2 = DatabaseManager::replace_database_name(url2, "postgres");

        assert_eq!(
            replaced2,
            "postgres://postgres:postgres@localhost:5432/postgres"
        );
    }

    #[tokio::test]

    async fn test_router_construction() {
        // Build test BosEngine instance to verify router compiles and builds with no route conflicts

        let engine = BosEngine {
            db_state: Arc::new(arc_swap::ArcSwap::from_pointee(DbClusterState {
                pool: sqlx::postgres::PgPoolOptions::new()
                    .connect_lazy("postgres://postgres:postgres@localhost:5432/postgres")
                    .unwrap(),
                owner_pool: None,
                replica_pool: None,
                pipelined_pool: None,
                listen_url: None,
                active_url: "postgres://postgres:postgres@localhost:5432/postgres".to_string(),
                pg_capabilities: PgCapabilities::default(),
            })),

            meta_cache: build_default_meta_cache(),

            event_registry: Arc::new(EventRegistry::new()),

            wasm_engine: Arc::new(WasmEngine::new().unwrap()),

            sidecar_host: Arc::new(SidecarHost::new()),

            notification_hub: Arc::new(NotificationHub::default_hub()),

            bytecode_cache: Arc::new(BytecodeCache::new()),

            prepared_statements: Arc::new(PreparedStatementRegistry::new()),

            emergency_sessions: build_emergency_sessions_cache(),

            session_cache: build_session_cache(),

            permission_sets_cache: Arc::new(arc_swap::ArcSwapOption::empty()),

            storage_strategy_cache: Arc::new(arc_swap::ArcSwapOption::empty()),

            dynamic_policy_cache: build_dynamic_policy_cache(),

            security_tables_ready: Arc::new(std::sync::atomic::AtomicU8::new(0)),

            job_tables_ready: Arc::new(std::sync::atomic::AtomicU8::new(0)),

            company_lookup_cache: build_company_lookup_cache(),

            table_info_cache: build_table_info_cache(),

            company_code_cache: build_company_code_cache(),

            default_tenant_cache: Arc::new(arc_swap::ArcSwapOption::empty()),

            passkey_challenges: build_passkey_challenges_cache(),

            pages: Arc::new(arc_swap::ArcSwapOption::empty()),

            audit_manager: Arc::new(audit_log::AuditManager::new()),

            rules_engine: Arc::new(RulesEngine::new()),

            setup_guard: Arc::new(setup_token::SetupTokenGuard::new()),

            must_change_pwd_tokens: Arc::new(dashmap::DashSet::new()),

            email_config: Arc::new(arc_swap::ArcSwap::from_pointee({
                let mut cfg = node_config::EmailSection::default();
                let mut node = node_config::NodeConfig::default();
                node.email = cfg;
                node.apply_email_env_overrides();
                cfg = node.email;
                cfg
            })),
        };

        // Verifies no panics during Axum router route registration (matchit conflict checks)

        let _router = create_api_router(engine);
    }

    #[test]

    fn test_meta_cache_operations() {
        let cache = build_default_meta_cache();

        let sample = meta_manager::MetaObjectDetails {
            summary: meta_manager::MetaObjectSummary {
                object_id: Uuid::now_v7(),

                object_type: "table".to_string(),

                object_name: "Customer".to_string(),

                package_name: "base".to_string(),

                version: "1.0".to_string(),

                caption: None,

                sub_type: Some("Normal".to_string()),

                status: "active".to_string(),

                created_at: chrono::Utc::now(),
                feature: None,
                definition: None,
            },

            fields: vec![],

            relations: vec![],

            definition: serde_json::json!({ "name": "Customer" }),

            object_type: "table".to_string(),

            source_script: None,
        };

        cache.insert("customer".to_string(), sample.clone());

        assert!(cache.contains_key("customer"));

        assert_eq!(
            cache.get("customer").unwrap().summary.object_name,
            "Customer"
        );

        cache.invalidate("customer");
        cache.run_pending_tasks();

        assert!(!cache.contains_key("customer"));
    }
}
