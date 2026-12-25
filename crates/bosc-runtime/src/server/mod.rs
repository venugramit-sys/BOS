use crate::db_manager::{
    CloneCompanyRequest, CreateCompanyRequest, CreateDatabaseRequest, CreateTenantRequest, DropDatabaseQuery,
    ManageDatabaseRequest, SwitchDatabaseRequest, TestConnectionRequest, UpdateDatabaseRequest,
};
use crate::capability::{mount, Capability};
use crate::detector::DatabaseDetector;
use crate::node_config::NodeConfig;
use crate::{
    ApplyTableScriptRequest, BosEngine, CompileScriptRequest, FirstRunProvisionRequest,
    QueryRequest, RegisterMetaObjectRequest, RegisterTableExtensionRequest, RuntimeError,
    SessionContext,
};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::{
    Json, Router,
    extract::{Extension, Path, Query},
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use serde::Deserialize;
use std::sync::Arc;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;
use tower_http::cors::{Any, CorsLayer};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;
use uuid::Uuid;

pub static TOTAL_REQUESTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static TOTAL_SQL_STATEMENTS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);


mod error;
mod studio;
pub use error::{clear_login_rate_limits, get_concurrency_semaphore, json_response_with_notifications, AppError};
use error::concurrency_mutex;
#[cfg(test)]
use error::sanitize_client_message;
mod auth;
use auth::*;
mod edge_guard;
pub(crate) use auth::spawn_email_outbox_flush;
mod db_routes;
use db_routes::*;
mod entity_routes;
use entity_routes::*;
mod meta_routes;
use meta_routes::*;
use studio::{api_studio_handler, dev_studio_handler, showcase_handler};

pub fn create_api_router(engine: BosEngine) -> Router {
    create_node_router(engine, NodeConfig::default())
}


async fn metrics_handler(Extension(engine): Extension<Arc<BosEngine>>) -> Response {
    let pool = engine.pool().await;
    let started = PROCESS_STARTED.get_or_init(std::time::Instant::now);
    let (job_pending, outbox_pending) = {
        let jobs = sqlx::query_scalar::<_, i64>(
            r#"SELECT COUNT(*)::bigint FROM "_bos_job_queue" WHERE "status" IN ('pending','queued','running')"#,
        )
        .fetch_one(&pool)
        .await
        .unwrap_or(0);
        let outbox = sqlx::query_scalar::<_, i64>(
            r#"SELECT COUNT(*)::bigint FROM "_bos_event_outbox" WHERE "status" IN ('pending','failed')"#,
        )
        .fetch_one(&pool)
        .await
        .unwrap_or(0);
        (jobs, outbox)
    };
    let sem_available = {
        let guard = concurrency_mutex();
        guard
            .as_ref()
            .map(|sem| sem.available_permits())
            .unwrap_or(0)
    };
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "status": "healthy",
            "database": {
                "pool_size": pool.size(),
                "pool_max": pool.options().get_max_connections(),
                "pool_idle": pool.num_idle()
            },
            "http": {
                "total_requests": TOTAL_REQUESTS.load(std::sync::atomic::Ordering::Relaxed),
                "concurrency_available": sem_available
            },
            "jobs": {
                "pending_or_running": job_pending
            },
            "outbox": {
                "pending_or_failed": outbox_pending
            },
            "total_sql_statements": TOTAL_SQL_STATEMENTS.load(std::sync::atomic::Ordering::Relaxed),
            "uptime_seconds": started.elapsed().as_secs()
        })),
    )
        .into_response()
}

fn is_valid_request_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
}

/// Correlates every request with `x-request-id` and emits one structured access-log line
/// per request inside a span carrying request_id, tenant_id and user_id.
async fn request_id_middleware(
    mut req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    use tracing::Instrument;

    let req_id = req
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .filter(|v| is_valid_request_id(v))
        .map(|s| s.to_string())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());

    let req_id_val = HeaderValue::from_str(&req_id)
        .unwrap_or_else(|_| HeaderValue::from_static("req-id-err"));
    req.headers_mut()
        .insert(HeaderName::from_static("x-request-id"), req_id_val.clone());

    let span = tracing::info_span!(
        "http_request",
        request_id = %req_id,
        method = %req.method(),
        path = %req.uri().path(),
        tenant_id = tracing::field::Empty,
        user_id = tracing::field::Empty,
    );
    if let Some(ctx) = req.extensions().get::<SessionContext>() {
        span.record("tenant_id", tracing::field::display(ctx.tenant_id));
        span.record("user_id", tracing::field::display(ctx.user_id));
    }

    TOTAL_REQUESTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let started = std::time::Instant::now();
    let mut resp = next.run(req).instrument(span.clone()).await;
    let status = resp.status().as_u16();
    let latency_ms = started.elapsed().as_secs_f64() * 1000.0;
    span.in_scope(|| {
        if status >= 500 {
            tracing::error!(status, latency_ms, "request completed");
        } else {
            tracing::info!(status, latency_ms, "request completed");
        }
    });
    resp.headers_mut()
        .insert(HeaderName::from_static("x-request-id"), req_id_val);
    resp
}


mod passkey;
use passkey::{
    passkey_challenge_handler, passkey_delete_handler, passkey_list_handler, passkey_login_handler,
    passkey_register_handler,
};
#[cfg(test)]
use passkey::{verify_webauthn_assertion, verify_webauthn_assertion_with_policy};
mod oidc;
use oidc::{auth_discover_handler, oidc_authorize_handler, oidc_callback_handler};



fn is_sse_path(path: &str) -> bool {
    path == "/api/notifications/stream" || path == "/api/v1/pages/manifest/stream"
}

async fn request_timeout_middleware(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    if is_sse_path(req.uri().path()) {
        return next.run(req).await;
    }
    match tokio::time::timeout(std::time::Duration::from_secs(20), next.run(req)).await {
        Ok(resp) => resp,
        Err(_) => (
            StatusCode::REQUEST_TIMEOUT,
            Json(serde_json::json!({
                "code": "REQUEST_TIMEOUT",
                "error": "Request timed out."
            })),
        )
            .into_response(),
    }
}

fn build_cors(origins: &[String]) -> CorsLayer {
    use axum::http::{header, Method};
    let layer = CorsLayer::new()
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            header::ACCEPT,
            header::COOKIE,
            HeaderName::from_static("x-request-id"),
            HeaderName::from_static("idempotency-key"),
            HeaderName::from_static("x-bos-tenant-id"),
            HeaderName::from_static("x-bos-company"),
            HeaderName::from_static("x-bos-setup-token"),
            HeaderName::from_static("x-session-token"),
        ]);
    if origins.iter().any(|origin| origin.trim() == "*") {
        return layer.allow_origin(Any);
    }
    let values: Vec<HeaderValue> = origins
        .iter()
        .filter_map(|origin| HeaderValue::from_str(origin.trim()).ok())
        .collect();
    if values.is_empty() {
        layer
    } else {
        layer.allow_origin(values).allow_credentials(true)
    }
}

// `Secure` is appended by `edge_guard` for every `bos_*` cookie unless the request is plain
// HTTP on loopback, so builders here must keep the `bos_` prefix.
pub(crate) fn session_cookie_with_max_age(token: &str, max_age_secs: Option<u64>) -> String {
    let mut cookie = format!("bos_session={token}; Path=/; HttpOnly; SameSite=Lax");
    if let Some(secs) = max_age_secs.filter(|s| *s > 0) {
        cookie.push_str(&format!("; Max-Age={secs}"));
    }
    cookie
}

pub(crate) fn session_cookie(token: &str) -> String {
    session_cookie_with_max_age(token, None)
}

pub(crate) fn trusted_device_cookie(token: &str) -> String {
    format!("bos_trusted_device={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age=2592000")
}

fn dev_mailbox_routes() -> Router {
    #[cfg(feature = "dev-mailbox")]
    {
        Router::new().route("/api/dev/mailbox", mount(Capability::Public, get(dev_mailbox_handler)))
    }
    #[cfg(not(feature = "dev-mailbox"))]
    {
        Router::new()
    }
}

static PROCESS_STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

