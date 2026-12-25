//! Prometheus text exposition for `bosd`, served on a private listener (`metrics_bind`)
//! and optionally guarded by a bearer scrape token (`BOS_METRICS_TOKEN`).

use axum::{
    Router,
    extract::{Request, State},
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::get,
};
use bosc_runtime::BosEngine;
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub static PANICS_TOTAL: AtomicU64 = AtomicU64::new(0);

const METHODS: [&str; 6] = ["GET", "POST", "PUT", "PATCH", "DELETE", "OTHER"];
const CLASSES: [&str; 5] = ["1xx", "2xx", "3xx", "4xx", "5xx"];
pub const LATENCY_BUCKETS: [f64; 12] = [
    0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0,
];
const DB_SCRAPE_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_TEXTFILE_BYTES: u64 = 64 * 1024;
const MAX_REQUEST_ID_LEN: usize = 128;

struct HttpMetrics {
    requests: [[AtomicU64; CLASSES.len()]; METHODS.len()],
    buckets: [AtomicU64; LATENCY_BUCKETS.len()],
    duration_micros_sum: AtomicU64,
    duration_count: AtomicU64,
    in_flight: AtomicI64,
}

static HTTP: HttpMetrics = HttpMetrics {
    requests: [const { [const { AtomicU64::new(0) }; CLASSES.len()] }; METHODS.len()],
    buckets: [const { AtomicU64::new(0) }; LATENCY_BUCKETS.len()],
    duration_micros_sum: AtomicU64::new(0),
    duration_count: AtomicU64::new(0),
    in_flight: AtomicI64::new(0),
};

fn method_index(method: &Method) -> usize {
    match *method {
        Method::GET => 0,
        Method::POST => 1,
        Method::PUT => 2,
        Method::PATCH => 3,
        Method::DELETE => 4,
        _ => 5,
    }
}

fn class_index(status: u16) -> usize {
    match status / 100 {
        1 => 0,
        2 => 1,
        3 => 2,
        4 => 3,
        _ => 4,
    }
}

fn record_request(method_idx: usize, status: u16, elapsed: Duration) {
    HTTP.requests[method_idx][class_index(status)].fetch_add(1, Ordering::Relaxed);
    let secs = elapsed.as_secs_f64();
    if let Some(idx) = LATENCY_BUCKETS.iter().position(|le| secs <= *le) {
        HTTP.buckets[idx].fetch_add(1, Ordering::Relaxed);
    }
    let micros = u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX);
    HTTP.duration_micros_sum.fetch_add(micros, Ordering::Relaxed);
    HTTP.duration_count.fetch_add(1, Ordering::Relaxed);
}

struct InFlightGuard;

impl InFlightGuard {
    fn enter() -> Self {
        HTTP.in_flight.fetch_add(1, Ordering::Relaxed);
        InFlightGuard
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        HTTP.in_flight.fetch_sub(1, Ordering::Relaxed);
    }
}

pub fn is_valid_request_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_REQUEST_ID_LEN
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
}

/// Outermost layer: assigns `x-request-id` before auth/concurrency layers run, so rejected
/// requests are still correlated, and records request counts and latency.
pub async fn track_http(mut req: Request, next: Next) -> Response {
    let request_id_header = HeaderName::from_static("x-request-id");
    let incoming = req
        .headers()
        .get(&request_id_header)
        .and_then(|v| v.to_str().ok())
        .filter(|v| is_valid_request_id(v))
        .map(str::to_string);
    let request_id = incoming.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let request_id_value = HeaderValue::from_str(&request_id)
        .unwrap_or_else(|_| HeaderValue::from_static("invalid-request-id"));
    req.headers_mut()
        .insert(request_id_header.clone(), request_id_value.clone());

    let method_idx = method_index(req.method());
    let started = Instant::now();
    let guard = InFlightGuard::enter();
    let mut resp = next.run(req).await;
    drop(guard);
    record_request(method_idx, resp.status().as_u16(), started.elapsed());
    if !resp.headers().contains_key(&request_id_header) {
        resp.headers_mut().insert(request_id_header, request_id_value);
    }
    resp
}

