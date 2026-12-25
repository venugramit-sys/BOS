//! HTTP routes of the compiled page service.
//!
//! | Route | Purpose |
//! | :--- | :--- |
//! | `GET  /api/v1/pages/manifest` | page manifest (ETag, `no-cache`) |
//! | `GET  /api/v1/pages/manifest/stream` | SSE: one `manifest` event per manifest change |
//! | `GET  /page-artifacts/{db}/{file}` | compiled page module (`immutable`; compiled on first request) |
//! | `GET  /page-artifacts/{db}/preview/{file}` | designer preview module |
//! | `GET  /api/v1/pages/{name}/artifact.svelte` | generated Svelte source (Vite dev plugin) |
//! | `GET  /api/v1/pages/{name}/compiled` | compiled page IR, diagnostics and artifact URL |
//! | `GET  /api/v1/pages/{name}/bundle` | composite initial record/list + sibling IDs for a page |
//! | `POST /api/v1/pages/preview` | compile an unsaved page definition |
//! | `POST /api/v1/pages/{name}/triggers/{trigger}` | run a server-side page trigger / action script |

use axum::{
    Json, Router,
    body::Body,
    extract::{Extension, Path, Query},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::sse::{Event, KeepAlive, Sse},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::WatchStream;

use crate::capability::{Capability, mount};
use crate::page_artifacts::{PageService, PageServiceError};
use crate::server::{AppError, ResolvedSession};
use crate::BosEngine;

pub(crate) fn page_routes() -> Router {
    Router::new()
        .merge(crate::page_designer::designer_routes())
        .route("/api/v1/pages/manifest", mount(Capability::Public, get(manifest_handler)))
        .route("/api/v1/pages/manifest/stream", mount(Capability::Public, get(manifest_stream_handler)))
        .route("/api/v1/pages/preview", mount(Capability::DesignPage, post(preview_handler)))
        .route("/api/v1/pages/{name}/artifact.svelte", mount(Capability::ExecuteEntity, get(page_source_handler)))
        .route("/api/v1/pages/{name}/compiled", mount(Capability::ExecuteEntity, get(compiled_page_handler)))
        .route("/api/v1/pages/{name}/bundle", mount(Capability::ExecuteEntity, get(page_bundle_handler)))
        .route("/api/v1/pages/{name}/triggers/{trigger}", mount(Capability::ExecuteEntity, post(trigger_handler)))
        .route("/page-artifacts/{db}/preview/{file}", get(preview_artifact_handler))
        .route("/page-artifacts/{db}/{file}", get(artifact_handler))
}

// Same early-return shape as `server::extract_context`: the error is the finished HTTP response.
#[allow(clippy::result_large_err)]
fn service(engine: &BosEngine) -> Result<Arc<PageService>, Response> {
    engine.page_service().ok_or_else(|| {
        AppError::new(StatusCode::SERVICE_UNAVAILABLE, "page service is not running on this node")
            .with_code("PAGES_UNAVAILABLE")
            .into_response()
    })
}

fn error_response(e: PageServiceError) -> Response {
    tracing::warn!(target: "bos::pages", "{e}");
    let (status, code, message) = match &e {
        PageServiceError::NotReady => (StatusCode::SERVICE_UNAVAILABLE, "PAGES_LOADING", "Pages are not ready."),
        PageServiceError::UnknownPage(_) | PageServiceError::UnknownArtifact(_) => {
            (StatusCode::NOT_FOUND, "NOT_FOUND", "The page was not found.")
        }
        PageServiceError::CompilerUnavailable(_) => {
            (StatusCode::SERVICE_UNAVAILABLE, "COMPILER_UNAVAILABLE", "The page compiler is unavailable.")
        }
        PageServiceError::BadRequest(_) => {
            (StatusCode::BAD_REQUEST, "BAD_REQUEST", "The request could not be completed.")
        }
        PageServiceError::Generate { .. } => {
            (StatusCode::UNPROCESSABLE_ENTITY, "PAGE_INVALID", "The page could not be compiled.")
        }
        PageServiceError::Compiler(_) | PageServiceError::Io { .. } | PageServiceError::Catalog(_) => {
            (StatusCode::INTERNAL_SERVER_ERROR, "PAGE_COMPILE_FAILED", "The request could not be completed.")
        }
    };
    AppError::new(status, message.to_string()).with_code(code).into_response()
}

fn signed_in(ext: Option<&crate::SessionContext>, headers: &HeaderMap) -> Option<crate::SessionContext> {
    if let Some(ctx) = ext {
        return if ctx.roles.is_empty() && ctx.user_id.is_nil() {
            None
        } else {
            Some(ctx.clone())
        };
    }
    let raw = headers.get("x-bos-session").and_then(|v| v.to_str().ok())?;
    let ctx = serde_json::from_str::<crate::SessionContext>(raw).ok()?;
    if ctx.roles.is_empty() && ctx.user_id.is_nil() {
        None
    } else {
        Some(ctx)
    }
}

fn quoted_etag(etag: &str) -> String {
    format!("\"{etag}\"")
}

async fn manifest_handler(
    headers: HeaderMap,
    ext: Option<Extension<crate::SessionContext>>,
    Extension(engine): Extension<Arc<BosEngine>>,
) -> Response {
    let svc = match service(&engine) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let published = if signed_in(ext.as_ref().map(|e| &e.0), &headers).is_some() {
        svc.manifest().map(|(etag, body)| (etag, body.as_ref().clone()))
    } else {
        svc.public_manifest()
    };
    let Some((etag, body)) = published else {
        return error_response(PageServiceError::NotReady);
    };
    let tag = quoted_etag(&etag);
    let matches = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|t| t.trim() == tag || t.trim() == "*"));
    let mut res = if matches {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        let mut r = Response::new(Body::from(body));
        r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
        r
    };
    let h = res.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    if let Ok(v) = HeaderValue::from_str(&tag) {
        h.insert(header::ETAG, v);
    }
    res
}