pub fn create_node_router(engine: BosEngine, node_config: NodeConfig) -> Router {
    let _started = PROCESS_STARTED.get_or_init(std::time::Instant::now);
    if std::env::var("BOS_ENV").map(|v| v.to_lowercase()).unwrap_or_default() == "production"
        && node_config.network.cors_origins.iter().any(|origin| origin.trim() == "*")
    {
        panic!("Production profile (BOS_ENV=production) refuses wildcard CORS origin '*' for security. Specify explicit allowed origins in [network.cors_origins].");
    }
    if let Err(e) = node_config.validate_bind_policy(crate::auth_outbox::is_production_profile()) {
        panic!("Refusing to build the node router: {e}");
    }
    let max_pool = node_config.database.max_pool_size.max(1) as usize;
    let concurrency = Arc::new(tokio::sync::Semaphore::new(max_pool));
    let sse_concurrency = Arc::new(tokio::sync::Semaphore::new(256));
    {
        let mut guard = concurrency_mutex();
        *guard = Some(concurrency.clone());
    }
    crate::package_manager::set_signed_package_policy(crate::package_manager::SignedPackagePolicy {
        require_signed: node_config.security.require_signed_packages,
        public_key_hex: node_config.security.package_public_key.clone(),
    });
    let engine_arc = Arc::new(engine);
    let node_config_arc = Arc::new(node_config.clone());

    let cors = build_cors(&node_config.network.cors_origins);
    let edge_policy = edge_guard::EdgePolicy::from_config(&node_config);

        if node_config.node.role == crate::node_config::NodeRole::NasWorker {
        return Router::new()
            .route("/api/health", mount(Capability::Public, get(health_check)))
            .route("/api/health/live", mount(Capability::Public, get(health_live)))
            .route("/api/health/ready", mount(Capability::Public, get(health_check)))
            .route("/api/metrics", mount(Capability::Session, get(metrics_handler)))
            .route(
                "/api/notifications/stream",
                mount(Capability::Session, get(notification_stream_handler)),
            )
            .layer(axum::middleware::from_fn(request_id_middleware))
            .layer(axum::middleware::from_fn(crate::auth_guard::require_session))
            .layer(Extension(engine_arc))
            .layer(Extension(node_config_arc))
            .layer(axum::middleware::from_fn_with_state(edge_policy, edge_guard::edge_guard))
            .layer(cors);
    }

    let mut router = Router::new()
        .route("/api/health", mount(Capability::Public, get(health_check)))
        .route("/api/health/live", mount(Capability::Public, get(health_live)))
        .route("/api/health/ready", mount(Capability::Public, get(health_check)))
        .route("/api/metrics", mount(Capability::Session, get(metrics_handler)))
        .route("/api/auth/passkey/challenge", mount(Capability::Public, post(passkey_challenge_handler)))
        .route("/api/auth/passkey/login", mount(Capability::Public, post(passkey_login_handler)))
        .route("/api/auth/passkey/register", mount(Capability::Session, post(passkey_register_handler)))
        .route("/api/auth/passkeys", mount(Capability::Session, get(passkey_list_handler)))
        .route("/api/auth/passkeys/{id}", mount(Capability::Session, delete(passkey_delete_handler)))
        .route("/api/auth/discover", mount(Capability::Public, post(auth_discover_handler)))
        .route("/api/auth/oidc/{provider_id}/authorize", mount(Capability::Public, get(oidc_authorize_handler)))
        .route("/api/auth/oidc/{provider_id}/callback", mount(Capability::Public, get(oidc_callback_handler)))
        .route("/api/node/info", mount(Capability::Public, get(node_info_handler)))
        .route(
            "/api/notifications/stream",
            mount(Capability::Session, get(notification_stream_handler)),
        )
        .route(
            "/api/notifications/stream-ticket",
            mount(Capability::Session, post(notification_stream_ticket_handler)),
        )
        .route(
            "/api/notifications",
            mount(Capability::Session, get(list_notifications_handler).delete(clear_notifications_handler)),
        )
        .route(
            "/api/notifications/test",
            mount(Capability::Session, post(send_test_notification_handler)),
        )
        .route("/api/auth/status", mount(Capability::Public, get(auth_status)))
        .route("/api/auth/session", mount(Capability::Public, get(auth_session_handler)))
        .route(
            "/api/auth/heartbeat",
            mount(Capability::Session, post(auth_session_handler).get(auth_session_handler)),
        )
        .route("/api/auth/login", mount(Capability::Public, post(auth_login_handler)))
        .route("/api/auth/mfa/verify", mount(Capability::Public, post(auth_mfa_verify_handler)))
        .route("/api/auth/mfa/resend", mount(Capability::Public, post(auth_mfa_resend_handler)))
        .route("/api/auth/logout", mount(Capability::Public, post(auth_logout_handler)))
        .route("/api/auth/claim/verify", mount(Capability::Public, post(auth_claim_verify_handler)))
        .route("/api/auth/claim/consume", mount(Capability::Public, post(auth_claim_consume_handler)))
        .route("/api/auth/forgot-password", mount(Capability::Public, post(auth_forgot_password_handler)))
        .route("/api/auth/change-password", mount(Capability::Session, post(auth_change_password_handler)))
        .route(
            "/api/auth/config",
            mount(Capability::Public, get(auth_config_get_handler)),
        )
        .route(
            "/api/auth/config",
            mount(Capability::Session, post(auth_config_post_handler)),
        )
        .route("/api/setup/status", mount(Capability::Public, get(setup_status_handler)))
        .route("/api/setup/provision", mount(Capability::Public, post(setup_provision_handler)))
        .route("/api/detect-db", mount(Capability::Public, get(detect_databases)))
        .route(
            "/api/databases",
            mount(Capability::PlatformAdmin, get(list_databases_handler).post(create_database_handler)),
        )
        .route(
            "/api/databases/current",
            mount(Capability::PlatformAdmin, get(get_current_database_handler)
                .put(update_current_database_handler)
                .delete(delete_current_database_handler)),
        )
        .route(
            "/api/databases/current/manage",
            mount(Capability::PlatformAdmin, post(manage_current_database_handler)),
        )
        .route(
            "/api/database/current",
            mount(Capability::PlatformAdmin, get(get_current_database_handler)
                .put(update_current_database_handler)
                .delete(delete_current_database_handler)),
        )
        .route(
            "/api/database/current/manage",
            mount(Capability::PlatformAdmin, post(manage_current_database_handler)),
        )
        .route(
            "/api/databases/{name}",
            mount(Capability::PlatformAdmin, get(get_database_handler)
                .put(update_database_handler)
                .delete(drop_database_handler)),
        )
        .route(
            "/api/databases/{name}/manage",
            mount(Capability::PlatformAdmin, post(manage_database_handler)),
        )
        .route(
            "/api/databases/{name}/packages/install",
            mount(Capability::PlatformAdmin, post(install_package_to_database_handler)),
        )
        .route(
            "/api/databases/test-connection",
            mount(Capability::PlatformAdmin, post(test_connection_handler)),
        )
        .route("/api/databases/switch", mount(Capability::PlatformAdmin, post(switch_database_handler)))
        .route(
            "/api/databases/{name}/tenants",
            mount(Capability::PlatformAdmin, get(list_database_tenants_handler)),
        )
        .route(
            "/api/databases/{name}/companies",
            mount(Capability::PlatformAdmin, get(list_database_companies_handler)),
        )
        .route("/api/meta/provision", mount(Capability::InstallPackage, post(provision_system_handler)))
        .route("/api/meta/system-status", mount(Capability::Session, get(get_system_status_handler)))
        .route("/api/meta/packages", mount(Capability::InstallPackage, get(list_packages_handler)))
        .route("/api/meta/kinds", mount(Capability::DesignPage, get(meta_kinds_handler)))
        .route("/api/meta/dsl-schema", mount(Capability::Session, get(meta_dsl_schema_handler)))
        .route("/api/v1/meta/dsl-schema", mount(Capability::Session, get(meta_dsl_schema_handler)))
        .route(
            "/api/meta/objects",
            mount(Capability::DesignPage, get(list_meta_objects_handler).post(register_meta_object_handler)),
        )
        .route(
            "/api/meta/objects/{name}",
            mount(Capability::DesignPage, get(get_meta_object_handler).delete(delete_meta_object_handler)),
        )
        .route("/api/meta/objects/{name}/feature", mount(Capability::DesignPage, post(assign_meta_object_feature_handler)))
        .route("/api/pages/{name}", mount(Capability::ExecuteEntity, get(get_resolved_page_handler)))
        .route("/api/v1/pages/{name}", mount(Capability::ExecuteEntity, get(get_resolved_page_handler)))
        .route("/api/v1/pages/{name}/parts", mount(Capability::ExecuteEntity, get(role_center_parts_handler)))
        .route("/api/meta/ambient.d.ts", mount(Capability::Session, get(get_ambient_dts_handler)))
        .route("/api/v1/meta/ambient.d.ts", mount(Capability::Session, get(get_ambient_dts_handler)))
        .route(
            "/api/meta/table-extensions",
            mount(Capability::DesignPage, post(register_table_extension_handler)),
        )
        .route(
            "/api/meta/tables/{table}/script",
            mount(Capability::InstallPackage, post(apply_table_script_handler)),
        )
        .route("/api/script/compile", mount(Capability::Session, post(compile_script_handler)))
        .route("/api/script/apply", mount(Capability::InstallPackage, post(apply_script_handler)))
        .route("/api/packages/install", mount(Capability::InstallPackage, post(install_package_handler)))
        .route("/api/packages/{id}/export", mount(Capability::InstallPackage, get(export_package_handler)))
        .route("/api/packages/{id}/uninstall", mount(Capability::InstallPackage, post(uninstall_package_handler)))
        .route("/api/codeunits", mount(Capability::InstallPackage, post(register_codeunit_handler)))
        .route("/api/codeunits/{name}/run", mount(Capability::RunCodeunit, post(execute_codeunit_handler)))
        .route("/api/navmenu/execute", mount(Capability::ExecuteEntity, post(execute_navmenu_handler)))
        .route("/api/navmenu/eval-badge", mount(Capability::Session, post(eval_navmenu_badge_handler)))
        .route("/api/tests/run", mount(Capability::ManageDatabase, post(run_tests_handler)))
        .route(
            "/api/system/storage-strategies",
            mount(Capability::ManageDatabase, get(list_storage_strategies_handler)),
        )
        .route(
            "/api/tenants",
            mount(Capability::PlatformAdmin, get(list_tenants_handler).post(create_tenant_handler)),
        )
        .route(
            "/api/companies",
            mount(Capability::Session, get(list_companies_handler))
                .post(create_company_handler),
        )
        .route("/api/companies/clone", mount(Capability::ManageDatabase, post(clone_company_handler)))
        .route("/api/companies/{code}/archive", mount(Capability::ManageDatabase, post(archive_company_handler)))
        .route("/api/companies/{code}", mount(Capability::ManageDatabase, delete(drop_company_handler)))
        .route("/api/meta/schema-drift", mount(Capability::InstallPackage, get(schema_drift_handler)))
        .route("/api/views/{name}", mount(Capability::ExecuteEntity, get(get_view_handler)))
        .route("/api/views/{name}/refresh", mount(Capability::ExecuteEntity, post(refresh_view_handler)))
        .route("/api/queries/{name}/run", mount(Capability::ExecuteEntity, post(execute_query_handler)))
        .route("/api/permissions/check", mount(Capability::Session, post(check_permission_handler)))
        .route("/api/query", mount(Capability::ExecuteEntity, post(execute_graphql_query)))
        .route("/api/v1/query/pipelined", mount(Capability::PlatformAdmin, post(execute_pipelined_query_handler)))
        .route(
            "/api/entities/{table}/schema",
            mount(Capability::ExecuteEntity, get(get_entity_schema_handler)),
        )
        .route("/api/entities/batch", mount(Capability::ExecuteEntity, post(mutate_batch_entities)))
        .route("/api/v1/entities/batch", mount(Capability::ExecuteEntity, post(mutate_batch_entities)))
        .route("/api/entities/{table}/batch", mount(Capability::ExecuteEntity, post(create_entities_batch)))
        .route(
            "/api/entities/{table}",
            mount(Capability::ExecuteEntity, get(query_entities).post(create_entity)),
        )
        .route(
            "/api/entities/{table}/{id}",
            mount(Capability::ExecuteEntity, get(get_entity)
                .put(update_entity)
                .patch(update_entity)
                .delete(delete_entity)),
        )
        .route("/api/entities/{table}/{id}/lock", mount(Capability::ExecuteEntity, post(lock_entity)))
        .route("/api/entities/{table}/lock", mount(Capability::ExecuteEntity, post(lock_table_handler)))
        .route(
            "/api/entities/{table}/{id}/transition",
            mount(Capability::ExecuteEntity, post(execute_transition)),
        )
        .route(
            "/api/entities/{table}/{id}/state-history",
            mount(Capability::ExecuteEntity, get(get_state_history)),
        )
        .route(
            "/api/entities/{table}/{id}/privileged-override",
            mount(Capability::ManageDatabase, post(privileged_override)),
        )
        .route("/api/jobs/enqueue", mount(Capability::EnqueueJob, post(enqueue_job_handler)))
        .route("/api/jobs/process-next", mount(Capability::EnqueueJob, post(execute_next_job_handler)))
        .route(
            "/api/events/subscribers",
            mount(Capability::InstallPackage, get(list_subscribers_handler).post(register_subscriber_handler)),
        )
        .route("/api/events/publish", mount(Capability::PublishEvent, post(publish_event_handler)))
        .route(
            "/api/events/outbox",
            mount(Capability::ProcessOutbox, get(list_outbox_handler).post(enqueue_outbox_handler)),
        )
        .route("/api/events/outbox/process", mount(Capability::ProcessOutbox, post(process_outbox_handler)))
        .route("/api/email/test", mount(Capability::ManageDatabase, post(email_test_handler)))
        .route("/api/email/outbox/process", mount(Capability::ProcessOutbox, post(process_email_outbox_handler)))
        .route(
            "/api/webhooks",
            mount(Capability::ManageWebhooks, get(list_webhooks_handler).post(register_webhook_handler)),
        )
        .route(
            "/api/webhooks/{id}",
            mount(Capability::ManageWebhooks, delete(delete_webhook_handler)),
        )
        .route(
            "/api/wasm/modules",
            mount(Capability::InstallPackage, get(list_wasm_modules_handler).post(load_wasm_module_handler)),
        )
        .route(
            "/api/wasm/{module}/{func}/invoke",
            mount(Capability::InvokeWasm, post(invoke_wasm_function_handler)),
        )
        .route(
            "/api/wasm/{name}/execute",
            mount(Capability::InvokeWasm, post(execute_wasm_plugin_handler)),
        )
        .route(
            "/api/v1/rules/{key}",
            mount(
                Capability::InstallPackage,
                axum::routing::put(register_decision_rule_handler)
                    .post(register_decision_rule_handler),
            ),
        )
        .route(
            "/api/v1/rules/{key}/evaluate",
            mount(Capability::ExecuteEntity, post(evaluate_decision_rule_handler)),
        )
        .route(
            "/api/v1/rules/evaluate",
            mount(Capability::ExecuteEntity, post(evaluate_inline_rule_handler)),
        )
        .route(
            "/api/sidecars",
            mount(Capability::RegisterSidecar, get(list_sidecars_handler).post(register_sidecar_handler)),
        )
        .route("/api/sidecars/{name}/call", mount(Capability::RegisterSidecar, post(call_sidecar_handler)))
        .route(
            "/api/sidecars/{name}/health",
            mount(Capability::RegisterSidecar, get(check_sidecar_health_handler)),
        )
        .merge(crate::page_routes::page_routes())
        .merge(crate::object_designer::designer_routes())
        .merge(crate::report_routes::report_routes())
        .merge(dev_mailbox_routes())
        // docs/08 2: every non-public /api route requires an authenticated session.
        // Must sit inside the Extension layers so the guard can reach the engine.
        .layer(axum::middleware::from_fn(request_id_middleware))
        .layer(axum::middleware::from_fn(request_timeout_middleware))
        .layer(axum::middleware::from_fn({
            let concurrency = concurrency.clone();
            let sse_concurrency = sse_concurrency.clone();
            move |req: axum::extract::Request, next: axum::middleware::Next| {
                let pool_sem = if is_sse_path(req.uri().path()) {
                    sse_concurrency.clone()
                } else {
                    concurrency.clone()
                };
                async move {
                    match pool_sem.try_acquire_owned() {
                        Ok(permit) => {
                            let resp = next.run(req).await;
                            drop(permit);
                            resp
                        }
                        Err(_) => (
                            StatusCode::TOO_MANY_REQUESTS,
                            [("retry-after", "5")],
                            Json(serde_json::json!({
                                "code": "CONCURRENCY_LIMIT_EXCEEDED",
                                "error": "Too many concurrent requests. System under high load."
                            })),
                        )
                            .into_response(),
                    }
                }
            }
        }))
        .layer(axum::middleware::from_fn(crate::auth_guard::require_session))
        .layer(Extension(engine_arc.clone()))
        .layer(axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024))
        .layer(Extension(node_config_arc.clone()))
        .layer(axum::middleware::from_fn_with_state(edge_policy, edge_guard::edge_guard))
        .layer(cors)
        .layer(tower_http::compression::CompressionLayer::new())
        .layer(TraceLayer::new_for_http());

    // Mount static compiled package artifacts (Svelte 5 ESM page chunks, styles, assets)
    let packages_artifacts_dir = std::path::Path::new("./dist/packages");
    if packages_artifacts_dir.is_dir() {
        let serve_packages = ServeDir::new(packages_artifacts_dir)
            .precompressed_br()
            .precompressed_zstd()
            .precompressed_gzip();
        router = router.nest_service("/packages", serve_packages);
    }

    let production = std::env::var("BOS_ENV")
        .map(|v| v.eq_ignore_ascii_case("production"))
        .unwrap_or(false);
    if node_config.node.role != crate::node_config::NodeRole::ApiGateway && node_config.ui.enabled
    {
        if !production {
            router = router
                .route("/dev-studio", get(dev_studio_handler))
                .route("/dev-studio/", get(dev_studio_handler))
                .route("/studio", get(dev_studio_handler))
                .route("/studio/", get(dev_studio_handler))
                .route("/dev-studio.html", get(dev_studio_handler))
                .route("/api-studio", get(api_studio_handler))
                .route("/api-studio/", get(api_studio_handler))
                .route("/api-studio.html", get(api_studio_handler))
                .route("/showcase", get(showcase_handler))
                .route("/showcase/", get(showcase_handler))
                .route("/showcase.html", get(showcase_handler));
        } else {
            router = router
                .route("/dev-studio", get(designer_unavailable))
                .route("/dev-studio/", get(designer_unavailable))
                .route("/studio", get(designer_unavailable))
                .route("/studio/", get(designer_unavailable))
                .route("/dev-studio.html", get(designer_unavailable))
                .route("/api-studio", get(designer_unavailable))
                .route("/api-studio/", get(designer_unavailable))
                .route("/api-studio.html", get(designer_unavailable))
                .route("/showcase", get(designer_unavailable))
                .route("/showcase/", get(designer_unavailable))
                .route("/showcase.html", get(designer_unavailable));
        }

        router = router
            .route("/", get(spa_index_handler))
            .route("/index.html", get(spa_index_handler));

        let static_dir = resolve_ui_static_dir(&node_config.ui.static_dir);
        if let Some(dir) = static_dir {
            let index_path = dir.join(&node_config.ui.index_file);
            let serve_dir = ServeDir::new(&dir)
                .precompressed_br()
                .precompressed_zstd()
                .precompressed_gzip()
                .not_found_service(ServeFile::new(index_path));
            router = router.fallback_service(serve_dir);
        } else {
            router = router.fallback(get(spa_index_handler));
        }

        router = router.layer(axum::middleware::from_fn(static_cache_headers_middleware));
    }

    router
        .layer(Extension(engine_arc))
        .layer(Extension(node_config_arc))
}