/// Compares SHA-256 digests so neither content nor length leaks through timing.
pub fn token_matches(provided: &str, expected: &str) -> bool {
    let a = Sha256::digest(provided.as_bytes());
    let b = Sha256::digest(expected.as_bytes());
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn scrape_authorized(headers: &HeaderMap, expected: Option<&str>) -> bool {
    let Some(expected) = expected else {
        return true;
    };
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .is_some_and(|token| token_matches(token.trim(), expected))
}

#[derive(Debug, Default)]
pub struct DbSnapshot {
    pub up: bool,
    pub pool_size: u32,
    pub pool_idle: usize,
    pub pool_max: u32,
    pub jobs: Vec<(String, i64)>,
    pub outbox: Vec<(String, i64)>,
    pub outbox_oldest_pending_seconds: f64,
}

async fn collect_db(engine: &BosEngine) -> DbSnapshot {
    let app_pool = engine.pool().await;
    let mut snap = DbSnapshot {
        pool_size: app_pool.size(),
        pool_idle: app_pool.num_idle(),
        pool_max: app_pool.options().get_max_connections(),
        ..Default::default()
    };
    let query_pool = if engine.has_owner_pool().await {
        engine.get_owner_pool().await
    } else {
        app_pool
    };
    let queries = async {
        let jobs = sqlx::query_as::<_, (String, i64)>(
            r#"SELECT "status"::text, COUNT(*)::bigint FROM "_bos_job_queue" WHERE "status" <> 'completed' GROUP BY "status""#,
        )
        .fetch_all(&query_pool)
        .await?;
        let outbox = sqlx::query_as::<_, (String, i64)>(
            r#"SELECT "status"::text, COUNT(*)::bigint FROM "_bos_event_outbox" WHERE "status" <> 'completed' GROUP BY "status""#,
        )
        .fetch_all(&query_pool)
        .await?;
        let oldest: f64 = sqlx::query_scalar(
            r#"SELECT COALESCE(EXTRACT(EPOCH FROM (NOW() - MIN("created_at"))), 0)::float8 FROM "_bos_event_outbox" WHERE "status" = 'pending'"#,
        )
        .fetch_one(&query_pool)
        .await?;
        Ok::<_, sqlx::Error>((jobs, outbox, oldest))
    };
    match tokio::time::timeout(DB_SCRAPE_TIMEOUT, queries).await {
        Ok(Ok((jobs, outbox, oldest))) => {
            snap.up = true;
            snap.jobs = jobs;
            snap.outbox = outbox;
            snap.outbox_oldest_pending_seconds = oldest;
        }
        Ok(Err(e)) => tracing::warn!(error = %e, "metrics scrape: database query failed"),
        Err(_) => tracing::warn!("metrics scrape: database query timed out"),
    }
    snap
}

fn label_value(raw: &str) -> String {
    raw.chars()
        .take(48)
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect()
}

fn header_lines(out: &mut String, name: &str, kind: &str, help: &str) {
    let _ = writeln!(out, "# HELP {name} {help}");
    let _ = writeln!(out, "# TYPE {name} {kind}");
}

pub fn render(snap: &DbSnapshot, uptime: Duration, textfiles: &str) -> String {
    let mut out = String::with_capacity(4096);

    header_lines(&mut out, "bos_build_info", "gauge", "bosd build metadata.");
    let _ = writeln!(out, "bos_build_info{{version=\"{}\"}} 1", env!("CARGO_PKG_VERSION"));

    header_lines(&mut out, "bos_process_uptime_seconds", "gauge", "Seconds since bosd started.");
    let _ = writeln!(out, "bos_process_uptime_seconds {}", uptime.as_secs());

    header_lines(&mut out, "bos_panics_total", "counter", "Panics caught by the bosd panic hook.");
    let _ = writeln!(out, "bos_panics_total {}", PANICS_TOTAL.load(Ordering::Relaxed));

    header_lines(&mut out, "bos_http_requests_total", "counter", "HTTP requests by method and status class.");
    for (m, method) in METHODS.iter().enumerate() {
        for (c, class) in CLASSES.iter().enumerate() {
            let v = HTTP.requests[m][c].load(Ordering::Relaxed);
            let _ = writeln!(out, "bos_http_requests_total{{method=\"{method}\",code=\"{class}\"}} {v}");
        }
    }

    header_lines(&mut out, "bos_http_requests_in_flight", "gauge", "HTTP requests currently being served.");
    let _ = writeln!(out, "bos_http_requests_in_flight {}", HTTP.in_flight.load(Ordering::Relaxed));

    header_lines(&mut out, "bos_http_request_duration_seconds", "histogram", "HTTP request latency.");
    let mut cumulative = 0u64;
    for (idx, le) in LATENCY_BUCKETS.iter().enumerate() {
        cumulative += HTTP.buckets[idx].load(Ordering::Relaxed);
        let _ = writeln!(out, "bos_http_request_duration_seconds_bucket{{le=\"{le}\"}} {cumulative}");
    }
    let count = HTTP.duration_count.load(Ordering::Relaxed);
    let _ = writeln!(out, "bos_http_request_duration_seconds_bucket{{le=\"+Inf\"}} {count}");
    let sum = HTTP.duration_micros_sum.load(Ordering::Relaxed) as f64 / 1_000_000.0;
    let _ = writeln!(out, "bos_http_request_duration_seconds_sum {sum}");
    let _ = writeln!(out, "bos_http_request_duration_seconds_count {count}");

    header_lines(&mut out, "bos_sql_statements_total", "counter", "SQL statements issued through the runtime.");
    let _ = writeln!(
        out,
        "bos_sql_statements_total {}",
        bosc_runtime::server::TOTAL_SQL_STATEMENTS.load(Ordering::Relaxed)
    );

    header_lines(
        &mut out,
        "bos_procedure_path_total",
        "counter",
        "Codeunit procedure executions by router path (pushdown, aot_hit, wasm, quickjs).",
    );
    for (path, n) in bosc_runtime::procedure_metrics::snapshot() {
        let _ = writeln!(
            out,
            "bos_procedure_path_total{{path=\"{}\"}} {n}",
            path.as_str()
        );
    }

    header_lines(&mut out, "bos_db_up", "gauge", "1 when the last metrics scrape could query PostgreSQL.");
    let _ = writeln!(out, "bos_db_up {}", u8::from(snap.up));

    header_lines(&mut out, "bos_db_pool_connections", "gauge", "Application pool connections by state.");
    let active = (snap.pool_size as usize).saturating_sub(snap.pool_idle);
    let _ = writeln!(out, "bos_db_pool_connections{{state=\"idle\"}} {}", snap.pool_idle);
    let _ = writeln!(out, "bos_db_pool_connections{{state=\"active\"}} {active}");
    header_lines(&mut out, "bos_db_pool_max_connections", "gauge", "Configured application pool ceiling.");
    let _ = writeln!(out, "bos_db_pool_max_connections {}", snap.pool_max);

    header_lines(&mut out, "bos_jobs", "gauge", "Background job queue rows by status (completed excluded).");
    for (status, n) in &snap.jobs {
        let _ = writeln!(out, "bos_jobs{{status=\"{}\"}} {n}", label_value(status));
    }
    header_lines(&mut out, "bos_outbox_events", "gauge", "Event outbox rows by status (completed excluded).");
    for (status, n) in &snap.outbox {
        let _ = writeln!(out, "bos_outbox_events{{status=\"{}\"}} {n}", label_value(status));
    }
    header_lines(&mut out, "bos_outbox_oldest_pending_seconds", "gauge", "Age of the oldest pending outbox event.");
    let _ = writeln!(out, "bos_outbox_oldest_pending_seconds {}", snap.outbox_oldest_pending_seconds);

    if !textfiles.is_empty() {
        out.push_str(textfiles);
        if !textfiles.ends_with('\n') {
            out.push('\n');
        }
    }
    out
}

/// Appends `*.prom` files (e.g. `bos_backup_last_success_timestamp_seconds` written by the
/// backup job) in the same way as node_exporter's textfile collector.
async fn read_textfiles(dir: Option<&PathBuf>) -> String {
    let Some(dir) = dir else {
        return String::new();
    };
    let mut out = String::new();
    let mut entries = match tokio::fs::read_dir(dir).await {
        Ok(e) => e,
        Err(e) => {
            tracing::debug!(dir = %dir.display(), error = %e, "metrics textfile dir unreadable");
            return out;
        }
    };
    let mut paths = Vec::new();
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("prom") {
            paths.push(path);
        }
    }
    paths.sort();
    for path in paths {
        let Ok(meta) = tokio::fs::metadata(&path).await else { continue };
        if !meta.is_file() || meta.len() > MAX_TEXTFILE_BYTES {
            continue;
        }
        if let Ok(text) = tokio::fs::read_to_string(&path).await {
            out.push_str(&text);
            if !text.ends_with('\n') {
                out.push('\n');
            }
        }
    }
    out
}

