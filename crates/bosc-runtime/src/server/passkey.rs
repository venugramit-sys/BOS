use super::*;
use base64::Engine as _;

#[derive(Deserialize)]
pub(super) struct PasskeyChallengeReq {
    pub username: Option<String>,
}

fn generate_webauthn_challenge() -> String {
    let mut bytes = [0u8; 32];
    bytes[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    bytes[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

pub(super) async fn passkey_challenge_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    node_config: Option<Extension<Arc<NodeConfig>>>,
    Json(body): Json<PasskeyChallengeReq>,
) -> Response {
    let req_meta = crate::auth_guard::extract_request_meta(&headers);
    let rl_key = format!("passkey_challenge:{}", req_meta.ip_address);
    if let Some(rl) = crate::auth_guard::rate_limit_exceeded(&engine, &rl_key, 20).await {
        return rl;
    }
    crate::auth_guard::rate_limit_record(&engine, &rl_key, 60).await;

    let username = body.username.unwrap_or_default().trim().to_string();
    let challenge_owner = if username.is_empty() {
        "*".to_string()
    } else {
        username.clone()
    };
    let challenge = generate_webauthn_challenge();
    engine.store_passkey_challenge(challenge.clone(), challenge_owner).await;

    let pool = engine.pool().await;
    let allow_credentials: Vec<serde_json::Value> = if !username.is_empty() {
        match sqlx::query_scalar::<_, String>(
            r#"SELECT credential_id FROM "user_passkey" WHERE LOWER(username) = LOWER($1) LIMIT 16"#,
        )
        .bind(&username)
        .fetch_all(&pool)
        .await
        {
            Ok(ids) => ids
                .into_iter()
                .map(|id| serde_json::json!({ "type": "public-key", "id": id }))
                .collect(),
            Err(e) => {
                tracing::warn!(error = %e, "passkey challenge credential lookup failed");
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({
                        "error": "Failed to load passkey credentials",
                        "reason": "PASSKEY_CHALLENGE_FAILED"
                    })),
                )
                    .into_response();
            }
        }
    } else {
        Vec::new()
    };

    let uv = node_config
        .as_ref()
        .map(|Extension(c)| {
            if c.security.passkey_uv_required() {
                "required"
            } else {
                "preferred"
            }
        })
        .unwrap_or("required");

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "challenge": challenge,
            "timeout": 60000,
            "userVerification": uv,
            "allowCredentials": allow_credentials
        })),
    )
        .into_response()
}

#[derive(Deserialize)]
pub(super) struct PasskeyLoginReq {
    pub credential_id: Option<String>,
    pub challenge: Option<String>,
    #[allow(dead_code)]
    pub username: Option<String>,
    pub client_data_json: Option<String>,
    pub authenticator_data: Option<String>,
    pub signature: Option<String>,
}

fn b64url_decode(input: &str) -> Result<Vec<u8>, ()> {
    let mut s = input.trim().replace('-', "+").replace('_', "/");
    while s.len() % 4 != 0 {
        s.push('=');
    }
    fn dec(c: u8) -> Result<u8, ()> {
        match c {
            b'A'..=b'Z' => Ok(c - b'A'),
            b'a'..=b'z' => Ok(c - b'a' + 26),
            b'0'..=b'9' => Ok(c - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(()),
        }
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    let mut i = 0;
    while i + 4 <= bytes.len() {
        if bytes[i] == b'=' {
            break;
        }
        let a = dec(bytes[i])?;
        let b = dec(bytes[i + 1])?;
        let c_pad = bytes[i + 2] == b'=';
        let d_pad = bytes[i + 3] == b'=';
        let c = if c_pad { 0 } else { dec(bytes[i + 2])? };
        let d = if d_pad { 0 } else { dec(bytes[i + 3])? };
        out.push((a << 2) | (b >> 4));
        if !c_pad {
            out.push((b << 4) | (c >> 2));
        }
        if !d_pad {
            out.push((c << 6) | d);
        }
        i += 4;
    }
    Ok(out)
}

/// Verify a WebAuthn assertion (ES256). Returns the authenticator sign counter.
#[cfg(test)]
pub(super) fn verify_webauthn_assertion(
    public_key_b64: &str,
    client_data_b64: &str,
    auth_data_b64: &str,
    signature_b64: &str,
    expected_challenge: &str,
) -> Result<u32, &'static str> {
    verify_webauthn_assertion_with_policy(
        public_key_b64,
        client_data_b64,
        auth_data_b64,
        signature_b64,
        expected_challenge,
        None,
        &[],
    )
}

/// Verify a WebAuthn assertion (ES256) with optional RP ID hash and allowed-origin policy.
#[cfg(test)]
pub(super) fn verify_webauthn_assertion_with_policy(
    public_key_b64: &str,
    client_data_b64: &str,
    auth_data_b64: &str,
    signature_b64: &str,
    expected_challenge: &str,
    expected_rp_id: Option<&str>,
    allowed_origins: &[String],
) -> Result<u32, &'static str> {
    verify_webauthn_assertion_with_alg(
        public_key_b64,
        -7,
        client_data_b64,
        auth_data_b64,
        signature_b64,
        expected_challenge,
        expected_rp_id,
        allowed_origins,
    )
}

