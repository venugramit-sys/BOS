use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize)]
pub struct PageTriggerResult {
    /// The record after the trigger ran (triggers such as `onValidate` may change fields).
    pub record: serde_json::Value,
    /// Page variables after the trigger ran.
    pub variables: serde_json::Value,
    /// `ctx.ui` toasts and messages.
    pub messages: serde_json::Value,
    /// `ctx.ui` directives (`modal`, `navigate`, `fieldVisible`, `fieldEditable`, `confirm`).
    pub directives: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub return_value: Option<serde_json::Value>,
    pub logs: Vec<String>,
    pub fuel_used: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notifications: Vec<crate::Notification>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]

pub struct QueryRequest {
    pub entity: String,

    #[serde(default)]
    pub select: Option<Vec<String>>,

    #[serde(default)]
    pub filter: Option<serde_json::Value>,

    #[serde(default)]
    pub include: Option<Vec<IncludeRelation>>,

    #[serde(default, alias = "orderBy")]
    pub order_by: Option<Vec<OrderByClause>>,

    #[serde(default)]
    pub limit: Option<i64>,

    #[serde(default)]
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]

pub struct IncludeRelation {
    pub relation: String,

    pub entity: Option<String>,

    #[serde(default, alias = "foreignKey")]
    pub foreign_key: Option<String>,

    pub select: Option<Vec<String>>,

    pub filter: Option<serde_json::Value>,

    pub limit: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]

pub struct OrderByClause {
    pub field: String,

    #[serde(default)]
    pub desc: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]

pub struct FirstRunProvisionRequest {
    pub database: Option<String>,

    pub storage_strategy: Option<String>,

    /// Operator acknowledged storage-strategy consequences in the wizard.
    #[serde(default)]
    pub storage_strategy_confirmed: bool,

    /// India residency confirmation (required when country_code is IN).
    #[serde(default)]
    pub india_residency_confirmed: bool,

    /// India backup checklist confirmation (required when country_code is IN).
    #[serde(default)]
    pub india_backup_checklist_confirmed: bool,

    #[serde(default = "default_provision_true")]
    pub import_base_packages: bool,

    #[serde(default)]
    pub packages: Vec<String>,

    pub tenant_code: Option<String>,

    pub tenant_name: Option<String>,

    pub company_code: Option<String>,

    pub company_name: Option<String>,

    /// "business_ready" / "setup_only" (default), "demo", or "blank"
    pub company_template: Option<String>,

    pub base_currency: Option<String>,

    pub country_code: Option<String>,

    pub fiscal_year_start_month: Option<i32>,

    pub admin_username: Option<String>,

    #[serde(default, skip_serializing)]
    pub admin_password: Option<String>,

    pub admin_display_name: Option<String>,

    pub admin_email: Option<String>,

    #[serde(default, skip_serializing)]
    pub setup_token: Option<String>,

    /// When true, create an inactive EmailAccount placeholder and skip outbound mail wiring.
    #[serde(default)]
    pub email_configure_later: bool,

    pub email_connector: Option<String>,

    pub email_from_name: Option<String>,

    pub email_from_address: Option<String>,

    pub email_reply_to: Option<String>,

    pub email_smtp_host: Option<String>,

    pub email_smtp_port: Option<u16>,

    pub email_smtp_tls_mode: Option<String>,

    pub email_smtp_username: Option<String>,

    #[serde(default, skip_serializing)]
    pub email_smtp_password: Option<String>,

    pub email_api_endpoint: Option<String>,

    #[serde(default, skip_serializing)]
    pub email_api_key: Option<String>,

    pub email_public_base_url: Option<String>,
}

fn default_provision_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]

pub struct EntityColumnSchema {
    pub name: String,

    pub sql_name: String,

    pub data_type: String,

    pub is_nullable: bool,

    pub is_primary_key: bool,

    pub is_unique: bool,

    pub default_val: Option<String>,

    pub caption: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]

pub struct EntitySchemaResponse {
    pub table_name: String,

    pub physical_table: String,

    pub package_name: Option<String>,

    pub caption: Option<String>,

    pub data_per_company: bool,

    pub columns: Vec<EntityColumnSchema>,

    pub state_machine: Option<serde_json::Value>,

    pub sample_create_payload: serde_json::Value,

    pub sample_batch_payload: Vec<serde_json::Value>,

    pub sample_update_payload: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]

pub struct EntityQueryParams {
    pub fields: Option<Vec<String>>,

    pub limit: Option<i64>,

    pub offset: Option<i64>,

    pub page: Option<i64>,

    pub sort: Option<String>,

    pub filter: Option<String>,

    pub count: Option<bool>,

    pub after: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]

pub struct PaginatedRecords {
    pub records: Vec<serde_json::Value>,

    pub total: i64,

    pub limit: i64,

    pub offset: i64,

    pub page: i64,

    pub total_pages: i64,

