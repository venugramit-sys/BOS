use super::*;

pub use crate::auth_guard::clear_login_rate_limits;

static CONCURRENCY_SEMAPHORE: std::sync::LazyLock<std::sync::Mutex<Option<Arc<tokio::sync::Semaphore>>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(None));

pub(super) fn concurrency_mutex(
) -> std::sync::MutexGuard<'static, Option<Arc<tokio::sync::Semaphore>>> {
    CONCURRENCY_SEMAPHORE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn get_concurrency_semaphore(capacity: usize) -> Arc<tokio::sync::Semaphore> {
    let mut guard = concurrency_mutex();
    if let Some(sem) = &*guard {
        sem.clone()
    } else {
        let sem = Arc::new(tokio::sync::Semaphore::new(capacity));
        *guard = Some(sem.clone());
        sem
    }
}

#[derive(Debug, Clone)]
pub struct AppError {
    pub status: StatusCode,
    pub message: String,
    pub code: Option<String>,
    pub notifications: Vec<crate::Notification>,
    pub field_errors: std::collections::HashMap<String, String>,
}

pub(super) fn extract_field_from_error(msg: &str) -> Option<String> {
    if let Some(pos) = msg.find("null value in column \"") {
        let rest = &msg[pos + 22..];
        if let Some(end) = rest.find('"') {
            return Some(rest[..end].to_string());
        }
    }
    if let Some(pos) = msg.find("Key (") {
        let rest = &msg[pos + 5..];
        if let Some(end) = rest.find(')') {
            return Some(rest[..end].to_string());
        }
    }
    None
}

fn build_app_error(status: StatusCode, message: String) -> AppError {
    let (status, message, code) = sanitize_client_message(status, message);
    let mut field_errors = std::collections::HashMap::new();
    let mut notifications = Vec::new();

    if let Some(field) = extract_field_from_error(&message) {
        notifications.push(crate::Notification::infield(&field, &message));
        field_errors.insert(field, message.clone());
    } else {
        notifications.push(crate::Notification::error(&message));
    }

    AppError {
        status,
        message,
        code,
        notifications,
        field_errors,
    }
}

pub(super) fn sanitize_client_message(status: StatusCode, message: String) -> (StatusCode, String, Option<String>) {
    let lower = message.to_ascii_lowercase();
    let leaked = message.contains("Database error:")
        || (lower.contains("syntax error") && (lower.contains("at or near") || lower.contains("sqlx") || lower.contains("postgres") || lower.contains("pg_")))
        || lower.contains("sqlx")
        || message.contains("SELECT ")
        || message.contains("UPDATE ")
        || message.contains("INSERT ")
        || message.contains("relation \"")
        || lower.contains("password authentication failed")
        || lower.contains("stack backtrace");
    if leaked {
        (
            if status.is_server_error() || status == StatusCode::BAD_REQUEST {
                StatusCode::INTERNAL_SERVER_ERROR
            } else {
                status
            },
            "The request could not be completed.".to_string(),
            Some("DATABASE_ERROR".to_string()),
        )
    } else {
        (status, message, None)
    }
}