fn resolve_ui_static_dir(configured: &str) -> Option<std::path::PathBuf> {
    let candidates = [
        std::path::PathBuf::from(configured),
        std::path::PathBuf::from("ui/dist"),
        std::path::PathBuf::from("../ui/dist"),
        std::path::PathBuf::from("../../ui/dist"),
    ];
    candidates.into_iter().find(|p| p.is_dir())
}

async fn static_cache_headers_middleware(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let path = req.uri().path().to_string();
    let mut res = next.run(req).await;
    if res.status().is_success() {
        let is_hashed_dir = path.starts_with("/assets/")
            || path.starts_with("/bos-runtime/")
            || path.starts_with("/packages/");
        let is_immutable_ext = path.ends_with(".js")
            || path.ends_with(".css")
            || path.ends_with(".woff2")
            || path.ends_with(".ttf");
        let is_mutable_meta = path.ends_with("importmap.json") || path.ends_with("version.json");
        if is_hashed_dir && is_immutable_ext && !is_mutable_meta {
            if !res.headers().contains_key(axum::http::header::CACHE_CONTROL) {
                res.headers_mut().insert(
                    axum::http::header::CACHE_CONTROL,
                    HeaderValue::from_static("public, max-age=31536000, immutable"),
                );
            }
        }
    }
    res
}

type SpaIndexCacheEntry = (
    std::path::PathBuf,
    Option<std::time::SystemTime>,
    Arc<str>,
);

static SPA_INDEX_CACHE: std::sync::LazyLock<tokio::sync::RwLock<Option<SpaIndexCacheEntry>>> =
    std::sync::LazyLock::new(|| tokio::sync::RwLock::new(None));

async fn load_spa_index_html(candidates: &[std::path::PathBuf]) -> String {
    const FALLBACK_HTML: &str = "<!doctype html><html lang=\"en\"><head><meta charset=\"UTF-8\" /><title>BOS</title></head><body><div id=\"app\"></div></body></html>";

    for path in candidates {
        let Ok(meta) = tokio::fs::metadata(path).await else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let mtime = meta.modified().ok();
        {
            let cache = SPA_INDEX_CACHE.read().await;
            if let Some((cached_path, cached_mtime, cached_html)) = cache.as_ref() {
                if cached_path == path && *cached_mtime == mtime {
                    return cached_html.to_string();
                }
            }
        }
        if let Ok(contents) = tokio::fs::read_to_string(path).await {
            let shared: Arc<str> = Arc::from(contents.as_str());
            *SPA_INDEX_CACHE.write().await = Some((path.clone(), mtime, shared));
            return contents;
        }
    }
    FALLBACK_HTML.to_string()
}

