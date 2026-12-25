use super::*;

pub(super) const COLUMNS_SQL: &str = r#"
    SELECT a.attname::text, format_type(a.atttypid, NULL), a.attgenerated <> ''
    FROM pg_attribute a
    WHERE a.attrelid = to_regclass(quote_ident($1)) AND a.attnum > 0 AND NOT a.attisdropped
"#;

pub(super) const PRIMARY_KEY_SQL: &str = r#"
    SELECT a.attname::text
    FROM pg_index i
    JOIN pg_attribute a ON a.attrelid = i.indrelid AND a.attnum = ANY(i.indkey)
    WHERE i.indrelid = to_regclass(quote_ident($1)) AND i.indisprimary
    ORDER BY array_position(i.indkey::int2[], a.attnum)
    LIMIT 1
"#;

pub(super) const FORBIDDEN_RAW_SQL: &[&str] = &[
    "DROP TABLE",
    "DROP DATABASE",
    "TRUNCATE",
    "ALTER SYSTEM",
    "DROP SCHEMA",
    "SET ROLE",
    "RESET ROLE",
    "SET SESSION AUTHORIZATION",
    "CREATE ROLE",
    "ALTER ROLE",
    "DROP ROLE",
    "CREATE USER",
    "ALTER USER",
    "DROP USER",
    "GRANT",
    "REVOKE",
    "COPY ",
];

pub(super) const NUMERIC_TYPES: &[&str] = &[
    "integer",
    "bigint",
    "smallint",
    "numeric",
    "real",
    "double precision",
];

/// Global lock-free bounded W-TinyLFU metadata cache across all scripts to eliminate redundant catalog introspection
pub(crate) static GLOBAL_TABLE_META_CACHE: std::sync::LazyLock<
    moka::sync::Cache<String, Arc<TableMeta>>,
> = std::sync::LazyLock::new(|| moka::sync::Cache::builder().max_capacity(4_096).build());

/// Clear global table metadata cache on schema changes or package installations
pub fn invalidate_global_table_meta_cache() {
    GLOBAL_TABLE_META_CACHE.invalidate_all();
}

/// Bridges BOS-Script data access to PostgreSQL through the caller's [`DbSession`].
/// Every failure surfaces as a JavaScript exception; nothing is silently defaulted.
pub(super) struct HostBridge {
    pub(super) db: Option<DbSession>,
    pub(super) ctx: SessionContext,
    pub(super) services: ScriptServices,
    pub(super) limits: ExecutionLimits,
    pub(super) depth: u32,
    pub(super) caller_object: String,
    pub(super) tables: Mutex<HashMap<String, Arc<TableMeta>>>,
    pub(super) ui_answers: std::collections::HashMap<String, bool>,
    pub(super) get_counts: Mutex<HashMap<String, usize>>,
    pub(super) request_meta: crate::RequestMeta,
    /// Per-invocation fuel and wall-clock budget shared with the interpreter interrupt handler.
    pub(super) meter: Arc<FuelMeter>,
    /// Whether the calling object's package holds the `platform.sql` capability (resolved once).
    pub(super) platform_sql: std::sync::OnceLock<bool>,
}

/// Column pairs for `jsonb_build_object`. `None` means "every column".
pub(super) fn projection_pairs(select: &JsonValue) -> Result<Option<Vec<String>>, RuntimeError> {
    let columns = if let Some(cols) = select.as_array() {
        let mut names = Vec::new();
        for c in cols {
            let name = c.as_str().ok_or_else(|| {
                RuntimeError::Internal(
                    "'select' must be an array of field names or { field: true }".to_string(),
                )
            })?;
            names.push(column_name(name)?);
        }
        names
    } else if let Some(obj) = select.as_object() {
        let mut names = Vec::new();
        for (key, value) in obj {
            if value.as_bool() == Some(false) {
                continue;
            }
            names.push(column_name(key)?);
        }
        names
    } else {
        return Err(RuntimeError::Internal(
            "'select' must be an array of field names or { field: true }".to_string(),
        ));
    };
    if columns.is_empty() {
        return Ok(None);
    }
    Ok(Some(
        columns
            .into_iter()
            .map(|col| format!("'{col}', t.\"{col}\""))
            .collect(),
    ))
}

pub(super) fn bind_all<'q, O>(
    mut q: sqlx::query::QueryScalar<'q, sqlx::Postgres, O, sqlx::postgres::PgArguments>,
    params: &'q [Option<String>],
) -> sqlx::query::QueryScalar<'q, sqlx::Postgres, O, sqlx::postgres::PgArguments> {
    for p in params {
        q = q.bind(p.as_deref());
    }
    q
}

pub(super) fn raw_params(params_json: &str) -> Result<Vec<JsonValue>, RuntimeError> {
    if params_json.trim().is_empty() {
        return Ok(Vec::new());
    }
    serde_json::from_str::<Vec<JsonValue>>(params_json)
        .map_err(|e| RuntimeError::Internal(format!("SQL parameters must be a JSON array: {}", e)))
}

pub(super) fn compute_hmac_sha256(key: &[u8], data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let block_size = 64;
    let mut k = [0u8; 64];
    if key.len() > block_size {
        let hash = Sha256::digest(key);
        k[..hash.len()].copy_from_slice(&hash);
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= k[i];
        opad[i] ^= k[i];
    }
    let mut inner = Sha256::new();
    inner.update(&ipad);
    inner.update(data);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(&opad);
    outer.update(&inner_hash);
    let result = outer.finalize();
    result.iter().map(|b| format!("{:02x}", b)).collect()
}

/// IPv4 address embedded in an IPv6 address by a translation or tunnelling scheme, if any:
/// IPv4-mapped `::ffff:0:0/96`, IPv4-compatible `::/96`, NAT64 `64:ff9b::/96` and `64:ff9b:1::/48`,
/// and 6to4 `2002::/16`.
fn embedded_ipv4(ipv6: &std::net::Ipv6Addr) -> Option<std::net::Ipv4Addr> {
    if let Some(v4) = ipv6.to_ipv4_mapped() {
        return Some(v4);
    }
    let s = ipv6.segments();
    let tail = std::net::Ipv4Addr::new(
        (s[6] >> 8) as u8,
        (s[6] & 0xff) as u8,
        (s[7] >> 8) as u8,
        (s[7] & 0xff) as u8,
    );
    if s[0..6] == [0, 0, 0, 0, 0, 0] && !ipv6.is_loopback() && !ipv6.is_unspecified() {
        return Some(tail);
    }
    if s[0] == 0x0064 && s[1] == 0xff9b && (s[2..6] == [0, 0, 0, 0] || s[2] == 0x0001) {
        return Some(tail);
    }
    if s[0] == 0x2002 {
        return Some(std::net::Ipv4Addr::new(
            (s[1] >> 8) as u8,
            (s[1] & 0xff) as u8,
            (s[2] >> 8) as u8,
            (s[2] & 0xff) as u8,
        ));
    }
    None
}

/// Validate an IP address against RFC 1918, CGNAT, Loopback, Link-Local/IMDS, and multicast/reserved ranges.
/// IPv6 addresses that embed an IPv4 address (mapped, compatible, NAT64, 6to4) are judged by that IPv4 address.
pub fn is_private_or_reserved_ip(ip: &std::net::IpAddr) -> bool {
    if let std::net::IpAddr::V6(ipv6) = ip {
        if let Some(v4) = embedded_ipv4(ipv6) {
            return is_private_or_reserved_ip(&std::net::IpAddr::V4(v4));
        }
    }
    match ip {
        std::net::IpAddr::V4(ipv4) => {
            let octets = ipv4.octets();
            // IETF protocol assignments (192.0.0.0/24), benchmarking (198.18.0.0/15), reserved (240.0.0.0/4)
            if (octets[0] == 192 && octets[1] == 0 && octets[2] == 0)
                || (octets[0] == 198 && (octets[1] == 18 || octets[1] == 19))
                || octets[0] >= 240
            {
                return true;
            }
            // Loopback (127.0.0.0/8)
            if ipv4.is_loopback() {
                return true;
            }
            // Link-local / Cloud IMDS (169.254.0.0/16, e.g. 169.254.169.254)
            if ipv4.is_link_local() {
                return true;
            }
            // Private IPv4 (RFC 1918)
            if octets[0] == 10 {
                return true;
            }
            if octets[0] == 172 && (16..=31).contains(&octets[1]) {
                return true;
            }
            if octets[0] == 192 && octets[1] == 168 {
                return true;
            }
            // CGNAT (100.64.0.0/10)
            if octets[0] == 100 && (64..=127).contains(&octets[1]) {
                return true;
            }
            // Documentation (192.0.2.0/24, 198.51.100.0/24, 203.0.113.0/24)
            if octets[0] == 192 && octets[1] == 0 && octets[2] == 2 {
                return true;
            }
            if octets[0] == 198 && octets[1] == 51 && octets[2] == 100 {
                return true;
            }
            if octets[0] == 203 && octets[1] == 0 && octets[2] == 113 {
                return true;
            }
            // Broadcast / Unspecified / Multicast
            if octets[0] == 0 || ipv4.is_broadcast() || ipv4.is_multicast() {
                return true;
            }
            false
        }
        std::net::IpAddr::V6(ipv6) => {
            // Loopback (::1)
            if ipv6.is_loopback() || ipv6.is_unspecified() || ipv6.is_multicast() {
                return true;
            }
            let segments = ipv6.segments();
            // Link-local (fe80::/10)
            if (segments[0] & 0xffc0) == 0xfe80 {
                return true;
            }
            // Unique Local Address (fc00::/7)
            if (segments[0] & 0xfe00) == 0xfc00 {
                return true;
            }
            // AWS IMDS IPv6 (fd00:ec2::254)
            if segments[0] == 0xfd00 && segments[1] == 0x0ec2 {
                return true;
            }
            // Teredo (2001::/32), documentation (2001:db8::/32), discard (100::/64), site-local (fec0::/10)
            if (segments[0] == 0x2001 && (segments[1] == 0 || segments[1] == 0x0db8))
                || (segments[0] == 0x0100 && segments[1..4] == [0, 0, 0])
                || (segments[0] & 0xffc0) == 0xfec0
            {
                return true;
            }
            false
        }
    }
}

pub fn is_reserved_or_private_http_host(host: &str) -> bool {
    let lower = host.trim().to_ascii_lowercase();
    if lower == "example"
        || lower == "example.com"
        || lower == "example.org"
        || lower == "example.net"
        || lower.ends_with(".example")
        || lower.ends_with(".example.com")
        || lower.ends_with(".example.org")
        || lower.ends_with(".example.net")
        || lower.ends_with(".test")
        || lower.ends_with(".invalid")
        || lower == "invalid"
        || lower == "localhost"
        || lower.ends_with(".localhost")
        || lower == "metadata.google.internal"
    {
        return true;
    }

    if let Ok(ip) = lower.parse::<std::net::IpAddr>() {
        return is_private_or_reserved_ip(&ip);
    }
    false
}

/// Hosts an operator explicitly allowed to resolve to private addresses (on-prem integrations,
/// local test servers). Set by node configuration or tests, never by scripts.
static PRIVATE_OUTBOUND_ALLOWLIST: std::sync::LazyLock<std::sync::RwLock<Vec<String>>> =
    std::sync::LazyLock::new(|| std::sync::RwLock::new(Vec::new()));

/// Replace the operator allowlist of hosts that may resolve to private or loopback addresses.
pub fn set_private_outbound_allowlist(hosts: Vec<String>) {
    let normalized = hosts
        .into_iter()
        .map(|h| h.trim().trim_matches(['[', ']']).to_ascii_lowercase())
        .filter(|h| !h.is_empty())
        .collect();
    *PRIVATE_OUTBOUND_ALLOWLIST
        .write()
        .unwrap_or_else(|p| p.into_inner()) = normalized;
}

fn host_is_operator_allowed(host: &str) -> bool {
    PRIVATE_OUTBOUND_ALLOWLIST
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .iter()
        .any(|h| h == host)
}

/// A URL whose host was resolved once and checked; requests must connect only to `addrs`.
#[derive(Debug, Clone)]
pub struct PinnedTarget {
    pub url: reqwest::Url,
    pub host: String,
    pub addrs: Vec<std::net::SocketAddr>,
}

fn parse_outbound_url(url: &str) -> Result<(reqwest::Url, String, u16), String> {
    let parsed = reqwest::Url::parse(url.trim())
        .map_err(|e| format!("outbound HTTP refused malformed URL '{url}': {e}"))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(format!("outbound HTTP only calls http and https URLs, refused '{url}'"));
    }
    let host = parsed
        .host_str()
        .map(|h| h.trim_matches(['[', ']']).to_ascii_lowercase())
        .unwrap_or_default();
    let port = parsed.port_or_known_default().unwrap_or(443);
    if host.is_empty() {
        return Err(format!("outbound HTTP refused URL without a host '{url}'"));
    }
    Ok((parsed, host, port))
}

