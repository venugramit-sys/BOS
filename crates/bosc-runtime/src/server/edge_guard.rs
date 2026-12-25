//! Edge middleware: trusted client IP, cookie-CSRF Origin check, `Secure` cookies and HSTS.

use crate::auth_guard::{
    resolve_client_ip, strip_edge_headers, CLIENT_IP_HEADER, LOOPBACK_HTTP_HEADER, UNKNOWN_CLIENT_IP,
};
use crate::node_config::{is_loopback_host, normalize_origin, IpCidr, NodeConfig};
use axum::{
    body::Body,
    extract::{ConnectInfo, State},
    http::{header, HeaderMap, HeaderValue, Method, Request, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use std::net::SocketAddr;
use std::sync::Arc;

pub(crate) const HSTS_VALUE: &str = "max-age=31536000; includeSubDomains";

#[derive(Clone)]
pub(crate) struct EdgePolicy {
    trusted_proxies: Arc<Vec<IpCidr>>,
    allowed_origins: Arc<Vec<String>>,
    production: bool,
}

impl EdgePolicy {
    pub(crate) fn from_config(cfg: &NodeConfig) -> Self {
        Self {
            trusted_proxies: Arc::new(cfg.trusted_proxy_cidrs()),
            allowed_origins: Arc::new(cfg.allowed_request_origins()),
            production: crate::auth_outbox::is_production_profile(),
        }
    }
}

fn host_header(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|h| !h.is_empty())
}

fn host_without_port(host: &str) -> &str {
    if let Some(rest) = host.strip_prefix('[') {
        return rest.split(']').next().unwrap_or(rest);
    }
    host.rsplit_once(':').map(|(h, _)| h).unwrap_or(host)
}

fn has_cookie(headers: &HeaderMap, names: &[&str]) -> bool {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .any(|(k, v)| names.contains(&k.trim()) && !v.trim().is_empty())
}

fn has_explicit_credentials(headers: &HeaderMap) -> bool {
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.len() > 7 && v[..7].eq_ignore_ascii_case("bearer "));
    bearer || headers.get("x-session-token").is_some()
}

fn request_origin(headers: &HeaderMap) -> Option<String> {
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        return normalize_origin(origin);
    }
    headers
        .get(header::REFERER)
        .and_then(|v| v.to_str().ok())
        .and_then(normalize_origin)
}

/// Cookie-authenticated, state-changing requests must come from an allowed origin. Bearer and
/// `x-session-token` callers are exempt: browsers never attach those cross-site on their own.
fn origin_allowed(policy: &EdgePolicy, req: &Request<Body>, https: bool) -> bool {
    let unsafe_method = matches!(
        *req.method(),
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    );
    let headers = req.headers();
    if !unsafe_method
        || has_explicit_credentials(headers)
        || !has_cookie(headers, &["bos_session", "bos_token"])
    {
        return true;
    }
    let Some(origin) = request_origin(headers) else {
        return false;
    };
    if policy.allowed_origins.iter().any(|o| *o == origin) {
        return true;
    }
    host_header(headers)
        .and_then(|host| normalize_origin(&format!("{}://{host}", if https { "https" } else { "http" })))
        .is_some_and(|same| same == origin)
}

pub(crate) async fn edge_guard(
    State(policy): State<EdgePolicy>,
    mut req: Request<Body>,
    next: Next,
) -> Response {
    strip_edge_headers(req.headers_mut());
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ci| crate::node_config::canonical_ip(ci.0.ip()));
    let peer_trusted = peer.is_some_and(|ip| policy.trusted_proxies.iter().any(|c| c.contains(&ip)));
    let client_ip = resolve_client_ip(peer, req.headers(), &policy.trusted_proxies)
        .map(|ip| ip.to_string())
        .unwrap_or_else(|| UNKNOWN_CLIENT_IP.to_string());

    let forwarded_https = peer_trusted
        && req
            .headers()
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(',').next())
            .is_some_and(|p| p.trim().eq_ignore_ascii_case("https"));
    let https = forwarded_https || req.uri().scheme_str() == Some("https");
    let loopback_http = !https
        && peer.is_none_or(|ip| ip.is_loopback())
        && host_header(req.headers()).is_some_and(|h| is_loopback_host(host_without_port(h)));

    if let Ok(v) = HeaderValue::from_str(&client_ip) {
        req.headers_mut().insert(CLIENT_IP_HEADER, v);
    }
    if loopback_http {
        req.headers_mut()
            .insert(LOOPBACK_HTTP_HEADER, HeaderValue::from_static("1"));
    }

    if !origin_allowed(&policy, &req, https) {
        tracing::warn!(
            client_ip = %client_ip,
            path = %req.uri().path(),
            "Rejected cookie-authenticated request with missing or foreign Origin"
        );
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "code": "ORIGIN_REJECTED",
                "error": "Request origin is not allowed for cookie-authenticated changes."
            })),
        )
            .into_response();
    }

    let mut resp = next.run(req).await;
    if !loopback_http {
        secure_bos_cookies(resp.headers_mut());
    }
    if policy.production {
        resp.headers_mut()
            .insert(header::STRICT_TRANSPORT_SECURITY, HeaderValue::from_static(HSTS_VALUE));
    }
    resp
}

/// Add `Secure` to every BOS cookie that lacks it.
fn secure_bos_cookies(headers: &mut HeaderMap) {
    let cookies: Vec<HeaderValue> = headers.get_all(header::SET_COOKIE).iter().cloned().collect();
    if cookies.is_empty() {
        return;
    }
    headers.remove(header::SET_COOKIE);
    for value in cookies {
        let updated = value.to_str().ok().and_then(|s| {
            let is_bos = s.trim_start().starts_with("bos_");
            let has_secure = s.split(';').any(|attr| attr.trim().eq_ignore_ascii_case("secure"));
            (is_bos && !has_secure)
                .then(|| HeaderValue::from_str(&format!("{s}; Secure")).ok())
                .flatten()
        });
        headers.append(header::SET_COOKIE, updated.unwrap_or(value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secure_flag_added_only_to_bos_cookies() {
        let mut h = HeaderMap::new();
        h.append(header::SET_COOKIE, HeaderValue::from_static("bos_session=a; Path=/; HttpOnly"));
        h.append(header::SET_COOKIE, HeaderValue::from_static("bos_trusted_device=b; Secure"));
        h.append(header::SET_COOKIE, HeaderValue::from_static("other=c; Path=/"));
        secure_bos_cookies(&mut h);
        let vals: Vec<&str> = h.get_all(header::SET_COOKIE).iter().filter_map(|v| v.to_str().ok()).collect();
        assert_eq!(vals[0], "bos_session=a; Path=/; HttpOnly; Secure");
        assert_eq!(vals[1], "bos_trusted_device=b; Secure");
        assert_eq!(vals[2], "other=c; Path=/");
    }

    #[test]
    fn host_port_split_handles_ipv6() {
        assert_eq!(host_without_port("[::1]:3000"), "::1");
        assert_eq!(host_without_port("localhost:3000"), "localhost");
        assert_eq!(host_without_port("example.com"), "example.com");
    }
}