async fn spa_index_handler(
    session: Option<Extension<SessionContext>>,
    Extension(engine): Extension<Arc<BosEngine>>,
    Extension(node_config): Extension<Arc<NodeConfig>>,
) -> Response {
    let index_name = &node_config.ui.index_file;
    let candidates = [
        std::path::Path::new(&node_config.ui.static_dir).join(index_name),
        std::path::PathBuf::from("ui/dist").join(index_name),
        std::path::PathBuf::from("../ui/dist").join(index_name),
        std::path::PathBuf::from("../../ui/dist").join(index_name),
    ];

    let mut html = load_spa_index_html(&candidates).await;

    let signed_in = session
        .as_ref()
        .is_some_and(|Extension(ctx)| !(ctx.roles.is_empty() && ctx.user_id.is_nil()));

    let mut head_inject = String::new();
    if let Some(svc) = engine.page_service() {
        let published = if signed_in {
            svc.manifest()
                .map(|(etag, body)| (etag, body.as_ref().clone()))
        } else {
            svc.public_manifest()
        };
        if let Some((etag, manifest_bytes)) = published {
            if let Ok(manifest_val) = serde_json::from_slice::<serde_json::Value>(&manifest_bytes) {
                let bootstrap = serde_json::json!({
                    "manifest": manifest_val,
                    "manifestEtag": etag,
                });
                let bootstrap_json = bootstrap.to_string().replace("</", "<\\/");
                head_inject.push_str(&format!(
                    "\n<script id=\"__BOS_BOOTSTRAP__\" type=\"application/json\">{}</script>",
                    bootstrap_json
                ));
            }
        }
    }

    if !head_inject.is_empty() {
        if let Some(pos) = html.rfind("</head>") {
            html.insert_str(pos, &head_inject);
        } else {
            html.push_str(&head_inject);
        }
    }

    let mut res = (StatusCode::OK, html).into_response();
    let h = res.headers_mut();
    h.insert(
        axum::http::header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    h.insert(
        axum::http::header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache, must-revalidate"),
    );
    res
}

async fn designer_unavailable() -> StatusCode {
    StatusCode::NOT_FOUND
}

async fn node_info_handler(
    session: Option<Extension<SessionContext>>,
    Extension(engine): Extension<Arc<BosEngine>>,
    node_config_opt: Option<Extension<Arc<NodeConfig>>>,
) -> Response {
    if session.is_none() {
        return (
            StatusCode::OK,
            Json(serde_json::json!({
                "status": "alive",
                "version": env!("CARGO_PKG_VERSION"),
            })),
        )
            .into_response();
    }
    let (
        node_id,
        node_name,
        role,
        default_tenant,
        default_company,
        ui_enabled,
        nas_enabled,
        maintenance_mode,
        _emergency_username,
    ) = match node_config_opt {
        Some(Extension(cfg)) => (
            cfg.node.id.clone(),
            cfg.node.name.clone(),
            format!("{:?}", cfg.node.role).to_lowercase(),
            cfg.defaults.default_tenant.clone(),
            cfg.defaults.default_company.clone(),
            cfg.ui.enabled,
            cfg.nas_worker.enabled,
            cfg.security.maintenance_mode,
            cfg.security.emergency_username.clone(),
        ),
        None => (
            "node-default".to_string(),
            "BOS Default Node".to_string(),
            "all_in_one".to_string(),
            "DEFAULT".to_string(),
            "MAIN".to_string(),
            true,
            false,
            false,
            "emergency.admin".to_string(),
        ),
    };

    let active_db = engine.active_db_name().await;

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "status": "alive",
            "version": env!("CARGO_PKG_VERSION"),
            "nodeId": node_id,
            "nodeName": node_name,
            "role": role,
            "activeDatabase": active_db,
            "defaultTenant": default_tenant,
            "defaultCompany": default_company,
            "uiEnabled": ui_enabled,
            "nasWorkerEnabled": nas_enabled,
            "maintenanceMode": maintenance_mode,
            "kernelVersion": "0.1.0",
            "serverTime": chrono::Utc::now().to_rfc3339()
        })),
    )
        .into_response()
}

fn is_superuser_roles(roles: &[String]) -> bool {
    roles.iter().any(|r| {
        r.eq_ignore_ascii_case("SUPER")
            || r.eq_ignore_ascii_case("Admin")
            || r.eq_ignore_ascii_case("Global Admin")
    })
}

pub(crate) struct ResolvedSession(pub SessionContext);

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for ResolvedSession {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        if let Some(ctx) = parts.extensions.get::<SessionContext>() {
            return Ok(Self(ctx.clone()));
        }
        extract_context(&parts.headers).map(Self)
    }
}

pub(crate) fn extract_context(headers: &HeaderMap) -> Result<SessionContext, Response> {
    if let Some(raw) = headers.get("x-bos-session").and_then(|value| value.to_str().ok()) {
        if let Ok(ctx) = serde_json::from_str::<SessionContext>(raw) {
            return Ok(ctx);
        }
    }
    let tenant_id = headers
        .get("x-bos-tenant-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or_else(Uuid::nil);
    let company_id = headers
        .get("x-bos-company-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or_else(Uuid::nil);
    let user_id = headers
        .get("x-bos-user-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or_else(Uuid::nil);
    let roles = headers
        .get("x-bos-roles")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(',').map(|r| r.trim().to_string()).collect())
        // No implicit privileges: protected routes always receive a server-built
        // x-bos-session from auth_guard; anything else is anonymous.
        .unwrap_or_default();

    Ok(SessionContext {
        tenant_id,
        company_id,
        user_id,
        roles,
    })
}

/// Object-level ACL gate. `ExecuteEntity` only proves a session exists; this enforces
/// permission-set grants (fail-closed for non-privileged roles).
pub(crate) async fn require_entity_permission(
    engine: &BosEngine,
    ctx: &SessionContext,
    entity: &str,
    action: &str,
) -> Result<(), Response> {
    match engine.check_permission(ctx, entity, action).await {
        Ok(true) => Ok(()),
        Ok(false) => Err((
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "error": "Permission denied",
                "message": format!("Missing {action} permission on {entity}"),
                "code": "PERMISSION_DENIED",
                "entity": entity,
                "action": action,
            })),
        )
            .into_response()),
        Err(e) => Err(AppError::from_runtime_error(&e).into_response()),
    }
}

fn push_table_name(names: &mut Vec<String>, value: Option<&serde_json::Value>) {
    let Some(name) = value.and_then(|item| item.as_str()).map(str::trim).filter(|item| !item.is_empty()) else {
        return;
    };
    if names.iter().any(|existing| existing.eq_ignore_ascii_case(name)) {
        return;
    }
    names.push(name.to_string());
}

fn collect_query_tables(node: &serde_json::Value, names: &mut Vec<String>) {
    push_table_name(names, node.get("table_name"));
    for key in ["elements", "data_items", "dataItems"] {
        if let Some(children) = node.get(key).and_then(|value| value.as_array()) {
            for child in children {
                collect_query_tables(child, names);
            }
        }
    }
}

fn collect_view_tables(definition: &serde_json::Value, names: &mut Vec<String>) {
    push_table_name(names, definition.get("source_table"));
    if let Some(joins) = definition.get("joins").and_then(|value| value.as_array()) {
        for join in joins {
            push_table_name(names, join.get("target_table"));
        }
    }
}

async fn object_read_tables(engine: &BosEngine, name: &str) -> Result<Vec<String>, RuntimeError> {
    let Some(object) = engine.get_meta_object(name).await? else {
        return Ok(Vec::new());
    };
    let mut names = Vec::new();
    match object.object_type.to_ascii_lowercase().as_str() {
        "view" => collect_view_tables(&object.definition, &mut names),
        "query" => collect_query_tables(&object.definition, &mut names),
        _ => {}
    }
    Ok(names)
}

async fn require_named_object(
    engine: &BosEngine,
    ctx: &SessionContext,
    name: &str,
) -> Result<(), Response> {
    if crate::capability::is_entry_point_object(name, "Execute") {
        return Ok(());
    }
    match engine.check_permission(ctx, name, "Execute").await {
        Ok(execute) => {
            let tables = if execute {
                Vec::new()
            } else {
                object_read_tables(engine, name).await.map_err(|e| AppError::from_runtime_error(&e).into_response())?
            };
            let mut reads = Vec::with_capacity(tables.len());
            let mut denial = None;
            if !execute {
                for table in &tables {
                    if let Err(resp) = require_entity_permission(engine, ctx, table, "read").await {
                        reads.push(false);
                        denial = Some(resp);
                        break;
                    }
                    reads.push(true);
                }
            }
            if crate::named_object_permitted(execute, &reads) {
                Ok(())
            } else {
                Err(denial.unwrap_or_else(|| {
                    (
                        StatusCode::FORBIDDEN,
                        Json(serde_json::json!({
                            "error": "Permission denied",
                            "message": format!("Missing Execute permission on {name}"),
                            "code": "PERMISSION_DENIED",
                            "entity": name,
                            "action": "Execute",
                        })),
                    )
                        .into_response()
                }))
            }
        }
        Err(e) => Err(AppError::from_runtime_error(&e).into_response()),
    }
}


async fn setup_provision_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(body): Json<FirstRunProvisionRequest>,
) -> Response {
    if workspace_is_sealed(&engine).await {
        return sealed_setup_response();
    }
    let provided_tok = headers
        .get("x-bos-setup-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| body.setup_token.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string))
        .unwrap_or_default();

    match engine.authorize_setup_token(&provided_tok).await {
        Ok(()) => {}
        Err(crate::setup_token::SetupDenial::Sealed) => return sealed_setup_response(),
        Err(denial) => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({
                    "code": denial.code(),
                    "error": denial.message()
                })),
            )
                .into_response();
        }
    }

    match engine.first_run_provision(body).await {
        Ok(session) => {
            let _ = engine.consume_setup_token(&provided_tok).await;
            let mut resp = (StatusCode::CREATED, Json(session.clone())).into_response();
            if let Some(token) = session.get("token").and_then(|v| v.as_str()) {
                if !token.is_empty() {
                    if let Ok(hdr) = HeaderValue::from_str(&session_cookie(token)) {
                        resp.headers_mut().insert(axum::http::header::SET_COOKIE, hdr);
                    }
                }
            }
            resp
        }
        Err(err) => {
            tracing::warn!("setup_provision_handler failed: {err}");
            AppError::from_runtime_error(&err).into_response()
        }
    }
}


#[derive(Debug, Deserialize)]
pub struct PrivilegedOverrideRequest {
    pub column: String,
    pub new_value: String,
    pub reason: String,
    pub ticket: String,
    pub authorizer: String,
}