/// Verify a WebAuthn assertion supporting ES256 (-7), EdDSA (-8), and RS256 (-257).
#[allow(clippy::too_many_arguments)]
pub(super) fn verify_webauthn_assertion_with_alg(
    public_key_b64: &str,
    cose_alg: i32,
    client_data_b64: &str,
    auth_data_b64: &str,
    signature_b64: &str,
    expected_challenge: &str,
    expected_rp_id: Option<&str>,
    allowed_origins: &[String],
) -> Result<u32, &'static str> {
    use sha2::{Digest, Sha256};

    if client_data_b64.is_empty() || auth_data_b64.is_empty() || signature_b64.is_empty() {
        return Err("SIGNATURE_INVALID");
    }
    let client_data = b64url_decode(client_data_b64).map_err(|_| "SIGNATURE_INVALID")?;
    let client_json: serde_json::Value =
        serde_json::from_slice(&client_data).map_err(|_| "SIGNATURE_INVALID")?;
    if client_json.get("type").and_then(|v| v.as_str()) != Some("webauthn.get") {
        return Err("SIGNATURE_INVALID");
    }
    if client_json.get("challenge").and_then(|v| v.as_str()) != Some(expected_challenge) {
        return Err("SIGNATURE_INVALID");
    }
    if !allowed_origins.is_empty() {
        let origin_matched = client_json
            .get("origin")
            .and_then(|v| v.as_str())
            .map(|o| {
                let norm = o.trim().trim_end_matches('/');
                allowed_origins
                    .iter()
                    .any(|allowed| allowed.trim().trim_end_matches('/').eq_ignore_ascii_case(norm))
            })
            .unwrap_or(false);
        if !origin_matched {
            return Err("SIGNATURE_INVALID");
        }
    } else if let Some(origin_val) = client_json.get("origin") {
        let valid_origin = origin_val
            .as_str()
            .map(|o| {
                let s = o.trim();
                (s.starts_with("https://") && s.len() > "https://".len())
                    || (s.starts_with("http://") && s.len() > "http://".len())
            })
            .unwrap_or(false);
        if !valid_origin {
            return Err("SIGNATURE_INVALID");
        }
    }
    let auth_data = b64url_decode(auth_data_b64).map_err(|_| "SIGNATURE_INVALID")?;
    if auth_data.len() < 37 {
        return Err("SIGNATURE_INVALID");
    }
    if let Some(rp_id) = expected_rp_id.map(str::trim).filter(|s| !s.is_empty()) {
        let expected_rp_hash = Sha256::digest(rp_id.as_bytes());
        if expected_rp_hash.as_slice() != &auth_data[0..32] {
            return Err("SIGNATURE_INVALID");
        }
    }
    // Enforce WebAuthn UP (User Present, bit 0) and UV (User Verified, bit 2).
    if (auth_data[32] & 0x01) == 0 {
        return Err("USER_NOT_PRESENT");
    }
    if (auth_data[32] & 0x04) == 0 {
        return Err("USER_NOT_VERIFIED");
    }
    let sign_count = u32::from_be_bytes([auth_data[33], auth_data[34], auth_data[35], auth_data[36]]);
    let client_hash = Sha256::digest(&client_data);
    let mut signed = auth_data;
    signed.extend_from_slice(&client_hash);

    let pk = b64url_decode(public_key_b64).map_err(|_| "SIGNATURE_INVALID")?;
    let sig = b64url_decode(signature_b64).map_err(|_| "SIGNATURE_INVALID")?;

    match cose_alg {
        -8 => {
            use ed25519_dalek::{Signature, Verifier, VerifyingKey};
            let raw_pk: [u8; 32] = if pk.len() == 32 {
                pk.as_slice().try_into().map_err(|_| "SIGNATURE_INVALID")?
            } else if pk.len() > 32 {
                pk[pk.len() - 32..].try_into().map_err(|_| "SIGNATURE_INVALID")?
            } else {
                return Err("SIGNATURE_INVALID");
            };
            let key = VerifyingKey::from_bytes(&raw_pk).map_err(|_| "SIGNATURE_INVALID")?;
            let signature = Signature::from_slice(&sig).map_err(|_| "SIGNATURE_INVALID")?;
            key.verify(&signed, &signature).map_err(|_| "SIGNATURE_INVALID")?;
        }
        -257 => {
            use rsa::pkcs1::DecodeRsaPublicKey;
            use rsa::pkcs8::DecodePublicKey;
            use rsa::signature::Verifier;
            let rsa_pk = rsa::RsaPublicKey::from_public_key_der(&pk)
                .or_else(|_| rsa::RsaPublicKey::from_pkcs1_der(&pk))
                .map_err(|_| "SIGNATURE_INVALID")?;
            let verifying_key = rsa::pkcs1v15::VerifyingKey::<Sha256>::new(rsa_pk);
            let signature =
                rsa::pkcs1v15::Signature::try_from(sig.as_slice()).map_err(|_| "SIGNATURE_INVALID")?;
            verifying_key.verify(&signed, &signature).map_err(|_| "SIGNATURE_INVALID")?;
        }
        _ => {
            use p256::ecdsa::signature::Verifier;
            let sec1_slice: &[u8] = if pk.len() == 65 && pk[0] == 0x04 {
                &pk
            } else if pk.len() > 65 && pk[pk.len() - 65] == 0x04 {
                &pk[pk.len() - 65..]
            } else {
                &pk
            };
            let key =
                p256::ecdsa::VerifyingKey::from_sec1_bytes(sec1_slice).map_err(|_| "SIGNATURE_INVALID")?;
            let signature = p256::ecdsa::Signature::from_der(&sig)
                .or_else(|_| p256::ecdsa::Signature::from_slice(&sig))
                .map_err(|_| "SIGNATURE_INVALID")?;
            key.verify(&signed, &signature).map_err(|_| "SIGNATURE_INVALID")?;
        }
    }

    Ok(sign_count)
}

