//! Session guard for the HTTP API (docs/08 section 2, `require_session`).
//!
//! * Public routes (docs/08 2.1) pass through untouched.
//! * Every other `/api/*` route needs a session token in `Authorization: Bearer <token>`
//!   or `x-session-token`. The token is verified through the `bos.core` package
//!   (`AuthManager.VerifySession`); the kernel keeps no session state of its own.
//! * Client-supplied identity headers (`x-bos-session`, `x-bos-user-id`, `x-bos-roles`)
//!   are always stripped; on success the guard injects a server-built `x-bos-session`
//!   so the existing handlers pick up the authenticated tenant/roles and RLS
//!   (`bos.current_tenant_id`) is set from the session, never from the caller.

use crate::{BosEngine, SessionContext};
use axum::{
    Json,
    body::Body,
    extract::Extension,
    http::{HeaderMap, HeaderValue, Method, Request, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

pub struct RateLimitEntry {
    pub count: u32,
    pub reset_at: std::time::Instant,
}

pub static LOGIN_RATE_LIMITER: std::sync::LazyLock<dashmap::DashMap<String, RateLimitEntry>> =
    std::sync::LazyLock::new(dashmap::DashMap::new);
const LOGIN_RATE_LIMITER_MAX: usize = 20_000;

pub fn touch_login_rate_limit(_key: &str) {
    let now = std::time::Instant::now();
    LOGIN_RATE_LIMITER.retain(|_, e| e.reset_at > now);
    while LOGIN_RATE_LIMITER.len() > LOGIN_RATE_LIMITER_MAX {
        if let Some(entry) = LOGIN_RATE_LIMITER.iter().next() {
            let k = entry.key().clone();
            drop(entry);
            LOGIN_RATE_LIMITER.remove(&k);
        } else {
            break;
        }
    }
}

pub fn clear_login_rate_limits() {
    LOGIN_RATE_LIMITER.clear();
}

fn rate_limited_response(retry_after: u64) -> Response {
    let retry_after = retry_after.max(1);
    let mut resp = (
        StatusCode::TOO_MANY_REQUESTS,
        Json(serde_json::json!({
            "error": "Too many failed login attempts. Please try again later.",
            "message": "Too many failed login attempts. Please try again later.",
            "reason": "RATE_LIMITED",
            "retryAfterSeconds": retry_after
        })),
    )
        .into_response();
    if let Ok(hv) = HeaderValue::from_str(&retry_after.to_string()) {
        resp.headers_mut().insert("retry-after", hv);
    }
    resp
}

/// In-process limiter check. Prefer `rate_limit_exceeded`, which shares state across nodes.
pub fn check_rate_limit_exceeded(key: &str, max_attempts: u32) -> Option<Response> {
    touch_login_rate_limit(key);
    let now = std::time::Instant::now();
    if let Some(entry) = LOGIN_RATE_LIMITER.get(key) {
        if entry.count >= max_attempts && entry.reset_at > now {
            let retry_after = entry.reset_at.saturating_duration_since(now).as_secs();
            return Some(rate_limited_response(retry_after));
        }
    }
    None
}

pub fn record_rate_limit_failure(key: &str, window_secs: u64) {
    let now = std::time::Instant::now();
    let mut entry = LOGIN_RATE_LIMITER
        .entry(key.to_string())
        .or_insert(RateLimitEntry {
            count: 0,
            reset_at: now + std::time::Duration::from_secs(window_secs),
        });
    if entry.reset_at <= now {
        entry.count = 0;
        entry.reset_at = now + std::time::Duration::from_secs(window_secs);
    }
    entry.count = entry.count.saturating_add(1);
}

pub fn clear_rate_limit_key(key: &str) {
    LOGIN_RATE_LIMITER.remove(key);
}

// ---------------------------------------------------------------------------
// Shared (Postgres-backed) rate limiter. Limits hold across every node that shares the
// database; the in-process map above is used only while the database is unreachable.
// ---------------------------------------------------------------------------

const SECURITY_STATE_DDL: &str = r#"
CREATE TABLE IF NOT EXISTS "_bos_auth_rate_limit" (
    "key" TEXT PRIMARY KEY,
    "window_start" TIMESTAMPTZ NOT NULL DEFAULT now(),
    "reset_at" TIMESTAMPTZ NOT NULL,
    "count" INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS "_bos_auth_rate_limit_reset_idx" ON "_bos_auth_rate_limit" ("reset_at");
CREATE TABLE IF NOT EXISTS "_bos_stream_ticket" (
    "ticket_hash" TEXT PRIMARY KEY,
    "session" JSONB NOT NULL,
    "expires_at" TIMESTAMPTZ NOT NULL
);
CREATE TABLE IF NOT EXISTS "_bos_oidc_state" (
    "state_hash" TEXT PRIMARY KEY,
    "provider_id" TEXT NOT NULL,
    "tenant_id" UUID NOT NULL,
    "code_verifier" TEXT NOT NULL,
    "nonce" TEXT NOT NULL,
    "redirect_to" TEXT NOT NULL,
    "redirect_uri" TEXT NOT NULL,
    "expires_at" TIMESTAMPTZ NOT NULL
);
"#;

/// Seconds the limiter skips the database after a failure before retrying it.
const SHARED_STATE_RETRY_SECS: u64 = 5;
/// Expired limiter rows are purged on every Nth recorded failure.
const RATE_LIMIT_PURGE_EVERY: u64 = 256;

static SECURITY_TABLES_READY: std::sync::LazyLock<dashmap::DashSet<String>> =
    std::sync::LazyLock::new(dashmap::DashSet::new);
static SHARED_STATE_DOWN_UNTIL: std::sync::LazyLock<dashmap::DashMap<String, std::time::Instant>> =
    std::sync::LazyLock::new(dashmap::DashMap::new);
static RATE_LIMIT_RECORDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Owner pool when configured (DDL and security-state writes), otherwise the app pool, plus the
/// database name used to key per-database readiness.
async fn security_state_pool(engine: &BosEngine) -> Option<(sqlx::PgPool, String)> {
    let db = engine.active_db_name().await;
    if let Some(until) = SHARED_STATE_DOWN_UNTIL.get(&db) {
        if *until > std::time::Instant::now() {
            return None;
        }
    }
    let pool = if engine.has_owner_pool().await {
        engine.get_owner_pool().await
    } else {
        engine.pool().await
    };
    if !SECURITY_TABLES_READY.contains(&db) {
        if let Err(e) = sqlx::raw_sql(SECURITY_STATE_DDL).execute(&pool).await {
            mark_shared_state_down(&db, &e);
            return None;
        }
        SECURITY_TABLES_READY.insert(db.clone());
    }
    Some((pool, db))
}

fn mark_shared_state_down(db: &str, err: &sqlx::Error) {
    let first = SHARED_STATE_DOWN_UNTIL
        .insert(
            db.to_string(),
            std::time::Instant::now() + std::time::Duration::from_secs(SHARED_STATE_RETRY_SECS),
        )
        .is_none();
    if first {
        tracing::warn!(
            "Shared auth state in database '{db}' unavailable ({err}); falling back to this node's in-process limiter and ticket store"
        );
    }
}

fn mark_shared_state_up(db: &str) {
    if SHARED_STATE_DOWN_UNTIL.remove(db).is_some() {
        tracing::info!("Shared auth state in database '{db}' restored");
    }
}

/// Shared limiter check: `Some(429)` once `key` has `max_attempts` failures in its window.
pub async fn rate_limit_exceeded(engine: &BosEngine, key: &str, max_attempts: u32) -> Option<Response> {
    if let Some((pool, db)) = security_state_pool(engine).await {
        let row = sqlx::query_as::<_, (i32, f64)>(
            r#"SELECT "count", GREATEST(EXTRACT(EPOCH FROM ("reset_at" - now())), 0)::float8
               FROM "_bos_auth_rate_limit" WHERE "key" = $1 AND "reset_at" > now()"#,
        )
        .bind(key)
        .fetch_optional(&pool)
        .await;
        match row {
            Ok(found) => {
                mark_shared_state_up(&db);
                return found
                    .filter(|(count, _)| *count >= 0 && (*count as u32) >= max_attempts)
                    .map(|(_, secs)| rate_limited_response(secs.ceil() as u64));
            }
            Err(e) => mark_shared_state_down(&db, &e),
        }
    }
    check_rate_limit_exceeded(key, max_attempts)
}

/// Shared limiter: count one failure for `key` in a `window_secs` window.
pub async fn rate_limit_record(engine: &BosEngine, key: &str, window_secs: u64) {
    if let Some((pool, db)) = security_state_pool(engine).await {
        let res = sqlx::query(
            r#"INSERT INTO "_bos_auth_rate_limit" AS r ("key", "window_start", "reset_at", "count")
               VALUES ($1, now(), now() + make_interval(secs => $2), 1)
               ON CONFLICT ("key") DO UPDATE SET
                 "count" = CASE WHEN r."reset_at" <= now() THEN 1 ELSE r."count" + 1 END,
                 "window_start" = CASE WHEN r."reset_at" <= now() THEN now() ELSE r."window_start" END,
                 "reset_at" = CASE WHEN r."reset_at" <= now() THEN now() + make_interval(secs => $2) ELSE r."reset_at" END"#,
        )
        .bind(key)
        .bind(window_secs as f64)
        .execute(&pool)
        .await;
        match res {
            Ok(_) => {
                mark_shared_state_up(&db);
                let n = RATE_LIMIT_RECORDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if n % RATE_LIMIT_PURGE_EVERY == 0 {
                    if let Err(e) = sqlx::query(r#"DELETE FROM "_bos_auth_rate_limit" WHERE "reset_at" < now()"#)
                        .execute(&pool)
                        .await
                    {
                        tracing::warn!("Failed to purge expired auth rate-limit rows: {e}");
                    }
                }
                return;
            }
            Err(e) => mark_shared_state_down(&db, &e),
        }
    }
    record_rate_limit_failure(key, window_secs);
}

/// Shared limiter: forget `key` (successful sign-in).
pub async fn rate_limit_clear(engine: &BosEngine, key: &str) {
    clear_rate_limit_key(key);
    if let Some((pool, db)) = security_state_pool(engine).await {
        if let Err(e) = sqlx::query(r#"DELETE FROM "_bos_auth_rate_limit" WHERE "key" = $1"#)
            .bind(key)
            .execute(&pool)
            .await
        {
            mark_shared_state_down(&db, &e);
        }
    }
}

/// Clear every shared and in-process limiter entry (tests and operator resets).
pub async fn clear_shared_rate_limits(engine: &BosEngine) {
    clear_login_rate_limits();
    if let Some((pool, db)) = security_state_pool(engine).await {
        if let Err(e) = sqlx::query(r#"DELETE FROM "_bos_auth_rate_limit""#).execute(&pool).await {
            mark_shared_state_down(&db, &e);
        }
    }
}

/// Pool for other security-state tables created alongside the limiter (`_bos_oidc_state`).
// ---------------------------------------------------------------------------
// SSE stream tickets: single-use, 60-second credentials for `/api/notifications/stream`
// so the session token never appears in a URL.
// ---------------------------------------------------------------------------

pub const STREAM_TICKET_TTL_SECS: u64 = 60;

static STREAM_TICKETS_LOCAL: std::sync::LazyLock<dashmap::DashMap<String, (SessionContext, std::time::Instant)>> =
    std::sync::LazyLock::new(dashmap::DashMap::new);

pub(crate) fn random_token_b64url(len: usize) -> String {
    use base64::Engine as _;
    use p256::elliptic_curve::rand_core::{OsRng, RngCore};
    let mut bytes = vec![0u8; len];
    OsRng.fill_bytes(&mut bytes);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// Issue a stream ticket bound to an already verified session.
pub async fn issue_stream_ticket(engine: &BosEngine, ctx: &SessionContext) -> String {
    let ticket = format!("bos_st_{}", random_token_b64url(32));
    let ticket_hash = crate::sha256_hex(&ticket);
    if let Some((pool, db)) = security_state_pool(engine).await {
        let session = serde_json::to_value(ctx).unwrap_or(serde_json::Value::Null);
        let res = sqlx::query(
            r#"INSERT INTO "_bos_stream_ticket" ("ticket_hash", "session", "expires_at")
               VALUES ($1, $2, now() + make_interval(secs => $3))"#,
        )
        .bind(&ticket_hash)
        .bind(&session)
        .bind(STREAM_TICKET_TTL_SECS as f64)
        .execute(&pool)
        .await;
        match res {
            Ok(_) => {
                mark_shared_state_up(&db);
                if let Err(e) = sqlx::query(r#"DELETE FROM "_bos_stream_ticket" WHERE "expires_at" < now()"#)
                    .execute(&pool)
                    .await
                {
                    tracing::warn!("Failed to purge expired stream tickets: {e}");
                }
                return ticket;
            }
            Err(e) => mark_shared_state_down(&db, &e),
        }
    }
    let now = std::time::Instant::now();
    STREAM_TICKETS_LOCAL.retain(|_, (_, exp)| *exp > now);
    STREAM_TICKETS_LOCAL.insert(
        ticket_hash,
        (ctx.clone(), now + std::time::Duration::from_secs(STREAM_TICKET_TTL_SECS)),
    );
    ticket
}

/// Redeem (and delete) a stream ticket. Expired, unknown, or reused tickets yield `None`.
pub async fn redeem_stream_ticket(engine: &BosEngine, ticket: &str) -> Option<SessionContext> {
    let ticket = ticket.trim();
    if ticket.is_empty() {
        return None;
    }
    let ticket_hash = crate::sha256_hex(ticket);
    if let Some((_, (ctx, exp))) = STREAM_TICKETS_LOCAL.remove(&ticket_hash) {
        return (exp > std::time::Instant::now()).then_some(ctx);
    }
    let (pool, db) = security_state_pool(engine).await?;
    let row = sqlx::query_scalar::<_, serde_json::Value>(
        r#"DELETE FROM "_bos_stream_ticket" WHERE "ticket_hash" = $1 AND "expires_at" > now() RETURNING "session""#,
    )
    .bind(&ticket_hash)
    .fetch_optional(&pool)
    .await;
    match row {
        Ok(found) => {
            mark_shared_state_up(&db);
            found.and_then(|v| serde_json::from_value::<SessionContext>(v).ok())
        }
        Err(e) => {
            mark_shared_state_down(&db, &e);
            None
        }
    }
}

pub fn extract_cookie(headers: &HeaderMap, cookie_name: &str) -> Option<String> {
    let prefix = format!("{cookie_name}=");
    if let Some(cookie_hdr) = headers.get("cookie").and_then(|v| v.to_str().ok()) {
        for cookie in cookie_hdr.split(';') {
            let trimmed = cookie.trim();
            if let Some(val) = trimmed.strip_prefix(&prefix) {
                let val = val.trim();
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

pub fn extract_request_meta(headers: &HeaderMap) -> crate::RequestMeta {
    let mut meta = crate::RequestMeta::default();
    meta.ip_address = extract_client_ip(headers);
    meta.user_agent = headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    meta.origin = headers
        .get("origin")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    meta.request_id = headers
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    meta.trusted_device_token = extract_cookie(headers, "bos_trusted_device");
    meta
}

/// Routes that docs/08 2.1 lists as public, plus the unauthenticated bootstrap
/// reads the Sign-In screen needs. Non-`/api` paths (SPA, static artifacts) are not guarded.
pub fn is_public_route(method: &Method, path: &str) -> bool {
    if !path.starts_with("/api/") {
        return true;
    }
    if method == Method::OPTIONS {
        return true;
    }
    // Only GET is public for auth config (fetching login methods); POST requires admin session
    if path == "/api/auth/config" && method != Method::GET {
        return false;
    }
    crate::capability::is_public_path(path)
}

/// Extract the bearer / x-session-token value.
pub fn token_from_headers(headers: &HeaderMap) -> Option<String> {
    if let Some(v) = headers.get("authorization").and_then(|v| v.to_str().ok()) {
        let v = v.trim();
        if let Some(rest) = v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")) {
            let t = rest.trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
    }
    if let Some(s) = headers
        .get("x-session-token")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        return Some(s);
    }
    // Check HttpOnly Cookie header (bos_session or bos_token)
    if let Some(cookie_hdr) = headers.get("cookie").and_then(|v| v.to_str().ok()) {
        for cookie in cookie_hdr.split(';') {
            let cookie = cookie.trim();
            if let Some(token) = cookie.strip_prefix("bos_session=").or_else(|| cookie.strip_prefix("bos_token=")) {
                let token = token.trim();
                if !token.is_empty() {
                    return Some(token.to_string());
                }
            }
        }
    }
    None
}

fn header_uuid(headers: &HeaderMap, name: &str) -> Uuid {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| Uuid::parse_str(s.trim()).ok())
        .unwrap_or_else(Uuid::nil)
}

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Resolve company from `x-bos-company-id` (UUID) or `x-bos-company` (name/code).
async fn resolve_company_id(engine: &BosEngine, headers: &HeaderMap, tenant_id: Uuid) -> Uuid {
    let from_id = header_uuid(headers, "x-bos-company-id");
    if !from_id.is_nil() {
        return from_id;
    }
    let Some(name) = header_str(headers, "x-bos-company") else {
        return Uuid::nil();
    };
    resolve_company_by_name(engine, name, tenant_id).await
}

async fn resolve_company_by_name(engine: &BosEngine, name: &str, tenant_id: Uuid) -> Uuid {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Uuid::nil();
    }
    let cache_key = (tenant_id, trimmed.to_ascii_lowercase());
    if let Some(cid) = engine.company_lookup_cache.get(&cache_key) {
        return cid;
    }
    let snake_code = trimmed.replace(' ', "_");
    let pool = engine.pool().await;
    let mut resolved: Option<Uuid> = if tenant_id.is_nil() {
        sqlx::query_scalar(
            r#"SELECT company_id FROM "_bos_companies"
               WHERE lower(name) = lower($1) OR lower(code) = lower($1) OR lower(code) = lower($2)
               ORDER BY created_at LIMIT 1"#,
        )
        .bind(trimmed)
        .bind(&snake_code)
        .fetch_optional(&pool)
        .await
        .ok()
        .flatten()
    } else {
        sqlx::query_scalar(
            r#"SELECT company_id FROM "_bos_companies"
               WHERE (lower(name) = lower($1) OR lower(code) = lower($1) OR lower(code) = lower($2))
                 AND tenant_id = $3
               ORDER BY created_at LIMIT 1"#,
        )
        .bind(trimmed)
        .bind(&snake_code)
        .bind(tenant_id)
        .fetch_optional(&pool)
        .await
        .ok()
        .flatten()
    };

    // Fallback to business "company" table (if _bos_companies has stale/old names like "Company MAIN_COMPANY")
    if resolved.is_none() {
        let biz_code: Option<String> = sqlx::query_scalar(
            r#"SELECT code FROM "company"
               WHERE lower(name) = lower($1) OR lower(code) = lower($1) OR lower(code) = lower($2)
               LIMIT 1"#,
        )
        .bind(trimmed)
        .bind(&snake_code)
        .fetch_optional(&pool)
        .await
        .ok()
        .flatten();
        if let Some(code) = biz_code {
            resolved = sqlx::query_scalar(
                r#"SELECT company_id FROM "_bos_companies" WHERE lower(code) = lower($1) ORDER BY created_at LIMIT 1"#,
            )
            .bind(&code)
            .fetch_optional(&pool)
            .await
            .ok()
            .flatten();
        }
    }

    let final_id = resolved.unwrap_or_else(Uuid::nil);
    if !final_id.is_nil() {
        engine.company_lookup_cache.insert(cache_key, final_id);
    }
    final_id
}

async fn default_company_for_tenant(engine: &BosEngine, tenant_id: Uuid) -> Uuid {
    let pool = engine.pool().await;
    if !tenant_id.is_nil() {
        sqlx::query_scalar(
            r#"SELECT b.company_id FROM "_bos_companies" b
               LEFT JOIN "company" c ON lower(c.code) = lower(b.code)
               WHERE b.is_active = true AND b.tenant_id = $1
               ORDER BY COALESCE(c.is_default_company, false) DESC, b.created_at ASC
               LIMIT 1"#,
        )
        .bind(tenant_id)
        .fetch_optional(&pool)
        .await
        .ok()
        .flatten()
        .unwrap_or_else(Uuid::nil)
    } else {
        sqlx::query_scalar(
            r#"SELECT b.company_id FROM "_bos_companies" b
               LEFT JOIN "company" c ON lower(c.code) = lower(b.code)
               WHERE b.is_active = true
               ORDER BY COALESCE(c.is_default_company, false) DESC, b.created_at ASC
               LIMIT 1"#,
        )
        .fetch_optional(&pool)
        .await
        .ok()
        .flatten()
        .unwrap_or_else(Uuid::nil)
    }
}

/// Prefer provisioned `DEFAULT`, then newest active tenant — never oldest-first.
/// Oldest-first picks stale create-db leftovers (e.g. `DEFAULT_TENANT`) while admin lives on `DEFAULT`.
pub const SQL_SELECT_PREFERRED_ACTIVE_TENANT: &str = r#"
SELECT tenant_id FROM "_bos_tenants"
WHERE is_active = true
ORDER BY
  CASE WHEN UPPER(TRIM(code)) = 'DEFAULT' THEN 0 ELSE 1 END,
  created_at DESC
LIMIT 1
"#;

/// Same preference as [`default_tenant`], for call sites that only have a `PgPool`.
pub async fn preferred_active_tenant(pool: &sqlx::PgPool) -> Uuid {
    sqlx::query_scalar::<_, Uuid>(SQL_SELECT_PREFERRED_ACTIVE_TENANT)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .unwrap_or_else(Uuid::nil)
}

/// Active tenant when a request has no session tenant yet (login page, public pages, seeds).
pub async fn default_tenant(engine: &BosEngine) -> Uuid {
    if let Some(entry) = engine.default_tenant_cache.load_full() {
        let (at, tid) = *entry;
        if !tid.is_nil() && at.elapsed() < std::time::Duration::from_secs(60) {
            return tid;
        }
    }
    let tid = preferred_active_tenant(&engine.pool_fast()).await;
    if !tid.is_nil() {
        engine
            .default_tenant_cache
            .store(Some(std::sync::Arc::new((std::time::Instant::now(), tid))));
    }
    tid
}

/// Pre-session identity paths: resolve tenant from username/email when unique, else [`default_tenant`].
/// Matches `/api/auth/login` so LoginPage / discover / passkey do not miss users on a later `DEFAULT` tenant.
pub async fn resolve_tenant_for_identifier(
    engine: &BosEngine,
    identifier: Option<&str>,
) -> Uuid {
    let clean = identifier.map(str::trim).filter(|s| !s.is_empty());
    if let Some(ident) = clean {
        let lookup_pool = if engine.has_owner_pool().await {
            engine.get_owner_pool().await
        } else {
            engine.pool().await
        };
        let user_tenants = sqlx::query_scalar::<_, Uuid>(
            r#"
            SELECT "_tenant_id" FROM "user"
            WHERE (LOWER("username") = LOWER($1) OR LOWER("email") = LOWER($1))
              AND "_tenant_id" IS NOT NULL
            ORDER BY "_created_at" DESC
            LIMIT 2
            "#,
        )
        .bind(ident)
        .fetch_all(&lookup_pool)
        .await
        .unwrap_or_default();
        if user_tenants.len() == 1 {
            return user_tenants[0];
        }
    }
    default_tenant(engine).await
}

/// Pull identifier/username/email from page trigger variables or record (LoginPage and templates).
pub fn identity_from_page_payload(
    variables: &serde_json::Value,
    record: &serde_json::Value,
) -> Option<String> {
    for src in [variables, record] {
        for key in ["identifier", "username", "email"] {
            if let Some(s) = src
                .get(key)
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Some(s.to_string());
            }
        }
    }
    None
}

fn unauthorized(reason: &str) -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(serde_json::json!({
            "error": "Authentication required.",
            "message": "Authentication required.",
            "code": "UNAUTHENTICATED",
            "reason": reason,
        })),
    )
        .into_response()
}

fn uuid_from_json(data: &serde_json::Value, keys: &[&str]) -> Uuid {
    for key in keys {
        if let Some(v) = data.get(*key) {
            if let Some(s) = v.as_str() {
                if let Ok(u) = Uuid::parse_str(s.trim()) {
                    return u;
                }
            }
        }
    }
    Uuid::nil()
}

fn can_switch_company(roles: &[String]) -> bool {
    roles.iter().any(|r| {
        matches!(
            r.trim().to_ascii_lowercase().as_str(),
            "super"
                | "superadmin"
                | "super_admin"
                | "admin"
                | "administrator"
                | "global admin"
                | "global_admin"
        )
    })
}

/// Verify a token and build the authenticated session context.
///
/// Tenant id is never taken from client headers. Lookup uses the node's default
/// active tenant only so RLS can find the session row; the returned context uses
/// `tenantId` from `VerifySession` (session row) when present.
pub async fn resolve_session(
    engine: &BosEngine,
    headers: &HeaderMap,
) -> Result<SessionContext, Response> {
    let token = token_from_headers(headers).ok_or_else(|| unauthorized("MISSING_TOKEN"))?;
    let has_company_header =
        headers.contains_key("x-bos-company-id") || headers.contains_key("x-bos-company");

    // L1 In-Memory Fast Path BEFORE querying PostgreSQL.
    if let Some(mut cached) = engine.get_cached_session(&token) {
        if !has_company_header && !cached.tenant_id.is_nil() && !cached.company_id.is_nil() {
            return Ok(cached);
        }
        let lookup_tenant = if cached.tenant_id.is_nil() {
            default_tenant(engine).await
        } else {
            cached.tenant_id
        };
        let can_switch = cached.company_id.is_nil() || can_switch_company(&cached.roles);
        if has_company_header && can_switch {
            let requested_company = resolve_company_id(engine, headers, lookup_tenant).await;
            if !requested_company.is_nil() {
                cached.company_id = requested_company;
            }
        }
        if cached.company_id.is_nil() {
            cached.company_id = default_company_for_tenant(engine, lookup_tenant).await;
        }
        cached.tenant_id = session_tenant_id(lookup_tenant, headers);
        return Ok(cached);
    }

    // Lookup-only tenant: resolve from session row if available (supports multi-tenant sessions),
    // falling back to first active tenant on this node. Never from x-bos-tenant-id.
    let token_hash = crate::sha256_hex(&token);
    let mut lookup_tenant = default_tenant(engine).await;
    {
        let lookup_pool = if engine.has_owner_pool().await {
            engine.get_owner_pool().await
        } else {
            engine.pool().await
        };
        if let Ok(Some(sess_tid)) = sqlx::query_scalar::<_, Uuid>(
            "SELECT \"_tenant_id\" FROM \"user_session\" WHERE \"token_hash\" = $1 AND \"session_state\" = 'Active' LIMIT 1",
        )
        .bind(&token_hash)
        .fetch_optional(&lookup_pool)
        .await
        {
            if !sess_tid.is_nil() {
                lookup_tenant = sess_tid;
            }
        }
    }
    let requested_company = if has_company_header {
        resolve_company_id(engine, headers, lookup_tenant).await
    } else {
        Uuid::nil()
    };

    // Fast-path for active, registered emergency super admin sessions
    if let Some(roles) = engine.validate_emergency_session(&token) {
        let company_id = if !requested_company.is_nil() {
            requested_company
        } else {
            Uuid::nil()
        };
        return Ok(SessionContext {
            tenant_id: session_tenant_id(lookup_tenant, headers),
            company_id,
            user_id: Uuid::from_u128(0xB05_EAEA_0001),
            roles,
        });
    }

    // Session verify runs with a privileged lookup context so RLS can see the session row.
    // Tenant/roles/user on the *returned* context come only from VerifySession payload.
    let lookup_ctx = SessionContext {
        tenant_id: lookup_tenant,
        company_id: Uuid::nil(),
        user_id: Uuid::nil(),
        roles: vec!["SUPER".to_string()],
    };
    let req_meta = extract_request_meta(headers);
    let ip = req_meta.ip_address.clone();

    let res = crate::with_request_meta(req_meta, async {
        engine
            .execute_procedure_with(
                "AuthManager",
                "VerifySession",
                serde_json::json!({ "token": token, "tokenHash": token_hash, "ipAddress": ip }),
                &lookup_ctx,
                HashMap::new(),
            )
            .await
    })
    .await
    .map_err(|e| {
        tracing::warn!("AuthManager.VerifySession failed: {}", e);
        unauthorized("SESSION_VERIFY_FAILED")
    })?;
    let data = res.mutated_data;
    if !data.get("valid").and_then(|v| v.as_bool()).unwrap_or(false) {
        let reason = data
            .get("reason")
            .and_then(|v| v.as_str())
            .unwrap_or("INVALID_SESSION")
            .to_string();
        return Err(unauthorized(&reason));
    }
    let roles = data
        .get("roles")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|r| r.as_str().map(|s| s.to_string()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let mut user_id = uuid_from_json(&data, &["userId", "user_id"]);
    if user_id.is_nil() {
        if let Some(uname) = data.get("username").and_then(|v| v.as_str()) {
            let pool = engine.pool().await;
            if let Ok(Some(uid)) = sqlx::query_scalar::<_, Uuid>(
                "SELECT \"_id\" FROM \"user\" WHERE LOWER(\"username\") = LOWER($1) LIMIT 1",
            )
            .bind(uname)
            .fetch_optional(&pool)
            .await
            {
                user_id = uid;
            }
        }
    }
    if user_id.is_nil() {
        tracing::warn!("Rejecting verified session without valid userId");
        return Err(unauthorized("INVALID_SESSION_USER"));
    }
    let mut tenant_id = uuid_from_json(&data, &["tenantId", "tenant_id"]);
    if tenant_id.is_nil() {
        tenant_id = lookup_tenant;
    }
    tenant_id = session_tenant_id(tenant_id, headers);
    let session_company = uuid_from_json(&data, &["companyId", "company_id"]);
    let mut company_id = session_company;
    let can_switch = company_id.is_nil() || can_switch_company(&roles);
    if !requested_company.is_nil() && can_switch {
        company_id = requested_company;
    }
    if company_id.is_nil() {
        if let Some(def_comp) = data.get("defaultCompany").and_then(|v| v.as_str()) {
            company_id = resolve_company_by_name(engine, def_comp, tenant_id).await;
        }
    }
    if company_id.is_nil() {
        company_id = default_company_for_tenant(engine, tenant_id).await;
    }
    let session_ctx = SessionContext {
        tenant_id,
        company_id,
        user_id,
        roles,
    };
    let must_change_pwd = data
        .get("mustChangePassword")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    engine.set_must_change_password_flag(&token, must_change_pwd);
    // B05: DB is authority; bos_session_channel invalidates revoked/updated tokens immediately.
    engine.cache_session(token, session_ctx.clone(), 30);
    Ok(session_ctx)
}

/// Tenant comes from the session. A client `x-bos-tenant-id` is ignored.
pub fn session_tenant_id(session_tenant: Uuid, headers: &HeaderMap) -> Uuid {
    let _client_tenant = headers.get("x-bos-tenant-id");
    session_tenant
}

/// Remove identity headers a client could use to impersonate a user, tenant, or company.
pub fn strip_identity_headers(headers: &mut HeaderMap) {
    for h in [
        "x-bos-session",
        "x-bos-user-id",
        "x-bos-roles",
        "x-bos-tenant-id",
        "x-bos-company-id",
        "x-bos-company",
    ] {
        headers.remove(h);
    }
}

/// Server-computed client IP, set by the edge guard from the TCP peer (and from proxy headers
/// only when the peer is a configured trusted proxy). Clients cannot supply it.
pub const CLIENT_IP_HEADER: &str = "x-bos-client-ip";
/// Server-set marker: request arrived over plain HTTP from loopback (cookies may omit `Secure`).
pub const LOOPBACK_HTTP_HEADER: &str = "x-bos-loopback-http";
/// Bucket used when the peer address is unavailable (embedder not serving with ConnectInfo).
pub const UNKNOWN_CLIENT_IP: &str = "unknown";

/// Remove internal edge headers a client could forge.
pub fn strip_edge_headers(headers: &mut HeaderMap) {
    headers.remove(CLIENT_IP_HEADER);
    headers.remove(LOOPBACK_HTTP_HEADER);
}

/// Resolve the real client address. Proxy headers are honoured only when the TCP peer is inside
/// `trusted`; then the right-most `X-Forwarded-For` hop that is not itself trusted wins, falling
/// back to `X-Real-IP`, then the peer.
pub fn resolve_client_ip(
    peer: Option<std::net::IpAddr>,
    headers: &HeaderMap,
    trusted: &[crate::node_config::IpCidr],
) -> Option<std::net::IpAddr> {
    let peer = crate::node_config::canonical_ip(peer?);
    let is_trusted = |ip: &std::net::IpAddr| trusted.iter().any(|c| c.contains(ip));
    if !is_trusted(&peer) {
        return Some(peer);
    }
    let parse = |s: &str| {
        let s = s.trim().trim_matches(|c| c == '[' || c == ']');
        s.parse::<std::net::IpAddr>()
            .or_else(|_| s.parse::<std::net::SocketAddr>().map(|sa| sa.ip()))
            .ok()
            .map(crate::node_config::canonical_ip)
    };
    let hops: Vec<std::net::IpAddr> = headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .filter_map(parse)
        .collect();
    if let Some(first_untrusted) = hops.iter().rev().find(|ip| !is_trusted(ip)) {
        return Some(*first_untrusted);
    }
    if let Some(leftmost) = hops.first() {
        return Some(*leftmost);
    }
    if let Some(real) = headers
        .get("x-real-ip")
        .and_then(|v| v.to_str().ok())
        .and_then(parse)
    {
        return Some(real);
    }
    Some(peer)
}

/// Client IP for rate limiting and audit. Reads only the edge-guard header; raw
/// `X-Forwarded-For` / `X-Real-IP` from the client are never trusted here.
pub fn extract_client_ip(headers: &HeaderMap) -> String {
    headers
        .get(CLIENT_IP_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or(UNKNOWN_CLIENT_IP)
        .to_string()
}

/// Axum middleware implementing docs/08 `require_session`.
pub async fn require_session(
    Extension(engine): Extension<Arc<BosEngine>>,
    mut req: Request<Body>,
    next: Next,
) -> Response {
    // Capture company switcher hints before strip. Tenant is never trusted from the client.
    let company_id_hint = header_uuid(req.headers(), "x-bos-company-id");
    let company_name_hint = header_str(req.headers(), "x-bos-company").map(|s| s.to_string());
    let preview_role = header_str(req.headers(), "x-bos-preview-role").map(|s| s.to_string());

    strip_identity_headers(req.headers_mut());
    req.headers_mut().remove("x-bos-preview-role");

    // EventSource cannot send headers; it presents a single-use `?ticket=` from
    // POST /api/notifications/stream-ticket. Session tokens are never accepted in the URL.
    let mut ticket_ctx: Option<SessionContext> = None;
    if req.uri().path() == "/api/notifications/stream" && token_from_headers(req.headers()).is_none() {
        let ticket = req
            .uri()
            .query()
            .and_then(|q| q.split('&').find_map(|pair| pair.strip_prefix("ticket=")))
            .map(|t| t.trim().to_string());
        if let Some(ticket) = ticket.filter(|t| !t.is_empty()) {
            match redeem_stream_ticket(&engine, &ticket).await {
                Some(ctx) => ticket_ctx = Some(ctx),
                None => {
                    return (
                        StatusCode::UNAUTHORIZED,
                        Json(serde_json::json!({
                            "code": "STREAM_TICKET_INVALID",
                            "error": "Stream ticket is invalid, expired, or already used."
                        })),
                    )
                        .into_response();
                }
            }
        }
    }

    // Re-insert company hints only for resolve_session; they are removed again after.
    if !company_id_hint.is_nil() {
        if let Ok(v) = HeaderValue::from_str(&company_id_hint.to_string()) {
            req.headers_mut().insert("x-bos-company-id", v);
        }
    } else if let Some(ref name) = company_name_hint {
        if let Ok(v) = HeaderValue::from_str(name) {
            req.headers_mut().insert("x-bos-company", v);
        }
    }

    let public = if is_public_route(req.method(), req.uri().path()) {
        true
    } else if let Some(rest) = req
        .uri()
        .path()
        .strip_prefix("/api/v1/pages/")
        .or_else(|| req.uri().path().strip_prefix("/api/pages/"))
    {
        if let Some(svc) = engine.page_service() {
            if let Some(after_art) = rest.strip_prefix("artifacts/") {
                let file = after_art.split('/').nth(1).unwrap_or("");
                svc.page_by_file(file)
                    .is_some_and(|e| e.merged.public_access || crate::capability::is_public_page_name(&e.name))
            } else {
                let page_name = rest.split('/').next().unwrap_or("");
                svc.is_public_page(page_name)
            }
        } else {
            false
        }
    } else {
        false
    };

    // Public routes still get the caller's session when one is presented (e.g. auth/config POST
    // is protected, but status reads may want it); a bad token on a public route is ignored.
    let resolved = if ticket_ctx.is_some() {
        ticket_ctx
    } else if public && token_from_headers(req.headers()).is_none() {
        None
    } else {
        match resolve_session(&engine, req.headers()).await {
            Ok(ctx) => Some(ctx),
            Err(resp) if !public => return resp,
            Err(_) => None,
        }
    };

    req.headers_mut().remove("x-bos-company-id");
    req.headers_mut().remove("x-bos-company");

    if let Some(mut ctx) = resolved {
        if let Some(requested) = preview_role.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
            let Some(role) = crate::capability::resolve_preview_role(&ctx.roles, requested) else {
                tracing::warn!(user_id = %ctx.user_id, requested, "Refused role preview");
                return (
                    StatusCode::FORBIDDEN,
                    Json(serde_json::json!({
                        "code": "PREVIEW_ROLE_FORBIDDEN",
                        "error": "You cannot preview pages as this role."
                    })),
                )
                    .into_response();
            };
            ctx.roles = vec![role];
        }
        let req_path = req.uri().path();
        let allowed_during_rotation = matches!(
            req_path,
            "/api/auth/session"
                | "/api/auth/logout"
                | "/api/auth/status"
                | "/api/auth/heartbeat"
                | "/api/auth/change-password"
        );
        if !public && !allowed_during_rotation {
            if let Some(tok) = token_from_headers(req.headers()) {
                if engine.is_password_change_required(&tok) {
                    return (
                        StatusCode::FORBIDDEN,
                        Json(serde_json::json!({
                            "code": "PASSWORD_CHANGE_REQUIRED",
                            "error": "You must change your temporary password before accessing the workspace.",
                            "message": "You must change your temporary password before accessing the workspace."
                        })),
                    )
                        .into_response();
                }
            }
        }
        if let Ok(json) = serde_json::to_string(&ctx) {
            if let Ok(v) = HeaderValue::from_str(&json) {
                req.headers_mut().insert("x-bos-session", v);
                if let Ok(t) = HeaderValue::from_str(&ctx.tenant_id.to_string()) {
                    req.headers_mut().insert("x-bos-tenant-id", t);
                }
            }
        }
        req.extensions_mut().insert(ctx);
    }
    next.run(req).await
}

/// Identity table state used by first-run detection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdentityState {
    pub user_table_exists: bool,
    pub users: i64,
    pub roles: i64,
}

impl IdentityState {
    /// No usable identity data: nobody can sign in, so the node needs bootstrap/setup.
    pub fn needs_bootstrap(&self) -> bool {
        !self.user_table_exists || self.users == 0 || self.roles == 0
    }
}

/// Count rows in the `bos.core` identity tables across all tenants.
///
/// Reads through the owner connection. When that role is subject to row security too, tenants are
/// visited one at a time until a usable identity is found, so the counts are then a lower bound.
pub async fn identity_state(engine: &BosEngine) -> IdentityState {
    let pool = engine.get_owner_pool().await;
    let exists: bool = sqlx::query_scalar(
        "SELECT to_regclass('public.\"user\"') IS NOT NULL AND to_regclass('public.\"role\"') IS NOT NULL",
    )
    .fetch_one(&pool)
    .await
    .unwrap_or(false);
    if !exists {
        return IdentityState { user_table_exists: false, users: 0, roles: 0 };
    }
    let (users, roles) = count_identities(&pool).await.unwrap_or_else(|e| {
        tracing::warn!(error = %e, "identity tables could not be read");
        (0, 0)
    });
    IdentityState { user_table_exists: true, users, roles }
}

async fn count_identities(pool: &sqlx::PgPool) -> Result<(i64, i64), sqlx::Error> {
    const COUNT: &str = r#"SELECT (SELECT count(*) FROM "user"), (SELECT count(*) FROM "role")"#;
    if crate::first_run_scope::bypasses_row_security(pool).await? {
        return sqlx::query_as(COUNT).fetch_one(pool).await;
    }
    let tenants: Vec<Uuid> =
        sqlx::query_scalar(r#"SELECT "tenant_id" FROM "_bos_tenants" ORDER BY "created_at""#)
            .fetch_all(pool)
            .await?;
    let (mut users, mut roles) = (0, 0);
    for tenant_id in tenants {
        let mut tx = pool.begin().await?;
        sqlx::query("SELECT set_config('bos.current_tenant_id', $1, true)")
            .bind(tenant_id.to_string())
            .execute(&mut *tx)
            .await?;
        let (u, r): (i64, i64) = sqlx::query_as(COUNT).fetch_one(&mut *tx).await?;
        users += u;
        roles += r;
        if users > 0 && roles > 0 {
            break;
        }
    }
    Ok((users, roles))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_routes_match_docs_08() {
        for p in ["/api/health", "/api/auth/status", "/api/auth/login",
                  "/api/setup/status", "/api/setup/provision", "/api/detect-db",
                  "/api/node/info", "/api/v1/pages/manifest", "/api/v1/pages/manifest/stream",
                  "/api/v1/pages/LoginPage/triggers/SignIn",
                  "/api/v1/pages/LoginPage/triggers/ForgotPassword",
                  "/", "/index.html"] {
            assert!(is_public_route(&Method::GET, p), "{p} should be public");
            assert!(is_public_route(&Method::POST, p), "{p} should be public");
        }
        assert!(is_public_route(&Method::GET, "/api/auth/config"));
        assert!(!is_public_route(&Method::POST, "/api/auth/config"));
        for p in ["/api/entities/user", "/api/entities/role/1", "/api/query", "/api/permissions/check",
                  "/api/packages/bos.core/export", "/api/codeunits/AuthManager/run", "/api/script/apply",
                  "/api/meta/objects", "/api/tenants", "/api/databases",
                  "/api/databases/switch", "/api/databases/current/manage", "/api/databases/x/packages/install",
                  "/api/v1/pages/CustomerCard/triggers/Post"] {
            assert!(!is_public_route(&Method::GET, p), "{p} must be protected");
            assert!(!is_public_route(&Method::POST, p), "{p} must be protected");
        }
    }

    #[test]
    fn token_extraction() {
        let mut h = HeaderMap::new();
        assert_eq!(token_from_headers(&h), None);
        h.insert("authorization", HeaderValue::from_static("Bearer abc"));
        assert_eq!(token_from_headers(&h).as_deref(), Some("abc"));
        let mut h2 = HeaderMap::new();
        h2.insert("x-session-token", HeaderValue::from_static("xyz"));
        assert_eq!(token_from_headers(&h2).as_deref(), Some("xyz"));
    }

    #[test]
    fn client_tenant_header_does_not_change_session_tenant() {
        let session_tenant = Uuid::from_u128(0xA11C);
        let client_tenant = Uuid::from_u128(0xBAD);
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-bos-tenant-id",
            HeaderValue::from_str(&client_tenant.to_string()).unwrap(),
        );
        assert_eq!(session_tenant_id(session_tenant, &headers), session_tenant);
        assert_ne!(session_tenant_id(session_tenant, &headers), client_tenant);
        strip_identity_headers(&mut headers);
        assert!(headers.get("x-bos-tenant-id").is_none());
        assert_eq!(session_tenant_id(session_tenant, &headers), session_tenant);
    }

    #[test]
    fn identity_headers_are_stripped() {
        let mut h = HeaderMap::new();
        h.insert("x-bos-session", HeaderValue::from_static("{}"));
        h.insert("x-bos-roles", HeaderValue::from_static("SUPER"));
        h.insert("x-bos-user-id", HeaderValue::from_static("x"));
        h.insert("x-bos-tenant-id", HeaderValue::from_static("00000000-0000-0000-0000-000000000001"));
        h.insert("x-bos-company-id", HeaderValue::from_static("00000000-0000-0000-0000-000000000002"));
        h.insert("x-bos-company", HeaderValue::from_static("MAIN"));
        strip_identity_headers(&mut h);
        assert!(h.is_empty());
    }

    #[test]
    fn empty_identity_needs_bootstrap() {
        assert!(IdentityState { user_table_exists: false, users: 0, roles: 0 }.needs_bootstrap());
        assert!(IdentityState { user_table_exists: true, users: 0, roles: 0 }.needs_bootstrap());
        assert!(IdentityState { user_table_exists: true, users: 1, roles: 0 }.needs_bootstrap());
        assert!(!IdentityState { user_table_exists: true, users: 1, roles: 2 }.needs_bootstrap());
    }
}