async fn privileged_override(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path((table, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(req): Json<PrivilegedOverrideRequest>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    let record_id = match Uuid::parse_str(&id) {
        Ok(u) => u,
        Err(_) => {
            return AppError::new(StatusCode::BAD_REQUEST, "Invalid UUID format".to_string())
                .into_response();
        }
    };

    match engine
        .update_privileged(
            &table,
            record_id,
            &req.column,
            &req.new_value,
            &req.reason,
            &req.ticket,
            &req.authorizer,
            &ctx,
        )
        .await
    {
        Ok(_) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "success": true,
                "message": "Privileged audit override executed and recorded into _system_privileged_audit_log"
            })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

// --- Meta-Objects & System Provisioning Handlers ---

#[derive(Debug, Deserialize, Default)]
pub struct ProvisionSystemRequest {
    pub storage_strategy: Option<String>,
}



fn collect_part_pages(controls: &[bosc_ir::PageControlIR], out: &mut Vec<String>) {
    for control in controls {
        let kind = control.kind.to_ascii_lowercase();
        if kind == "part" || kind == "factbox" || kind == "subform" {
            let named = ["subPage", "pagePart", "page", "SubPage"]
                .iter()
                .find_map(|key| control.properties.get(*key));
            let page = named
                .map(String::as_str)
                .or(control.source_expr.as_deref())
                .unwrap_or("")
                .trim();
            if !page.is_empty() && !out.iter().any(|known| known.eq_ignore_ascii_case(page)) {
                out.push(page.to_string());
            }
        }
        collect_part_pages(&control.children, out);
    }
}

/// One Role Center request loads every part list on the caller's session.
async fn role_center_parts_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    let page = match engine.resolve_page(&name).await {
        Ok(Some(page)) => page,
        Ok(None) => {
            return AppError::new(StatusCode::NOT_FOUND, format!("Page '{}' not found", name)).into_response();
        }
        Err(e) => return AppError::from_runtime_error(&e).into_response(),
    };
    let mut part_pages = Vec::new();
    collect_part_pages(&page.page.controls, &mut part_pages);
    let mut parts = serde_json::Map::new();
    for part_name in part_pages {
        let part = match engine.resolve_page(&part_name).await {
            Ok(Some(part)) => part,
            Ok(None) => continue,
            Err(e) => return AppError::from_runtime_error(&e).into_response(),
        };
        let Some(table) = part.page.source_table.clone().filter(|table| !table.trim().is_empty()) else {
            continue;
        };
        if let Err(resp) = require_entity_permission(&engine, &ctx, &table, "read").await {
            let _ = resp;
            continue;
        }
        let params = crate::EntityQueryParams {
            fields: None,
            limit: Some(8),
            offset: None,
            page: Some(1),
            sort: None,
            filter: None,
            count: Some(true),
            after: None,
        };
        match engine.query_records_paginated(&table, &params, &ctx).await {
            Ok(result) => match serde_json::to_value(&result) {
                Ok(value) => {
                    parts.insert(table, value);
                }
                Err(e) => {
                    return AppError::new(StatusCode::INTERNAL_SERVER_ERROR, format!("Part '{}' could not be read: {e}", part_name),
                    )
                    .into_response();
                }
            },
            Err(e) => return AppError::from_runtime_error(&e).into_response(),
        }
    }
    (StatusCode::OK, Json(serde_json::json!({ "parts": parts }))).into_response()
}

async fn get_resolved_page_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
) -> Response {
    match engine.resolve_page(&name).await {
        Ok(Some(resolved)) => (StatusCode::OK, Json(resolved)).into_response(),
        Ok(None) => AppError::new(StatusCode::NOT_FOUND, format!("Page '{}' not found", name),
        )
        .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

async fn get_ambient_dts_handler(Extension(engine): Extension<Arc<BosEngine>>) -> Response {
    let dts = engine.generate_ambient_dts().await;
    (
        StatusCode::OK,
        [(
            axum::http::header::CONTENT_TYPE,
            "application/typescript; charset=utf-8",
        )],
        dts,
    )
        .into_response()
}

async fn list_packages_handler(Extension(engine): Extension<Arc<BosEngine>>) -> Response {
    match engine.list_packages().await {
        Ok(packages) => (StatusCode::OK, Json(packages)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct ExecuteCodeunitRequest {
    pub method: String,
    pub params: Option<serde_json::Value>,
    #[serde(default)]
    pub ui_answers: std::collections::HashMap<String, bool>,
}

#[derive(Debug, Deserialize, Default)]
pub struct InstallPackageQuery {
    pub db: Option<String>,
    pub database: Option<String>,
    /// Permit schema changes that delete or truncate data.
    #[serde(default)]
    pub allow_destructive: bool,
    /// Preview SchemaSync + onUpgrade intent without mutating catalog/vault.
    #[serde(default)]
    pub dry_run: bool,
}

async fn install_package_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Query(query): Query<InstallPackageQuery>,
    Json(bundle): Json<bosc_ir::PackageBundleIR>,
) -> Response {
    let target_db = query.db.or(query.database).or_else(|| {
        headers
            .get("x-bos-database")
            .and_then(|v| v.to_str().ok().map(|s| s.to_string()))
    });

    let outcome = if let Some(db_name) = target_db {
        install_to_selected_db(
            &engine,
            &db_name,
            bundle,
            query.allow_destructive,
            query.dry_run,
        )
        .await
    } else {
        engine
            .install_package_ex(bundle, query.allow_destructive, query.dry_run)
            .await
    };
    match outcome {
        Ok(res) => {
            let status = if res.dry_run {
                StatusCode::OK
            } else {
                StatusCode::CREATED
            };
            (status, Json(res)).into_response()
        }
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

/// 409 when a deployment was refused because it would lose data; 400 for every other failure.
async fn install_package_to_database_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
    Query(query): Query<InstallPackageQuery>,
    Json(bundle): Json<bosc_ir::PackageBundleIR>,
) -> Response {
    match install_to_selected_db(
        &engine,
        &name,
        bundle,
        query.allow_destructive,
        query.dry_run,
    )
    .await
    {
        Ok(res) => {
            let status = if res.dry_run {
                StatusCode::OK
            } else {
                StatusCode::CREATED
            };
            (status, Json(res)).into_response()
        }
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

async fn install_to_selected_db(
    engine: &BosEngine,
    db_name: &str,
    bundle: bosc_ir::PackageBundleIR,
    allow_destructive: bool,
    dry_run: bool,
) -> Result<crate::package_manager::PackageInstallResult, RuntimeError> {
    let current_url = engine.active_url().await;
    let target_url = if db_name.starts_with("postgres://") || db_name.starts_with("postgresql://") {
        db_name.to_string()
    } else {
        crate::db_manager::DatabaseManager::validate_db_name(db_name)?;
        crate::db_manager::DatabaseManager::replace_database_name(&current_url, db_name)
    };

    let target_pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(5)
        .connect(&target_url)
        .await?;

    let sys_status = crate::meta_manager::MetaManager::get_system_status(&target_pool).await?;
    if !sys_status.is_provisioned {
        let _ =
            crate::meta_manager::MetaManager::provision_system_kernel(&target_pool, None).await?;
    }

    let res = crate::package_manager::PackageManager::install_package(
        &target_pool,
        bundle,
        None,
        allow_destructive,
        dry_run,
    )
    .await?;
    let _ = target_pool.close().await;
    Ok(res)
}

async fn export_package_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(id): Path<String>,
) -> Response {
    match engine.export_package(&id).await {
        Ok(bundle) => (StatusCode::OK, Json(bundle)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

async fn register_table_extension_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(req): Json<RegisterTableExtensionRequest>,
) -> Response {
    match engine.register_table_extension(req).await {
        Ok(ext) => (StatusCode::CREATED, Json(ext)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

async fn register_codeunit_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(cu): Json<bosc_ir::CodeunitIR>,
) -> Response {
    let cu_name = cu.name.clone();
    match engine.register_codeunit(cu).await {
        Ok(id) => (
            StatusCode::CREATED,
            Json(serde_json::json!({ "success": true, "id": id, "name": cu_name })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

async fn execute_codeunit_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
    Json(req): Json<ExecuteCodeunitRequest>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    // Soft-auth procedures are host-only (password/passkey/OIDC HTTP handlers).
    if name.eq_ignore_ascii_case("AuthManager")
        && matches!(
            req.method.trim(),
            "PasskeyAuthenticate"
                | "Authenticate"
                | "CompletePasskeyLogin"
                | "CompleteOidcLogin"
                | "MintVerifiedSession"
        )
    {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "error": "This authentication procedure cannot be invoked over the codeunit API",
                "code": "AUTH_PROCEDURE_HOST_ONLY",
            })),
        )
            .into_response();
    }
    if let Err(resp) = require_entity_permission(&engine, &ctx, &name, "Execute").await {
        return resp;
    }
    let params = req.params.unwrap_or(serde_json::json!({}));
    match engine
        .execute_procedure_with(&name, &req.method, params, &ctx, req.ui_answers)
        .await
    {
        Ok(res) => (StatusCode::OK, Json(res)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct RunTestsRequest {
    pub filter: Option<String>,
}

async fn run_tests_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    req_opt: Option<Json<RunTestsRequest>>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    let filter = req_opt.and_then(|r| r.filter.clone());
    match engine.run_tests(filter.as_deref(), &ctx).await {
        Ok(results) => (StatusCode::OK, Json(results)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

async fn apply_table_script_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(table): Path<String>,
    Json(req): Json<ApplyTableScriptRequest>,
) -> Response {
    match engine.apply_table_script(&table, req).await {
        Ok(res) => (StatusCode::OK, Json(res)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

async fn compile_script_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(mut req): Json<CompileScriptRequest>,
) -> Response {
    req.apply = false;
    match engine.compile_script(req).await {
        Ok(res) => (StatusCode::OK, Json(res)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

async fn apply_script_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(mut req): Json<CompileScriptRequest>,
) -> Response {
    req.apply = true;
    match engine.compile_script(req).await {
        Ok(res) => (StatusCode::OK, Json(res)).into_response(),
        Err(e) => {
            eprintln!("APPLY_SCRIPT_ERROR: {:?}", e);
            AppError::from_runtime_error(&e).into_response()
        }
    }
}

async fn update_entity(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path((table, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(payload): Json<serde_json::Value>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    if let Err(resp) = require_entity_permission(&engine, &ctx, &table, "modify").await {
        return resp;
    }
    let record_id = match Uuid::parse_str(&id) {
        Ok(u) => u,
        Err(_) => {
            return AppError::new(StatusCode::BAD_REQUEST, "Invalid UUID format".to_string())
                .into_response();
        }
    };
    let req_hash = crate::json_sha256_checksum(&serde_json::json!({
        "op": "update",
        "table": &table,
        "id": record_id,
        "payload": &payload
    }));
    if let Some(replay) = replay_idempotent(&engine, &ctx, &headers, &req_hash).await {
        return replay;
    }

    match engine.update_record(&table, record_id, payload, &ctx).await {
        Ok(mut updated_record) => {
            let messages = if let Some(msgs) = updated_record
                .as_object_mut()
                .and_then(|o| o.remove("_system_messages"))
            {
                msgs.as_array().cloned().unwrap_or_default()
            } else {
                Vec::new()
            };
            let mut notifs = vec![crate::Notification::success(format!(
                "Record updated in {}",
                table
            ))];
            for m in &messages {
                if let Some(notif) = entity_routes::notification_from_system_message(m) {
                    notifs.push(notif);
                }
            }
            let body = serde_json::json!({
                "success": true,
                "_id": record_id,
                "data": updated_record,
                "message": format!("Record updated in {}", table),
                "messages": messages
            });
            store_idempotent(&engine, &ctx, &headers, &req_hash, StatusCode::OK, &body).await;
            json_response_with_notifications(StatusCode::OK, body, notifs)
        }
        Err(RuntimeError::ConcurrencyConflict(msg)) => {
            release_idempotent(&engine, &ctx, &headers).await;
            (
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "error": msg.clone(),
                    "conflict": true,
                    "message": msg
                })),
            )
                .into_response()
        }
        Err(RuntimeError::VersionRequired(msg)) => {
            release_idempotent(&engine, &ctx, &headers).await;
            (
                StatusCode::PRECONDITION_REQUIRED,
                Json(serde_json::json!({
                    "error": msg.clone(),
                    "version_required": true,
                    "message": msg
                })),
            )
                .into_response()
        }
        Err(RuntimeError::ImmutableLedger(msg)) => {
            release_idempotent(&engine, &ctx, &headers).await;
            (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({
                    "error": msg.clone(),
                    "immutable": true,
                    "message": msg
                })),
            )
                .into_response()
        }
        Err(e) => {
            release_idempotent(&engine, &ctx, &headers).await;
            AppError::from_runtime_error(&e).into_response()
        }
    }
}

async fn delete_entity(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path((table, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    if let Err(resp) = require_entity_permission(&engine, &ctx, &table, "delete").await {
        return resp;
    }
    let record_id = match Uuid::parse_str(&id) {
        Ok(u) => u,
        Err(_) => {
            return AppError::new(StatusCode::BAD_REQUEST, "Invalid UUID format".to_string())
                .into_response();
        }
    };
    let req_hash = crate::json_sha256_checksum(&serde_json::json!({
        "op": "delete",
        "table": &table,
        "id": record_id
    }));
    if let Some(replay) = replay_idempotent(&engine, &ctx, &headers, &req_hash).await {
        return replay;
    }

    match engine.delete_record(&table, record_id, &ctx).await {
        Ok(deleted_rec) => {
            let notifs = vec![crate::Notification::info(format!(
                "Record deleted from {}",
                table
            ))];
            let body = serde_json::json!({
                "success": true,
                "_id": record_id,
                "data": deleted_rec,
                "message": format!("Record deleted from {}", table)
            });
            store_idempotent(&engine, &ctx, &headers, &req_hash, StatusCode::OK, &body).await;
            json_response_with_notifications(StatusCode::OK, body, notifs)
        }
        Err(RuntimeError::NotFound(t, r)) => {
            release_idempotent(&engine, &ctx, &headers).await;
            AppError::new(StatusCode::NOT_FOUND, format!("Record not found in {}: {}", t, r),
            )
            .into_response()
        }
        Err(RuntimeError::ImmutableLedger(msg)) => {
            release_idempotent(&engine, &ctx, &headers).await;
            (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({
                    "error": msg.clone(),
                    "immutable": true,
                    "message": msg
                })),
            )
                .into_response()
        }
        Err(e) => {
            release_idempotent(&engine, &ctx, &headers).await;
            AppError::from_runtime_error(&e).into_response()
        }
    }
}

async fn lock_entity() -> Response {
    (
        StatusCode::GONE,
        Json(serde_json::json!({
            "code": "HTTP_LOCK_PROHIBITED",
            "error": "HTTP record locks are not supported. Save the record in one request."
        })),
    )
        .into_response()
}

async fn lock_table_handler() -> Response {
    (
        StatusCode::GONE,
        Json(serde_json::json!({
            "code": "HTTP_LOCK_PROHIBITED",
            "error": "HTTP table locks are not supported."
        })),
    )
        .into_response()
}

async fn execute_graphql_query(
    Extension(engine): Extension<Arc<BosEngine>>,
    headers: HeaderMap,
    Json(req): Json<QueryRequest>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    if let Err(resp) = require_entity_permission(&engine, &ctx, &req.entity, "read").await {
        return resp;
    }
    for include in req.include.iter().flatten() {
        let related = include.entity.as_deref().unwrap_or(&include.relation);
        if let Err(resp) = require_entity_permission(&engine, &ctx, related, "read").await {
            return resp;
        }
    }
    match engine.execute_query(&req, &ctx).await {
        Ok(items) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "success": true,
                "entity": req.entity,
                "count": items.len(),
                "data": items
            })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct PipelinedQueryBatchRequest {
    pub queries: Vec<crate::pipelined_pg::PipelinedQuery>,
}

/// Runs caller-supplied SQL, so object and field permissions cannot apply. Platform admins only.
async fn execute_pipelined_query_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    headers: HeaderMap,
    Json(req): Json<PipelinedQueryBatchRequest>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    match engine.execute_pipelined_batch(&ctx, &req.queries).await {
        Ok(results) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "success": true,
                "count": results.len(),
                "data": results,
            })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

#[derive(Debug, Deserialize)]
struct InlineRuleEvalRequest {
    decision: serde_json::Value,
    #[serde(default)]
    context: serde_json::Value,
}

async fn register_decision_rule_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(key): Path<String>,
    headers: HeaderMap,
    Json(decision): Json<serde_json::Value>,
) -> Response {
    if let Err(resp) = extract_context(&headers) {
        return resp;
    }
    match engine.rules_engine.register_rule(&key, decision) {
        Ok(()) => (
            StatusCode::CREATED,
            Json(serde_json::json!({ "success": true, "key": key })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

async fn evaluate_decision_rule_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(key): Path<String>,
    headers: HeaderMap,
    Json(context): Json<serde_json::Value>,
) -> Response {
    if let Err(resp) = extract_context(&headers) {
        return resp;
    }
    match engine.rules_engine.evaluate(&key, context) {
        Ok(result) => (StatusCode::OK, Json(serde_json::json!({ "result": result }))).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

async fn evaluate_inline_rule_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    headers: HeaderMap,
    Json(req): Json<InlineRuleEvalRequest>,
) -> Response {
    if let Err(resp) = extract_context(&headers) {
        return resp;
    }
    match engine.rules_engine.evaluate_inline(req.decision, req.context) {
        Ok(result) => (StatusCode::OK, Json(serde_json::json!({ "result": result }))).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct EnqueueJobRequest {
    pub job_type: String,
    pub codeunit_name: String,
    pub method_name: String,
    pub payload: Option<serde_json::Value>,
    pub chunk_size: Option<usize>,
}

async fn enqueue_job_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(req): Json<EnqueueJobRequest>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    let payload = req.payload.unwrap_or(serde_json::json!({}));
    let chunk_size = req.chunk_size.unwrap_or(500);

    match engine
        .enqueue_job(
            &ctx,
            &req.job_type,
            &req.codeunit_name,
            &req.method_name,
            payload,
            chunk_size,
            None,
        )
        .await
    {
        Ok(job_id) => (
            StatusCode::ACCEPTED,
            Json(serde_json::json!({
                "success": true,
                "job_id": job_id,
                "message": "Job enqueued successfully"
            })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

async fn execute_next_job_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    match engine.execute_next_job(Some(&ctx)).await {
        Ok(Some(job_id)) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "success": true,
                "processed_job_id": job_id,
                "message": "Processed next ready job from queue"
            })),
        )
            .into_response(),
        Ok(None) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "success": true,
                "processed_job_id": null,
                "message": "No ready jobs in queue"
            })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

// ---------------------------------------------------------------------------
// Event Subscriber Handlers
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct RegisterSubscriberRequest {
    pub id: Option<Uuid>,
    pub publisher: String,
    pub event_name: String,
    pub subscriber_name: String,
    pub method_name: String,
    pub priority: Option<i32>,
    pub script: String,
    pub is_active: Option<bool>,
}

async fn list_subscribers_handler(Extension(engine): Extension<Arc<BosEngine>>) -> Response {
    let subs = engine.event_registry.list_all();
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "success": true,
            "count": subs.len(),
            "subscribers": subs
        })),
    )
        .into_response()
}

async fn register_subscriber_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(req): Json<RegisterSubscriberRequest>,
) -> Response {
    let pool = engine.pool().await;
    let sub = crate::EventSubscriber {
        id: req.id.unwrap_or_else(Uuid::new_v4),
        publisher: req.publisher,
        event_name: req.event_name,
        subscriber_name: req.subscriber_name,
        method_name: req.method_name,
        priority: req.priority.unwrap_or(100),
        script: req.script,
        is_active: req.is_active.unwrap_or(true),
    };
    match engine.event_registry.persist_subscriber(&pool, sub).await {
        Ok(id) => (
            StatusCode::CREATED,
            Json(serde_json::json!({
                "success": true,
                "subscriber_id": id,
                "message": "Event subscriber registered and persisted successfully"
            })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct PublishEventRequest {
    pub publisher: String,
    pub event_name: String,
    pub data: serde_json::Value,
}

async fn publish_event_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(req): Json<PublishEventRequest>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    if let Err(resp) = require_entity_permission(&engine, &ctx, &req.publisher, "Execute").await {
        return resp;
    }
    let scope = match engine.begin_scope(&ctx).await {
        Ok(scope) => scope,
        Err(e) => {
            return AppError::from_runtime_error(&e).into_response();
        }
    };
    let outcome = engine
        .event_registry
        .dispatch_in(&req.publisher, &req.event_name, req.data, None, &scope)
        .await;

    match scope.db.finish(outcome).await {
        Ok((data, logs)) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "success": true,
                "publisher": req.publisher,
                "event_name": req.event_name,
                "mutated_data": data,
                "execution_logs": logs
            })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

// ---------------------------------------------------------------------------
// Transactional Event Outbox Handlers
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, Default)]
pub struct ListOutboxQuery {
    pub status: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct EnqueueOutboxRequest {
    pub topic: String,
    pub event_name: String,
    pub payload: serde_json::Value,
    pub aggregate_type: Option<String>,
    pub aggregate_id: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct ProcessOutboxRequest {
    pub batch_size: Option<i64>,
}

async fn list_outbox_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Query(query): Query<ListOutboxQuery>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    let tenant_filter = if crate::is_privileged_role(&ctx.roles) {
        None
    } else {
        Some(ctx.tenant_id)
    };
    let pool = engine.pool().await;
    match crate::event_engine::EventRegistry::list_outbox(
        &pool,
        query.status.as_deref(),
        query.limit.unwrap_or(50),
        tenant_filter,
    )
    .await
    {
        Ok(events) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "success": true,
                "count": events.len(),
                "events": events
            })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

async fn enqueue_outbox_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(req): Json<EnqueueOutboxRequest>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    if let Err(resp) = require_entity_permission(&engine, &ctx, &req.topic, "Execute").await {
        return resp;
    }
    let company_id = if ctx.company_id.is_nil() { None } else { Some(ctx.company_id) };
    let pool = engine.pool().await;
    match crate::event_engine::EventRegistry::enqueue_outbox(
        &pool,
        ctx.tenant_id,
        company_id,
        &req.topic,
        &req.event_name,
        &req.payload,
    )
    .await
    {
        Ok(event_id) => (
            StatusCode::CREATED,
            Json(serde_json::json!({
                "success": true,
                "id": event_id,
                "message": "Event queued into transactional outbox table (_bos_event_outbox)"
            })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

async fn process_outbox_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(req): Json<ProcessOutboxRequest>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    let tenant_filter = if crate::is_privileged_role(&ctx.roles) {
        None
    } else {
        Some(ctx.tenant_id)
    };
    let pool = engine.pool().await;
    let batch_size = req.batch_size.unwrap_or(50);

    match engine
        .event_registry
        .process_outbox_batch(&pool, &engine.script_services(), batch_size, tenant_filter)
        .await
    {
        Ok(summary) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "success": true,
                "summary": summary
            })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

#[derive(Debug, Deserialize)]
struct EmailTestRequest {
    #[serde(default, alias = "accountId")]
    account_id: Option<String>,
    to: String,
}

async fn email_test_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(req): Json<EmailTestRequest>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    let clean_to = req.to.trim();
    if clean_to.is_empty() {
        return AppError::new(StatusCode::BAD_REQUEST, "Recipient email 'to' is required.".to_string())
            .into_response();
    }
    match engine
        .send_test_email(&ctx, req.account_id.as_deref(), clean_to)
        .await
    {
        Ok(receipt) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "success": true,
                "providerMessageId": receipt.provider_message_id,
                "transport": receipt.transport,
                "latencyMs": receipt.latency_ms
            })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

async fn process_email_outbox_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    body: Option<Json<ProcessOutboxRequest>>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    let tenant_filter = if crate::is_privileged_role(&ctx.roles) {
        None
    } else {
        Some(ctx.tenant_id)
    };
    let batch_size = body.and_then(|Json(r)| r.batch_size).unwrap_or(50);

    match engine
        .process_email_outbox_batch(batch_size, tenant_filter)
        .await
    {
        Ok(summary) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "success": true,
                "summary": summary
            })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

// ---------------------------------------------------------------------------
// WebAssembly (Wasm) Host Handlers
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct LoadWasmRequest {
    pub name: String,
    pub code: String,
}

async fn list_wasm_modules_handler(Extension(engine): Extension<Arc<BosEngine>>) -> Response {
    let modules = engine.wasm_engine.list_modules();
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "success": true,
            "count": modules.len(),
            "modules": modules
        })),
    )
        .into_response()
}

async fn load_wasm_module_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(req): Json<LoadWasmRequest>,
) -> Response {
    match engine
        .wasm_engine
        .load_module(&req.name, req.code.as_bytes())
    {
        Ok(_) => (
            StatusCode::CREATED,
            Json(serde_json::json!({
                "success": true,
                "module": req.name,
                "message": "Wasm module loaded and compiled successfully"
            })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct InvokeWasmRequest {
    pub a: Option<f64>,
    pub b: Option<f64>,
    pub fuel_limit: Option<u64>,
}

async fn invoke_wasm_function_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Path((module, func)): Path<(String, String)>,
    Json(req): Json<InvokeWasmRequest>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    if let Err(resp) = require_entity_permission(&engine, &ctx, &module, "Execute").await {
        return resp;
    }
    let a = req.a.unwrap_or(0.0);
    let b = req.b.unwrap_or(0.0);
    match engine.wasm_engine.execute_f64_op(&module, &func, a, b) {
        Ok(res) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "success": true,
                "module": module,
                "function": func,
                "result": res
            })),
        )
            .into_response(),
        Err(e) => {
            // Fallback to integer operation if f64 fails
            match engine
                .wasm_engine
                .execute_i32_op(&module, &func, a as i32, b as i32)
            {
                Ok(i_res) => (
                    StatusCode::OK,
                    Json(serde_json::json!({
                        "success": true,
                        "module": module,
                        "function": func,
                        "result": i_res
                    })),
                )
                    .into_response(),
                Err(_) => AppError::from_runtime_error(&e).into_response(),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Sidecar Microservice Host Handlers
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct RegisterSidecarRequest {
    pub name: String,
    pub endpoint_url: String,
    pub command: Option<String>,
    pub args: Option<Vec<String>>,
    pub description: Option<String>,
}

async fn list_sidecars_handler(Extension(engine): Extension<Arc<BosEngine>>) -> Response {
    let services = engine.sidecar_host.list_services();
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "success": true,
            "count": services.len(),
            "services": services
        })),
    )
        .into_response()
}

async fn register_sidecar_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(req): Json<RegisterSidecarRequest>,
) -> Response {
    match engine.sidecar_host.register_service(
        &req.name,
        &req.endpoint_url,
        req.command,
        req.args.unwrap_or_default(),
        req.description,
    ) {
        Ok(()) => (
            StatusCode::CREATED,
            Json(serde_json::json!({
                "success": true,
                "name": req.name,
                "endpoint_url": req.endpoint_url,
                "message": "Sidecar registered"
            })),
        )
            .into_response(),
        Err(err) => {
            tracing::warn!("request failed: {err}");
            AppError::new(StatusCode::BAD_REQUEST, "The request could not be completed.".to_string(),
            )
            .into_response()
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct CallSidecarRequest {
    pub path: Option<String>,
    pub payload: Option<serde_json::Value>,
}

async fn call_sidecar_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
    Json(req): Json<CallSidecarRequest>,
) -> Response {
    let path = req.path.unwrap_or_default();
    let payload = req.payload.unwrap_or(serde_json::json!({}));
    match engine.sidecar_host.invoke(&name, &path, &payload).await {
        Ok(res) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "success": true,
                "sidecar": name,
                "response": res
            })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

async fn check_sidecar_health_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
) -> Response {
    let healthy = engine.sidecar_host.check_health(&name).await;
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "success": true,
            "sidecar": name,
            "is_healthy": healthy,
            "status": if healthy { "Running" } else { "Unhealthy" }
        })),
    )
        .into_response()
}

#[derive(Debug, Deserialize)]
struct NavMenuExecuteRequest {
    #[serde(default)]
    menu: Option<String>,
    #[serde(default)]
    menu_name: Option<String>,
    #[serde(default)]
    item_id: Option<String>,
    #[serde(default)]
    params: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct NavMenuBadgeRequest {
    #[serde(default)]
    menu: Option<String>,
    #[serde(default)]
    menu_name: Option<String>,
    #[serde(default)]
    item_id: Option<String>,
}

fn nav_text<'a>(item: &'a serde_json::Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|key| {
        item.get(*key)
            .and_then(|value| value.as_str())
            .filter(|text| !text.trim().is_empty())
    })
}

async fn execute_navmenu_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(req): Json<NavMenuExecuteRequest>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    let menu = req.menu.or(req.menu_name).unwrap_or_default();
    let item_id = req.item_id.unwrap_or_default();
    let item = match engine.find_stored_nav_item(&menu, &item_id).await {
        Ok(item) => item,
        Err(e) => return AppError::from_runtime_error(&e).into_response(),
    };
    let params = req.params.unwrap_or_else(|| serde_json::json!({}));
    let script = nav_text(&item, &["action_script", "actionScript"]);
    let codeunit = nav_text(&item, &["codeunit"]);
    let method = nav_text(&item, &["method"]).unwrap_or("run");
    let target = nav_text(&item, &["target_type", "targetType"]).unwrap_or("");
    let outcome = if target.eq_ignore_ascii_case("script") || (script.is_some() && codeunit.is_none()) {
        let Some(script) = script else {
            return AppError::bad_request("The stored menu item has no action script.").into_response();
        };
        engine
            .execute_navmenu_action("script", None, None, Some(script), params, &ctx)
            .await
    } else if let Some(codeunit) = codeunit {
        if codeunit.eq_ignore_ascii_case("AuthManager")
            && matches!(
                method.to_ascii_lowercase().as_str(),
                "authenticate"
                    | "passkeyauthenticate"
                    | "completepasskeylogin"
                    | "completeoidclogin"
                    | "mintverifiedsession"
            )
        {
            return (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({
                    "error": "This authentication procedure cannot be invoked from a menu",
                    "code": "AUTH_PROCEDURE_HOST_ONLY",
                })),
            )
                .into_response();
        }
        if let Err(resp) = require_entity_permission(&engine, &ctx, codeunit, "Execute").await {
            return resp;
        }
        engine
            .execute_navmenu_action("codeunit", Some(codeunit), Some(method), None, params, &ctx)
            .await
    } else {
        return AppError::bad_request("The stored menu item has no action.").into_response();
    };
    match outcome {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

async fn eval_navmenu_badge_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(req): Json<NavMenuBadgeRequest>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    let menu = req.menu.or(req.menu_name).unwrap_or_default();
    let item_id = req.item_id.unwrap_or_default();
    let item = match engine.find_stored_nav_item(&menu, &item_id).await {
        Ok(item) => item,
        Err(e) => return AppError::from_runtime_error(&e).into_response(),
    };
    let script = nav_text(&item, &["badge_script", "badgeScript"]);
    let codeunit = nav_text(&item, &["badge_codeunit", "badgeCodeunit"]);
    let method = nav_text(&item, &["badge_method", "badgeMethod"]).unwrap_or("run");
    let target = nav_text(&item, &["badge_type", "badgeType"]).unwrap_or("");
    let count = if target.eq_ignore_ascii_case("script") || (script.is_some() && codeunit.is_none()) {
        let Some(script) = script else {
            return AppError::bad_request("The stored menu item has no badge script.").into_response();
        };
        engine.eval_navmenu_badge("script", None, None, Some(script), &ctx).await
    } else if let Some(codeunit) = codeunit {
        if let Err(resp) = require_entity_permission(&engine, &ctx, codeunit, "Execute").await {
            return resp;
        }
        engine
            .eval_navmenu_badge("codeunit", Some(codeunit), Some(method), None, &ctx)
            .await
    } else {
        return AppError::bad_request("The stored menu item has no badge.").into_response();
    };
    match count {
        Ok(count) => (
            StatusCode::OK,
            Json(serde_json::json!({ "success": true, "count": count })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct ViewQueryParams {
    pub filter: Option<String>,
    pub order_by: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

async fn get_view_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
    Query(params): Query<ViewQueryParams>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    if let Err(resp) = require_named_object(&engine, &ctx, &name).await {
        return resp;
    }
    let filter_val = params.filter.and_then(|f| serde_json::from_str(&f).ok());
    let limit = params.limit.unwrap_or(100);
    let offset = params.offset.unwrap_or(0);

    match engine
        .execute_view(
            &name,
            filter_val,
            params.order_by.as_deref(),
            limit,
            offset,
            &ctx,
        )
        .await
    {
        Ok(results) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "success": true,
                "view": name,
                "count": results.len(),
                "data": results
            })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct RefreshViewRequest {
    pub concurrently: Option<bool>,
}

async fn refresh_view_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
    req_opt: Option<Json<RefreshViewRequest>>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    if let Err(resp) = require_named_object(&engine, &ctx, &name).await {
        return resp;
    }
    let conc = req_opt
        .map(|r| r.concurrently.unwrap_or(false))
        .unwrap_or(false);
    match engine.refresh_view(&name, conc).await {
        Ok(_) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "success": true,
                "view": name,
                "message": format!("View '{}' refreshed successfully", name)
            })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct ExecuteQueryRequest {
    pub params: Option<serde_json::Value>,
}

async fn execute_query_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
    req_opt: Option<Json<ExecuteQueryRequest>>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    if let Err(resp) = require_named_object(&engine, &ctx, &name).await {
        return resp;
    }
    let params = req_opt
        .and_then(|r| r.params.clone())
        .unwrap_or(serde_json::json!({}));

    match engine.execute_named_query(&name, params, &ctx).await {
        Ok(results) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "success": true,
                "query": name,
                "count": results.len(),
                "data": results
            })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct CheckPermissionRequest {
    pub entity: String,
    pub action: String,
}

async fn check_permission_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(req): Json<CheckPermissionRequest>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    match engine
        .check_permission(&ctx, &req.entity, &req.action)
        .await
    {
        Ok(allowed) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "entity": req.entity,
                "action": req.action,
                "allowed": allowed
            })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct SendNotificationRequest {
    #[serde(default = "default_severity")]
    pub severity: String,
    #[serde(default = "default_target")]
    pub target: String,
    pub title: Option<String>,
    pub message: String,
    pub field: Option<String>,
    pub code: Option<String>,
    pub details: Option<String>,
    pub duration_ms: Option<u64>,
}

fn default_severity() -> String {
    "info".to_string()
}

fn default_target() -> String {
    "toast".to_string()
}

async fn notification_stream_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
) -> Sse<impl futures_util::stream::Stream<Item = Result<Event, std::convert::Infallible>>> {
    let rx = engine.notification_hub.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|item| match item {
        Ok(notification) => {
            let json = serde_json::to_string(&notification).unwrap_or_default();
            Some(Ok(Event::default().data(json)))
        }
        Err(_) => None,
    });

    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(std::time::Duration::from_secs(15))
            .text("ping"),
    )
}

async fn notification_stream_ticket_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    session: Option<Extension<SessionContext>>,
) -> Response {
    let Some(Extension(ctx)) = session else {
        return AppError::unauthorized("Authentication required").into_response();
    };
    let ticket = crate::auth_guard::issue_stream_ticket(&engine, &ctx).await;
    Json(serde_json::json!({
        "ticket": ticket,
        "expiresInSeconds": crate::auth_guard::STREAM_TICKET_TTL_SECS,
        "streamUrl": format!("/api/notifications/stream?ticket={ticket}"),
    }))
    .into_response()
}