fn accept_sign_count(credential_id: &str, sign_count: u32) -> bool {
    use std::sync::OnceLock;
    static COUNTS: OnceLock<dashmap::DashMap<String, u32>> = OnceLock::new();
    let counts = COUNTS.get_or_init(dashmap::DashMap::new);
    let prev = counts.get(credential_id).map(|c| *c).unwrap_or(0);
    if sign_count == 0 {
        return prev == 0;
    }
    if sign_count <= prev {
        return false;
    }
    counts.insert(credential_id.to_string(), sign_count);
    true
}

pub(super) async fn passkey_login_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    node_config: Option<Extension<Arc<NodeConfig>>>,
    Json(body): Json<PasskeyLoginReq>,
) -> Response {
    let req_meta = crate::auth_guard::extract_request_meta(&headers);
    let rl_key = format!("passkey_login:{}", req_meta.ip_address);
    if let Some(rl) = crate::auth_guard::rate_limit_exceeded(&engine, &rl_key, 10).await {
        return rl;
    }

    let challenge = match body.challenge {
        Some(c) if !c.is_empty() => c,
        _ => {
            crate::auth_guard::rate_limit_record(&engine, &rl_key, 60).await;
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({
                    "error": "Missing challenge",
                    "reason": "INVALID_CHALLENGE"
                })),
            )
                .into_response();
        }
    };

    let stored_username = match engine.consume_passkey_challenge(&challenge).await {
        Some(u) => u,
        None => {
            crate::auth_guard::rate_limit_record(&engine, &rl_key, 60).await;
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({
                    "error": "Invalid or expired challenge",
                    "reason": "INVALID_CHALLENGE"
                })),
            )
                .into_response();
        }
    };

    let cred_id = match body.credential_id {
        Some(id) if !id.is_empty() => id,
        _ => {
            crate::auth_guard::rate_limit_record(&engine, &rl_key, 60).await;
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({
                    "error": "Missing credential ID",
                    "reason": "PASSKEY_NOT_FOUND"
                })),
            )
                .into_response();
        }
    };

    let pool = if engine.has_owner_pool().await {
        engine.get_owner_pool().await
    } else {
        engine.pool().await
    };

    // Prefer user_passkey table; fallback to _bos_passkeys for compatibility
    let mut from_bos_table = false;
    let row: Option<(String, String, i32, i64)> = match sqlx::query_as::<_, (String, String, i32, i64)>(
        r#"SELECT username, public_key_spki, COALESCE(cose_alg, -7), COALESCE(sign_count, 0) FROM "user_passkey" WHERE credential_id = $1 LIMIT 1"#,
    )
    .bind(&cred_id)
    .fetch_optional(&pool)
    .await
    {
        Ok(Some(r)) => {
            from_bos_table = true;
            Some(r)
        }
        _ => sqlx::query_as::<_, (String, String, i64)>(
            r#"SELECT username, public_key, COALESCE(sign_count, 0) FROM "_bos_passkeys" WHERE credential_id = $1 LIMIT 1"#,
        )
        .bind(&cred_id)
        .fetch_optional(&pool)
        .await
        .ok()
        .flatten()
        .map(|(u, pk, sc)| (u, pk, -7, sc)),
    };

    match row {
        Some((user, pubkey, cose_alg, stored_sign_count)) => {
            let trimmed_chal_user = stored_username.trim();
            if !trimmed_chal_user.is_empty()
                && trimmed_chal_user != "*"
                && !trimmed_chal_user.eq_ignore_ascii_case(&user)
            {
                crate::auth_guard::rate_limit_record(&engine, &rl_key, 60).await;
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({
                        "error": "Passkey challenge does not match credential user",
                        "reason": "INVALID_CHALLENGE"
                    })),
                )
                    .into_response();
            }
            let cfg_rp_id = node_config
                .as_ref()
                .and_then(|Extension(c)| c.security.webauthn_rp_id.clone())
                .or_else(|| {
                    std::env::var("BOS_WEBAUTHN_RP_ID")
                        .ok()
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                });
            let cfg_origins = node_config
                .as_ref()
                .map(|Extension(c)| c.security.webauthn_allowed_origins.clone())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| {
                    std::env::var("BOS_WEBAUTHN_ALLOWED_ORIGINS")
                        .map(|s| {
                            s.split(',')
                                .map(|o| o.trim().to_string())
                                .filter(|o| !o.is_empty())
                                .collect()
                        })
                        .unwrap_or_default()
                });
            let sign_count = match verify_webauthn_assertion_with_alg(
                &pubkey,
                cose_alg,
                body.client_data_json.as_deref().unwrap_or(""),
                body.authenticator_data.as_deref().unwrap_or(""),
                body.signature.as_deref().unwrap_or(""),
                &challenge,
                cfg_rp_id.as_deref(),
                &cfg_origins,
            ) {
                Ok(count) => count,
                Err(reason) => {
                    crate::auth_guard::rate_limit_record(&engine, &rl_key, 60).await;
                    return (
                        StatusCode::UNAUTHORIZED,
                        Json(serde_json::json!({
                            "error": "Passkey signature was not accepted",
                            "reason": reason
                        })),
                    )
                        .into_response();
                }
            };
            let db_counter_ok = if sign_count == 0 {
                stored_sign_count == 0
            } else {
                (sign_count as i64) > stored_sign_count
            };
            if !db_counter_ok || !accept_sign_count(&cred_id, sign_count) {
                crate::auth_guard::rate_limit_record(&engine, &rl_key, 60).await;
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({
                        "error": "Passkey counter replay",
                        "reason": "SIGN_COUNT"
                    })),
                )
                    .into_response();
            }
            if sign_count > 0 {
                let update_res = if from_bos_table {
                    sqlx::query(
                        r#"UPDATE "user_passkey" SET sign_count = $1, last_used_at = NOW() WHERE credential_id = $2 AND COALESCE(sign_count, 0) < $1"#,
                    )
                    .bind(sign_count as i64)
                    .bind(&cred_id)
                    .execute(&pool)
                    .await
                } else {
                    sqlx::query(
                        r#"UPDATE "_bos_passkeys" SET sign_count = $1 WHERE credential_id = $2 AND COALESCE(sign_count, 0) < $1"#,
                    )
                    .bind(sign_count as i64)
                    .bind(&cred_id)
                    .execute(&pool)
                    .await
                };
                if let Err(e) = update_res {
                    tracing::warn!("Failed to persist WebAuthn sign_count update: {e}");
                    crate::auth_guard::rate_limit_record(&engine, &rl_key, 60).await;
                    return (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(serde_json::json!({
                            "error": "Passkey counter could not be persisted",
                            "reason": "SIGN_COUNT_STORE_FAILED"
                        })),
                    )
                        .into_response();
                }
            }
            let lookup_tenant = crate::auth_guard::resolve_tenant_for_identifier(
                &engine,
                Some(user.as_str()),
            )
            .await;
            let lookup_ctx = SessionContext {
                tenant_id: lookup_tenant,
                company_id: Uuid::nil(),
                user_id: Uuid::nil(),
                roles: vec!["SUPER".to_string()],
            };
            let proc_name = if from_bos_table {
                "CompletePasskeyLogin"
            } else {
                "PasskeyAuthenticate"
            };
            let mint = match crate::with_request_meta(req_meta.clone(), async {
                engine
                    .execute_procedure_with(
                        "AuthManager",
                        proc_name,
                        serde_json::json!({
                            "credentialId": cred_id,
                            "username": user,
                            "signCount": sign_count,
                            "ipAddress": req_meta.ip_address,
                            "userAgent": req_meta.user_agent,
                            "assertionVerified": true
                        }),
                        &lookup_ctx,
                        std::collections::HashMap::new(),
                    )
                    .await
            })
            .await
            {
                Ok(r) => r.mutated_data,
                Err(e) => {
                    tracing::warn!("{proc_name} failed after WebAuthn verify: {}", e);
                    return (
                        StatusCode::UNAUTHORIZED,
                        Json(serde_json::json!({
                            "error": "Passkey login could not create a session",
                            "reason": "SESSION_CREATE_FAILED"
                        })),
                    )
                        .into_response();
                }
            };
            if !mint
                .get("authenticated")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                let reason = mint
                    .get("reason")
                    .and_then(|v| v.as_str())
                    .unwrap_or("PASSKEY_AUTH_FAILED");
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({
                        "error": "Passkey authentication failed",
                        "reason": reason
                    })),
                )
                    .into_response();
            }
            let token = mint
                .get("token")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if token.is_empty() {
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({
                        "error": "Passkey login missing session token",
                        "reason": "SESSION_CREATE_FAILED"
                    })),
                )
                    .into_response();
            }
            crate::auth_guard::rate_limit_clear(&engine, &rl_key).await;
            let roles = mint
                .get("roles")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|r| r.as_str().map(|s| s.to_string()))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_else(|| vec!["User".to_string()]);
            let user_id = mint
                .get("userId")
                .or_else(|| mint.get("user_id"))
                .and_then(|v| v.as_str())
                .and_then(|s| Uuid::parse_str(s).ok())
                .unwrap_or_else(Uuid::nil);
            let mut tenant_id = mint
                .get("tenantId")
                .or_else(|| mint.get("tenant_id"))
                .and_then(|v| v.as_str())
                .and_then(|s| Uuid::parse_str(s).ok())
                .unwrap_or_else(Uuid::nil);
            if tenant_id.is_nil() {
                tenant_id = lookup_tenant;
            }
            let company_id = mint
                .get("companyId")
                .or_else(|| mint.get("company_id"))
                .and_then(|v| v.as_str())
                .and_then(|s| Uuid::parse_str(s).ok())
                .unwrap_or_else(Uuid::nil);
            let uname = mint
                .get("username")
                .and_then(|v| v.as_str())
                .unwrap_or(&user)
                .to_string();
            engine.cache_session(
                token.clone(),
                SessionContext {
                    tenant_id,
                    company_id,
                    user_id,
                    roles: roles.clone(),
                },
                5,
            );
            let mut resp = (
                StatusCode::OK,
                Json(serde_json::json!({
                    "authenticated": true,
                    "token": token,
                    "user": {
                        "id": uname,
                        "userId": user_id,
                        "username": uname,
                        "name": mint.get("fullName").and_then(|v| v.as_str()).unwrap_or(&uname),
                        "email": mint.get("email").and_then(|v| v.as_str()).unwrap_or(""),
                        "roles": roles,
                        "authorizedCompanies": mint.get("authorizedCompanies").cloned().unwrap_or_else(|| serde_json::json!([]))
                    },
                    "companies": mint.get("authorizedCompanies").cloned().unwrap_or_else(|| serde_json::json!([])),
                    "activeCompany": mint.get("defaultCompany").and_then(|v| v.as_str()).unwrap_or("MAIN"),
                    "expiresAt": mint.get("expiresAt")
                })),
            )
                .into_response();
            if let Ok(hdr) = HeaderValue::from_str(&session_cookie(&token)) {
                resp.headers_mut().insert(axum::http::header::SET_COOKIE, hdr);
            }
            resp
        }
        None => {
            crate::auth_guard::rate_limit_record(&engine, &rl_key, 60).await;
            (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({
                    "error": "Passkey not found",
                    "reason": "PASSKEY_NOT_FOUND"
                })),
            )
                .into_response()
        }
    }
}

