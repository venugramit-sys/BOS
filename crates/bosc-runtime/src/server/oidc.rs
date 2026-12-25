use super::*;
use axum::http::header;
use base64::Engine as _;
use sha2::{Digest, Sha256};

#[derive(Clone)]
struct OidcPendingState {
    provider_id: String,
    tenant_id: Uuid,
    code_verifier: String,
    nonce: String,
    redirect_to: String,
    redirect_uri: String,
}

static OIDC_STATE_CACHE: std::sync::LazyLock<moka::sync::Cache<String, OidcPendingState>> =
    std::sync::LazyLock::new(|| {
        moka::sync::Cache::builder()
            .max_capacity(10_000)
            .time_to_live(std::time::Duration::from_secs(600))
            .build()
    });

static OIDC_HTTP_CLIENT: std::sync::LazyLock<reqwest::Client> = std::sync::LazyLock::new(|| {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
});

fn random_b64url(len: usize) -> String {
    let mut bytes = Vec::with_capacity(len);
    while bytes.len() < len {
        bytes.extend_from_slice(Uuid::new_v4().as_bytes());
    }
    bytes.truncate(len);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

#[derive(Debug, Deserialize, Default)]
pub(super) struct OidcAuthorizeQuery {
    #[serde(default)]
    pub redirect_to: Option<String>,
    #[serde(default)]
    pub login_hint: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct OidcCallbackQuery {
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub error_description: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct DiscoverReq {
    pub identifier: String,
}

pub(super) async fn auth_discover_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(body): Json<DiscoverReq>,
) -> Response {
    let req_meta = crate::auth_guard::extract_request_meta(&headers);
    let rl_key = format!("discover:{}", req_meta.ip_address);
    if let Some(rl) = crate::auth_guard::rate_limit_exceeded(&engine, &rl_key, 20).await {
        return rl;
    }
    crate::auth_guard::rate_limit_record(&engine, &rl_key, 60).await;

    let ident = body.identifier.trim();
    let tenant_id =
        crate::auth_guard::resolve_tenant_for_identifier(&engine, Some(ident)).await;
    let ctx = SessionContext {
        tenant_id,
        company_id: Uuid::nil(),
        user_id: Uuid::nil(),
        roles: vec!["SUPER".to_string()],
    };

    match crate::with_request_meta(req_meta, async {
        engine
            .execute_procedure_with(
                "AuthManager",
                "DiscoverIdentifier",
                serde_json::json!({ "identifier": ident }),
                &ctx,
                std::collections::HashMap::new(),
            )
            .await
    })
    .await
    {
        Ok(res) => (StatusCode::OK, Json(res.mutated_data)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

struct OidcProviderRow {
    provider_id: String,
    tenant_id: Uuid,
    issuer_url: String,
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
    client_id: String,
    client_secret: String,
    scopes: String,
}

async fn load_enabled_provider(engine: &BosEngine, provider_id: &str) -> Option<OidcProviderRow> {
    use sqlx::Row;
    let pool = if engine.has_owner_pool().await {
        engine.get_owner_pool().await
    } else {
        engine.pool().await
    };
    let row = sqlx::query(
        r#"
        SELECT provider_id, _tenant_id, issuer_url, authorization_endpoint, token_endpoint,
               jwks_uri, client_id, client_secret, scopes
        FROM "external_auth_provider"
        WHERE LOWER(provider_id) = LOWER($1) AND is_enabled = true
        LIMIT 1
        "#,
    )
    .bind(provider_id.trim())
    .fetch_optional(&pool)
    .await
    .ok()
    .flatten()?;

    Some(OidcProviderRow {
        provider_id: row.try_get("provider_id").ok()?,
        tenant_id: row.try_get("_tenant_id").unwrap_or_else(|_| Uuid::nil()),
        issuer_url: row.try_get::<Option<String>, _>("issuer_url").ok().flatten().unwrap_or_default(),
        authorization_endpoint: row.try_get::<Option<String>, _>("authorization_endpoint").ok().flatten().unwrap_or_default(),
        token_endpoint: row.try_get::<Option<String>, _>("token_endpoint").ok().flatten().unwrap_or_default(),
        jwks_uri: row.try_get::<Option<String>, _>("jwks_uri").ok().flatten().unwrap_or_default(),
        client_id: row.try_get::<Option<String>, _>("client_id").ok().flatten().unwrap_or_default(),
        client_secret: row.try_get::<Option<String>, _>("client_secret").ok().flatten().unwrap_or_default(),
        scopes: row
            .try_get::<Option<String>, _>("scopes")
            .ok()
            .flatten()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "openid profile email".to_string()),
    })
}

async fn resolve_discovery_endpoints(mut prov: OidcProviderRow) -> Result<OidcProviderRow, String> {
    if !prov.authorization_endpoint.is_empty()
        && !prov.token_endpoint.is_empty()
        && !prov.jwks_uri.is_empty()
    {
        return Ok(prov);
    }
    let issuer = prov.issuer_url.trim().trim_end_matches('/');
    if issuer.is_empty() {
        return Err("OIDC provider missing issuerUrl and explicit endpoints.".to_string());
    }
    let well_known = format!("{}/.well-known/openid-configuration", issuer);
    let doc: serde_json::Value = OIDC_HTTP_CLIENT
        .get(&well_known)
        .send()
        .await
        .map_err(|e| format!("OIDC discovery failed: {e}"))?
        .json()
        .await
        .map_err(|e| format!("Invalid OIDC discovery JSON: {e}"))?;

    if prov.authorization_endpoint.is_empty() {
        prov.authorization_endpoint = doc
            .get("authorization_endpoint")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
    }
    if prov.token_endpoint.is_empty() {
        prov.token_endpoint = doc
            .get("token_endpoint")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
    }
    if prov.jwks_uri.is_empty() {
        prov.jwks_uri = doc
            .get("jwks_uri")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
    }
    Ok(prov)
}

fn callback_url_from_public_origin(
    public_origin: &str,
    provider_id: &str,
) -> Result<String, String> {
    let origin = public_origin.trim().trim_end_matches('/');
    if !(origin.starts_with("https://") || origin.starts_with("http://")) {
        return Err(format!(
            "network.public_origin '{origin}' must be an http(s) origin"
        ));
    }
    Ok(format!(
        "{origin}/api/auth/oidc/{provider_id}/callback"
    ))
}

/// Prefer the pinned `network.public_origin`. Header-derived URLs are only a
/// non-production fallback so local OIDC still works without a full node config.
fn resolve_oidc_redirect_uri(
    node_config: Option<&NodeConfig>,
    headers: &HeaderMap,
    provider_id: &str,
) -> Result<String, String> {
    if let Some(origin) = node_config
        .and_then(|c| c.network.public_origin.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return callback_url_from_public_origin(origin, provider_id);
    }
    let production = crate::auth_outbox::is_production_profile();
    if production {
        return Err(
            "OIDC redirect_uri requires network.public_origin in production (refusing Host-header pinning)."
                .to_string(),
        );
    }
    let scheme = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .filter(|s| *s == "http" || *s == "https")
        .unwrap_or("http");
    let host = headers
        .get("host")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("localhost:3000");
    Ok(format!(
        "{scheme}://{host}/api/auth/oidc/{provider_id}/callback"
    ))
}

pub(super) async fn oidc_authorize_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    node_config: Option<Extension<Arc<NodeConfig>>>,
    Path(provider_id): Path<String>,
    Query(q): Query<OidcAuthorizeQuery>,
) -> Response {
    let Some(prov_raw) = load_enabled_provider(&engine, &provider_id).await else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "External identity provider not found or disabled." })),
        )
            .into_response();
    };
    let prov = match resolve_discovery_endpoints(prov_raw).await {
        Ok(p) if !p.authorization_endpoint.is_empty() && !p.client_id.is_empty() => p,
        Ok(_) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "OIDC provider is missing authorization endpoint or client ID." })),
            )
                .into_response();
        }
        Err(e) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response();
        }
    };

    let state = random_b64url(24);
    let nonce = random_b64url(24);
    let code_verifier = random_b64url(48);
    let code_challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(Sha256::digest(code_verifier.as_bytes()));
    let redirect_uri = match resolve_oidc_redirect_uri(
        node_config.as_ref().map(|Extension(c)| c.as_ref()),
        &headers,
        &prov.provider_id,
    ) {
        Ok(uri) => uri,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e, "reason": "OIDC_REDIRECT_UNPINNED" })),
            )
                .into_response();
        }
    };
    let safe_redirect = q
        .redirect_to
        .filter(|r| r.starts_with('/') && !r.starts_with("//"))
        .unwrap_or_else(|| "/".to_string());

    OIDC_STATE_CACHE.insert(
        state.clone(),
        OidcPendingState {
            provider_id: prov.provider_id.clone(),
            tenant_id: prov.tenant_id,
            code_verifier,
            nonce: nonce.clone(),
            redirect_to: safe_redirect,
            redirect_uri: redirect_uri.clone(),
        },
    );

    let Ok(mut auth_url) = reqwest::Url::parse(&prov.authorization_endpoint) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Invalid OIDC authorization endpoint URL." })),
        )
            .into_response();
    };
    {
        let mut qp = auth_url.query_pairs_mut();
        qp.append_pair("response_type", "code")
            .append_pair("client_id", &prov.client_id)
            .append_pair("redirect_uri", &redirect_uri)
            .append_pair("scope", &prov.scopes)
            .append_pair("state", &state)
            .append_pair("nonce", &nonce)
            .append_pair("code_challenge", &code_challenge)
            .append_pair("code_challenge_method", "S256");
        if let Some(hint) = q.login_hint.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            qp.append_pair("login_hint", hint);
        }
    }

    (
        StatusCode::FOUND,
        [(header::LOCATION, auth_url.to_string())],
    )
        .into_response()
}

