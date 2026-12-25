//! Iteration-5 Phase F tests (Client correctness, error safety, UI bundle sanitization).

use axum::http::StatusCode;
use bosc_runtime::{AppError, RuntimeError};

#[test]
fn f01_safe_errors_scrubs_sql_and_paths() {
    // 1. NotFound has stable code and expected text
    let not_found_err = RuntimeError::NotFound("customer".to_string(), "123".to_string());
    let app_err = AppError::from_runtime_error(&not_found_err);
    assert_eq!(app_err.status, StatusCode::NOT_FOUND);
    assert_eq!(app_err.code.as_deref(), Some("RECORD_NOT_FOUND"));
    assert!(app_err.message.contains("Record not found in customer: 123"));

    // 2. Concurrency conflict has 409 and CONCURRENCY_CONFLICT
    let conflict_err = RuntimeError::ConcurrencyConflict("Record changed by another user".to_string());
    let app_err = AppError::from_runtime_error(&conflict_err);
    assert_eq!(app_err.status, StatusCode::CONFLICT);
    assert_eq!(app_err.code.as_deref(), Some("CONCURRENCY_CONFLICT"));

    // 3. Version required has 428 and VERSION_REQUIRED
    let ver_err = RuntimeError::VersionRequired("Record version missing".to_string());
    let app_err = AppError::from_runtime_error(&ver_err);
    assert_eq!(app_err.status, StatusCode::PRECONDITION_REQUIRED);
    assert_eq!(app_err.code.as_deref(), Some("VERSION_REQUIRED"));

    // 4. Immutable ledger has 403 and IMMUTABLE_LEDGER
    let ledger_err = RuntimeError::ImmutableLedger("G/L Entry is immutable".to_string());
    let app_err = AppError::from_runtime_error(&ledger_err);
    assert_eq!(app_err.status, StatusCode::FORBIDDEN);
    assert_eq!(app_err.code.as_deref(), Some("IMMUTABLE_LEDGER"));

    // 5. Database driver error text is NEVER leaked to client
    let leak_msg = "Database error: syntax error at or near 'SELECT' in PgPool connection to postgres://secret@db:5432";
    let internal_err = RuntimeError::Internal(leak_msg.to_string());
    let app_err = AppError::from_runtime_error(&internal_err);
    assert_eq!(app_err.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(app_err.code.as_deref(), Some("INTERNAL_ERROR"));
    assert_eq!(app_err.message, "Database operation failed");
    assert!(!app_err.message.contains("postgres://"));
    assert!(!app_err.message.contains("PgPool"));

    // 6. Absolute server paths are never leaked
    let path_leak = "Failed to load module at C:\\Users\\Administrator\\secret\\file.rs:42";
    let path_err = RuntimeError::Internal(path_leak.to_string());
    let app_err = AppError::from_runtime_error(&path_err);
    assert_eq!(app_err.message, "Internal server error");
    assert!(!app_err.message.contains("C:\\"));
}