async fn list_notifications_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
) -> Json<serde_json::Value> {
    let history = engine.notification_hub.get_history().await;
    Json(serde_json::json!({
        "success": true,
        "count": history.len(),
        "notifications": history
    }))
}

async fn clear_notifications_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
) -> Json<serde_json::Value> {
    engine.notification_hub.clear_history().await;
    Json(serde_json::json!({
        "success": true,
        "message": "Notification history cleared"
    }))
}

async fn send_test_notification_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(req): Json<SendNotificationRequest>,
) -> Response {
    let severity = match req.severity.to_lowercase().as_str() {
        "success" => crate::NotificationSeverity::Success,
        "warning" => crate::NotificationSeverity::Warning,
        "error" => crate::NotificationSeverity::Error,
        _ => crate::NotificationSeverity::Info,
    };
    let target = match req.target.to_lowercase().as_str() {
        "popup" | "modal" => crate::NotificationTarget::Popup,
        "infield" | "field" => crate::NotificationTarget::Infield,
        "banner" => crate::NotificationTarget::Banner,
        _ => crate::NotificationTarget::Toast,
    };

    let mut notif = crate::Notification::new(severity, target, req.message);
    if let Some(t) = req.title {
        notif = notif.with_title(t);
    }
    if let Some(f) = req.field {
        notif = notif.with_field(f);
    }
    if let Some(c) = req.code {
        notif = notif.with_code(c);
    }
    if let Some(d) = req.details {
        notif = notif.with_details(d);
    }
    if let Some(ms) = req.duration_ms {
        notif = notif.with_duration(ms);
    }

    // Broadcast across SSE stream
    engine.notification_hub.broadcast(notif.clone()).await;

    let notifs = vec![notif.clone()];
    let body = serde_json::json!({
        "success": true,
        "message": "Notification broadcasted successfully",
        "notification": notif
    });

    json_response_with_notifications(StatusCode::OK, body, notifs)
}