pub(super) async fn passkey_register_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(body): Json<serde_json::Value>,
) -> Response {
    let ctx = match crate::auth_guard::resolve_session(&engine, &headers).await {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let cred = body
        .get("credential_id")
        .or_else(|| body.get("credentialId"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let pk = body
        .get("public_key")
        .or_else(|| body.get("publicKey"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if cred.is_empty() || pk.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "credential_id and public_key are required",
                "reason": "PASSKEY_INVALID_PARAMS"
            })),
        )
            .into_response();
    }

    let cd_b64 = body
        .get("client_data_json")
        .or_else(|| body.get("clientDataJSON"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let expected_ch = body
        .get("challenge")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if cd_b64.is_empty() || expected_ch.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "client_data_json and challenge are required for passkey registration",
                "reason": "INVALID_CHALLENGE"
            })),
        )
            .into_response();
    }
    let Ok(cd_bytes) = b64url_decode(cd_b64) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Invalid clientDataJSON encoding", "reason": "INVALID_CLIENT_DATA" })),
        )
            .into_response();
    };
    let Ok(cd_json) = serde_json::from_slice::<serde_json::Value>(&cd_bytes) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Invalid clientDataJSON payload", "reason": "INVALID_CLIENT_DATA" })),
        )
            .into_response();
    };
    if cd_json.get("type").and_then(|v| v.as_str()) != Some("webauthn.create")
        || cd_json.get("challenge").and_then(|v| v.as_str()) != Some(expected_ch)
        || engine.consume_passkey_challenge(expected_ch).await.is_none()
    {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Passkey registration challenge verification failed", "reason": "INVALID_CHALLENGE" })),
        )
            .into_response();
    }

    let cose_alg = body
        .get("cose_alg")
        .or_else(|| body.get("coseAlg"))
        .and_then(|v| v.as_i64())
        .unwrap_or(-7) as i32;
    let device_name = body
        .get("device_name")
        .or_else(|| body.get("deviceName"))
        .and_then(|v| v.as_str())
        .unwrap_or("Security Key / Passkey")
        .to_string();
    let transports = body
        .get("transports")
        .and_then(|v| v.as_str())
        .unwrap_or("internal")
        .to_string();

    let pool = engine.pool().await;
    let session_username = sqlx::query_scalar::<_, String>(
        r#"SELECT username FROM "user" WHERE _id = $1 LIMIT 1"#,
    )
    .bind(ctx.user_id)
    .fetch_optional(&pool)
    .await
    .ok()
    .flatten()
    .or_else(|| {
        body.get("username")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    })
    .unwrap_or_else(|| "user".to_string());

    let mut tx = match pool.begin().await {
        Ok(t) => t,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": "Database error" })),
            )
                .into_response();
        }
    };
    if let Err(e) = engine.apply_isolation_context(&mut tx, &ctx).await {
        tracing::warn!(error = %e, "passkey register isolation failed");
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({
                "error": "Failed to prepare passkey registration transaction",
                "reason": "PASSKEY_STORE_FAILED"
            })),
        )
            .into_response();
    }

    if let Err(e) = sqlx::query(
        r#"INSERT INTO "_bos_passkeys" (credential_id, username, public_key, sign_count)
           VALUES ($1, $2, $3, 0)
           ON CONFLICT (credential_id) DO UPDATE SET public_key = EXCLUDED.public_key, sign_count = 0"#,
    )
    .bind(cred)
    .bind(&session_username)
    .bind(pk)
    .execute(&mut *tx)
    .await
    {
        tracing::warn!(error = %e, "passkey register _bos_passkeys insert failed");
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({
                "error": "Passkey was not stored",
                "reason": "PASSKEY_STORE_FAILED"
            })),
        )
            .into_response();
    }

    if let Err(e) = sqlx::query(
        r#"
        INSERT INTO "user_passkey" (
            "_id", "_tenant_id", "credential_id", "user_id", "username",
            "public_key_spki", "cose_alg", "sign_count", "transports", "device_name",
            "backed_up", "created_at", "_created_at", "_updated_at"
        )
        VALUES (
            gen_random_uuid(), $1, $2, $3, $4,
            $5, $6, 0, $7, $8,
            false, NOW(), NOW(), NOW()
        )
        ON CONFLICT ("credential_id") DO UPDATE
        SET "public_key_spki" = EXCLUDED."public_key_spki",
            "cose_alg" = EXCLUDED."cose_alg",
            "device_name" = EXCLUDED."device_name",
            "_updated_at" = NOW()
        "#,
    )
    .bind(ctx.tenant_id)
    .bind(cred)
    .bind(ctx.user_id)
    .bind(&session_username)
    .bind(pk)
    .bind(cose_alg)
    .bind(&transports)
    .bind(&device_name)
    .execute(&mut *tx)
    .await
    {
        tracing::warn!(error = %e, "passkey register user_passkey insert failed");
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({
                "error": "Passkey was not stored",
                "reason": "PASSKEY_STORE_FAILED"
            })),
        )
            .into_response();
    }

    if let Err(e) = sqlx::query(
        r#"
        INSERT INTO "security_audit_log" ("id", "_id", "_tenant_id", "username", "action", "auth_method", "details", "is_success", "_created_at", "_updated_at")
        VALUES (gen_random_uuid(), gen_random_uuid(), $1, $2, 'PasskeyRegistered', 'passkey', $3, true, NOW(), NOW())
        "#,
    )
    .bind(ctx.tenant_id)
    .bind(&session_username)
    .bind(format!("Registered passkey device '{}'.", device_name))
    .execute(&mut *tx)
    .await
    {
        tracing::warn!(error = %e, "passkey register audit insert failed");
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({
                "error": "Passkey was not stored",
                "reason": "PASSKEY_STORE_FAILED"
            })),
        )
            .into_response();
    }

    match tx.commit().await {
        Ok(_) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "registered": true,
                "credentialId": cred,
                "deviceName": device_name
            })),
        )
            .into_response(),
        Err(e) => {
            tracing::warn!(error = %e, "passkey register commit failed");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({
                    "error": "Passkey was not stored",
                    "reason": "PASSKEY_STORE_FAILED"
                })),
            )
                .into_response()
        }
    }
}