fn verify_jwt_with_jwks(
    id_token: &str,
    jwks: &serde_json::Value,
    expected_iss: &str,
    expected_aud: &str,
    expected_nonce: &str,
) -> Result<serde_json::Value, String> {
    let parts: Vec<&str> = id_token.split('.').collect();
    if parts.len() != 3 {
        return Err("Invalid JWT structure".to_string());
    }
    let b64 = &base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let hdr_bytes = b64.decode(parts[0]).map_err(|_| "Invalid JWT header".to_string())?;
    let claims_bytes = b64.decode(parts[1]).map_err(|_| "Invalid JWT claims".to_string())?;
    let sig_bytes = b64.decode(parts[2]).map_err(|_| "Invalid JWT signature".to_string())?;

    let hdr: serde_json::Value =
        serde_json::from_slice(&hdr_bytes).map_err(|_| "Invalid JWT header JSON".to_string())?;
    let claims: serde_json::Value =
        serde_json::from_slice(&claims_bytes).map_err(|_| "Invalid JWT claims JSON".to_string())?;

    let alg = hdr.get("alg").and_then(|v| v.as_str()).unwrap_or("");
    let kid = hdr.get("kid").and_then(|v| v.as_str());
    let keys = jwks
        .get("keys")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "JWKS missing keys array".to_string())?;

    let jwk = keys
        .iter()
        .find(|k| match kid {
            Some(target) => k.get("kid").and_then(|v| v.as_str()) == Some(target),
            None => true,
        })
        .ok_or_else(|| "Matching JWK kid not found in JWKS".to_string())?;

    let signing_input = format!("{}.{}", parts[0], parts[1]);

    match alg {
        "RS256" => {
            use rsa::signature::Verifier;
            let n_b64 = jwk.get("n").and_then(|v| v.as_str()).ok_or("Missing RSA modulus n")?;
            let e_b64 = jwk.get("e").and_then(|v| v.as_str()).ok_or("Missing RSA exponent e")?;
            let n = rsa::BigUint::from_bytes_be(
                &b64.decode(n_b64).map_err(|_| "Invalid JWK n".to_string())?,
            );
            let e = rsa::BigUint::from_bytes_be(
                &b64.decode(e_b64).map_err(|_| "Invalid JWK e".to_string())?,
            );
            let rsa_pk = rsa::RsaPublicKey::new(n, e).map_err(|_| "Invalid RSA public key".to_string())?;
            let vk = rsa::pkcs1v15::VerifyingKey::<Sha256>::new(rsa_pk);
            let sig = rsa::pkcs1v15::Signature::try_from(sig_bytes.as_slice())
                .map_err(|_| "Malformed RSA signature".to_string())?;
            vk.verify(signing_input.as_bytes(), &sig)
                .map_err(|_| "ID token RSA signature verification failed".to_string())?;
        }
        "ES256" => {
            use p256::ecdsa::signature::Verifier;
            let x_b64 = jwk.get("x").and_then(|v| v.as_str()).ok_or("Missing EC x")?;
            let y_b64 = jwk.get("y").and_then(|v| v.as_str()).ok_or("Missing EC y")?;
            let x = b64.decode(x_b64).map_err(|_| "Invalid EC x".to_string())?;
            let y = b64.decode(y_b64).map_err(|_| "Invalid EC y".to_string())?;
            let mut sec1 = Vec::with_capacity(1 + x.len() + y.len());
            sec1.push(0x04);
            sec1.extend_from_slice(&x);
            sec1.extend_from_slice(&y);
            let vk = p256::ecdsa::VerifyingKey::from_sec1_bytes(&sec1)
                .map_err(|_| "Invalid EC public key".to_string())?;
            let sig = p256::ecdsa::Signature::from_slice(&sig_bytes)
                .or_else(|_| p256::ecdsa::Signature::from_der(&sig_bytes))
                .map_err(|_| "Malformed EC signature".to_string())?;
            vk.verify(signing_input.as_bytes(), &sig)
                .map_err(|_| "ID token ES256 signature verification failed".to_string())?;
        }
        other => return Err(format!("Unsupported ID token alg '{}'", other)),
    }

    let now_secs = chrono::Utc::now().timestamp();
    let exp = claims.get("exp").and_then(|v| v.as_i64()).unwrap_or(0);
    if exp <= now_secs - 30 {
        return Err("ID token has expired".to_string());
    }
    if !expected_iss.trim().is_empty() {
        let iss = claims.get("iss").and_then(|v| v.as_str()).unwrap_or("");
        if iss.trim_end_matches('/') != expected_iss.trim().trim_end_matches('/') {
            return Err("ID token issuer mismatch".to_string());
        }
    }
    let aud_ok = match claims.get("aud") {
        Some(serde_json::Value::String(s)) => s == expected_aud,
        Some(serde_json::Value::Array(arr)) => arr.iter().any(|a| a.as_str() == Some(expected_aud)),
        _ => false,
    };
    if !aud_ok {
        return Err("ID token audience mismatch".to_string());
    }
    if claims.get("nonce").and_then(|v| v.as_str()) != Some(expected_nonce) {
        return Err("ID token nonce mismatch".to_string());
    }
    Ok(claims)
}