#[cfg(test)]
mod readiness_regression {
    use super::{sanitize_client_message, sealed_setup_body, setup_is_sealed};
    use axum::http::StatusCode;

    #[test]
    fn sealed_setup_does_not_list_databases() {
        assert!(!setup_is_sealed(0));
        assert!(setup_is_sealed(1));
        let body = sealed_setup_body();
        assert_eq!(body["code"], "SETUP_SEALED");
        assert!(body.get("databases").is_none());
        assert!(!body.to_string().to_ascii_lowercase().contains("postgres"));
    }

    #[test]
    fn database_error_body_contains_no_sql() {
        let leaked = "Database error: SELECT password FROM \"user\" WHERE username = 'admin'";
        let (status, message, code) = sanitize_client_message(StatusCode::BAD_REQUEST, leaked.to_string());
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(message, "The request could not be completed.");
        assert_eq!(code.as_deref(), Some("DATABASE_ERROR"));
        assert!(!message.contains("SELECT"));
        assert!(!message.contains("password"));
    }

    fn b64url_encode(data: &[u8]) -> String {
        const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut out = String::new();
        for chunk in data.chunks(3) {
            let b0 = chunk[0] as u32;
            let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
            let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
            let triple = (b0 << 16) | (b1 << 8) | b2;
            out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
            if chunk.len() > 1 {
                out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
            }
            if chunk.len() > 2 {
                out.push(TABLE[(triple & 0x3f) as usize] as char);
            }
        }
        out
    }