pub(super) async fn passkey_list_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
) -> Response {
    let ctx = match crate::auth_guard::resolve_session(&engine, &headers).await {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let pool = engine.pool().await;
    let mut tx = match pool.begin().await {
        Ok(t) => t,
        Err(_) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": "Database error" }))).into_response();
        }
    };
    if let Err(e) = engine.apply_isolation_context(&mut tx, &ctx).await {
        tracing::warn!(error = %e, "passkey list isolation failed");
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "Failed to list passkeys", "reason": "PASSKEY_LIST_FAILED" })),
        )
            .into_response();
    }
    let rows = match sqlx::query_as::<_, (String, String, i32, i32, Option<String>, Option<chrono::DateTime<chrono::Utc>>, Option<chrono::DateTime<chrono::Utc>>)>(
        r#"
        SELECT credential_id, COALESCE(device_name, 'Passkey'), COALESCE(cose_alg, -7), COALESCE(sign_count, 0), transports, created_at, last_used_at
        FROM "user_passkey"
        WHERE user_id = $1
        ORDER BY created_at DESC
        "#,
    )
    .bind(ctx.user_id)
    .fetch_all(&mut *tx)
    .await
    {
        Ok(rows) => rows
            .into_iter()
            .map(|(cid, name, alg, sc, tr, ca, lua)| {
                serde_json::json!({
                    "credentialId": cid,
                    "deviceName": name,
                    "coseAlg": alg,
                    "signCount": sc,
                    "transports": tr.unwrap_or_default(),
                    "createdAt": ca.map(|t| t.to_rfc3339()),
                    "lastUsedAt": lua.map(|t| t.to_rfc3339())
                })
            })
            .collect::<Vec<_>>(),
        Err(e) => {
            tracing::warn!(error = %e, "passkey list query failed");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": "Failed to list passkeys", "reason": "PASSKEY_LIST_FAILED" })),
            )
                .into_response();
        }
    };
    if let Err(e) = tx.commit().await {
        tracing::warn!(error = %e, "passkey list commit failed");
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "Failed to list passkeys", "reason": "PASSKEY_LIST_FAILED" })),
        )
            .into_response();
    }
    (StatusCode::OK, Json(serde_json::json!({ "passkeys": rows }))).into_response()
}