    pub has_more: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum BatchOperation {
    Insert {
        table: String,
        data: serde_json::Value,
    },
    Update {
        table: String,
        id: Uuid,
        data: serde_json::Value,
    },
    Delete {
        table: String,
        id: Uuid,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchOpResult {
    pub op: String,
    pub table: String,
    pub id: Option<Uuid>,
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

#[derive(Debug, Error)]

pub enum RuntimeError {
    #[error("Database error: {0}")]
    DatabaseError(#[from] sqlx::Error),

    #[error("Pipelined database error: {0}")]
    PipelinedDbError(#[from] tokio_postgres::Error),

    #[error("Record not found in {0}: {1}")]
    NotFound(String, String),

    #[error("State machine transition error: {0}")]
    TransitionError(String),

    #[error("Security / Permission error: {0}")]
    SecurityError(String),

    #[error("Optimistic concurrency conflict: {0}")]
    ConcurrencyConflict(String),

    #[error("Immutable ledger violation: {0}")]
    ImmutableLedger(String),

    #[error("Record version required: {0}")]
    VersionRequired(String),

    #[error("Transaction rolled back after database error: {0}")]
    TransactionAborted(String),

    #[error("Transaction constraint error: {0}")]
    TransactionError(String),

    #[error("Schema synchronization blocked: {0}")]
    SchemaSyncBlocked(String),

    #[error("Execution error: {0}")]
    Execution(String),

    #[error("{0}")]
    Internal(String),
}

impl RuntimeError {
    /// Inner message without the `Display` label (`Execution error:`, `Database error:`, …).
    /// Use when re-wrapping or throwing into QuickJS so labels do not nest.
    pub fn detail_message(&self) -> String {
        match self {
            Self::DatabaseError(e) => e.to_string(),
            Self::PipelinedDbError(e) => e.to_string(),
            Self::NotFound(table, key) => format!("Record not found in {table}: {key}"),
            Self::TransitionError(m)
            | Self::SecurityError(m)
            | Self::ConcurrencyConflict(m)
            | Self::ImmutableLedger(m)
            | Self::VersionRequired(m)
            | Self::TransactionAborted(m)
            | Self::TransactionError(m)
            | Self::SchemaSyncBlocked(m)
            | Self::Execution(m)
            | Self::Internal(m) => m.clone(),
        }
    }
}

/// Check if an error was caused by a PostgreSQL deadlock (40P01) or serialization failure (40001) (E02 / DBI-06)
pub fn is_deadlock_or_serialization_error(err: &RuntimeError) -> bool {
    match err {
        RuntimeError::DatabaseError(db_err) => {
            if let Some(pg_err) = db_err.as_database_error() {
                let code = pg_err.code().unwrap_or_default();
                if code == "40P01" || code == "40001" {
                    return true;
                }
            }
            let s = db_err.to_string();
            s.contains("40P01") || s.contains("40001") || s.contains("deadlock detected")
        }
        RuntimeError::PipelinedDbError(pg_err) => {
            if let Some(code) = pg_err.code() {
                if code.code() == "40P01" || code.code() == "40001" {
                    return true;
                }
            }
            let s = pg_err.to_string();
            s.contains("40P01") || s.contains("40001") || s.contains("deadlock detected")
        }
        RuntimeError::Internal(msg) | RuntimeError::Execution(msg) | RuntimeError::TransactionError(msg) => {
            msg.contains("40P01") || msg.contains("40001") || msg.contains("deadlock detected")
        }
        _ => false,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]

pub struct SessionContext {
    pub tenant_id: Uuid,

    pub company_id: Uuid,

    pub user_id: Uuid,

    pub roles: Vec<String>,
}

impl Default for SessionContext {
    fn default() -> Self {
        Self {
            tenant_id: Uuid::nil(),

            company_id: Uuid::nil(),

            user_id: Uuid::nil(),

            roles: Vec::new(),
        }
    }
}

/// Kernel-verified HTTP request telemetry propagated to `.bos` scripts as immutable `ctx.request`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestMeta {
    pub ip_address: String,
    pub user_agent: String,
    pub origin: String,
    pub request_id: String,
    pub security_profile: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trusted_device_token: Option<String>,
}

impl Default for RequestMeta {
    fn default() -> Self {
        let profile = std::env::var("BOS_ENV")
            .or_else(|_| std::env::var("NODE_ENV"))
            .unwrap_or_else(|_| "development".to_string());
        Self {
            ip_address: "127.0.0.1".to_string(),
            user_agent: "BOS-Internal".to_string(),
            origin: String::new(),
            request_id: String::new(),
            security_profile: profile,
            trusted_device_token: None,
        }
    }
}

tokio::task_local! {
    static CURRENT_REQUEST_META: RequestMeta;
}

/// Run an async future with kernel-verified HTTP request metadata bound in task-local storage.
pub async fn with_request_meta<F, R>(meta: RequestMeta, fut: F) -> R
where
    F: std::future::Future<Output = R>,
{
    CURRENT_REQUEST_META.scope(meta, fut).await
}

/// Read the active HTTP request metadata (or sensible internal defaults when outside an HTTP request).
pub fn current_request_meta() -> RequestMeta {
    CURRENT_REQUEST_META
        .try_with(|m| m.clone())
        .unwrap_or_default()
}