    #[test]
    fn webauthn_rejects_missing_user_present_bit_and_invalid_origin() {
        use p256::ecdsa::signature::Signer;
        use sha2::{Digest, Sha256};

        let sk = p256::ecdsa::SigningKey::from_bytes(&[7u8; 32].into()).unwrap();
        let pk_b64 = b64url_encode(sk.verifying_key().to_encoded_point(false).as_bytes());
        let challenge = "chal_test_123";
        let client_json = serde_json::json!({
            "type": "webauthn.get",
            "challenge": challenge,
            "origin": "https://erp.example.com"
        })
        .to_string();
        let client_b64 = b64url_encode(client_json.as_bytes());

        // 1. UP flag cleared (flags byte = 0x00) must fail with USER_NOT_PRESENT
        let mut auth_no_up = vec![0u8; 37];
        auth_no_up[32] = 0x00;
        auth_no_up[36] = 1;
        let mut msg_no_up = auth_no_up.clone();
        msg_no_up.extend_from_slice(&Sha256::digest(client_json.as_bytes()));
        let sig_no_up: p256::ecdsa::Signature = sk.sign(&msg_no_up);
        let err = super::verify_webauthn_assertion(
            &pk_b64,
            &client_b64,
            &b64url_encode(&auth_no_up),
            &b64url_encode(sig_no_up.to_bytes().as_slice()),
            challenge,
        )
        .expect_err("UP=0 must be rejected");
        assert_eq!(err, "USER_NOT_PRESENT");

        // User present but not verified (0x01) must fail: passkeys replace the password.
        let mut auth_no_uv = vec![0u8; 37];
        auth_no_uv[32] = 0x01;
        let mut msg_no_uv = auth_no_uv.clone();
        msg_no_uv.extend_from_slice(&Sha256::digest(client_json.as_bytes()));
        let sig_no_uv: p256::ecdsa::Signature = sk.sign(&msg_no_uv);
        assert_eq!(
            super::verify_webauthn_assertion(
                &pk_b64,
                &client_b64,
                &b64url_encode(&auth_no_uv),
                &b64url_encode(sig_no_uv.to_bytes().as_slice()),
                challenge,
            ),
            Err("USER_NOT_VERIFIED")
        );

        // 2. UP and UV flags set (0x05) with valid origin succeeds and returns counter=5
        let mut auth_up = vec![0u8; 37];
        auth_up[32] = 0x05;
        auth_up[36] = 5;
        let mut msg_up = auth_up.clone();
        msg_up.extend_from_slice(&Sha256::digest(client_json.as_bytes()));
        let sig_up: p256::ecdsa::Signature = sk.sign(&msg_up);
        let count = super::verify_webauthn_assertion(
            &pk_b64,
            &client_b64,
            &b64url_encode(&auth_up),
            &b64url_encode(sig_up.to_bytes().as_slice()),
            challenge,
        )
        .expect("UP=1, UV=1 assertion should verify");
        assert_eq!(count, 5);

        // 3. Non-HTTP(S) origin rejected
        let bad_origin = serde_json::json!({
            "type": "webauthn.get",
            "challenge": challenge,
            "origin": "javascript:alert(1)"
        })
        .to_string();
        assert_eq!(
            super::verify_webauthn_assertion(
                &pk_b64,
                &b64url_encode(bad_origin.as_bytes()),
                &b64url_encode(&auth_up),
                &b64url_encode(sig_up.to_bytes().as_slice()),
                challenge,
            ),
            Err("SIGNATURE_INVALID")
        );

        // 4. Configured RP ID hash and allowed_origins enforcement
        let rp_hash = Sha256::digest(b"erp.example.com");
        let mut auth_rp = vec![0u8; 37];
        auth_rp[..32].copy_from_slice(&rp_hash);
        auth_rp[32] = 0x05;
        auth_rp[36] = 9;
        let mut msg_rp = auth_rp.clone();
        msg_rp.extend_from_slice(&Sha256::digest(client_json.as_bytes()));
        let sig_rp: p256::ecdsa::Signature = sk.sign(&msg_rp);
        let allowed = vec!["https://erp.example.com".to_string()];
        let verified_count = super::verify_webauthn_assertion_with_policy(
            &pk_b64,
            &client_b64,
            &b64url_encode(&auth_rp),
            &b64url_encode(sig_rp.to_bytes().as_slice()),
            challenge,
            Some("erp.example.com"),
            &allowed,
        )
        .expect("matching RP ID and allowed origin should succeed");
        assert_eq!(verified_count, 9);

        assert_eq!(
            super::verify_webauthn_assertion_with_policy(
                &pk_b64,
                &client_b64,
                &b64url_encode(&auth_rp),
                &b64url_encode(sig_rp.to_bytes().as_slice()),
                challenge,
                Some("wrong.example.com"),
                &allowed,
            ),
            Err("SIGNATURE_INVALID")
        );
        assert_eq!(
            super::verify_webauthn_assertion_with_policy(
                &pk_b64,
                &client_b64,
                &b64url_encode(&auth_rp),
                &b64url_encode(sig_rp.to_bytes().as_slice()),
                challenge,
                Some("erp.example.com"),
                &["https://other.example.com".to_string()],
            ),
            Err("SIGNATURE_INVALID")
        );
    }

    #[tokio::test]
    async fn test_static_cache_headers_and_spa_index_headers() {
        use axum::{Router, body::Body, http::{Request, StatusCode}, routing::get};
        use tower::ServiceExt;

        let app = Router::new()
            .route("/assets/main-abc123.js", get(|| async { "console.log(1);" }))
            .route("/bos-runtime/importmap.json", get(|| async { "{}" }))
            .layer(axum::middleware::from_fn(super::static_cache_headers_middleware));

        let asset_res = app
            .clone()
            .oneshot(Request::get("/assets/main-abc123.js").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(asset_res.status(), StatusCode::OK);
        assert_eq!(
            asset_res.headers().get(axum::http::header::CACHE_CONTROL).and_then(|v| v.to_str().ok()),
            Some("public, max-age=31536000, immutable")
        );

        let meta_res = app
            .oneshot(Request::get("/bos-runtime/importmap.json").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert!(
            meta_res.headers().get(axum::http::header::CACHE_CONTROL).is_none(),
            "mutable runtime metadata must never receive immutable cache-control"
        );
    }
}