async fn manifest_stream_handler(Extension(engine): Extension<Arc<BosEngine>>) -> Response {
    let svc = match service(&engine) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let stream = WatchStream::new(svc.subscribe())
        .filter(|etag| !etag.is_empty())
        .map(|etag| Ok::<Event, std::convert::Infallible>(Event::default().event("manifest").data(etag)));
    Sse::new(stream).keep_alive(KeepAlive::default()).into_response()
}

fn module_response(bytes: Vec<u8>, cache: &'static str) -> Response {
    use sha2::{Sha256, Digest};
    let hash = format!("{:x}", Sha256::digest(&bytes));
    let mut res = Response::new(Body::from(bytes));
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/javascript; charset=utf-8"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    if let Ok(v) = HeaderValue::from_str(&format!("sha256-{hash}")) {
        h.insert("x-bos-integrity", v);
    }
    if let Ok(v) = HeaderValue::from_str(&format!("\"{hash}\"")) {
        h.insert(header::ETAG, v);
    }
    res
}

async fn artifact_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path((db, file)): Path<(String, String)>,
) -> Response {
    // Published page modules are content-addressed (`Page.<hash>.js`) and loaded via
    // `import()`, which cannot attach Authorization headers. Access control for data
    // stays on the API; these bytes are the compiled UI shell only.
    let svc = match service(&engine) {
        Ok(s) => s,
        Err(r) => return r,
    };
    match svc.artifact(&db, &file).await {
        Ok(bytes) => module_response(bytes, "public, max-age=31536000, immutable"),
        Err(e) => error_response(e),
    }
}