impl AppError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        build_app_error(status, message.into())
    }

    pub fn bad_request(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, msg)
    }

    pub fn not_found(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, msg)
    }

    pub fn unauthorized(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, msg)
    }

    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(code.into());
        self
    }

    pub fn with_notification(mut self, notification: crate::Notification) -> Self {
        self.notifications.push(notification);
        self
    }

    pub fn with_field_error(mut self, field: impl Into<String>, msg: impl Into<String>) -> Self {
        let f = field.into();
        let m = msg.into();
        self.notifications
            .push(crate::Notification::infield(&f, &m));
        self.field_errors.insert(f, m);
        self
    }

    /// Stable client error for a runtime failure. Driver text and filesystem paths stay on the server.
    pub fn from_runtime_error(err: &crate::RuntimeError) -> Self {
        let (status, message, code) = match err {
            crate::RuntimeError::NotFound(table, id) => (
                StatusCode::NOT_FOUND,
                format!("Record not found in {table}: {id}"),
                Some("RECORD_NOT_FOUND".to_string()),
            ),
            crate::RuntimeError::ConcurrencyConflict(msg) => (
                StatusCode::CONFLICT,
                msg.clone(),
                Some("CONCURRENCY_CONFLICT".to_string()),
            ),
            crate::RuntimeError::VersionRequired(msg) => (
                StatusCode::PRECONDITION_REQUIRED,
                msg.clone(),
                Some("VERSION_REQUIRED".to_string()),
            ),
            crate::RuntimeError::ImmutableLedger(msg) => (
                StatusCode::FORBIDDEN,
                msg.clone(),
                Some("IMMUTABLE_LEDGER".to_string()),
            ),
            crate::RuntimeError::SecurityError(msg) => (
                StatusCode::FORBIDDEN,
                msg.clone(),
                Some("SECURITY_ERROR".to_string()),
            ),
            crate::RuntimeError::DatabaseError(db_err) => {
                if let Some(pg_err) = db_err.as_database_error() {
                    let code = pg_err.code();
                    match code.as_deref() {
                        Some("23505") => (
                            StatusCode::CONFLICT,
                            "A record with the same unique key already exists.".to_string(),
                            Some("DUPLICATE_KEY".to_string()),
                        ),
                        Some("23503") => (
                            StatusCode::CONFLICT,
                            "Operation violates a referential integrity relation with existing records.".to_string(),
                            Some("FOREIGN_KEY_VIOLATION".to_string()),
                        ),
                        _ => (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "The request could not be completed.".to_string(),
                            Some("DATABASE_ERROR".to_string()),
                        ),
                    }
                } else {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "The request could not be completed.".to_string(),
                        Some("DATABASE_ERROR".to_string()),
                    )
                }
            }
            crate::RuntimeError::PipelinedDbError(_)
            | crate::RuntimeError::TransactionAborted(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "The request could not be completed.".to_string(),
                Some("DATABASE_ERROR".to_string()),
            ),
            crate::RuntimeError::SchemaSyncBlocked(msg) => {
                sanitize_client_message(StatusCode::CONFLICT, msg.clone())
            }
            crate::RuntimeError::Execution(msg)
            | crate::RuntimeError::TransitionError(msg)
            | crate::RuntimeError::TransactionError(msg) => {
                sanitize_client_message(StatusCode::BAD_REQUEST, msg.clone())
            }
            crate::RuntimeError::Internal(msg) => scrub_internal_message(msg),
        };
        let mut notifications = Vec::new();
        notifications.push(crate::Notification::error(&message));
        AppError {
            status,
            message,
            code,
            notifications,
            field_errors: std::collections::HashMap::new(),
        }
    }
}

pub(super) fn scrub_internal_message(msg: &str) -> (StatusCode, String, Option<String>) {
    let lower = msg.to_ascii_lowercase();
    let db_leak = msg.contains("Database error:")
        || (lower.contains("syntax error") && (lower.contains("at or near") || lower.contains("sqlx") || lower.contains("postgres") || lower.contains("pg_")))
        || lower.contains("sqlx")
        || lower.contains("pgpool")
        || msg.contains("postgres://")
        || msg.contains("SELECT ")
        || msg.contains("UPDATE ")
        || msg.contains("INSERT ")
        || msg.contains("relation \"");
    if db_leak {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Database operation failed".to_string(),
            Some("INTERNAL_ERROR".to_string()),
        );
    }
    if msg.contains(":\\") || msg.contains(".rs:") || msg.contains("/Users/") || msg.contains("/home/") {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Internal server error".to_string(),
            Some("INTERNAL_ERROR".to_string()),
        );
    }
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "Internal server error".to_string(),
        Some("INTERNAL_ERROR".to_string()),
    )
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let notif_header_val = serde_json::to_string(&self.notifications)
            .ok()
            .and_then(|s| HeaderValue::from_str(&s).ok());

        let body = Json(serde_json::json!({
            "error": self.message.clone(),
            "message": self.message.clone(),
            "code": self.code.as_deref().unwrap_or(if self.status.is_client_error() { "CLIENT_ERROR" } else { "INTERNAL_ERROR" }),
            "notifications": self.notifications,
            "field_errors": self.field_errors,
        }));

        let mut res = (self.status, body).into_response();
        if let Some(h) = notif_header_val {
            res.headers_mut().insert("x-bos-notifications", h);
        }
        res
    }
}

pub fn json_response_with_notifications(
    status: StatusCode,
    mut body: serde_json::Value,
    notifications: Vec<crate::Notification>,
) -> Response {
    if let serde_json::Value::Object(ref mut map) = body {
        map.insert(
            "notifications".to_string(),
            serde_json::to_value(&notifications).unwrap_or(serde_json::Value::Array(vec![])),
        );
    }
    let notif_header_val = serde_json::to_string(&notifications)
        .ok()
        .and_then(|s| HeaderValue::from_str(&s).ok());

    let mut res = (status, Json(body)).into_response();
    if let Some(h) = notif_header_val {
        res.headers_mut().insert("x-bos-notifications", h);
    }
    res
}