fn check_resolved(host: &str, addrs: &[std::net::SocketAddr]) -> Result<(), String> {
    if addrs.is_empty() {
        return Err(format!("outbound HTTP refused host '{host}': it resolved to no address"));
    }
    if host_is_operator_allowed(host) {
        return Ok(());
    }
    for addr in addrs {
        if is_private_or_reserved_ip(&addr.ip()) {
            return Err(format!(
                "outbound HTTP refuses private or internal IP address '{}' resolved for host '{}'",
                addr.ip(),
                host
            ));
        }
    }
    Ok(())
}

fn check_host_name(host: &str) -> Result<(), String> {
    if host_is_operator_allowed(host) {
        return Ok(());
    }
    if is_reserved_or_private_http_host(host) {
        return Err(format!("outbound HTTP refuses reserved, internal, or private host '{host}'"));
    }
    Ok(())
}

/// Resolve `url` once and refuse it unless every address is public. A resolver error is a refusal.
pub async fn resolve_public_target(url: &str) -> Result<PinnedTarget, String> {
    let (parsed, host, port) = parse_outbound_url(url)?;
    check_host_name(&host)?;
    let addrs: Vec<std::net::SocketAddr> = if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        vec![std::net::SocketAddr::new(ip, port)]
    } else {
        tokio::net::lookup_host((host.as_str(), port))
            .await
            .map_err(|e| format!("outbound HTTP refused host '{host}': DNS resolution failed: {e}"))?
            .collect()
    };
    check_resolved(&host, &addrs)?;
    Ok(PinnedTarget { url: parsed, host, addrs })
}

/// Maximum redirects followed by [`send_pinned`]; each hop is resolved and checked again.
pub const MAX_OUTBOUND_REDIRECTS: usize = 5;

/// Send one outbound request with DNS pinning. Redirects are followed manually: every hop is
/// resolved, checked, and pinned into a fresh connector, so DNS rebinding between the check and
/// the connect cannot switch the request to an internal address.
pub async fn send_pinned(
    method: reqwest::Method,
    url: &str,
    headers: &[(String, String)],
    body: Option<String>,
    timeout: std::time::Duration,
) -> Result<reqwest::Response, String> {
    let mut current = url.to_string();
    let mut method = method;
    let mut body = body;
    for hop in 0..=MAX_OUTBOUND_REDIRECTS {
        let target = resolve_public_target(&current).await?;
        let client = reqwest::Client::builder()
            .timeout(timeout)
            .redirect(reqwest::redirect::Policy::none())
            .resolve_to_addrs(&target.host, &target.addrs)
            .build()
            .map_err(|e| format!("outbound HTTP client could not be built: {e}"))?;
        let mut req = client.request(method.clone(), target.url.clone());
        for (k, v) in headers {
            req = req.header(k.as_str(), v.as_str());
        }
        if let Some(b) = &body {
            req = req.body(b.clone());
        }
        let resp = req.send().await.map_err(|e| e.to_string())?;
        if !resp.status().is_redirection() {
            return Ok(resp);
        }
        if hop == MAX_OUTBOUND_REDIRECTS {
            return Err("too many redirects".to_string());
        }
        let Some(location) = resp
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
        else {
            return Ok(resp);
        };
        let next = target
            .url
            .join(location)
            .map_err(|e| format!("invalid redirect location '{location}': {e}"))?;
        let status = resp.status().as_u16();
        if status == 301 || status == 302 || status == 303 {
            if method != reqwest::Method::GET && method != reqwest::Method::HEAD {
                method = reqwest::Method::GET;
            }
            body = None;
        }
        current = next.to_string();
    }
    Err("too many redirects".to_string())
}

/// Synchronous pre-check used before queuing outbound work. Documentation hosts, loopback,
/// private ranges, IMDS, non-HTTP schemes, and hosts that fail to resolve are refused.
/// The actual request must still go through [`send_pinned`], which re-resolves and pins.
pub fn refuse_unreal_http(url: &str) -> Result<(), String> {
    let (_, host, port) = parse_outbound_url(url)?;
    check_host_name(&host)?;
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return check_resolved(&host, &[std::net::SocketAddr::new(ip, port)]);
    }
    use std::net::ToSocketAddrs;
    let addrs: Vec<std::net::SocketAddr> = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| format!("outbound HTTP refused host '{host}': DNS resolution failed: {e}"))?
        .collect();
    check_resolved(&host, &addrs)
}

pub(super) static HTTP_CIRCUIT_FAILURES: std::sync::LazyLock<dashmap::DashMap<String, (u32, std::time::Instant)>> =
    std::sync::LazyLock::new(dashmap::DashMap::new);
pub(super) const HTTP_CIRCUIT_MAX: usize = 5_000;

pub(super) fn evict_http_circuits() {
    let now = std::time::Instant::now();
    HTTP_CIRCUIT_FAILURES.retain(|_, (_, t)| now.duration_since(*t) < std::time::Duration::from_secs(120));
    while HTTP_CIRCUIT_FAILURES.len() > HTTP_CIRCUIT_MAX {
        if let Some(entry) = HTTP_CIRCUIT_FAILURES.iter().next() {
            let key = entry.key().clone();
            drop(entry);
            HTTP_CIRCUIT_FAILURES.remove(&key);
        } else {
            break;
        }
    }
}

pub fn is_circuit_open(host: &str) -> bool {
    if let Some(entry) = HTTP_CIRCUIT_FAILURES.get(host) {
        let (failures, last_fail) = *entry.value();
        if failures >= 5 && last_fail.elapsed() < std::time::Duration::from_secs(30) {
            return true;
        }
    }
    false
}

pub fn record_circuit_success(host: &str) {
    HTTP_CIRCUIT_FAILURES.remove(host);
}

pub fn record_circuit_failure(host: &str) {
    HTTP_CIRCUIT_FAILURES
        .entry(host.to_string())
        .and_modify(|(cnt, t)| {
            *cnt += 1;
            *t = std::time::Instant::now();
        })
        .or_insert((1, std::time::Instant::now()));
    if HTTP_CIRCUIT_FAILURES.len() > HTTP_CIRCUIT_MAX {
        evict_http_circuits();
    }
}

pub fn extract_host_from_url(url: &str) -> String {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let hostport = authority.rsplit('@').next().unwrap_or(authority);
    let host = if let Some(inner) = hostport.strip_prefix('[') {
        inner.split(']').next().unwrap_or("")
    } else {
        hostport.split(':').next().unwrap_or("")
    };
    host.trim().to_ascii_lowercase()
}

pub(super) fn guard_raw_sql(sql: &str) -> Result<(), RuntimeError> {
    // Strip inline comments (-- ...) and multi-line comments (/* ... */)
    let mut cleaned = String::with_capacity(sql.len());
    let mut chars = sql.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            while let Some(c2) = chars.next() {
                if c2 == '*' && chars.peek() == Some(&'/') {
                    chars.next();
                    break;
                }
            }
            cleaned.push(' ');
        } else if c == '-' && chars.peek() == Some(&'-') {
            chars.next();
            for c2 in chars.by_ref() {
                if c2 == '\n' {
                    break;
                }
            }
            cleaned.push(' ');
        } else {
            cleaned.push(c);
        }
    }

    // Collapse whitespace and uppercase
    let tokens: Vec<&str> = cleaned.split_whitespace().collect();
    let normalized = tokens.join(" ").to_ascii_uppercase();

    for forbidden in FORBIDDEN_RAW_SQL {
        let forb_norm = forbidden.split_whitespace().collect::<Vec<_>>().join(" ");
        if normalized.contains(&forb_norm) {
            return Err(RuntimeError::SecurityError(format!(
                "Destructive or privileged SQL statement '{}' is forbidden in the BOS-Script sandbox",
                forbidden
            )));
        }
    }
    Ok(())
}

/// Column assignments in input order plus the `_system_version` the caller expects, if any.
type Assignments = (Vec<(String, JsonValue)>, Option<JsonValue>);

/// Collect `{ field: value }` into column assignments; camelCase keys win over snake_case duplicates.
pub(super) fn collect_assignments(
    meta: &TableMeta,
    obj: &serde_json::Map<String, JsonValue>,
    strict: bool,
) -> Result<Assignments, RuntimeError> {
    let mut order: Vec<String> = Vec::new();
    let mut values: HashMap<String, (JsonValue, bool)> = HashMap::new();
    let mut version = None;
    for (k, v) in obj {
        let col = match column_name(k) {
            Ok(c) => c,
            Err(e) if strict => return Err(e),
            Err(_) => continue,
        };
        if col == "_system_version" {
            version = Some(v.clone());
            continue;
        }
        if SYSTEM_MANAGED.contains(&col.as_str()) {
            continue;
        }
        let Some(cm) = meta.columns.get(&col) else {
            if strict {
                return Err(RuntimeError::Internal(format!(
                    "Unknown field '{}' on table '{}'",
                    k, meta.physical
                )));
            }
            continue;
        };
        if cm.generated {
            if strict {
                return Err(RuntimeError::Internal(format!(
                    "Field '{}' on table '{}' is computed and cannot be assigned",
                    k, meta.physical
                )));
            }
            continue;
        }
        let camel = k.chars().any(|c| c.is_ascii_uppercase());
        match values.get(&col) {
            Some((_, existing_camel)) if *existing_camel && !camel => {}
            Some(_) => {
                values.insert(col, (v.clone(), camel));
            }
            None => {
                order.push(col.clone());
                values.insert(col, (v.clone(), camel));
            }
        }
    }
    let out = order
        .into_iter()
        .filter_map(|c| values.remove(&c).map(|(v, _)| (c, v)))
        .collect();
    Ok((out, version))
}