async fn preview_artifact_handler(
    headers: HeaderMap,
    ext: Option<Extension<crate::SessionContext>>,
    Extension(engine): Extension<Arc<BosEngine>>,
    Path((db, file)): Path<(String, String)>,
) -> Response {
    let Some(ctx) = signed_in(ext.as_ref().map(|e| &e.0), &headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({
                "error": "Authentication required.",
                "code": "UNAUTHENTICATED"
            })),
        )
            .into_response();
    };
    if !ctx.roles.iter().any(|r| DESIGNER_ROLES.iter().any(|d| d.eq_ignore_ascii_case(r))) {
        return AppError::new(StatusCode::FORBIDDEN, "page preview requires a designer role")
            .with_code("FORBIDDEN")
            .into_response();
    }
    let svc = match service(&engine) {
        Ok(s) => s,
        Err(r) => return r,
    };
    match svc.preview_artifact(&db, &file).await {
        Ok(bytes) => module_response(bytes, "private, max-age=3600"),
        Err(e) => error_response(e),
    }
}

async fn page_source_handler(Extension(engine): Extension<Arc<BosEngine>>, Path(name): Path<String>) -> Response {
    let svc = match service(&engine) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let Some(entry) = svc.page(&name) else {
        return error_response(PageServiceError::UnknownPage(name));
    };
    let mut res = Response::new(Body::from(entry.source.as_ref().clone()));
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    if let Ok(v) = HeaderValue::from_str(&quoted_etag(&entry.hash[..16])) {
        h.insert(header::ETAG, v);
    }
    res
}

async fn compiled_page_handler(Extension(engine): Extension<Arc<BosEngine>>, Path(name): Path<String>) -> Response {
    let svc = match service(&engine) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let Some(entry) = svc.page(&name) else {
        return error_response(PageServiceError::UnknownPage(name));
    };
    let url = svc.db_key().map(|db| format!("{}/{db}/{}", crate::page_artifacts::ARTIFACT_ROUTE, entry.file));
    // Authored base page and its extensions in merge order: the designer previews a draft against them.
    let (base, extensions) = svc.base_page(&entry.name).unzip();
    Json(serde_json::json!({
        "page": entry.compiled,
        "diagnostics": entry.diagnostics,
        "hash": entry.hash,
        "url": url,
        "base": base,
        "extensions": extensions.unwrap_or_default(),
    }))
    .into_response()
}

#[derive(Debug, Deserialize, Default)]
pub struct PageBundleQuery {
    #[serde(default)]
    pub record_id: Option<String>,
    #[serde(default)]
    pub page: Option<usize>,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub filter: Option<String>,
    #[serde(default)]
    pub sort: Option<String>,
    #[serde(default)]
    pub fields: Option<String>,
    #[serde(default)]
    pub include_siblings: Option<bool>,
}