pub(super) async fn passkey_delete_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(cred_id): Path<String>,
) -> Response {
    let ctx = match crate::auth_guard::resolve_session(&engine, &headers).await {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let pool = engine.pool().await;
    let mut tx = match pool.begin().await {
        Ok(t) => t,
        Err(_) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": "Database error" }))).into_response();
        }
    };
    if let Err(e) = engine.apply_isolation_context(&mut tx, &ctx).await {
        tracing::warn!(error = %e, "passkey delete isolation failed");
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "Failed to delete passkey", "reason": "PASSKEY_DELETE_FAILED" })),
        )
            .into_response();
    }
    let res = match sqlx::query(
        r#"DELETE FROM "user_passkey" WHERE credential_id = $1 AND user_id = $2"#,
    )
    .bind(&cred_id)
    .bind(ctx.user_id)
    .execute(&mut *tx)
    .await
    {
        Ok(done) => done,
        Err(e) => {
            tracing::warn!(error = %e, "passkey delete user_passkey failed");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": "Failed to delete passkey", "reason": "PASSKEY_DELETE_FAILED" })),
            )
                .into_response();
        }
    };
    if let Err(e) = sqlx::query(r#"DELETE FROM "_bos_passkeys" WHERE credential_id = $1"#)
        .bind(&cred_id)
        .execute(&mut *tx)
        .await
    {
        tracing::warn!(error = %e, "passkey delete _bos_passkeys failed");
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "Failed to delete passkey", "reason": "PASSKEY_DELETE_FAILED" })),
        )
            .into_response();
    }
    if let Err(e) = tx.commit().await {
        tracing::warn!(error = %e, "passkey delete commit failed");
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "Failed to delete passkey", "reason": "PASSKEY_DELETE_FAILED" })),
        )
            .into_response();
    }
    if res.rows_affected() > 0 {
        (StatusCode::OK, Json(serde_json::json!({ "deleted": true }))).into_response()
    } else {
        (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Passkey not found." })),
        )
            .into_response()
    }
}