pub(super) fn version_number(v: &JsonValue) -> Result<i64, RuntimeError> {
    match v {
        JsonValue::Number(n) => n.as_i64(),
        JsonValue::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
    .ok_or_else(|| {
        RuntimeError::Internal(format!("'_system_version' must be an integer, got {}", v))
    })
}

impl HostBridge {
    pub(super) fn session(&self) -> Result<&DbSession, RuntimeError> {
        self.db.as_ref().ok_or_else(|| {
            RuntimeError::Internal(
                "Database access is unavailable: this script is running without a database session"
                    .to_string(),
            )
        })
    }

    /// Milliseconds for `statement_timeout` when the remaining script budget is shorter than the
    /// session default; `None` keeps the session's own timeout.
    pub(super) fn lowered_statement_timeout_ms(&self) -> Option<u64> {
        let timeout = self.meter.statement_timeout();
        (timeout < SCRIPT_STATEMENT_TIMEOUT_CAP).then(|| timeout.as_millis().max(1) as u64)
    }

    /// Lower `statement_timeout` for one statement; returns the value to restore afterwards.
    pub(super) async fn lower_statement_timeout(
        db: &DbSession,
        conn: &mut sqlx::PgConnection,
        ms: Option<u64>,
    ) -> Result<Option<String>, RuntimeError> {
        let Some(ms) = ms else {
            return Ok(None);
        };
        let res = sqlx::query_scalar::<_, String>(
            "SELECT prev FROM (SELECT current_setting('statement_timeout') AS prev) p, \
             LATERAL (SELECT set_config('statement_timeout', $1, true)) s",
        )
        .bind(format!("{ms}ms"))
        .fetch_one(&mut *conn)
        .await;
        db.track(res).map(Some)
    }

    pub(super) async fn restore_statement_timeout(
        db: &DbSession,
        conn: &mut sqlx::PgConnection,
        previous: Option<String>,
    ) -> Result<(), RuntimeError> {
        let Some(prev) = previous else {
            return Ok(());
        };
        if db.failure().is_some() {
            return Ok(());
        }
        let res = sqlx::query("SELECT set_config('statement_timeout', $1, true)")
            .bind(prev)
            .execute(&mut *conn)
            .await;
        db.track(res).map(|_| ())
    }

    pub(super) fn query_rows(
        &self,
        sql: &str,
        params: &[Option<String>],
    ) -> Result<Vec<JsonValue>, RuntimeError> {
        let db = self.session()?;
        let lowered = self.lowered_statement_timeout_ms();
        run_blocking(async {
            let mut conn = db.conn().await?;
            let prev = Self::lower_statement_timeout(db, &mut conn, lowered).await?;
            let res = bind_all(sqlx::query_scalar::<_, JsonValue>(sql), params)
                .fetch_all(&mut *conn)
                .await;
            let out = db.track(res);
            Self::restore_statement_timeout(db, &mut conn, prev).await?;
            out
        })?
    }

    pub(super) fn query_one<O>(&self, sql: &str, params: &[Option<String>]) -> Result<O, RuntimeError>
    where
        O: Send + Unpin + for<'r> sqlx::Decode<'r, sqlx::Postgres> + sqlx::Type<sqlx::Postgres>,
    {
        let db = self.session()?;
        let lowered = self.lowered_statement_timeout_ms();
        run_blocking(async {
            let mut conn = db.conn().await?;
            let prev = Self::lower_statement_timeout(db, &mut conn, lowered).await?;
            let res = bind_all(sqlx::query_scalar::<_, O>(sql), params)
                .fetch_one(&mut *conn)
                .await;
            let out = db.track(res);
            Self::restore_statement_timeout(db, &mut conn, prev).await?;
            out
        })?
    }

    pub(super) fn execute(&self, sql: &str, params: &[Option<String>]) -> Result<u64, RuntimeError> {
        let db = self.session()?;
        let lowered = self.lowered_statement_timeout_ms();
        run_blocking(async {
            let mut conn = db.conn().await?;
            let prev = Self::lower_statement_timeout(db, &mut conn, lowered).await?;
            let mut q = sqlx::query(sql);
            for p in params {
                q = q.bind(p.as_deref());
            }
            let res = q.execute(&mut *conn).await;
            let out = db.track(res).map(|r| r.rows_affected());
            Self::restore_statement_timeout(db, &mut conn, prev).await?;
            out
        })?
    }

    pub(super) fn catalog_exists(&self) -> Result<bool, RuntimeError> {
        self.query_one::<bool>("SELECT to_regclass('_bos_meta_objects') IS NOT NULL", &[])
    }

    /// Latest catalog definition of a meta-object, matched by name or by an alternate definition key.
    pub(super) fn catalog_definition(
        &self,
        kind: &str,
        name: &str,
        alt_key: &str,
    ) -> Result<Option<JsonValue>, RuntimeError> {
        let needle = name.trim();
        // L1: reuse BosEngine meta_cache (keyed by object name) when already hydrated.
        if let Some(cache) = &self.services.meta_cache {
            if let Some(hit) = cache.get(&needle.to_ascii_lowercase()) {
                if hit.object_type.eq_ignore_ascii_case(kind)
                    || hit.summary.object_type.eq_ignore_ascii_case(kind)
                {
                    return Ok(Some(hit.definition.clone()));
                }
            }
            if !alt_key.is_empty() {
                for (_key, details) in cache.iter() {
                    if !(details.object_type.eq_ignore_ascii_case(kind)
                        || details.summary.object_type.eq_ignore_ascii_case(kind))
                    {
                        continue;
                    }
                    if details.summary.object_name.eq_ignore_ascii_case(needle) {
                        return Ok(Some(details.definition.clone()));
                    }
                    if let Some(alt) = details.definition.get(alt_key).and_then(|v| v.as_str()) {
                        if alt.eq_ignore_ascii_case(needle) {
                            return Ok(Some(details.definition.clone()));
                        }
                    }
                }
            }
        }
        if !self.catalog_exists()? {
            return Ok(None);
        }
        let sql = format!(
            "SELECT definition FROM \"_bos_meta_objects\" WHERE LOWER(object_type) = $1 AND (LOWER(object_name) = LOWER($2) OR LOWER(definition->>'{}') = LOWER($2)) ORDER BY updated_at DESC LIMIT 1",
            crate::sanitize_identifier(alt_key)?
        );
        let rows = self.query_rows(
            &sql,
            &[Some(kind.to_string()), Some(needle.to_string())],
        )?;
        Ok(rows.into_iter().next())
    }

    pub(super) fn table(&self, name: &str) -> Result<Arc<TableMeta>, RuntimeError> {
        let key = name.trim().trim_matches('"').to_string();
        if let Some(m) = self
            .tables
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&key)
        {
            return Ok(m.clone());
        }

        if let Some(meta) = GLOBAL_TABLE_META_CACHE.get(&key) {
            self.tables
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(key, meta.clone());
            return Ok(meta);
        }

        let mut physical = physical_table_name(&key)?;
        let mut catalog_pk = None;
        let mut data_per_company = true;
        let mut is_immutable_ledger = false;
        let mut flow_fields = Vec::new();
        if let Some(def) = self.catalog_definition("table", &key, "sql_table_name")? {
            if let Some(sql_name) = def
                .get("sql_table_name")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                physical = crate::sanitize_identifier(&sql_name.to_lowercase())?;
            }
            catalog_pk = def
                .get("primary_key")
                .and_then(|p| p.get(0))
                .and_then(|p| p.as_str())
                .map(|p| {
                    if p.starts_with('_') {
                        p.to_string()
                    } else {
                        crate::to_snake_case(p)
                    }
                });
            if let Some(dpc) = def.get("data_per_company").and_then(|v| v.as_bool()) {
                data_per_company = dpc;
            }
            if let Some(imm) = def.get("is_immutable_ledger").and_then(|v| v.as_bool()) {
                is_immutable_ledger = imm;
            }
            if let Some(ffs) = def.get("flow_fields").and_then(|v| v.as_array()) {
                for ff in ffs {
                    if let (Some(fname), Some(subq)) = (
                        ff.get("name")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty()),
                        ff.get("sql_subquery")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.trim().is_empty()),
                    ) {
                        let rewritten = subq
                            .replace(&format!("\"{}\".", physical), "t.")
                            .replace(&format!("\"{}\".", key.to_lowercase()), "t.");
                        flow_fields.push((fname.to_string(), rewritten));
                    }
                }
            }
        }

        let db = self.session()?;
        let (cols, pg_pk) = run_blocking(async {
            let mut conn = db.conn().await?;
            let cols: Vec<(String, String, bool)> = db.track(
                sqlx::query_as(COLUMNS_SQL)
                    .bind(&physical)
                    .fetch_all(&mut *conn)
                    .await,
            )?;
            let pg_pk: Option<String> = db.track(
                sqlx::query_scalar(PRIMARY_KEY_SQL)
                    .bind(&physical)
                    .fetch_optional(&mut *conn)
                    .await,
            )?;
            Ok::<_, RuntimeError>((cols, pg_pk))
        })??;

        if cols.is_empty() {
            return Err(RuntimeError::NotFound("Table".to_string(), key));
        }
        let columns: HashMap<String, ColumnMeta> = cols
            .into_iter()
            .map(|(n, t, g)| {
                (
                    n,
                    ColumnMeta {
                        sql_type: t,
                        generated: g,
                    },
                )
            })
            .collect();
        let key_column = catalog_pk
            .filter(|c| columns.contains_key(c))
            .or(pg_pk)
            .or_else(|| columns.contains_key("_id").then(|| "_id".to_string()))
            .ok_or_else(|| {
                RuntimeError::Internal(format!("Table '{}' has no primary key", physical))
            })?;

        let meta = Arc::new(TableMeta {
            physical,
            columns,
            key_column,
            data_per_company,
            is_immutable_ledger,
            flow_fields,
        });
        GLOBAL_TABLE_META_CACHE.insert(key.clone(), meta.clone());
        self.tables
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(key, meta.clone());
        Ok(meta)
    }

    pub(super) fn scope_clause(&self, meta: &TableMeta) -> Option<String> {
        let mut clauses = Vec::new();
        if meta.has("_tenant_id") {
            if !self.ctx.tenant_id.is_nil() {
                clauses.push(format!("t.\"_tenant_id\" = '{}'::uuid", self.ctx.tenant_id));
            } else {
                clauses.push(format!(
                    "(t.\"_tenant_id\" IS NULL OR t.\"_tenant_id\" = '{}'::uuid)",
                    Uuid::nil()
                ));
            }
        }
        if meta.data_per_company && meta.has("_company_id") {
            if !self.ctx.company_id.is_nil() {
                clauses.push(format!("t.\"_company_id\" = '{}'::uuid", self.ctx.company_id));
            } else {
                clauses.push(format!(
                    "(t.\"_company_id\" IS NULL OR t.\"_company_id\" = '{}'::uuid)",
                    Uuid::nil()
                ));
            }
        }
        if clauses.is_empty() {
            None
        } else {
            Some(clauses.join(" AND "))
        }
    }

    pub(super) fn with_scope(&self, meta: &TableMeta, pred: &str) -> String {
        match self.scope_clause(meta) {
            Some(sc) => format!("({}) AND {}", pred, sc),
            None => pred.to_string(),
        }
    }

    pub(super) fn select_by_key(
        &self,
        meta: &TableMeta,
        pk: &str,
        suffix: &str,
    ) -> Result<Option<JsonValue>, RuntimeError> {
        let Some(pred) = meta.key_predicate(pk, 1) else {
            return Ok(None);
        };
        let scoped_pred = self.with_scope(meta, &pred);
        let sql = format!(
            "SELECT {} FROM {} t WHERE {} LIMIT 1 {}",
            meta.row_json_expr(),
            meta.quoted(),
            scoped_pred,
            suffix
        );
        Ok(self
            .query_rows(&sql, &[Some(pk.to_string())])?
            .into_iter()
            .next())
    }

    pub(super) fn get(&self, table: &str, pk: &str, opts_json: &str) -> Result<String, RuntimeError> {
        if let Ok(mut counts) = self.get_counts.lock() {
            let entry = counts.entry(table.to_string()).or_insert(0);
            *entry += 1;
            if *entry == 6 {
                tracing::warn!(
                    target: "bos::n1_detector",
                    table = %table,
                    count = *entry,
                    "Potential N+1 query detected: {} single .get() queries executed on table '{}'. Consider using {}.getMany() or FlowFields.",
                    *entry,
                    table,
                    table
                );
            }
        }
        let meta = self.table(table)?;
        let opts = if opts_json.trim().is_empty() {
            JsonValue::Object(serde_json::Map::new())
        } else {
            parse_opts(opts_json)?
        };
        if let Some(select) = opts.get("select") {
            if let Some(pairs) = projection_pairs(select)? {
                let Some(pred) = meta.key_predicate(pk, 1) else {
                    return Ok("null".to_string());
                };
                let scoped_pred = self.with_scope(&meta, &pred);
                let sql = format!(
                    "SELECT jsonb_build_object({}) FROM {} t WHERE {} LIMIT 1",
                    pairs.join(", "),
                    meta.quoted(),
                    scoped_pred
                );
                return Ok(self
                    .query_rows(&sql, &[Some(pk.to_string())])?
                    .into_iter()
                    .next()
                    .map(|r| r.to_string())
                    .unwrap_or_else(|| "null".to_string()));
            }
        }
        Ok(self
            .select_by_key(&meta, pk, "")?
            .map(|r| r.to_string())
            .unwrap_or_else(|| "null".to_string()))
    }

    pub(super) fn get_many(&self, table: &str, keys_json: &str) -> Result<String, RuntimeError> {
        let meta = self.table(table)?;
        let keys: Vec<JsonValue> = serde_json::from_str(keys_json).map_err(|e| {
            RuntimeError::Internal(format!("getMany expects a JSON array of keys: {}", e))
        })?;
        if keys.is_empty() {
            return Ok("[]".to_string());
        }
        if keys.len() > 1000 {
            return Err(RuntimeError::Internal(
                "getMany accepts at most 1000 keys".to_string(),
            ));
        }
        let mut params = Vec::with_capacity(keys.len());
        let mut placeholders = Vec::with_capacity(keys.len());
        for key in &keys {
            let text = json_to_text(key).unwrap_or_default();
            params.push(Some(text));
            placeholders.push(format!("${}", params.len()));
        }
        let in_pred = format!(
            "t.\"{}\"::text IN ({})",
            meta.key_column,
            placeholders.join(", ")
        );
        let scoped_pred = self.with_scope(&meta, &in_pred);
        let sql = format!(
            "SELECT {} || jsonb_build_object('__bosKey', t.\"{}\"::text) FROM {} t WHERE {}",
            meta.row_json_expr(),
            meta.key_column,
            meta.quoted(),
            scoped_pred
        );
        let rows = self.query_rows(&sql, &params)?;
        Ok(JsonValue::Array(rows).to_string())
    }

    pub(super) fn create_many(&self, table: &str, records_json: &str) -> Result<String, RuntimeError> {
        let meta = self.table(table)?;
        let rows: Vec<JsonValue> = serde_json::from_str(records_json).map_err(|e| {
            RuntimeError::Internal(format!("createMany expects a JSON array: {}", e))
        })?;
        if rows.is_empty() {
            return Ok("[]".to_string());
        }
        let mut prepared: Vec<Vec<(String, JsonValue)>> = Vec::with_capacity(rows.len());
        let mut columns: Vec<String> = Vec::new();
        for row in &rows {
            let obj = row.as_object().ok_or_else(|| {
                RuntimeError::Internal(format!("createMany on '{}' expects objects", meta.physical))
            })?;
            let (mut assignments, _) = collect_assignments(&meta, obj, false)?;
            let tenant = JsonValue::String(self.ctx.tenant_id.to_string());
            let company = JsonValue::String(self.ctx.company_id.to_string());
            let user = JsonValue::String(self.ctx.user_id.to_string());
            for (col, val) in [
                ("_tenant_id", tenant),
                ("_company_id", company),
                ("_created_by", user.clone()),
                ("_updated_by", user),
            ] {
                if meta.has(col) {
                    assignments.push((col.to_string(), val));
                }
            }
            for (col, _) in &assignments {
                if !columns.iter().any(|c| c == col) {
                    columns.push(col.clone());
                }
            }
            prepared.push(assignments);
        }

        // Enforce state machine initial state in bulk insertion
        if let Ok(Some(sm)) = self.catalog_definition("statemachine", &meta.physical, "target_table") {
            if let Ok(status_col) = Self::status_column(&sm) {
                if let Some(init_state) = sm.get("initial_state").and_then(|v| v.as_str()) {
                    for assignments in &mut prepared {
                        if let Some(pos) = assignments.iter().position(|(c, _)| c.eq_ignore_ascii_case(&status_col)) {
                            let (_, val) = &assignments[pos];
                            if let Some(s) = json_to_text(val) {
                                if !s.eq_ignore_ascii_case(init_state) {
                                    return Err(RuntimeError::TransitionError(format!(
                                        "Cannot insert record into table '{}' with non-initial status '{}'. Initial state must be '{}'.",
                                        meta.physical, s, init_state
                                    )));
                                }
                            }
                        } else if meta.has(&status_col) {
                            assignments.push((status_col.clone(), JsonValue::String(init_state.to_string())));
                            if !columns.iter().any(|c| c == &status_col) {
                                columns.push(status_col.clone());
                            }
                        }
                    }
                }
            }
        }
        if columns.is_empty() {
            return Err(RuntimeError::Internal(format!(
                "createMany on '{}' has no writable columns",
                meta.physical
            )));
        }
        let mut params: Vec<Option<String>> = Vec::new();
        let mut tuples = Vec::with_capacity(prepared.len());
        for assignments in &prepared {
            let mut placeholders = Vec::with_capacity(columns.len());
            for col in &columns {
                let value = assignments
                    .iter()
                    .find(|(name, _)| name == col)
                    .map(|(_, v)| v);
                match value {
                    Some(v) => {
                        params.push(meta.bind_value(col, v));
                        placeholders.push(meta.placeholder(params.len(), col));
                    }
                    None => placeholders.push("DEFAULT".to_string()),
                }
            }
            tuples.push(format!("({})", placeholders.join(", ")));
        }
        let cols_sql = columns
            .iter()
            .map(|c| format!("\"{c}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "INSERT INTO {} AS t ({}) VALUES {} RETURNING {}",
            meta.quoted(),
            cols_sql,
            tuples.join(", "),
            meta.row_json_expr()
        );
        let inserted = self.query_rows(&sql, &params)?;
        Ok(JsonValue::Array(inserted).to_string())
    }

    pub(super) fn lock(&self, table: &str, pk: &str) -> Result<String, RuntimeError> {
        let meta = self.table(table)?;
        Ok(self
            .select_by_key(&meta, pk, "FOR UPDATE")?
            .map(|r| r.to_string())
            .unwrap_or_else(|| "null".to_string()))
    }

    pub(super) fn advisory_lock(&self, key: &str) -> Result<bool, RuntimeError> {
        let db = match self.session() {
            Ok(s) => s,
            Err(_) => return Ok(true),
        };
        run_blocking(async {
            let mut conn = db.conn().await?;
            let res = sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1))")
                .bind(key)
                .execute(&mut *conn)
                .await;
            db.track(res).map(|_| true)
        })?
    }

    pub(super) fn next_sequence(&self, series_code: &str, start_val: i64, increment_by: i64) -> Result<i64, RuntimeError> {
        let db = match self.session() {
            Ok(s) => s,
            Err(_) => return Ok(start_val),
        };
        let tenant_id = self.ctx.tenant_id.to_string().replace('-', "_");
        let clean_code = series_code
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect::<String>()
            .to_lowercase();
        let seq_name = format!("_bos_seq_{}_{}", tenant_id, clean_code);
        let start = start_val.max(1);
        let inc = increment_by.max(1);
        let create_sql = format!(
            "CREATE SEQUENCE IF NOT EXISTS {} START WITH {} INCREMENT BY {}",
            seq_name, start, inc
        );
        let next_sql = format!("SELECT nextval('{}')::bigint", seq_name);

        run_blocking(async {
            let mut conn = db.conn().await?;
            let create_res = sqlx::query(&create_sql).execute(&mut *conn).await;
            db.track(create_res)?;
            let next_res = sqlx::query_scalar::<_, i64>(&next_sql).fetch_one(&mut *conn).await;
            db.track(next_res)
        })?
    }

    pub(super) fn calc_flow_fields(
        &self,
        table: &str,
        pk: &str,
        fields_json: &str,
    ) -> Result<String, RuntimeError> {
        let meta = self.table(table)?;
        let (requested, filters_opt): (Vec<String>, Option<serde_json::Map<String, serde_json::Value>>) =
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(fields_json) {
                if let Some(arr) = val.as_array() {
                    (arr.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(), None)
                } else if let Some(obj) = val.as_object() {
                    let fields = obj.get("fields")
                        .and_then(|v| v.as_array())
                        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                        .unwrap_or_default();
                    let flt = obj.get("filters").and_then(|v| v.as_object()).cloned();
                    (fields, flt)
                } else {
                    (Vec::new(), None)
                }
            } else {
                (Vec::new(), None)
            };
        let mut calculated = serde_json::Map::new();
        let Some(def) = self.catalog_definition("table", table, "sql_table_name")? else {
            return Ok(JsonValue::Object(calculated).to_string());
        };
        let Some(pred) = meta.key_predicate(pk, 1) else {
            return Err(RuntimeError::NotFound(
                meta.physical.clone(),
                pk.to_string(),
            ));
        };
        let scoped_pred = self.with_scope(&meta, &pred);
        let flow_fields = def
            .get("flow_fields")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        for rf in &requested {
            let known = flow_fields.iter().any(|ff| {
                ff.get("name")
                    .and_then(|v| v.as_str())
                    .map(|n| {
                        n.eq_ignore_ascii_case(rf)
                            || crate::to_snake_case(n) == crate::to_snake_case(rf)
                    })
                    .unwrap_or(false)
            });
            if !known {
                return Err(RuntimeError::Internal(format!(
                    "'{}' is not a FlowField of table '{}'",
                    rf, meta.physical
                )));
            }
        }
        for ff in &flow_fields {
            let (Some(name), Some(subq)) = (
                ff.get("name").and_then(|v| v.as_str()),
                ff.get("sql_subquery").and_then(|v| v.as_str()),
            ) else {
                continue;
            };
            let wanted = requested.is_empty()
                || requested.iter().any(|rf| {
                    rf.eq_ignore_ascii_case(name)
                        || crate::to_snake_case(rf) == crate::to_snake_case(name)
                });
            if !wanted {
                continue;
            }

            // Dynamically inject runtime FlowFilters (date ranges, analytical dimensions) into subquery
            let mut effective_subq = subq
                .replace(&format!("{}.", meta.quoted()), "t.")
                .replace(&format!("\"{}\".", meta.physical), "t.")
                .replace(&format!("\"{}\".", meta.physical.to_lowercase()), "t.");
            if let Some(ref flt) = filters_opt {
                let mut extra_conds = Vec::new();
                for (k, v) in flt {
                    let col_name = crate::sanitize_identifier(&crate::to_snake_case(k))?;
                    if let Some(s) = v.as_str() {
                        extra_conds.push(format!("\"{}\" = '{}'", col_name, s.replace('\'', "''")));
                    } else if let Some(n) = v.as_i64() {
                        extra_conds.push(format!("\"{}\" = {}", col_name, n));
                    } else if let Some(map) = v.as_object() {
                        if let Some(gte) = map.get("gte").and_then(|x| x.as_str()) {
                            extra_conds.push(format!("\"{}\" >= '{}'", col_name, gte.replace('\'', "''")));
                        }
                        if let Some(lte) = map.get("lte").and_then(|x| x.as_str()) {
                            extra_conds.push(format!("\"{}\" <= '{}'", col_name, lte.replace('\'', "''")));
                        }
                    }
                }
                if !extra_conds.is_empty() {
                    let injected = format!(" AND ({})", extra_conds.join(" AND "));
                    if let Some(pos) = effective_subq.rfind(')') {
                        effective_subq.insert_str(pos, &injected);
                    }
                }
            }

            let sql = format!(
                "SELECT to_jsonb(({})) FROM {} t WHERE {} LIMIT 1",
                effective_subq,
                meta.quoted(),
                scoped_pred
            );
            let rows = self.query_rows_nullable(&sql, &[Some(pk.to_string())])?;
            let Some(val) = rows.into_iter().next() else {
                return Err(RuntimeError::NotFound(
                    meta.physical.clone(),
                    pk.to_string(),
                ));
            };
            calculated.insert(name.to_string(), val.unwrap_or(JsonValue::Null));
        }
        Ok(JsonValue::Object(calculated).to_string())
    }

    pub(super) fn query_rows_nullable(
        &self,
        sql: &str,
        params: &[Option<String>],
    ) -> Result<Vec<Option<JsonValue>>, RuntimeError> {
        let db = self.session()?;
        run_blocking(async {
            let mut conn = db.conn().await?;
            let res = bind_all(sqlx::query_scalar::<_, Option<JsonValue>>(sql), params)
                .fetch_all(&mut *conn)
                .await;
            db.track(res)
        })?
    }

    pub(super) fn type_resolver(meta: &TableMeta) -> impl Fn(&str) -> Option<String> + '_ {
        move |c: &str| meta.type_of(c).map(|s| s.to_string())
    }

    pub(super) fn checked_opts(&self, meta: &TableMeta, query: &str) -> Result<JsonValue, RuntimeError> {
        let opts = parse_opts(query)?;
        validate_fields(meta, &opts)?;
        Ok(opts)
    }

    pub(super) fn first(&self, table: &str, query: &str, last: bool) -> Result<String, RuntimeError> {
        let meta = self.table(table)?;
        let mut opts = self.checked_opts(&meta, query)?;
        let mut default_order = None;
        if last {
            match opts.get_mut("orderBy").and_then(|o| o.as_object_mut()) {
                Some(order) if !order.is_empty() => {
                    for dir in order.values_mut() {
                        let desc = dir
                            .as_str()
                            .map(|d| d.eq_ignore_ascii_case("desc"))
                            .unwrap_or(false);
                        *dir = JsonValue::String(if desc { "asc" } else { "desc" }.to_string());
                    }
                }
                _ => default_order = Some(format!("t.\"{}\" DESC", meta.key_column)),
            }
        } else if opts.get("orderBy").is_none() {
            default_order = Some(format!("t.\"{}\" ASC", meta.key_column));
        }
        let sc = self.scope_clause(&meta);
        let (sql, params) =
            QuickJsEngine::build_select_sql(&meta, sc.as_deref(), &opts, Some(1), default_order)?;
        Ok(self
            .query_rows(&sql, &params)?
            .into_iter()
            .next()
            .map(|r| r.to_string())
            .unwrap_or_else(|| "null".to_string()))
    }

    pub(super) fn find_many(&self, table: &str, query: &str) -> Result<String, RuntimeError> {
        let meta = self.table(table)?;
        let opts = self.checked_opts(&meta, query)?;
        let paged = opts.get("take").is_some();
        let sc = self.scope_clause(&meta);
        let (sql, params) =
            QuickJsEngine::build_select_sql(&meta, sc.as_deref(), &opts, None, None)?;
        let rows = self.query_rows(&sql, &params)?;
        if !paged && rows.len() > MAX_UNPAGED_ROWS {
            return Err(RuntimeError::Internal(format!(
                "findMany on '{}' matched more than {} rows; pass 'take'/'skip' to page through the result",
                meta.physical, MAX_UNPAGED_ROWS
            )));
        }
        Ok(JsonValue::Array(rows).to_string())
    }

    pub(super) fn where_sql(
        &self,
        meta: &TableMeta,
        filter: &str,
    ) -> Result<(String, Vec<Option<String>>), RuntimeError> {
        let opts = self.checked_opts(meta, filter)?;
        let (mut where_sql, params) = compile_where(&opts, &Self::type_resolver(meta))?;
        if let Some(sc) = self.scope_clause(meta) {
            if where_sql.trim().is_empty() {
                where_sql = format!("WHERE {}", sc);
            } else if let Some(rest) = where_sql.trim().strip_prefix("WHERE ") {
                where_sql = format!("WHERE ({}) AND {}", rest, sc);
            } else {
                where_sql = format!("({}) AND {}", where_sql, sc);
            }
        }
        Ok((where_sql, params))
    }

    pub(super) fn exists(&self, table: &str, filter: &str) -> Result<bool, RuntimeError> {
        let meta = self.table(table)?;
        let (where_sql, params) = self.where_sql(&meta, filter)?;
        let sql = format!(
            "SELECT EXISTS(SELECT 1 FROM {} t {})",
            meta.quoted(),
            where_sql
        );
        self.query_one::<bool>(&sql, &params)
    }

    pub(super) fn count(&self, table: &str, filter: &str) -> Result<i64, RuntimeError> {
        let meta = self.table(table)?;
        let (where_sql, params) = self.where_sql(&meta, filter)?;
        let sql = format!(
            "SELECT COUNT(*)::bigint FROM {} t {}",
            meta.quoted(),
            where_sql
        );
        self.query_one::<i64>(&sql, &params)
    }

    pub(super) fn aggregate(
        &self,
        table: &str,
        op: &str,
        field: &str,
        filter: &str,
    ) -> Result<String, RuntimeError> {
        let meta = self.table(table)?;
        let op_sql = match op.trim().to_ascii_uppercase().as_str() {
            "SUM" => "SUM",
            "AVG" => "AVG",
            "MIN" => "MIN",
            "MAX" => "MAX",
            other => {
                return Err(RuntimeError::Internal(format!(
                    "Unsupported aggregate '{}'",
                    other
                )));
            }
        };
        let col = column_name(field.trim().trim_matches('"'))?;
        let ty = meta.type_of(&col).ok_or_else(|| {
            RuntimeError::Internal(format!(
                "Unknown field '{}' on table '{}'",
                field, meta.physical
            ))
        })?;
        if !NUMERIC_TYPES.contains(&ty) {
            return Err(RuntimeError::Internal(format!(
                "Cannot aggregate non-numeric field '{}' ({}) on table '{}'",
                field, ty, meta.physical
            )));
        }
        let (where_sql, params) = self.where_sql(&meta, filter)?;
        let sql = format!(
            "SELECT COALESCE({}(t.\"{}\")::numeric, 0)::text FROM {} t {}",
            op_sql,
            col,
            meta.quoted(),
            where_sql
        );
        self.query_one::<String>(&sql, &params)
    }

    pub(super) fn create_record(
        &self,
        meta: &TableMeta,
        obj: &serde_json::Map<String, JsonValue>,
    ) -> Result<JsonValue, RuntimeError> {
        let (mut assignments, _) = collect_assignments(meta, obj, false)?;
        if let Some(id) = obj.get("_id").filter(|v| !v.is_null())
            && meta.has("_id")
        {
            assignments.push(("_id".to_string(), id.clone()));
        }

        // Enforce state machine initial state on record creation
        if let Ok(Some(sm)) = self.catalog_definition("statemachine", &meta.physical, "target_table") {
            if let Ok(status_col) = Self::status_column(&sm) {
                if let Some(init_state) = sm.get("initial_state").and_then(|v| v.as_str()) {
                    if let Some(pos) = assignments.iter().position(|(c, _)| c.eq_ignore_ascii_case(&status_col)) {
                        let (_, val) = &assignments[pos];
                        if let Some(s) = json_to_text(val) {
                            if !s.eq_ignore_ascii_case(init_state) {
                                return Err(RuntimeError::TransitionError(format!(
                                    "Cannot insert record into table '{}' with non-initial status '{}'. Initial state must be '{}'.",
                                    meta.physical, s, init_state
                                )));
                            }
                        }
                    } else if meta.has(&status_col) {
                        assignments.push((status_col, JsonValue::String(init_state.to_string())));
                    }
                }
            }
        }

        let tenant = JsonValue::String(self.ctx.tenant_id.to_string());
        let company = JsonValue::String(self.ctx.company_id.to_string());
        let user = JsonValue::String(self.ctx.user_id.to_string());
        for (col, val) in [
            ("_tenant_id", tenant),
            ("_company_id", company),
            ("_created_by", user.clone()),
            ("_updated_by", user),
        ] {
            if meta.has(col) {
                assignments.push((col.to_string(), val));
            }
        }

        let sql_and_params = if assignments.is_empty() {
            (
                format!(
                    "INSERT INTO {} AS t DEFAULT VALUES RETURNING {}",
                    meta.quoted(),
                    meta.row_json_expr()
                ),
                Vec::new(),
            )
        } else {
            let mut cols = Vec::new();
            let mut phs = Vec::new();
            let mut params = Vec::new();
            for (col, val) in &assignments {
                params.push(meta.bind_value(col, val));
                cols.push(format!("\"{}\"", col));
                phs.push(meta.placeholder(params.len(), col));
            }
            (
                format!(
                    "INSERT INTO {} AS t ({}) VALUES ({}) RETURNING {}",
                    meta.quoted(),
                    cols.join(", "),
                    phs.join(", "),
                    meta.row_json_expr()
                ),
                params,
            )
        };
        let (sql, params) = sql_and_params;
        self.query_rows(&sql, &params)?
            .into_iter()
            .next()
            .ok_or_else(|| {
                RuntimeError::Internal(format!("INSERT into '{}' returned no row", meta.physical))
            })
    }

    /// Fire tablelogic / table / codeunit triggers for sandbox writes (BC RunTrigger=true parity).
    pub(super) fn run_triggers(
        &self,
        table: &str,
        event: TriggerEventIR,
        data: &mut JsonValue,
        x_rec: Option<&JsonValue>,
    ) -> Result<(), RuntimeError> {
        if self.depth + 1 > MAX_CALL_DEPTH {
            return Err(RuntimeError::Internal(format!(
                "Call depth limit exceeded (maximum {} nested calls)",
                MAX_CALL_DEPTH
            )));
        }
        let db = self.session()?.clone();
        let scope = ExecScope {
            db,
            ctx: self.ctx.clone(),
            services: self.services.clone(),
            depth: self.depth + 1,
            ui_answers: self.ui_answers.clone(),
            request_meta: self.request_meta.clone(),
        };
        let _logs = run_blocking(ExecutionEngine::dispatch_triggers(
            &scope, table, &event, data, x_rec,
        ))??;
        Ok(())
    }

    pub(super) fn create(&self, table: &str, data: &str) -> Result<String, RuntimeError> {
        let meta = self.table(table)?;
        let val: JsonValue = serde_json::from_str(data).map_err(|e| {
            RuntimeError::Internal(format!("Invalid record JSON for '{}': {}", table, e))
        })?;
        let obj = val.as_object().ok_or_else(|| {
            RuntimeError::Internal(format!("create on '{}' expects an object", table))
        })?;
        let mut payload = JsonValue::Object(obj.clone());
        let incoming: Vec<String> = payload
            .as_object()
            .map(|o| o.keys().filter(|k| !k.starts_with('_')).cloned().collect())
            .unwrap_or_default();
        for k in incoming {
            self.run_triggers(table, TriggerEventIR::OnValidate(k), &mut payload, None)?;
        }
        self.run_triggers(table, TriggerEventIR::OnBeforeInsert, &mut payload, None)?;
        let created = {
            let map = payload.as_object().ok_or_else(|| {
                RuntimeError::Internal(format!("create on '{}' expects an object", table))
            })?;
            self.create_record(&meta, map)?
        };
        let mut after = created;
        self.run_triggers(table, TriggerEventIR::OnAfterInsert, &mut after, None)?;
        Ok(after.to_string())
    }

    /// Server-maintained columns appended to every UPDATE: version bump and audit stamps.
    pub(super) fn update_stamps(
        &self,
        meta: &TableMeta,
        sets: &mut Vec<String>,
        params: &mut Vec<Option<String>>,
    ) {
        if meta.has("_system_version") {
            sets.push("\"_system_version\" = t.\"_system_version\" + 1".to_string());
        }
        if meta.has("_updated_at") {
            sets.push("\"_updated_at\" = NOW()".to_string());
        }
        if meta.has("_updated_by") {
            params.push(Some(self.ctx.user_id.to_string()));
            sets.push(format!(
                "\"_updated_by\" = {}",
                meta.placeholder(params.len(), "_updated_by")
            ));
        }
    }

    pub(super) fn update(
        &self,
        table: &str,
        pk: &str,
        patch: &str,
        strict: bool,
    ) -> Result<String, RuntimeError> {
        let meta = self.table(table)?;
        if meta.is_immutable_ledger {
            return Err(RuntimeError::ImmutableLedger(format!(
                "Cannot modify immutable ledger table '{}'",
                meta.physical
            )));
        }
        let val: JsonValue = serde_json::from_str(patch).map_err(|e| {
            RuntimeError::Internal(format!("Invalid patch JSON for '{}': {}", table, e))
        })?;
        let obj = val.as_object().ok_or_else(|| {
            RuntimeError::Internal(format!("update on '{}' expects an object patch", table))
        })?;
        let (assignments, version) = collect_assignments(&meta, obj, strict)?;
        let Some(pred) = meta.key_predicate(pk, 1) else {
            return Ok("null".to_string());
        };
        if assignments.is_empty() {
            return self.get(table, pk, "");
        }

        // Guard against direct bypass of state-machine-governed status fields
        if let Ok(Some(sm)) = self.catalog_definition("statemachine", table, "target_table") {
            if let Ok(status_col) = Self::status_column(&sm) {
                if let Some((_, new_val)) = assignments.iter().find(|(c, _)| c.eq_ignore_ascii_case(&status_col)) {
                    if let Ok(Some(existing_row)) = self.select_by_key(&meta, pk, "") {
                        let cur_val = existing_row.get(&status_col).and_then(|v| v.as_str());
                        let new_str = json_to_text(new_val);
                        if let (Some(cur), Some(new_s)) = (cur_val, new_str.as_deref()) {
                            if !cur.eq_ignore_ascii_case(new_s) {
                                return Err(RuntimeError::TransitionError(format!(
                                    "Status field '{}' on table '{}' is governed by state machine. Direct mutation from '{}' to '{}' is prohibited; invoke transition() instead.",
                                    status_col,
                                    meta.physical,
                                    cur,
                                    new_s
                                )));
                            }
                        }
                    }
                }
            }
        }

        let x_rec = self.select_by_key(&meta, pk, "")?;
        let mut payload = {
            let mut base = x_rec.clone().unwrap_or_else(|| JsonValue::Object(Default::default()));
            if let Some(map) = base.as_object_mut() {
                for (col, v) in &assignments {
                    map.insert(col.clone(), v.clone());
                }
            }
            base
        };
        for (col, _) in &assignments {
            self.run_triggers(
                table,
                TriggerEventIR::OnValidate(col.clone()),
                &mut payload,
                x_rec.as_ref(),
            )?;
        }
        self.run_triggers(
            table,
            TriggerEventIR::OnBeforeModify,
            &mut payload,
            x_rec.as_ref(),
        )?;

        let mut params = vec![Some(pk.to_string())];
        let mut sets = Vec::new();
        for (col, v) in &assignments {
            params.push(meta.bind_value(col, v));
            sets.push(format!(
                "\"{}\" = {}",
                col,
                meta.placeholder(params.len(), col)
            ));
        }
        self.update_stamps(&meta, &mut sets, &mut params);

        let mut where_sql = self.with_scope(&meta, &pred);
        let expected = match (&version, meta.has("_system_version")) {
            (Some(v), true) if !v.is_null() => Some(version_number(v)?),
            _ => None,
        };
        if let Some(ver) = expected {
            params.push(Some(ver.to_string()));
            where_sql = format!(
                "{} AND t.\"_system_version\" = ${}::bigint",
                where_sql,
                params.len()
            );
        }

        let sql = format!(
            "UPDATE {} AS t SET {} WHERE {} RETURNING {}",
            meta.quoted(),
            sets.join(", "),
            where_sql,
            meta.row_json_expr()
        );
        if let Some(row) = self.query_rows(&sql, &params)?.into_iter().next() {
            let mut after = row;
            self.run_triggers(
                table,
                TriggerEventIR::OnAfterModify,
                &mut after,
                x_rec.as_ref(),
            )?;
            return Ok(after.to_string());
        }
        if let Some(ver) = expected
            && self.select_by_key(&meta, pk, "")?.is_some()
        {
            return Err(RuntimeError::ConcurrencyConflict(format!(
                "Record '{}' in '{}' was changed by another user (expected version {})",
                pk, meta.physical, ver
            )));
        }
        Ok("null".to_string())
    }

    pub(super) fn delete(&self, table: &str, pk: &str) -> Result<bool, RuntimeError> {
        let meta = self.table(table)?;
        if meta.is_immutable_ledger {
            return Err(RuntimeError::ImmutableLedger(format!(
                "Cannot delete from immutable ledger table '{}'",
                meta.physical
            )));
        }

        // Guard: records governed by a state machine can only be deleted in their initial state
        let sm_opt = self.catalog_definition("statemachine", &meta.physical, "target_table")?
            .or_else(|| self.catalog_definition("statemachine", table, "target_table").ok().flatten());
        if let Some(sm) = sm_opt {
            if let Ok(status_col) = Self::status_column(&sm) {
                if let Some(init_state) = sm.get("initial_state").and_then(|v| v.as_str()) {
                    if let Ok(Some(existing_row)) = self.select_by_key(&meta, pk, "") {
                        if let Some(cur_status) = existing_row.get(&status_col).and_then(json_to_text) {
                            if !cur_status.eq_ignore_ascii_case(init_state) {
                                return Err(RuntimeError::TransitionError(format!(
                                    "Cannot delete record '{}' from table '{}' in state '{}'. Only records in the initial state ('{}') can be deleted.",
                                    pk, meta.physical, cur_status, init_state
                                )));
                            }
                        }
                    }
                }
            }
        }

        let mut payload = self
            .select_by_key(&meta, pk, "")?
            .unwrap_or_else(|| JsonValue::Object(Default::default()));
        self.run_triggers(table, TriggerEventIR::OnBeforeDelete, &mut payload, None)?;

        let Some(pred) = meta.key_predicate(pk, 1) else {
            return Ok(false);
        };
        let scoped_pred = self.with_scope(&meta, &pred);
        let sql = format!("DELETE FROM {} AS t WHERE {}", meta.quoted(), scoped_pred);
        let deleted = self.execute(&sql, &[Some(pk.to_string())])? > 0;
        if deleted {
            self.run_triggers(table, TriggerEventIR::OnAfterDelete, &mut payload, None)?;
        }
        Ok(deleted)
    }

    /// Insert-or-update by an arbitrary filter, without requiring a matching unique constraint.
    pub(super) fn upsert(&self, table: &str, options: &str) -> Result<String, RuntimeError> {
        let meta = self.table(table)?;
        let parsed = parse_opts(options)?;
        let where_obj = parsed
            .get("where")
            .and_then(|w| w.as_object())
            .filter(|w| !w.is_empty())
            .ok_or_else(|| {
                RuntimeError::Internal("upsert requires a non-empty 'where' filter".to_string())
            })?;
        let filter = JsonValue::Object(where_obj.clone());
        validate_fields(&meta, &filter)?;
        let (mut where_sql, params) = compile_where(&filter, &Self::type_resolver(&meta))?;
        if let Some(sc) = self.scope_clause(&meta) {
            if where_sql.trim().is_empty() {
                where_sql = format!("WHERE {}", sc);
            } else if let Some(rest) = where_sql.trim().strip_prefix("WHERE ") {
                where_sql = format!("WHERE ({}) AND {}", rest, sc);
            }
        }
        let sql = format!(
            "SELECT {} FROM {} t {} LIMIT 2 FOR UPDATE",
            meta.row_json_expr(),
            meta.quoted(),
            where_sql
        );
        let existing = self.query_rows(&sql, &params)?;
        if existing.len() > 1 {
            return Err(RuntimeError::Internal(format!(
                "upsert filter on '{}' matches more than one record",
                meta.physical
            )));
        }

        if let Some(row) = existing.into_iter().next() {
            let patch = parsed
                .get("update")
                .or_else(|| parsed.get("create"))
                .cloned()
                .unwrap_or_else(|| serde_json::json!({}));
            let key = row
                .get("_id")
                .or_else(|| row.get(&meta.key_column))
                .and_then(json_to_text)
                .ok_or_else(|| {
                    RuntimeError::Internal(format!(
                        "Record in '{}' has no key value",
                        meta.physical
                    ))
                })?;
            return self.update(
                table,
                &key,
                &patch.to_string(),
                parsed.get("update").is_some(),
            );
        }

        let mut record = where_obj.clone();
        if let Some(c) = parsed.get("create").and_then(|c| c.as_object()) {
            for (k, v) in c {
                record.insert(k.clone(), v.clone());
            }
        }
        Ok(self.create_record(&meta, &record)?.to_string())
    }

    pub(super) fn modify_all(&self, table: &str, patch: &str, filter: &str) -> Result<u64, RuntimeError> {
        let meta = self.table(table)?;
        if meta.is_immutable_ledger {
            return Err(RuntimeError::ImmutableLedger(format!(
                "Cannot modify immutable ledger table '{}'",
                meta.physical
            )));
        }
        let patch_val: JsonValue = serde_json::from_str(patch)
            .map_err(|e| RuntimeError::Internal(format!("Invalid modifyAll patch JSON: {}", e)))?;
        let obj = patch_val.as_object().ok_or_else(|| {
            RuntimeError::Internal("modifyAll expects an object patch".to_string())
        })?;
        let (assignments, _) = collect_assignments(&meta, obj, true)?;
        if assignments.is_empty() {
            return Ok(0);
        }

        // Guard against bulk modification of state-machine-governed status fields
        let sm_opt = self.catalog_definition("statemachine", &meta.physical, "target_table")?
            .or_else(|| self.catalog_definition("statemachine", table, "target_table").ok().flatten());
        if let Some(sm) = sm_opt {
            if let Ok(status_col) = Self::status_column(&sm) {
                if assignments.iter().any(|(c, _)| c.eq_ignore_ascii_case(&status_col)) {
                    return Err(RuntimeError::TransitionError(format!(
                        "Bulk modification of status field '{}' on table '{}' is prohibited because it is governed by a state machine. Use entity transitions instead.",
                        status_col,
                        meta.physical
                    )));
                }
            }
        }

        let (where_sql, mut params) = self.where_sql(&meta, filter)?;
        let mut sets = Vec::new();
        for (col, v) in &assignments {
            params.push(meta.bind_value(col, v));
            sets.push(format!(
                "\"{}\" = {}",
                col,
                meta.placeholder(params.len(), col)
            ));
        }
        self.update_stamps(&meta, &mut sets, &mut params);
        let sql = format!(
            "UPDATE {} AS t SET {} {}",
            meta.quoted(),
            sets.join(", "),
            where_sql
        );
        self.execute(&sql, &params)
    }

    pub(super) fn delete_all(&self, table: &str, filter: &str) -> Result<u64, RuntimeError> {
        let meta = self.table(table)?;
        if meta.is_immutable_ledger {
            return Err(RuntimeError::ImmutableLedger(format!(
                "Cannot delete from immutable ledger table '{}'",
                meta.physical
            )));
        }

        // Guard: records governed by a state machine can only be deleted if they are in their initial state
        let sm_opt = self.catalog_definition("statemachine", &meta.physical, "target_table")?
            .or_else(|| self.catalog_definition("statemachine", table, "target_table").ok().flatten());
        if let Some(sm) = sm_opt {
            if let Ok(status_col) = Self::status_column(&sm) {
                if let Some(init_state) = sm.get("initial_state").and_then(|v| v.as_str()) {
                    let (where_sql, mut params) = self.where_sql(&meta, filter)?;
                    params.push(Some(init_state.to_string()));
                    let ph = meta.placeholder(params.len(), &status_col);
                    let check_where = if where_sql.trim().is_empty() {
                        format!("WHERE LOWER(\"{}\"::text) != LOWER({})", status_col, ph)
                    } else if let Some(rest) = where_sql.trim().strip_prefix("WHERE ") {
                        format!("WHERE ({}) AND LOWER(\"{}\"::text) != LOWER({})", rest, status_col, ph)
                    } else {
                        format!("WHERE ({}) AND LOWER(\"{}\"::text) != LOWER({})", where_sql, status_col, ph)
                    };
                    let check_sql = format!("SELECT COUNT(*)::bigint FROM {} AS t {}", meta.quoted(), check_where);
                    let non_initial_count: i64 = self.query_one::<i64>(&check_sql, &params).unwrap_or(0);
                    if non_initial_count > 0 {
                        return Err(RuntimeError::TransitionError(format!(
                            "Cannot deleteAll from table '{}': {} matching record(s) are not in the initial state ('{}').",
                            meta.physical, non_initial_count, init_state
                        )));
                    }
                }
            }
        }

        let (where_sql, params) = self.where_sql(&meta, filter)?;
        let sql = format!("DELETE FROM {} AS t {}", meta.quoted(), where_sql);
        self.execute(&sql, &params)
    }

    /// `ctx.db.query(sql, params)`: one parsed, read-only `SELECT` over package tables.
    ///
    /// Layers, outermost first: the `sqlparser` guard (single SELECT, no writes, no denied
    /// functions, no platform relations); every relation must be a catalog-registered package table
    /// and no `WITH` name may shadow a real relation; each table reference is rewritten to a
    /// derived table filtered by the caller's tenant/company scope (the same predicate the typed
    /// APIs use); the statement runs inside a savepoint with `transaction_read_only = on` and a
    /// `statement_timeout` of the remaining script budget, and the savepoint is always rolled back;
    /// under the non-superuser runtime role, forced row-level security applies on top.
    pub(super) fn guarded_query(&self, sql: &str, params_json: &str) -> Result<String, RuntimeError> {
        let guarded = crate::sql_guard::guard_select(sql)
            .map_err(|e| RuntimeError::SecurityError(e.0))?;
        let vals = raw_params(params_json)?;
        let db = self.session()?;

        let mut metas: HashMap<String, Arc<TableMeta>> = HashMap::new();
        for rel in &guarded.relations {
            if self.catalog_definition("table", rel, "sql_table_name")?.is_none() {
                return Err(RuntimeError::SecurityError(format!(
                    "ctx.db.query can only read package tables; '{rel}' is not a registered table"
                )));
            }
            metas.insert(rel.clone(), self.table(rel)?);
        }
        let cte_names: Vec<String> = guarded.cte_names.iter().cloned().collect();
        if !cte_names.is_empty() {
            let shadowing: Option<String> = run_blocking(async {
                let mut conn = db.conn().await?;
                let res = sqlx::query_scalar::<_, String>(
                    "SELECT n FROM unnest($1::text[]) AS n WHERE to_regclass(quote_ident(n)) IS NOT NULL LIMIT 1",
                )
                .bind(&cte_names)
                .fetch_optional(&mut *conn)
                .await;
                db.track(res)
            })??;
            if let Some(name) = shadowing {
                return Err(RuntimeError::SecurityError(format!(
                    "ctx.db.query WITH name '{name}' shadows an existing relation; rename it"
                )));
            }
        }

        let scoped = |name: &str| -> Result<String, crate::sql_guard::SqlGuardError> {
            let meta = metas.get(name).ok_or_else(|| {
                crate::sql_guard::SqlGuardError(format!("relation '{name}' was not validated"))
            })?;
            let pred = self.scope_clause(meta).unwrap_or_else(|| "TRUE".to_string());
            Ok(format!("(SELECT * FROM {} AS t WHERE {})", meta.quoted(), pred))
        };
        let scoped_sql = crate::sql_guard::rewrite_scoped(&guarded, &scoped)
            .map_err(|e| RuntimeError::SecurityError(e.0))?;
        let wrapped = format!(
            "SELECT COALESCE(jsonb_agg(to_jsonb(q.*)), '[]'::jsonb) FROM ({scoped_sql}) q"
        );
        let timeout_ms = self.meter.statement_timeout().as_millis().max(1) as u64;

        run_blocking(async {
            let mut conn = db.conn().await?;
            let setup = sqlx::raw_sql(&format!(
                "SAVEPOINT bos_script_query; SET LOCAL transaction_read_only = on; SET LOCAL statement_timeout = {timeout_ms}"
            ))
            .execute(&mut *conn)
            .await;
            db.track(setup)?;
            let mut q = sqlx::query_scalar::<_, JsonValue>(&wrapped);
            for v in &vals {
                q = bind_raw_scalar(q, v);
            }
            let res = q.fetch_one(&mut *conn).await;
            let undo = sqlx::raw_sql("ROLLBACK TO SAVEPOINT bos_script_query; RELEASE SAVEPOINT bos_script_query")
                .execute(&mut *conn)
                .await;
            match (res, undo) {
                (Ok(v), Ok(_)) => Ok(v.to_string()),
                (Err(e), Ok(_)) => Err(RuntimeError::DatabaseError(e)),
                (_, Err(e)) => db.track(Err(e)),
            }
        })?
    }

    /// Whether the calling object belongs to a package that was granted `platform.sql` at install
    /// (signed by a node-trusted, non-revoked publisher key). Resolved once per bridge.
    pub(super) fn has_platform_sql(&self) -> Result<bool, RuntimeError> {
        if let Some(v) = self.platform_sql.get() {
            return Ok(*v);
        }
        let row: Option<(Option<String>, bool)> = self.query_rows(
            r#"SELECT jsonb_build_array(to_jsonb(p) ->> 'public_key', COALESCE((to_jsonb(p) ->> 'platform_sql')::boolean, false))
               FROM "_bos_meta_objects" o
               JOIN "_bos_meta_packages" p ON p.package_id = o.package_name
               WHERE lower(o.object_name) = lower($1) AND p.status = 'active'
               ORDER BY 1 DESC
               LIMIT 1"#,
            &[Some(self.caller_object.clone())],
        )?
        .into_iter()
        .next()
        .and_then(|v| serde_json::from_value(v).ok());
        let granted = match row {
            Some((Some(key), true)) => crate::package_manager::publisher_key_is_trusted(&key),
            _ => false,
        };
        let _ = self.platform_sql.set(granted);
        Ok(granted)
    }

    /// `ctx.db.execute(sql, params)`: raw write SQL, available only to platform packages.
    pub(super) fn raw_execute(&self, sql: &str, params_json: &str) -> Result<u64, RuntimeError> {
        if !self.has_platform_sql()? {
            return Err(RuntimeError::SecurityError(format!(
                "ctx.db.execute is not available to '{}': raw SQL requires the 'platform.sql' capability \
                 granted to packages signed by a node-trusted publisher. Use the typed table APIs.",
                self.caller_object
            )));
        }
        guard_raw_sql(sql)?;
        let vals = raw_params(params_json)?;
        let db = self.session()?;
        run_blocking(async {
            let mut conn = db.conn().await?;
            let mut q = sqlx::query(sql);
            for v in &vals {
                q = match v {
                    JsonValue::String(s) => q.bind(s.clone()),
                    JsonValue::Number(n) if n.is_i64() => q.bind(n.as_i64()),
                    JsonValue::Number(n) => {
                        let s = n.to_string();
                        if let Ok(dec) = s.parse::<rust_decimal::Decimal>() {
                            q.bind(dec)
                        } else {
                            q.bind(s)
                        }
                    },
                    JsonValue::Bool(b) => q.bind(*b),
                    JsonValue::Null => q.bind(Option::<String>::None),
                    other => q.bind(other.clone()),
                };
            }
            let res = q.execute(&mut *conn).await;
            db.track(res).map(|r| r.rows_affected())
        })?
    }

    pub(super) fn state_machine(&self, table: &str) -> Result<JsonValue, RuntimeError> {
        let meta = self.table(table).ok();
        let sm = if let Some(m) = &meta {
            self.catalog_definition("statemachine", &m.physical, "target_table")?
                .or_else(|| self.catalog_definition("statemachine", table, "target_table").ok().flatten())
        } else {
            self.catalog_definition("statemachine", table, "target_table")?
        };
        sm.ok_or_else(|| {
            RuntimeError::TransitionError(format!(
                "No state machine is defined for table '{}'",
                table
            ))
        })
    }

    /// Transition definition matching `action` (by transition name, action name, or target state) from `current`.
    pub(super) fn find_transition<'a>(
        sm: &'a JsonValue,
        action: &str,
        current: Option<&str>,
    ) -> Option<&'a JsonValue> {
        sm.get("transitions")?.as_array()?.iter().find(|tr| {
            let name = tr.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let act = tr.get("action").and_then(|v| v.as_str()).unwrap_or("");
            let to = tr.get("to_state").and_then(|v| v.as_str()).unwrap_or("");
            let action_ok = name.eq_ignore_ascii_case(action)
                || act.eq_ignore_ascii_case(action)
                || to.eq_ignore_ascii_case(action);
            let from_ok = if let Some(arr) = tr.get("from_states").and_then(|v| v.as_array()) {
                arr.is_empty()
                    || arr.iter().any(|f| {
                        let fs = f.as_str().unwrap_or("");
                        fs == "*" || current.is_some_and(|c| c.eq_ignore_ascii_case(fs))
                    })
            } else {
                let from = tr.get("from_state").and_then(|v| v.as_str()).unwrap_or("*");
                from == "*" || current.is_some_and(|c| c.eq_ignore_ascii_case(from))
            };
            action_ok && from_ok
        })
    }

    pub(super) fn status_column(sm: &JsonValue) -> Result<String, RuntimeError> {
        column_name(
            sm.get("status_field")
                .and_then(|s| s.as_str())
                .unwrap_or("status"),
        )
    }

    pub(super) fn can_transition(&self, table: &str, pk: &str, action: &str) -> Result<bool, RuntimeError> {
        let Some(sm) = self.catalog_definition("statemachine", table, "target_table")? else {
            return Ok(false);
        };
        let meta = self.table(table)?;
        let status_col = Self::status_column(&sm)?;
        let Some(row) = self.select_by_key(&meta, pk, "")? else {
            return Ok(false);
        };
        let current = row.get(&status_col).and_then(|v| v.as_str());
        let Some(tr) = Self::find_transition(&sm, action.trim(), current) else {
            return Ok(false);
        };
        if let Some(req_roles) = tr.get("required_roles").and_then(|v| v.as_array()) {
            let non_empty: Vec<&str> = req_roles
                .iter()
                .filter_map(|r| r.as_str())
                .filter(|s| !s.is_empty())
                .collect();
            if !non_empty.is_empty() {
                let has_role = self.ctx.roles.iter().any(|ur| {
                    ur.eq_ignore_ascii_case("admin")
                        || ur.eq_ignore_ascii_case("super_admin")
                        || non_empty.iter().any(|rr| rr.eq_ignore_ascii_case(ur))
                });
                if !has_role {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    pub(super) fn transition(
        &self,
        table: &str,
        pk: &str,
        action: &str,
        comments: &str,
    ) -> Result<String, RuntimeError> {
        let sm = self.state_machine(table)?;
        let meta = self.table(table)?;
        let status_col = Self::status_column(&sm)?;
        if !meta.has(&status_col) {
            return Err(RuntimeError::TransitionError(format!(
                "Status field '{}' does not exist on table '{}'",
                status_col, meta.physical
            )));
        }
        let row = self
            .select_by_key(&meta, pk, "FOR UPDATE")?
            .ok_or_else(|| RuntimeError::NotFound(meta.physical.clone(), pk.to_string()))?;
        let current = row
            .get(&status_col)
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let action = action.trim();
        let tr = Self::find_transition(&sm, action, current.as_deref()).ok_or_else(|| {
            RuntimeError::TransitionError(format!(
                "Action '{}' is not allowed on '{}' record '{}' in state '{}'",
                action,
                meta.physical,
                pk,
                current.as_deref().unwrap_or("<none>")
            ))
        })?;
        if let Some(req_roles) = tr.get("required_roles").and_then(|v| v.as_array()) {
            let non_empty: Vec<&str> = req_roles
                .iter()
                .filter_map(|r| r.as_str())
                .filter(|s| !s.is_empty())
                .collect();
            if !non_empty.is_empty() {
                let has_role = self.ctx.roles.iter().any(|ur| {
                    ur.eq_ignore_ascii_case("admin")
                        || ur.eq_ignore_ascii_case("super_admin")
                        || non_empty.iter().any(|rr| rr.eq_ignore_ascii_case(ur))
                });
                if !has_role {
                    return Err(RuntimeError::TransitionError(format!(
                        "Transition '{}' requires one of roles {:?}, held roles: {:?}",
                        action, non_empty, self.ctx.roles
                    )));
                }
            }
        }
        let target = tr
            .get("to_state")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                RuntimeError::TransitionError(format!(
                    "Transition '{}' has no target state",
                    action
                ))
            })?
            .to_string();

        let key = row
            .get("_id")
            .or_else(|| row.get(&meta.key_column))
            .and_then(json_to_text)
            .ok_or_else(|| {
                RuntimeError::Internal(format!("Record in '{}' has no key value", meta.physical))
            })?;
        let pred = meta.key_predicate(&key, 1).ok_or_else(|| {
            RuntimeError::Internal(format!("Invalid key '{}' for '{}'", key, meta.physical))
        })?;
        let scoped_pred = self.with_scope(&meta, &pred);
        let mut params = vec![Some(key.clone()), Some(target.clone())];
        let mut sets = vec![format!(
            "\"{}\" = {}",
            status_col,
            meta.placeholder(2, &status_col)
        )];
        self.update_stamps(&meta, &mut sets, &mut params);
        let sql = format!(
            "UPDATE {} AS t SET {} WHERE {} RETURNING {}",
            meta.quoted(),
            sets.join(", "),
            scoped_pred,
            meta.row_json_expr()
        );
        let updated = self
            .query_rows(&sql, &params)?
            .into_iter()
            .next()
            .ok_or_else(|| RuntimeError::NotFound(meta.physical.clone(), pk.to_string()))?;

        let hist_table = format!("{}_state_history", meta.physical);
        let has_history = self.query_one::<bool>(
            "SELECT to_regclass(quote_ident($1)) IS NOT NULL",
            &[Some(hist_table.clone())],
        )?;
        if has_history {
            let entity_id = updated.get("_id").and_then(json_to_text).unwrap_or(key);
            self.execute(
                &format!(
                    "INSERT INTO \"{}\" (\"entity_id\", \"from_state\", \"to_state\", \"action\", \"actor_id\", \"comments\", \"_tenant_id\", \"_company_id\") VALUES ($1::uuid, $2, $3, $4, $5::uuid, $6, $7::uuid, $8::uuid)",
                    hist_table
                ),
                &[
                    Some(entity_id),
                    Some(current.unwrap_or_default()),
                    Some(target),
                    Some(action.to_string()),
                    Some(self.ctx.user_id.to_string()),
                    Some(comments.to_string()),
                    if self.ctx.tenant_id.is_nil() { None } else { Some(self.ctx.tenant_id.to_string()) },
                    if self.ctx.company_id.is_nil() { None } else { Some(self.ctx.company_id.to_string()) },
                ],
            )?;
        }
        Ok(updated.to_string())
    }

    /// Same rules as `BosEngine::check_permission`: privileged roles pass, otherwise only a
    /// permission set assigned to one of the user's roles may grant the action (no fallback
    /// to unrelated sets). Shares `permission_granted` / `is_privileged_role` with the engine.
    pub(super) fn check_permission(&self, entity: &str, perm: &str) -> Result<bool, RuntimeError> {
        // Privileged roles bypass, using the same role policy as the HTTP engine.
        if crate::is_privileged_role(&self.ctx.roles) {
            return Ok(true);
        }
        let action = match perm.trim().to_ascii_lowercase().as_str() {
            "read" | "r" => "read",
            "insert" | "create" | "i" => "insert",
            "modify" | "update" | "m" => "modify",
            "delete" | "d" => "delete",
            "execute" | "x" => "execute",
            other => {
                return Err(RuntimeError::SecurityError(format!(
                    "Unknown permission '{}'",
                    other
                )));
            }
        };
        // Basic core entry-point objects (LoginPage, AuthManager, public auth config tables)
        // are granted execute/read by default without requiring an assigned permission set.
        if crate::capability::is_entry_point_object(entity, action) {
            return Ok(true);
        }
        if !self.catalog_exists()? {
            return Ok(false);
        }
        let sets = self.query_rows(
            "SELECT definition FROM \"_bos_meta_objects\" WHERE LOWER(object_type) = 'permissionset'",
            &[],
        )?;
        let parsed_sets: Vec<bosc_ir::PermissionSetIR> = sets
            .into_iter()
            .filter_map(|def| serde_json::from_value::<bosc_ir::PermissionSetIR>(def).ok())
            .collect();
        // Shared decision: grants come only from role-matched sets (no all-sets fallback).
        Ok(crate::permission_granted(
            &parsed_sets,
            &self.ctx.roles,
            entity,
            action,
        ))
    }

    pub(super) fn wasm_invoke(&self, module: &str, func: &str, a: f64, b: f64) -> Result<f64, RuntimeError> {
        let wasm = self.services.wasm.as_ref().ok_or_else(|| {
            RuntimeError::Internal(
                "WASM engine is not available in this execution context".to_string(),
            )
        })?;
        match wasm.execute_f64_op(module, func, a, b) {
            Ok(v) => Ok(v),
            Err(f64_err) => wasm
                .execute_i32_op(module, func, a as i32, b as i32)
                .map(|v| v as f64)
                .map_err(|_| f64_err),
        }
    }

    pub(super) fn rules_evaluate(&self, key: &str, input_json: &str) -> Result<String, RuntimeError> {
        let rules = self.services.rules_engine.as_ref().ok_or_else(|| {
            RuntimeError::Internal(
                "RulesEngine is not available in this execution context".to_string(),
            )
        })?;
        let context: JsonValue = serde_json::from_str(input_json).map_err(|e| {
            RuntimeError::Internal(format!("Invalid rules context JSON: {e}"))
        })?;
        let result = rules.evaluate(key, context)?;
        Ok(result.to_string())
    }

    pub(super) fn sidecar_call(
        &self,
        service: &str,
        path: &str,
        payload: &str,
    ) -> Result<String, RuntimeError> {
        let host = self
            .services
            .sidecars
            .as_ref()
            .ok_or_else(|| {
                RuntimeError::Internal(
                    "Sidecar host is not available in this execution context".to_string(),
                )
            })?
            .clone();
        let payload: JsonValue = serde_json::from_str(payload)
            .map_err(|e| RuntimeError::Internal(format!("Invalid sidecar payload JSON: {}", e)))?;
        run_blocking(async move { host.invoke(service, path, &payload).await })?
            .map(|v| v.to_string())
    }

    pub(super) fn publish_event(
        &self,
        publisher: &str,
        event_name: &str,
        data: &str,
    ) -> Result<String, RuntimeError> {
        let registry = self.services.events.as_ref().ok_or_else(|| {
            RuntimeError::Internal(
                "Event registry is not available in this execution context".to_string(),
            )
        })?;
        if self.depth + 1 > MAX_CALL_DEPTH {
            return Err(RuntimeError::Internal(format!(
                "Call depth limit exceeded (maximum {} nested calls)",
                MAX_CALL_DEPTH
            )));
        }
        let mut payload: JsonValue = serde_json::from_str(data)
            .map_err(|e| RuntimeError::Internal(format!("Invalid event payload JSON: {}", e)))?;
        let engine = QuickJsEngine::with_limits(self.services.clone(), self.limits)?
            .with_depth(self.depth + 1)
            .with_request_meta(self.request_meta.clone());
        let mut logs = Vec::new();
        registry.dispatch(
            publisher,
            event_name,
            &mut payload,
            None,
            &self.ctx,
            self.db.as_ref(),
            &engine,
            &mut logs,
        )?;
        Ok(payload.to_string())
    }

    pub(super) fn enqueue_outbox(
        &self,
        publisher: &str,
        event_name: &str,
        data: &str,
    ) -> Result<String, RuntimeError> {
        let db = self.session()?.clone();
        let payload: JsonValue = serde_json::from_str(data)
            .map_err(|e| RuntimeError::Internal(format!("Invalid outbox payload JSON: {}", e)))?;
        let tenant_id = self.ctx.tenant_id;
        let company_id = if self.ctx.company_id.is_nil() {
            None
        } else {
            Some(self.ctx.company_id)
        };
        let pub_str = publisher.to_string();
        let ev_str = event_name.to_string();
        let payload_clone = payload.clone();
        let pub_clone = pub_str.clone();
        let ev_clone = ev_str.clone();
        let id = run_blocking(async move {
            EventRegistry::enqueue_outbox_in(
                &db,
                tenant_id,
                company_id,
                &pub_str,
                &ev_str,
                &payload,
            )
            .await
        })??;
        crate::auth_outbox::record_auth_outbox_message(
            id,
            tenant_id,
            &pub_clone,
            &ev_clone,
            &payload_clone,
        );
        Ok(id.to_string())
    }

    pub(super) fn enqueue_email(&self, opts_json: &str) -> Result<String, RuntimeError> {
        let parsed: JsonValue = serde_json::from_str(opts_json).map_err(|e| {
            RuntimeError::Execution(format!("Invalid ctx.email.send options JSON: {e}"))
        })?;
        let to = crate::email_client::parse_address_list(
            parsed.get("to").unwrap_or(&JsonValue::Null),
        )?;
        let cc = crate::email_client::parse_address_list(
            parsed.get("cc").unwrap_or(&JsonValue::Null),
        )?;
        let bcc = crate::email_client::parse_address_list(
            parsed.get("bcc").unwrap_or(&JsonValue::Null),
        )?;
        let reply_to = parsed
            .get("replyTo")
            .or_else(|| parsed.get("reply_to"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let from_name = parsed
            .get("fromName")
            .or_else(|| parsed.get("from_name"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let subject = parsed
            .get("subject")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let text_body = parsed
            .get("text")
            .or_else(|| parsed.get("body"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let html_body = parsed
            .get("html")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let scenario = parsed
            .get("scenario")
            .and_then(|v| v.as_str())
            .unwrap_or("Default")
            .to_string();
        let account_id = parsed
            .get("accountId")
            .or_else(|| parsed.get("account_id"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let template_code = parsed
            .get("templateCode")
            .or_else(|| parsed.get("template_code"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let priority = parsed
            .get("priority")
            .and_then(|v| v.as_str())
            .unwrap_or("Normal")
            .to_string();
        let attachments: Vec<crate::email_client::EmailAttachment> = parsed
            .get("attachments")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        let headers: std::collections::BTreeMap<String, String> = parsed
            .get("headers")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        let idempotency_key = parsed
            .get("idempotencyKey")
            .or_else(|| parsed.get("idempotency_key"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let correlation_id = parsed
            .get("correlationId")
            .or_else(|| parsed.get("correlation_id"))
            .and_then(|v| v.as_str())
            .map(str::to_string);

        let req = crate::email_client::OutboundEmailRequest {
            to: to.clone(),
            cc,
            bcc,
            reply_to,
            from_name,
            subject: subject.clone(),
            text_body,
            html_body,
            scenario,
            account_id,
            template_code,
            priority,
            attachments,
            headers,
            idempotency_key,
            correlation_id,
            queued_by: None,
        };

        let db = self.session()?.clone();
        let ctx = self.ctx.clone();
        let fallback_cfg = self
            .services
            .email_config
            .as_ref()
            .map(|c| (*c.load_full()).clone())
            .unwrap_or_default();
        let message_id = run_blocking(async move {
            crate::email_client::enqueue_in_session(&db, &ctx, req, &fallback_cfg).await
        })??;

        let res = serde_json::json!({
            "status": "queued",
            "to": to.join(", "),
            "subject": subject,
            "messageId": format!("msg_{message_id}"),
            "id": message_id.to_string(),
            "timestamp": chrono::Utc::now().to_rfc3339()
        });
        Ok(res.to_string())
    }

    pub(super) fn enqueue_templated_email(
        &self,
        template_code: &str,
        opts_json: &str,
    ) -> Result<String, RuntimeError> {
        let parsed: JsonValue = serde_json::from_str(opts_json).map_err(|e| {
            RuntimeError::Execution(format!(
                "Invalid ctx.email.sendTemplate options JSON: {e}"
            ))
        })?;
        let to = crate::email_client::parse_address_list(
            parsed.get("to").unwrap_or(&JsonValue::Null),
        )?;
        let cc = crate::email_client::parse_address_list(
            parsed.get("cc").unwrap_or(&JsonValue::Null),
        )?;
        let bcc = crate::email_client::parse_address_list(
            parsed.get("bcc").unwrap_or(&JsonValue::Null),
        )?;
        let vars = parsed
            .get("variables")
            .or_else(|| parsed.get("vars"))
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let scenario = parsed
            .get("scenario")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let account_id = parsed
            .get("accountId")
            .or_else(|| parsed.get("account_id"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let priority = parsed
            .get("priority")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let attachments: Vec<crate::email_client::EmailAttachment> = parsed
            .get("attachments")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        let headers: std::collections::BTreeMap<String, String> = parsed
            .get("headers")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        let idempotency_key = parsed
            .get("idempotencyKey")
            .or_else(|| parsed.get("idempotency_key"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let correlation_id = parsed
            .get("correlationId")
            .or_else(|| parsed.get("correlation_id"))
            .and_then(|v| v.as_str())
            .map(str::to_string);

        let db = self.session()?.clone();
        let ctx = self.ctx.clone();
        let tpl = template_code.to_string();
        let origin_hint = if self.request_meta.origin.trim().is_empty() {
            None
        } else {
            Some(self.request_meta.origin.clone())
        };
        let fallback_cfg = self
            .services
            .email_config
            .as_ref()
            .map(|c| (*c.load_full()).clone())
            .unwrap_or_default();

        let to_joined = to.join(", ");
        let message_id = run_blocking(async move {
            crate::email_client::enqueue_templated_in_session(
                &db,
                &ctx,
                &tpl,
                to,
                cc,
                bcc,
                vars,
                scenario,
                account_id,
                priority,
                attachments,
                headers,
                idempotency_key,
                correlation_id,
                origin_hint.as_deref(),
                &fallback_cfg,
            )
            .await
        })??;

        let res = serde_json::json!({
            "status": "queued",
            "to": to_joined,
            "templateCode": template_code,
            "messageId": format!("msg_{message_id}"),
            "id": message_id.to_string(),
            "timestamp": chrono::Utc::now().to_rfc3339()
        });
        Ok(res.to_string())
    }

    pub(super) fn call_codeunit(
        &self,
        codeunit: &str,
        method: &str,
        params: &str,
    ) -> Result<String, RuntimeError> {
        if self.depth + 1 > MAX_CALL_DEPTH {
            return Err(RuntimeError::Internal(format!(
                "Call depth limit exceeded (maximum {} nested calls)",
                MAX_CALL_DEPTH
            )));
        }
        let auth_manager = codeunit.trim().eq_ignore_ascii_case("AuthManager");
        let method_name = method.trim().to_ascii_lowercase();
        if auth_manager
            && matches!(
                method_name.as_str(),
                "passkeyauthenticate" | "completepasskeylogin" | "completeoidclogin"
            )
        {
            return Err(RuntimeError::SecurityError(format!(
                "{} cannot be invoked from a script.",
                method.trim()
            )));
        }
        if auth_manager
            && method_name == "mintverifiedsession"
            && !self.caller_object.trim().eq_ignore_ascii_case("AuthManager")
        {
            return Err(RuntimeError::SecurityError(
                "MintVerifiedSession is internal and cannot be invoked directly.".to_string(),
            ));
        }
        let db = self.session()?.clone();
        let parsed: JsonValue = serde_json::from_str(params).map_err(|e| {
            RuntimeError::Internal(format!("Invalid codeunit parameters JSON: {}", e))
        })?;
        let params = if parsed.is_null() {
            serde_json::json!({})
        } else {
            parsed
        };
        let login_method = auth_manager
            && matches!(
                method_name.as_str(),
                "authenticate"
                    | "verifymfachallenge"
                    | "discoveridentifier"
                    | "generatepasskeychallenge"
                    | "verifypasskeyassertion"
                    | "requestpasswordreset"
                    | "resetpassword"
                    | "validateresettoken"
                    | "getauthconfig"
                    | "getloginconfiguration"
                    | "getactiveproviders"
                    | "discovertenantdomain"
                    | "requestmagiclink"
                    | "verifymagiclink"
                    | "unlockpin"
            );
        if !login_method {
            match self.check_permission(codeunit.trim(), "execute")? {
                true => {}
                false => {
                    return Err(RuntimeError::SecurityError(format!(
                        "Missing Execute permission on {}",
                        codeunit.trim()
                    )));
                }
            }
        }
        let scope = ExecScope {
            db,
            ctx: self.ctx.clone(),
            services: self.services.clone(),
            depth: self.depth + 1,
            ui_answers: self.ui_answers.clone(),
            request_meta: self.request_meta.clone(),
        };
        let res = run_blocking(ExecutionEngine::execute_procedure_in(
            &scope,
            codeunit.trim(),
            method.trim(),
            params,
        ))??;
        Ok(res.mutated_data.to_string())
    }
}

pub(super) fn bind_raw_scalar<'q>(
    q: sqlx::query::QueryScalar<'q, sqlx::Postgres, JsonValue, sqlx::postgres::PgArguments>,
    v: &JsonValue,
) -> sqlx::query::QueryScalar<'q, sqlx::Postgres, JsonValue, sqlx::postgres::PgArguments> {
    match v {
        JsonValue::String(s) => q.bind(s.clone()),
        JsonValue::Number(n) if n.is_i64() => q.bind(n.as_i64()),
        JsonValue::Number(n) => {
            let s = n.to_string();
            if let Ok(dec) = s.parse::<rust_decimal::Decimal>() {
                q.bind(dec)
            } else {
                q.bind(s)
            }
        },
        JsonValue::Bool(b) => q.bind(*b),
        JsonValue::Null => q.bind(Option::<String>::None),
        other => q.bind(other.clone()),
    }
}

/// Reject filters, sort keys and projections that name columns the table does not have,
/// before any SQL reaches PostgreSQL (a failed statement would abort the whole transaction).
pub(super) fn validate_fields(meta: &TableMeta, opts: &JsonValue) -> Result<(), RuntimeError> {
    pub(super) fn check_map(
        meta: &TableMeta,
        map: &serde_json::Map<String, JsonValue>,
    ) -> Result<(), RuntimeError> {
        for (k, v) in map {
            if RESERVED_QUERY_KEYS.contains(&k.as_str()) {
                continue;
            }
            if k == "OR" || k == "AND" {
                if let Some(arr) = v.as_array() {
                    for item in arr {
                        if let Some(sub) = item.as_object() {
                            check_map(meta, sub)?;
                        }
                    }
                }
                continue;
            }
            check_col(meta, k)?;
        }
        Ok(())
    }
    pub(super) fn check_col(meta: &TableMeta, k: &str) -> Result<(), RuntimeError> {
        let col = column_name(k)?;
        if meta.has(&col) {
            Ok(())
        } else {
            Err(RuntimeError::Internal(format!(
                "Unknown field '{}' on table '{}'",
                k, meta.physical
            )))
        }
    }

    match opts.get("where").and_then(|w| w.as_object()) {
        Some(w) => check_map(meta, w)?,
        None => {
            if let Some(root) = opts.as_object() {
                check_map(meta, root)?;
            }
        }
    }
    if let Some(order) = opts.get("orderBy").and_then(|o| o.as_object()) {
        for k in order.keys() {
            check_col(meta, k)?;
        }
    }
    if let Some(sel) = opts.get("select").and_then(|s| s.as_array()) {
        for c in sel.iter().filter_map(|c| c.as_str()) {
            check_col(meta, c)?;
        }
    }
    Ok(())
}