async fn page_bundle_handler(
    ResolvedSession(ctx): ResolvedSession,
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
    Query(q): Query<PageBundleQuery>,
) -> Response {
    let resolved = match engine.resolve_page(&name).await {
        Ok(Some(p)) => p,
        Ok(None) => {
            return AppError::new(StatusCode::NOT_FOUND, format!("Page '{}' not found", name))
                .with_code("NOT_FOUND")
                .into_response();
        }
        Err(e) => return AppError::from_runtime_error(&e).into_response(),
    };

    let Some(table) = resolved
        .page
        .source_table
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Json(serde_json::json!({
            "page": name,
            "source_table": serde_json::Value::Null,
            "record": serde_json::Value::Null,
            "sibling_ids": [],
            "records": serde_json::Value::Null,
            "total_count": serde_json::Value::Null,
        }))
        .into_response();
    };

    if let Err(resp) = crate::server::require_entity_permission(&engine, &ctx, table, "read").await {
        return resp;
    }

    let fields: Option<Vec<String>> = q
        .fields
        .as_deref()
        .map(|csv| {
            csv.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
        })
        .filter(|v| !v.is_empty());

    let validated_filter = match q.filter.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            if let Err(e) = serde_json::from_str::<serde_json::Value>(raw) {
                return AppError::new(
                    StatusCode::BAD_REQUEST,
                    format!("Invalid filter JSON: {e}"),
                )
                .with_code("INVALID_FILTER")
                .into_response();
            }
            Some(raw.to_string())
        }
        None => None,
    };

    let is_list_type = matches!(
        resolved.page.page_type.as_str(),
        "List" | "Worksheet" | "ListPart"
    );

    if is_list_type && q.record_id.is_none() {
        let params = crate::EntityQueryParams {
            fields,
            limit: Some(q.limit.unwrap_or(50).clamp(1, 500) as i64),
            offset: None,
            page: Some(q.page.unwrap_or(1).max(1) as i64),
            sort: q.sort,
            filter: validated_filter,
            count: Some(true),
            after: None,
        };
        return match engine.query_records_paginated(table, &params, &ctx).await {
            Ok(res) => Json(serde_json::json!({
                "page": name,
                "source_table": table,
                "record": serde_json::Value::Null,
                "sibling_ids": [],
                "records": res.records,
                "total_count": res.total,
            }))
            .into_response(),
            Err(e) => AppError::from_runtime_error(&e).into_response(),
        };
    }

    let explicit_id = match q.record_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(id_str) => match uuid::Uuid::parse_str(id_str) {
            Ok(uuid) => Some(uuid),
            Err(_) => {
                return AppError::new(StatusCode::BAD_REQUEST, "Invalid record_id UUID format")
                    .with_code("INVALID_ID")
                    .into_response();
            }
        },
        None => None,
    };

    let include_siblings = q.include_siblings.unwrap_or(true);
    let record_fut = async {
        if let Some(uuid) = explicit_id {
            engine.get_record(table, uuid, fields.as_deref(), &ctx).await
        } else {
            let params = crate::EntityQueryParams {
                fields: fields.clone(),
                limit: Some(1),
                offset: None,
                page: Some(1),
                sort: q.sort.clone(),
                filter: validated_filter.clone(),
                count: Some(false),
                after: None,
            };
            engine
                .query_records_paginated(table, &params, &ctx)
                .await
                .map(|res| res.records.into_iter().next())
        }
    };

    let siblings_fut = async {
        if !include_siblings {
            return Ok(Vec::new());
        }
        let params = crate::EntityQueryParams {
            fields: Some(vec!["_id".to_string()]),
            limit: Some(200),
            offset: None,
            page: Some(1),
            sort: q.sort.clone().or_else(|| Some("_id:asc".to_string())),
            filter: validated_filter.clone(),
            count: Some(false),
            after: None,
        };
        engine.query_records_paginated(table, &params, &ctx).await.map(|res| {
            res.records
                .into_iter()
                .filter_map(|r| {
                    r.get("_id")
                        .and_then(|v| v.as_str())
                        .map(ToString::to_string)
                })
                .collect::<Vec<String>>()
        })
    };

    let (record_res, siblings_res) = tokio::join!(record_fut, siblings_fut);
    let record = match record_res {
        Ok(rec) => rec,
        Err(e) => return AppError::from_runtime_error(&e).into_response(),
    };
    if explicit_id.is_some() && record.is_none() {
        return AppError::new(StatusCode::NOT_FOUND, format!("Record not found in {table}"))
            .with_code("NOT_FOUND")
            .into_response();
    }
    let sibling_ids = match siblings_res {
        Ok(ids) => ids,
        Err(e) => {
            tracing::warn!(target: "bos::pages", "bundle sibling_ids query failed: {e}");
            Vec::new()
        }
    };

    Json(serde_json::json!({
        "page": name,
        "source_table": table,
        "record": record,
        "sibling_ids": sibling_ids,
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
pub struct PreviewRequest {
    pub page: bosc_ir::PageIR,
    #[serde(default)]
    pub extensions: Option<Vec<bosc_ir::PageExtensionIR>>,
    #[serde(default = "default_true")]
    pub design: bool,
}

fn default_true() -> bool {
    true
}

/// Roles allowed to compile unsaved page definitions (designer preview).
const DESIGNER_ROLES: &[&str] = &["SUPER", "Admin", "Global Admin", "Developer", "PageDesigner"];

async fn preview_handler(
    ResolvedSession(mut ctx): ResolvedSession,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(req): Json<PreviewRequest>,
) -> Response {
    if ctx.tenant_id.is_nil() {
        ctx.tenant_id = crate::auth_guard::default_tenant(&engine).await;
    }
    if !ctx.roles.iter().any(|r| DESIGNER_ROLES.iter().any(|d| d.eq_ignore_ascii_case(r))) {
        return AppError::new(StatusCode::FORBIDDEN, "page preview requires a designer role").with_code("FORBIDDEN").into_response();
    }
    let svc = match service(&engine) {
        Ok(s) => s,
        Err(r) => return r,
    };
    match svc.preview(req.page, req.extensions, req.design).await {
        Ok(result) => Json(result).into_response(),
        Err(e) => error_response(e),
    }
}

#[derive(Debug, Deserialize, Default)]
pub struct TriggerRequest {
    #[serde(default)]
    pub record: Option<serde_json::Value>,
    #[serde(default)]
    pub variables: Option<serde_json::Value>,
    #[serde(default)]
    pub ui_answers: HashMap<String, bool>,
}

/// Extracts the question of a `ctx.ui.confirm` that still needs an answer.
fn pending_confirm(message: &str) -> Option<String> {
    let start = message.find("ConfirmRequired: ")? + "ConfirmRequired: ".len();
    let rest = &message[start..];
    let end = rest.find(" [stack:").unwrap_or(rest.len());
    Some(rest[..end].trim().to_string())
}

async fn trigger_handler(
    ResolvedSession(mut ctx): ResolvedSession,
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Path((name, trigger)): Path<(String, String)>,
    body: Option<Json<TriggerRequest>>,
) -> Response {
    let req_meta = crate::auth_guard::extract_request_meta(&headers);
    let is_public_page = crate::capability::is_public_page_name(&name)
        || engine.page_service().is_some_and(|svc| svc.is_public_page(&name));

    // Dynamic authorization: Public pages (LoginPage, ForgotPasswordPage, etc.)
    // are accessible unauthenticated, but always rate-limited at the gateway.
    if is_public_page {
        let rl_key = format!("page_trigger:{}:{}:{}", req_meta.ip_address, name, trigger);
        if let Some(rl_resp) = crate::auth_guard::rate_limit_exceeded(&engine, &rl_key, 10).await {
            return rl_resp;
        }
        crate::auth_guard::rate_limit_record(&engine, &rl_key, 60).await;
    } else {
        if ctx.roles.is_empty() {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({
                    "error": "Authentication required.",
                    "message": "Authentication required.",
                    "code": "UNAUTHENTICATED",
                    "required_capability": "ExecuteEntity"
                })),
            )
                .into_response();
        }
        if !crate::capability::has_capability(&ctx.roles, Capability::ExecuteEntity) {
            return (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({
                    "error": "Access denied: missing required capability 'ExecuteEntity'",
                    "message": "Access denied: missing required capability 'ExecuteEntity'",
                    "code": "FORBIDDEN",
                    "required_capability": "ExecuteEntity"
                })),
            )
                .into_response();
        }
    }

    let req = body.map(|Json(b)| b).unwrap_or_default();
    let record = req.record.unwrap_or_else(|| serde_json::json!({}));
    let variables = req.variables.unwrap_or_else(|| serde_json::json!({}));
    // Pre-session public triggers (LoginPage SignIn, etc.): resolve tenant from identifier
    // so AuthManager.Authenticate / User.get hit the provisioned tenant, not a create-db leftover.
    if ctx.tenant_id.is_nil() {
        let ident = crate::auth_guard::identity_from_page_payload(&variables, &record);
        ctx.tenant_id = crate::auth_guard::resolve_tenant_for_identifier(
            &engine,
            ident.as_deref(),
        )
        .await;
    }
    match crate::with_request_meta(req_meta.clone(), async {
        engine
            .run_page_trigger(&name, &trigger, record, variables, req.ui_answers, &ctx)
            .await
    })
    .await
    {
        Ok(result) => {
            let rv = result.return_value.as_ref();
            let authenticated = rv
                .and_then(|v| v.get("authenticated"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let mfa_required = rv
                .and_then(|v| v.get("mfaRequired"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if mfa_required || trigger.eq_ignore_ascii_case("ForgotPassword") {
                crate::server::spawn_email_outbox_flush(&engine, Some(ctx.tenant_id));
            }
            if authenticated && !mfa_required {
                if let Some(token_val) = rv
                    .and_then(|v| v.get("token"))
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                {
                    if is_public_page {
                        let rl_key = format!("page_trigger:{}:{}:{}", req_meta.ip_address, name, trigger);
                        crate::auth_guard::rate_limit_clear(&engine, &rl_key).await;
                    }
                    let must_change = rv
                        .and_then(|v| v.get("mustChangePassword"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    engine.set_must_change_password_flag(token_val, must_change);
                    let max_age = if rv
                        .and_then(|v| v.get("persistentCookie"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false)
                    {
                        rv.and_then(|v| v.get("maxAgeSeconds")).and_then(|v| v.as_u64())
                    } else {
                        None
                    };
                    let mut resp = Json(&result).into_response();
                    if let Ok(hv) = axum::http::HeaderValue::from_str(&crate::server::session_cookie_with_max_age(token_val, max_age)) {
                        resp.headers_mut().append(axum::http::header::SET_COOKIE, hv);
                    }
                    if let Some(dt) = rv
                        .and_then(|v| v.get("trustedDeviceToken"))
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                    {
                        if let Ok(hv) = axum::http::HeaderValue::from_str(&crate::server::trusted_device_cookie(dt)) {
                            resp.headers_mut().append(axum::http::header::SET_COOKIE, hv);
                        }
                    }
                    return resp;
                }
            }
            Json(result).into_response()
        }
        Err(e) => {
            let message = e.to_string();
            if let Some(question) = pending_confirm(&message) {
                let body = serde_json::json!({
                    "error": question,
                    "code": "CONFIRM_REQUIRED",
                    "confirm": question
                });
                return (StatusCode::CONFLICT, Json(body)).into_response();
            }
            tracing::warn!(target: "bos::pages", "page trigger failed: {e}");
            AppError::from_runtime_error(&e).into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirm_question_is_extracted() {
        let msg = "Business logic exception in 'User.action.Post' (Error): ConfirmRequired: Post the order? [stack: at x]";
        assert_eq!(pending_confirm(msg).as_deref(), Some("Post the order?"));
        assert_eq!(pending_confirm("ConfirmRequired: Delete?").as_deref(), Some("Delete?"));
        assert_eq!(pending_confirm("other failure"), None);
    }

    #[test]
    fn public_page_triggers_allow_anonymous_while_business_pages_reject() {
        assert!(crate::capability::is_public_page_name("LoginPage"));
        assert!(crate::capability::is_public_page_name("SignIn"));
        // Password recovery is a trigger on LoginPage; there is no separate public page for it.
        assert!(!crate::capability::is_public_page_name("ForgotPasswordPage"));
        assert!(crate::capability::is_public_path("/api/v1/pages/LoginPage/triggers/ForgotPassword"));
        assert!(!crate::capability::is_public_page_name("CustomerCard"));

        assert!(crate::capability::is_public_path("/api/v1/pages/LoginPage/triggers/SignIn"));
        assert!(!crate::capability::is_public_path("/api/v1/pages/CustomerCard/triggers/Post"));
        assert!(!crate::capability::is_public_path("/api/v1/pages/CustomerCard/bundle"));
    }

    #[test]
    fn page_bundle_query_defaults_and_parses_options() {
        let empty: PageBundleQuery = serde_json::from_str("{}").expect("default bundle query");
        assert!(empty.record_id.is_none());
        assert!(empty.include_siblings.is_none());

        let populated: PageBundleQuery = serde_json::from_str(
            r#"{"record_id":"00000000-0000-0000-0000-000000000001","page":2,"limit":25,"include_siblings":false}"#,
        )
        .expect("populated bundle query");
        assert_eq!(populated.page, Some(2));
        assert_eq!(populated.limit, Some(25));
        assert_eq!(populated.include_siblings, Some(false));
    }
}