#[derive(Clone)]
pub struct MetricsState {
    engine: BosEngine,
    token: Option<Arc<str>>,
    textfile_dir: Option<PathBuf>,
    started: Instant,
}

impl MetricsState {
    pub fn new(engine: BosEngine, token: Option<String>, textfile_dir: Option<PathBuf>) -> Self {
        Self {
            engine,
            token: token.map(Arc::from),
            textfile_dir,
            started: Instant::now(),
        }
    }
}

async fn metrics_endpoint(State(state): State<MetricsState>, headers: HeaderMap) -> Response {
    if !scrape_authorized(&headers, state.token.as_deref()) {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
            "unauthorized\n",
        )
            .into_response();
    }
    let snap = collect_db(&state.engine).await;
    let textfiles = read_textfiles(state.textfile_dir.as_ref()).await;
    let body = render(&snap, state.started.elapsed(), &textfiles);
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8")],
        body,
    )
        .into_response()
}

pub fn router(state: MetricsState) -> Router {
    Router::new()
        .route("/metrics", get(metrics_endpoint))
        .with_state(state)
}

pub async fn bind(addr: SocketAddr) -> anyhow::Result<tokio::net::TcpListener> {
    tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| anyhow::anyhow!("cannot bind metrics listener {addr}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_comparison_rejects_wrong_and_prefix_tokens() {
        assert!(token_matches("0123456789abcdef", "0123456789abcdef"));
        assert!(!token_matches("0123456789abcdeX", "0123456789abcdef"));
        assert!(!token_matches("0123456789abcde", "0123456789abcdef"));
    }

    #[test]
    fn scrape_requires_bearer_when_token_configured() {
        let mut headers = HeaderMap::new();
        assert!(scrape_authorized(&headers, None));
        assert!(!scrape_authorized(&headers, Some("0123456789abcdef")));
        headers.insert(header::AUTHORIZATION, HeaderValue::from_static("Bearer 0123456789abcdef"));
        assert!(scrape_authorized(&headers, Some("0123456789abcdef")));
        headers.insert(header::AUTHORIZATION, HeaderValue::from_static("Basic 0123456789abcdef"));
        assert!(!scrape_authorized(&headers, Some("0123456789abcdef")));
    }

    #[test]
    fn request_ids_reject_injection_and_oversize_values() {
        assert!(is_valid_request_id("3f2c9a1e-7b7d-4c55-9d1b-0a6f3e2b1c4d"));
        assert!(!is_valid_request_id(""));
        assert!(!is_valid_request_id("abc\ninjected=1"));
        assert!(!is_valid_request_id(&"a".repeat(129)));
    }

    #[test]
    fn exposition_has_cumulative_histogram_and_sanitised_labels() {
        record_request(0, 200, Duration::from_millis(3));
        record_request(1, 503, Duration::from_millis(400));
        let snap = DbSnapshot {
            up: true,
            pool_size: 4,
            pool_idle: 1,
            pool_max: 10,
            jobs: vec![("failed\"}x".to_string(), 2)],
            outbox: vec![("pending".to_string(), 5)],
            outbox_oldest_pending_seconds: 12.5,
        };
        let text = render(&snap, Duration::from_secs(9), "bos_backup_last_success_timestamp_seconds 1700000000");
        assert!(text.contains("bos_db_up 1"));
        assert!(text.contains("bos_db_pool_connections{state=\"active\"} 3"));
        assert!(text.contains("bos_jobs{status=\"failed__x\"} 2"));
        assert!(text.contains("bos_outbox_events{status=\"pending\"} 5"));
        assert!(text.contains("bos_http_request_duration_seconds_bucket{le=\"+Inf\"}"));
        assert!(text.ends_with("bos_backup_last_success_timestamp_seconds 1700000000\n"));

        let mut last = 0u64;
        for line in text.lines().filter(|l| l.starts_with("bos_http_request_duration_seconds_bucket")) {
            let v: u64 = line.rsplit(' ').next().and_then(|n| n.parse().ok()).expect("bucket value");
            assert!(v >= last, "histogram buckets must be cumulative: {line}");
            last = v;
        }
        assert!(text.contains(&format!("bos_build_info{{version=\"{}\"}} 1", env!("CARGO_PKG_VERSION"))));
    }
}