pub(super) async fn oidc_callback_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(provider_id): Path<String>,
    Query(q): Query<OidcCallbackQuery>,
) -> Response {
    if let Some(err) = q.error {
        let desc = q.error_description.unwrap_or(err);
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": format!("OIDC error: {desc}"), "reason": "OIDC_ERROR" })),
        )
            .into_response();
    }

    let Some(state_val) = q.state else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Missing OIDC state" }))).into_response();
    };
    let Some(pending) = OIDC_STATE_CACHE.remove(&state_val) else {
        return (StatusCode::UNAUTHORIZED, Json(serde_json::json!({ "error": "Invalid or expired OIDC state" }))).into_response();
    };
    if !pending.provider_id.eq_ignore_ascii_case(&provider_id) {
        return (StatusCode::UNAUTHORIZED, Json(serde_json::json!({ "error": "Provider mismatch" }))).into_response();
    }
    let Some(code) = q.code.filter(|c| !c.trim().is_empty()) else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Missing authorization code" }))).into_response();
    };

    let Some(prov_raw) = load_enabled_provider(&engine, &pending.provider_id).await else {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "OIDC provider disabled" }))).into_response();
    };
    let Ok(prov) = resolve_discovery_endpoints(prov_raw).await else {
        return (StatusCode::BAD_GATEWAY, Json(serde_json::json!({ "error": "OIDC discovery failed" }))).into_response();
    };

    let mut form = vec![
        ("grant_type", "authorization_code".to_string()),
        ("code", code),
        ("redirect_uri", pending.redirect_uri.clone()),
        ("client_id", prov.client_id.clone()),
        ("code_verifier", pending.code_verifier.clone()),
    ];
    if !prov.client_secret.trim().is_empty() {
        form.push(("client_secret", prov.client_secret.clone()));
    }

    let token_res = match OIDC_HTTP_CLIENT
        .post(&prov.token_endpoint)
        .form(&form)
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            return (StatusCode::BAD_GATEWAY, Json(serde_json::json!({ "error": format!("OIDC token exchange error: {e}") }))).into_response();
        }
    };
    let token_json: serde_json::Value = match token_res.json().await {
        Ok(v) => v,
        Err(e) => {
            return (StatusCode::BAD_GATEWAY, Json(serde_json::json!({ "error": format!("Invalid OIDC token response: {e}") }))).into_response();
        }
    };
    let Some(id_token) = token_json.get("id_token").and_then(|v| v.as_str()) else {
        return (StatusCode::UNAUTHORIZED, Json(serde_json::json!({ "error": "OIDC provider did not return an id_token" }))).into_response();
    };

    let jwks: serde_json::Value = match OIDC_HTTP_CLIENT.get(&prov.jwks_uri).send().await {
        Ok(r) => r.json().await.unwrap_or(serde_json::Value::Null),
        Err(e) => {
            return (StatusCode::BAD_GATEWAY, Json(serde_json::json!({ "error": format!("JWKS fetch failed: {e}") }))).into_response();
        }
    };

    let claims = match verify_jwt_with_jwks(
        id_token,
        &jwks,
        &prov.issuer_url,
        &prov.client_id,
        &pending.nonce,
    ) {
        Ok(c) => c,
        Err(e) => {
            return (StatusCode::UNAUTHORIZED, Json(serde_json::json!({ "error": e, "reason": "OIDC_INVALID_ID_TOKEN" }))).into_response();
        }
    };

    let email = claims
        .get("email")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let full_name = claims
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(&email)
        .to_string();
    let subject = claims
        .get("sub")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let req_meta = crate::auth_guard::extract_request_meta(&headers);
    let tenant_id = if pending.tenant_id.is_nil() {
        crate::auth_guard::default_tenant(&engine).await
    } else {
        pending.tenant_id
    };
    let ctx = SessionContext {
        tenant_id,
        company_id: Uuid::nil(),
        user_id: Uuid::nil(),
        roles: vec!["SUPER".to_string()],
    };

    let mint = match crate::with_request_meta(req_meta.clone(), async {
        engine
            .execute_procedure_with(
                "AuthManager",
                "CompleteOidcLogin",
                serde_json::json!({
                    "providerId": prov.provider_id,
                    "email": email,
                    "fullName": full_name,
                    "subject": subject,
                    "ipAddress": req_meta.ip_address,
                    "userAgent": req_meta.user_agent,
                }),
                &ctx,
                std::collections::HashMap::new(),
            )
            .await
    })
    .await
    {
        Ok(r) => r.mutated_data,
        Err(e) => return AppError::from_runtime_error(&e).into_response(),
    };

    if !mint.get("authenticated").and_then(|v| v.as_bool()).unwrap_or(false) {
        let msg = mint
            .get("message")
            .or_else(|| mint.get("reason"))
            .and_then(|v| v.as_str())
            .unwrap_or("OIDC sign in failed");
        return (StatusCode::UNAUTHORIZED, Json(serde_json::json!({ "error": msg }))).into_response();
    }

    let token = mint.get("token").and_then(|v| v.as_str()).unwrap_or("");
    let mut resp = (StatusCode::FOUND, [(header::LOCATION, pending.redirect_to)]).into_response();
    if !token.is_empty() {
        if let Ok(hdr) = HeaderValue::from_str(&session_cookie(token)) {
            resp.headers_mut().insert(header::SET_COOKIE, hdr);
        }
    }
    resp
}
