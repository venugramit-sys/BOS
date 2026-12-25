use super::*;

pub(super) async fn health_live() -> Response {
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "status": "alive",
            "live": true,
            "service": "BOS Core Engine Live API Server",
            "version": env!("CARGO_PKG_VERSION")
        })),
    )
        .into_response()
}

fn page_service_health(svc: Option<Arc<crate::page_artifacts::PageService>>) -> serde_json::Value {
    match svc {
        None => serde_json::json!({ "status": "disabled" }),
        Some(s) => {
            let ready = s.manifest().is_some();
            let err = s.compiler_error();
            let compiles = s.compile_count();
            let status = if err.is_some() {
                "degraded"
            } else if ready {
                "ready"
            } else {
                "loading"
            };
            let mut obj = serde_json::json!({
                "status": status,
                "compile_count": compiles
            });
            if let Some(msg) = err {
                if let Some(map) = obj.as_object_mut() {
                    map.insert(
                        "compiler_error".to_string(),
                        serde_json::Value::String(msg.to_string()),
                    );
                }
            }
            obj
        }
    }
}

pub(super) async fn health_check(Extension(engine): Extension<Arc<BosEngine>>) -> Response {
    let pool = engine.pool().await;
    let pg_caps = engine.pg_capabilities().await;
    let pages = page_service_health(engine.page_service());
    match sqlx::query("SELECT 1").execute(&pool).await {
        Ok(_) => {
            // Hybrid NAS readiness: surface job-queue depth and expired leases (non-fatal for /ready).
            let job_pending = sqlx::query_scalar::<_, i64>(
                r#"SELECT COUNT(*)::bigint FROM "_bos_job_queue" WHERE "status" IN ('pending','queued','running')"#,
            )
            .fetch_one(&pool)
            .await
            .unwrap_or(0);
            let expired_leases = sqlx::query_scalar::<_, i64>(
                r#"SELECT COUNT(*)::bigint FROM "_bos_job_queue"
                   WHERE "status" = 'running'
                     AND "lease_until" IS NOT NULL
                     AND "lease_until" < NOW()"#,
            )
            .fetch_one(&pool)
            .await
            .unwrap_or(0);
            let nas = serde_json::json!({
                "job_pending_or_running": job_pending,
                "expired_leases": expired_leases,
                "lease_lag_ok": expired_leases == 0
            });
            (
                StatusCode::OK,
                Json(serde_json::json!({
                    "status": "ready",
                    "database": "up",
                    "pg_capabilities": pg_caps.summary(),
                    "pages": pages,
                    "nas": nas,
                    "ready_for_invites": expired_leases == 0,
                    "service": "BOS Core Engine Live API Server",
                    "version": env!("CARGO_PKG_VERSION")
                })),
            )
                .into_response()
        }
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({
                "status": "unhealthy",
                "database": "down",
                "pages": pages,
                "code": "DATABASE_UNAVAILABLE",
                "ready_for_invites": false,
                "service": "BOS Core Engine Live API Server",
                "version": env!("CARGO_PKG_VERSION")
            })),
        )
            .into_response(),
    }
}

pub(super) async fn auth_status(Extension(engine): Extension<Arc<BosEngine>>) -> Response {
    let sys_status =
        engine
            .get_system_status()
            .await
            .unwrap_or(crate::meta_manager::SystemProvisionStatus {
                is_provisioned: false,
                kernel_version: None,
                schema_version: None,
                status: None,
                storage_strategy: None,
                provisioned_at: None,
                meta_objects_count: 0,
                tenants_count: 0,
                companies_count: 0,
            });
    let active_db = engine.active_db_name().await;
    // A provisioned node with no users or roles cannot be signed into: it still needs setup.
    let identity = crate::auth_guard::identity_state(&engine).await;
    let needs_bootstrap = sys_status.is_provisioned && identity.needs_bootstrap();
    let needs_setup = !sys_status.is_provisioned || needs_bootstrap;

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "isProvisioned": sys_status.is_provisioned,
            "needsSetup": needs_setup,
            "needsBootstrap": needs_bootstrap,
            "usersCount": identity.users,
            "rolesCount": identity.roles,
            "activeDatabase": active_db,
            "storageStrategy": sys_status.storage_strategy.unwrap_or_else(|| "shared_rls".to_string()),
            "metaObjectsCount": sys_status.meta_objects_count,
            "tenantsCount": sys_status.tenants_count,
            "companiesCount": sys_status.companies_count
        })),
    )
        .into_response()
}

/// Public first-run probe. Once tenants and initial users exist the payload is sealed.
pub(super) async fn setup_status_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
) -> Response {
    if workspace_is_sealed(&engine).await {
        return (
            StatusCode::OK,
            Json(serde_json::json!({
                "sealed": true,
                "needsSetup": false,
                "needsBootstrap": false,
                "isProvisioned": true,
                "tokenRequired": false,
                "tokenValid": false
            })),
        )
            .into_response();
    }
    let sys_status = engine
        .get_system_status()
        .await
        .unwrap_or(crate::meta_manager::SystemProvisionStatus {
            is_provisioned: false,
            kernel_version: None,
            schema_version: None,
            status: None,
            storage_strategy: None,
            provisioned_at: None,
            meta_objects_count: 0,
            tenants_count: 0,
            companies_count: 0,
        });
    let identity = crate::auth_guard::identity_state(&engine).await;
    engine.hydrate_setup_guard_from_db().await;
    let token_required = engine.setup_guard().requires_token();
    let provided_token = headers
        .get("x-bos-setup-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim();
    let token_valid = if token_required {
        engine.setup_guard().verify(provided_token)
    } else {
        true
    };
    let email = engine.email_config();
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "sealed": false,
            "isProvisioned": sys_status.is_provisioned,
            "needsSetup": true,
            "needsBootstrap": true,
            "tokenRequired": token_required,
            "tokenValid": token_valid,
            "usersCount": identity.users,
            "rolesCount": identity.roles,
            "activeDatabase": engine.active_db_name().await,
            "storageStrategy": sys_status.storage_strategy.unwrap_or_else(|| "shared_rls".to_string()),
            "metaObjectsCount": sys_status.meta_objects_count,
            "tenantsCount": sys_status.tenants_count,
            "companiesCount": sys_status.companies_count,
            "emailDefaults": {
                "connector": email.connector,
                "fromName": email.from_name,
                "fromEmail": email.from_email,
                "smtpHost": email.smtp_host,
                "smtpPort": email.smtp_port,
                "smtpTlsMode": email.smtp_tls_mode,
                "smtpUsername": email.smtp_username,
                "publicBaseUrl": email.public_base_url,
                "apiEndpoint": email.api_endpoint,
                "enabled": email.enabled
            }
        })),
    )
        .into_response()
}

pub(super) async fn auth_config_get_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    node_config: Option<Extension<Arc<NodeConfig>>>,
) -> Response {
    let default_tid = crate::auth_guard::default_tenant(&engine).await;
    let ctx = SessionContext {
        tenant_id: default_tid,
        company_id: Uuid::nil(),
        user_id: Uuid::nil(),
        roles: vec!["SUPER".to_string(), "Admin".to_string()],
    };
    let req_meta = crate::auth_guard::extract_request_meta(&headers);

    let pool = engine.pool().await;
    let oidc_providers: Vec<serde_json::Value> = sqlx::query_as::<_, (String, String, String, Option<String>)>(
        "SELECT provider_id, provider_type, name, icon_name FROM \"external_auth_provider\" WHERE is_enabled = true ORDER BY name",
    )
    .fetch_all(&pool)
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|(id, provider_type, name, icon_name)| {
        serde_json::json!({
            "id": id,
            "providerId": id,
            "providerType": provider_type,
            "name": name,
            "iconName": icon_name.unwrap_or_default()
        })
    })
    .collect();

    // 1. Attempt to query codeunit AuthManager.GetLoginConfiguration
    match crate::with_request_meta(req_meta, async {
        engine
            .execute_procedure_with(
                "AuthManager",
                "GetLoginConfiguration",
                serde_json::json!({}),
                &ctx,
                std::collections::HashMap::new(),
            )
            .await
    })
    .await
    {
        Ok(exec_res) => {
            let mut data = exec_res.mutated_data;
            if data.get("applicationTitle").is_some() {
                if let Some(obj) = data.as_object_mut() {
                    obj.entry("oidcProviders".to_string())
                        .or_insert_with(|| serde_json::Value::Array(oidc_providers.clone()));
                }
                return (StatusCode::OK, Json(data)).into_response();
            }
        }
        Err(e) => {
            tracing::debug!("AuthManager.GetLoginConfiguration procedure not available: {}", e);
        }
    }

    // 2. Direct database query fallback — DB Err fails closed; missing row = first-boot defaults.
    let setup_row = match sqlx::query_as::<_, (Option<i32>, Option<i32>, Option<i32>, Option<bool>)>(
        "SELECT min_password_length, remember_session_days, trusted_device_days, allow_passkeys FROM \"auth_setup\" WHERE \"primary_key_code\" = 'PRIMARY' LIMIT 1",
    )
    .fetch_optional(&pool)
    .await
    {
        Ok(row) => row,
        Err(e) => {
            tracing::warn!("auth_setup query failed: {e}");
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(serde_json::json!({
                    "error": "Authentication configuration is temporarily unavailable.",
                    "code": "AUTH_CONFIG_UNAVAILABLE"
                })),
            )
                .into_response();
        }
    };
    let (min_pwd_len, remember_days, trusted_days, passkey_enabled) = match setup_row {
        Some((m, r, t, pk)) => (
            m.unwrap_or(12).max(8),
            r.unwrap_or(14).max(1),
            t.unwrap_or(30).max(1),
            pk.unwrap_or(true),
        ),
        None => (12, 14, 30, true),
    };
    // Emergency login is controlled by node TOML maintenance_mode + BOS_EMERGENCY_PASSWORD —
    // do not echo a lying DB flag as if it gated login.
    let allow_emergency_fallback = node_config
        .as_ref()
        .map(|Extension(c)| c.security.maintenance_mode)
        .unwrap_or(false);

    let db_row = match sqlx::query(
        "SELECT id, application_title, company_logo_url, company_logo_dark_url, welcome_message, primary_color, active_login_page, layout_preset, hero_illustration, privacy_policy_url, allow_remember_me, sso_enabled, sso_provider_name, sso_login_url, terms_of_service_url, support_email, custom_disclaimer FROM \"auth_configuration\" WHERE \"id\" = 'PRIMARY' LIMIT 1"
    )
    .fetch_optional(&pool)
    .await
    {
        Ok(row) => row,
        Err(e) => {
            tracing::warn!("auth_configuration query failed: {e}");
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(serde_json::json!({
                    "error": "Authentication configuration is temporarily unavailable.",
                    "code": "AUTH_CONFIG_UNAVAILABLE"
                })),
            )
                .into_response();
        }
    };

    if let Some(row) = db_row {
        use sqlx::Row;
        return (
            StatusCode::OK,
            Json(serde_json::json!({
                "id": row.try_get::<String, _>("id").unwrap_or_else(|_| "PRIMARY".to_string()),
                "applicationTitle": row.try_get::<String, _>("application_title").unwrap_or_else(|_| "BOS Enterprise Platform".to_string()),
                "companyLogoUrl": row.try_get::<Option<String>, _>("company_logo_url").unwrap_or_default().unwrap_or_default(),
                "companyLogoDarkUrl": row.try_get::<Option<String>, _>("company_logo_dark_url").unwrap_or_default().unwrap_or_default(),
                "welcomeMessage": row.try_get::<String, _>("welcome_message").unwrap_or_else(|_| "Sign in to access your enterprise workspace.".to_string()),
                "primaryColor": row.try_get::<String, _>("primary_color").unwrap_or_else(|_| "#4f46e5".to_string()),
                "activeLoginPage": row.try_get::<Option<String>, _>("active_login_page").unwrap_or_default().unwrap_or_else(|| "LoginPage".to_string()),
                "layoutPreset": row.try_get::<Option<String>, _>("layout_preset").unwrap_or_default().unwrap_or_else(|| "split-executive".to_string()),
                "heroIllustration": row.try_get::<Option<String>, _>("hero_illustration").unwrap_or_default().unwrap_or_default(),
                "privacyPolicyUrl": row.try_get::<Option<String>, _>("privacy_policy_url").unwrap_or_default().unwrap_or_default(),
                "allowRememberMe": row.try_get::<bool, _>("allow_remember_me").unwrap_or(true),
                "allowEmergencyFallback": allow_emergency_fallback,
                "ssoEnabled": row.try_get::<bool, _>("sso_enabled").unwrap_or(false),
                "ssoProviderName": row.try_get::<Option<String>, _>("sso_provider_name").unwrap_or_default().unwrap_or_else(|| "Corporate SSO".to_string()),
                "ssoLoginUrl": row.try_get::<Option<String>, _>("sso_login_url").unwrap_or_default().unwrap_or_default(),
                "termsOfServiceUrl": row.try_get::<Option<String>, _>("terms_of_service_url").unwrap_or_default().unwrap_or_default(),
                "supportEmail": row.try_get::<Option<String>, _>("support_email").unwrap_or_default().unwrap_or_else(|| "admin@bos.local".to_string()),
                "customDisclaimer": row.try_get::<Option<String>, _>("custom_disclaimer").unwrap_or_default().unwrap_or_else(|| "Authorized personnel only. All access attempts are monitored and audited.".to_string()),
                "minPasswordLength": min_pwd_len,
                "rememberSessionDays": remember_days,
                "trustedDeviceDays": trusted_days,
                "passkeyEnabled": passkey_enabled,
                "oidcProviders": oidc_providers
            })),
        )
            .into_response();
    }

    // 3. Sensible defaults
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "id": "PRIMARY",
            "applicationTitle": "BOS Enterprise Platform",
            "companyLogoUrl": "",
            "companyLogoDarkUrl": "",
            "welcomeMessage": "Sign in to access your enterprise workspace.",
            "primaryColor": "#4f46e5",
            "activeLoginPage": "LoginPage",
            "layoutPreset": "split-executive",
            "heroIllustration": "",
            "privacyPolicyUrl": "",
            "allowRememberMe": true,
            "allowEmergencyFallback": allow_emergency_fallback,
            "ssoEnabled": false,
            "ssoProviderName": "Corporate SSO",
            "ssoLoginUrl": "",
            "termsOfServiceUrl": "",
            "supportEmail": "admin@bos.local",
            "customDisclaimer": "Authorized personnel only. All access attempts are monitored and audited.",
            "minPasswordLength": min_pwd_len,
            "rememberSessionDays": remember_days,
            "trustedDeviceDays": trusted_days,
            "passkeyEnabled": passkey_enabled,
            "oidcProviders": oidc_providers
        })),
    )
        .into_response()
}

pub(super) async fn auth_config_post_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(body): Json<serde_json::Value>,
) -> Response {
    let ctx = match crate::auth_guard::resolve_session(&engine, &headers).await {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    if !is_superuser_roles(&ctx.roles) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "error": "Administrator privileges required to update login configuration.",
                "code": "FORBIDDEN"
            })),
        )
            .into_response();
    }
    let req_meta = crate::auth_guard::extract_request_meta(&headers);

    match crate::with_request_meta(req_meta, async {
        engine
            .execute_procedure_with(
                "AuthManager",
                "UpdateLoginConfiguration",
                body.clone(),
                &ctx,
                std::collections::HashMap::new(),
            )
            .await
    })
    .await
    {
        Ok(exec_res) => (StatusCode::OK, Json(exec_res.mutated_data)).into_response(),
        Err(err) => {
            tracing::warn!("login configuration update failed: {err}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({
                    "error": "The request could not be completed.",
                    "code": "REQUEST_FAILED"
                })),
            )
                .into_response()
        }
    }
}

#[derive(Debug, Deserialize)]
pub(super) struct AuthLoginRequest {
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub tenant_code: Option<String>,
    #[serde(default, alias = "rememberMe")]
    pub remember_me: bool,
}

/// Length-independent comparison: both sides are hashed first so timing reveals neither
/// content nor length of the expected secret.
pub(crate) fn constant_time_str_eq(candidate: &str, expected: &str) -> bool {
    use sha2::{Digest, Sha256};
    let a = Sha256::digest(candidate.as_bytes());
    let b = Sha256::digest(expected.as_bytes());
    a.iter().zip(b.iter()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// After a verified sign-in, upgrade a legacy (bcrypt/SHA-256) hash to Argon2id. Runs on the host
/// so the upgrade persists even when the script-side rehash is denied or fails.
pub(crate) async fn rehash_legacy_password(engine: &BosEngine, tenant_id: Uuid, username: &str, password: &str) {
    if tenant_id.is_nil() || username.is_empty() {
        return;
    }
    let pool = if engine.has_owner_pool().await {
        engine.get_owner_pool().await
    } else {
        engine.pool().await
    };
    let rows = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT \"_id\", COALESCE(\"password_hash\", '') FROM \"user\" WHERE \"_tenant_id\" = $1 AND (LOWER(\"username\") = LOWER($2) OR LOWER(\"email\") = LOWER($2)) LIMIT 2",
    )
    .bind(tenant_id)
    .bind(username)
    .fetch_all(&pool)
    .await;
    let (user_id, stored) = match rows.as_deref() {
        Ok([only]) => only.clone(),
        Ok(_) => return,
        Err(e) => {
            tracing::warn!("Legacy password rehash lookup failed: {e}");
            return;
        }
    };
    if stored.is_empty() || !crate::password_needs_rehash(&stored) {
        return;
    }
    let plain = password.to_string();
    let check_hash = stored.clone();
    let new_hash = match tokio::task::spawn_blocking(move || {
        if crate::verify_password(&plain, &check_hash) {
            crate::try_hash_password_argon2(&plain).map(Some)
        } else {
            Ok(None)
        }
    })
    .await
    {
        Ok(Ok(Some(h))) => h,
        Ok(Ok(None)) => return,
        Ok(Err(e)) => {
            tracing::warn!("Legacy password rehash failed: {e}");
            return;
        }
        Err(e) => {
            tracing::warn!("Legacy password rehash task failed: {e}");
            return;
        }
    };
    if let Err(e) = sqlx::query(
        "UPDATE \"user\" SET \"password_hash\" = $1, \"_updated_at\" = NOW() WHERE \"_id\" = $2 AND \"password_hash\" = $3",
    )
    .bind(&new_hash)
    .bind(user_id)
    .bind(&stored)
    .execute(&pool)
    .await
    {
        tracing::warn!("Legacy password rehash update failed: {e}");
    }
}

pub(super) async fn auth_login_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    node_config_opt: Option<Extension<Arc<NodeConfig>>>,
    Json(body): Json<AuthLoginRequest>,
) -> Response {
    let username = body.username.trim().to_string();
    let password = body.password;

    if username.is_empty() || password.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "Username and password are required."
            })),
        )
            .into_response();
    }

    let node_config = node_config_opt.map(|Extension(c)| c);

    // Rate limit before any credential check, including the emergency account.
    let req_meta = crate::auth_guard::extract_request_meta(&headers);
    let ip = req_meta.ip_address.clone();
    let rate_limit_key = format!("{}:{}", ip, username.to_lowercase());
    if let Some(rl_resp) = crate::auth_guard::rate_limit_exceeded(&engine, &rate_limit_key, 5).await {
        return rl_resp;
    }

    // 1. Check emergency Super Admin bypass (maintenance mode)
    // docs/13 4.3: granted in maintenance mode, or under auto-fallback only when the
    // identity store is missing/empty (nobody could otherwise sign in).
    let is_emergency_name = username == "emergency_admin"
        || node_config
            .as_ref()
            .map(|c| c.security.emergency_username.eq_ignore_ascii_case(&username))
            .unwrap_or(false);
    if is_emergency_name {
        let maintenance = node_config.as_ref().map(|c| c.security.maintenance_mode).unwrap_or(false);
        let auto_fallback = node_config
            .as_ref()
            .map(|c| c.security.auto_fallback_on_auth_failure)
            .unwrap_or(false);
        let is_emergency_allowed = maintenance
            || (auto_fallback && crate::auth_guard::identity_state(&engine).await.needs_bootstrap());

        if is_emergency_allowed {
            let expected_pwd = std::env::var("BOS_EMERGENCY_PASSWORD").unwrap_or_default();
            if expected_pwd.is_empty() || !constant_time_str_eq(&password, &expected_pwd) {
                crate::auth_guard::rate_limit_record(&engine, &rate_limit_key, 60).await;
                tracing::warn!(client_ip = %ip, "Emergency sign-in rejected");
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({
                        "error": "Invalid User ID or Password.",
                        "message": "Invalid User ID or Password.",
                        "reason": "INVALID_CREDENTIALS"
                    })),
                )
                    .into_response();
            }
            crate::auth_guard::rate_limit_clear(&engine, &rate_limit_key).await;
            let token = format!("bos_sess_emergency_{}", Uuid::new_v4().simple());
            let emergency_roles = node_config
                .as_ref()
                .map(|c| c.security.emergency_roles.clone())
                .unwrap_or_else(|| vec!["SUPER".to_string(), "Admin".to_string(), "Global Admin".to_string()]);
            engine.register_emergency_session(&token, emergency_roles.clone(), std::time::Duration::from_secs(15 * 60));
            let mut resp = (
                StatusCode::OK,
                Json(serde_json::json!({
                    "authenticated": true,
                    "user": {
                        "id": "emergency_admin",
                        "username": "emergency_admin",
                        "name": "Emergency Super Admin",
                        "email": "emergency@system.local",
                        "roles": emergency_roles,
                        "is_emergency": true
                    },
                    "emergency_fallback": true,
                    "warning": "Emergency Super Admin session active (Maintenance Mode)."
                })),
            )
                .into_response();
            if let Ok(hdr) = HeaderValue::from_str(&session_cookie(&token)) {
                resp.headers_mut().insert(axum::http::header::SET_COOKIE, hdr);
            }
            return resp;
        }
    }

    let user_agent = if req_meta.user_agent.is_empty() {
        "BOS-UI".to_string()
    } else {
        req_meta.user_agent.clone()
    };

    // Unauthenticated caller: AuthManager is an entry-point object and runs with no roles.
    let mut ctx = extract_context(&headers).unwrap_or(SessionContext {
        tenant_id: Uuid::nil(),
        company_id: Uuid::nil(),
        user_id: Uuid::nil(),
        roles: Vec::new(),
    });
    ctx.roles = Vec::new();

    if ctx.tenant_id.is_nil() {
        let lookup_pool = if engine.has_owner_pool().await {
            engine.get_owner_pool().await
        } else {
            engine.pool().await
        };
        let mut resolved_tenant: Option<Uuid> = None;
        if let Some(ref tc) = body.tenant_code {
            let tc_clean = tc.trim();
            if !tc_clean.is_empty() {
                resolved_tenant = sqlx::query_scalar::<_, Uuid>(
                    "SELECT tenant_id FROM \"_bos_tenants\" WHERE is_active = true AND UPPER(code) = UPPER($1) LIMIT 1",
                )
                .bind(tc_clean)
                .fetch_optional(&lookup_pool)
                .await
                .unwrap_or(None);
            }
        }
        if resolved_tenant.is_none() {
            resolved_tenant = Some(
                crate::auth_guard::resolve_tenant_for_identifier(&engine, Some(username.as_str()))
                    .await,
            );
        }

        ctx.tenant_id = resolved_tenant.unwrap_or_else(Uuid::nil);
    }

    let params = serde_json::json!({
        "username": username,
        "password": password,
        "rememberMe": body.remember_me,
        "ipAddress": ip,
        "userAgent": user_agent,
        "trustedDeviceToken": req_meta.trusted_device_token,
    });

    // 3. Thin RPC Gateway: Delegate directly to .bospkg codeunit AuthManager.Authenticate
    match crate::with_request_meta(req_meta, async {
        engine
            .execute_procedure_with(
                "AuthManager",
                "Authenticate",
                params,
                &ctx,
                std::collections::HashMap::new(),
            )
            .await
    })
    .await
    {
        Ok(exec_result) => {
            let data = exec_result.mutated_data;
            let mfa_required = data
                .get("mfaRequired")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let authenticated = data
                .get("authenticated")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);

            // 2-Phase MFA Gate: NEVER issue session token or Set-Cookie before factor 2 is verified!
            if mfa_required {
                crate::auth_guard::rate_limit_clear(&engine, &rate_limit_key).await;
                rehash_legacy_password(&engine, ctx.tenant_id, &username, &password).await;
                spawn_email_outbox_flush(&engine, Some(ctx.tenant_id));
                return (
                    StatusCode::OK,
                    Json(serde_json::json!({
                        "authenticated": false,
                        "mfaRequired": true,
                        "mfaTicket": data.get("mfaTicket").cloned().unwrap_or(serde_json::Value::Null),
                        "availableMethods": data.get("availableMethods").cloned().unwrap_or_else(|| serde_json::json!(["TOTP"])),
                        "preferredMethod": data.get("preferredMethod").cloned().unwrap_or_else(|| serde_json::json!("TOTP")),
                        "expiresAt": data.get("expiresAt").cloned().unwrap_or(serde_json::Value::Null),
                        "username": data.get("username").cloned().unwrap_or_else(|| serde_json::json!(username)),
                    })),
                )
                    .into_response();
            }

            if authenticated {
                let token = data
                    .get("token")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                if token.is_empty() {
                    return (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(serde_json::json!({
                            "error": "Authentication completed without session token.",
                            "reason": "MISSING_SESSION_TOKEN"
                        })),
                    )
                        .into_response();
                }
                let uname = data
                    .get("username")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&username)
                    .to_string();
                let full_name = data
                    .get("fullName")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&uname)
                    .to_string();
                let email = data
                    .get("email")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let roles = data
                    .get("roles")
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!([]));

                crate::auth_guard::rate_limit_clear(&engine, &rate_limit_key).await;
                rehash_legacy_password(&engine, ctx.tenant_id, &uname, &password).await;
                let authorized_companies = data
                    .get("authorizedCompanies")
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!([]));
                let default_company = data
                    .get("defaultCompany")
                    .and_then(|v| v.as_str())
                    .unwrap_or("MAIN");
                let must_change_password = data
                    .get("mustChangePassword")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                engine.set_must_change_password_flag(&token, must_change_password);

                let max_age = if data
                    .get("persistentCookie")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    data.get("maxAgeSeconds").and_then(|v| v.as_u64())
                } else {
                    None
                };

                let mut resp = (
                    StatusCode::OK,
                    Json(serde_json::json!({
                        "authenticated": true,
                        "token": token,
                        "user": {
                            "id": uname,
                            "userId": data.get("userId").cloned().unwrap_or(serde_json::Value::Null),
                            "username": uname,
                            "name": full_name,
                            "email": email,
                            "roles": roles,
                            "authorizedCompanies": authorized_companies
                        },
                        "companies": authorized_companies,
                        "authorizedCompanies": authorized_companies,
                        "activeCompany": default_company,
                        "expiresAt": data.get("expiresAt"),
                        "persistentCookie": max_age.is_some(),
                        "maxAgeSeconds": max_age,
                        "mustChangePassword": must_change_password
                    })),
                )
                    .into_response();
                let cookie_val = super::session_cookie_with_max_age(&token, max_age);
                if let Ok(hdr) = HeaderValue::from_str(&cookie_val) {
                    resp.headers_mut().insert(axum::http::header::SET_COOKIE, hdr);
                }
                resp
            } else {
                crate::auth_guard::rate_limit_record(&engine, &rate_limit_key, 60).await;
                let reason = data
                    .get("reason")
                    .and_then(|v| v.as_str())
                    .unwrap_or("INVALID_CREDENTIALS");
                let message = if let Some(msg) = data.get("message").and_then(|v| v.as_str()) {
                    msg.to_string()
                } else {
                    match reason {
                        "ACCOUNT_LOCKED" => "Account is locked due to too many failed attempts.".to_string(),
                        "ACCOUNT_INACTIVE" => "Account is inactive. Please contact your administrator.".to_string(),
                        "NO_ROLES_ASSIGNED" => "Access Denied: No security roles have been assigned to your account in the database. Please contact your system administrator.".to_string(),
                        "NO_COMPANY_ASSIGNED" => "Access Denied: No company access has been assigned to your account in the database. Please contact your system administrator.".to_string(),
                        "SSO_REQUIRED" => "Your organization requires signing in via Single Sign-On.".to_string(),
                        _ => "Invalid User ID or Password.".to_string(),
                    }
                };
                let status = if reason == "SSO_REQUIRED" {
                    StatusCode::FORBIDDEN
                } else {
                    StatusCode::UNAUTHORIZED
                };

                (
                    status,
                    Json(serde_json::json!({
                        "error": message,
                        "message": message,
                        "reason": reason,
                        "ssoProviderId": data.get("ssoProviderId").cloned().unwrap_or(serde_json::Value::Null),
                        "ssoProviderName": data.get("ssoProviderName").cloned().unwrap_or(serde_json::Value::Null)
                    })),
                )
                    .into_response()
            }
        }
        Err(err) => {
            crate::auth_guard::rate_limit_record(&engine, &rate_limit_key, 60).await;
            tracing::error!("AuthManager.Authenticate execution error: {}", err);
            (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({
                    "error": "Invalid User ID or Password.",
                    "message": "Invalid User ID or Password.",
                    "reason": "INVALID_CREDENTIALS"
                })),
            )
                .into_response()
        }
    }
}

#[derive(Debug, Deserialize)]
pub(super) struct MfaVerifyRequest {
    #[serde(alias = "mfaTicket")]
    pub mfa_ticket: String,
    pub code: String,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default, alias = "trustDevice")]
    pub trust_device: bool,
}

pub(super) async fn auth_mfa_verify_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(body): Json<MfaVerifyRequest>,
) -> Response {
    let ticket = body.mfa_ticket.trim().to_string();
    let code = body.code.trim().to_string();
    if ticket.is_empty() || code.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "MFA verification ticket and code are required.",
                "reason": "MISSING_MFA_PARAMS"
            })),
        )
            .into_response();
    }

    let req_meta = crate::auth_guard::extract_request_meta(&headers);
    let rl_key = format!("mfa:{}:{}", req_meta.ip_address, ticket);
    if let Some(rl) = crate::auth_guard::rate_limit_exceeded(&engine, &rl_key, 5).await {
        return rl;
    }

    let lookup_pool = if engine.has_owner_pool().await {
        engine.get_owner_pool().await
    } else {
        engine.pool().await
    };
    let mut tenant_id = crate::auth_guard::default_tenant(&engine).await;
    if let Ok(Some(tid)) = sqlx::query_scalar::<_, Uuid>(
        "SELECT \"_tenant_id\" FROM \"user_mfa_challenge\" WHERE \"id\" = $1 LIMIT 1",
    )
    .bind(&ticket)
    .fetch_optional(&lookup_pool)
    .await
    {
        if !tid.is_nil() {
            tenant_id = tid;
        }
    }

    let ctx = SessionContext {
        tenant_id,
        company_id: Uuid::nil(),
        user_id: Uuid::nil(),
        roles: vec!["SUPER".to_string()],
    };
    let params = serde_json::json!({
        "mfaTicket": ticket,
        "code": code,
        "method": body.method.unwrap_or_else(|| "TOTP".to_string()),
        "trustDevice": body.trust_device,
        "ipAddress": req_meta.ip_address,
        "userAgent": req_meta.user_agent,
    });

    match crate::with_request_meta(req_meta, async {
        engine
            .execute_procedure_with(
                "AuthManager",
                "VerifyMfaChallenge",
                params,
                &ctx,
                std::collections::HashMap::new(),
            )
            .await
    })
    .await
    {
        Ok(res) => {
            let data = res.mutated_data;
            let authenticated = data
                .get("authenticated")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if !authenticated {
                crate::auth_guard::rate_limit_record(&engine, &rl_key, 60).await;
                let reason = data
                    .get("reason")
                    .and_then(|v| v.as_str())
                    .unwrap_or("INVALID_MFA_CODE");
                let message = data
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Invalid or expired verification code.");
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({
                        "error": message,
                        "message": message,
                        "reason": reason
                    })),
                )
                    .into_response();
            }

            let token = data
                .get("token")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if token.is_empty() {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({
                        "error": "MFA verification succeeded without a session token.",
                        "reason": "MISSING_SESSION_TOKEN"
                    })),
                )
                    .into_response();
            }

            crate::auth_guard::rate_limit_clear(&engine, &rl_key).await;
            let must_change_password = data
                .get("mustChangePassword")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            engine.set_must_change_password_flag(&token, must_change_password);

            let uname = data
                .get("username")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let full_name = data
                .get("fullName")
                .and_then(|v| v.as_str())
                .unwrap_or(uname);
            let email = data
                .get("email")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let roles = data
                .get("roles")
                .cloned()
                .unwrap_or_else(|| serde_json::json!([]));
            let authorized_companies = data
                .get("authorizedCompanies")
                .cloned()
                .unwrap_or_else(|| serde_json::json!([]));
            let default_company = data
                .get("defaultCompany")
                .and_then(|v| v.as_str())
                .unwrap_or("MAIN");

            let max_age = if data
                .get("persistentCookie")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                data.get("maxAgeSeconds").and_then(|v| v.as_u64())
            } else {
                None
            };

            let mut resp = (
                StatusCode::OK,
                Json(serde_json::json!({
                    "authenticated": true,
                    "token": token,
                    "user": {
                        "id": uname,
                        "userId": data.get("userId").cloned().unwrap_or(serde_json::Value::Null),
                        "username": uname,
                        "name": full_name,
                        "email": email,
                        "roles": roles,
                        "authorizedCompanies": authorized_companies
                    },
                    "companies": authorized_companies,
                    "authorizedCompanies": authorized_companies,
                    "activeCompany": default_company,
                    "expiresAt": data.get("expiresAt"),
                    "persistentCookie": max_age.is_some(),
                    "maxAgeSeconds": max_age,
                    "mustChangePassword": must_change_password
                })),
            )
                .into_response();
            if let Ok(hdr) = HeaderValue::from_str(&super::session_cookie_with_max_age(&token, max_age)) {
                resp.headers_mut().append(axum::http::header::SET_COOKIE, hdr);
            }
            if let Some(dt) = data
                .get("trustedDeviceToken")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                if let Ok(hdr) = HeaderValue::from_str(&super::trusted_device_cookie(dt)) {
                    resp.headers_mut().append(axum::http::header::SET_COOKIE, hdr);
                }
            }
            resp
        }
        Err(err) => {
            crate::auth_guard::rate_limit_record(&engine, &rl_key, 60).await;
            tracing::warn!("AuthManager.VerifyMfaChallenge failed: {}", err);
            AppError::from_runtime_error(&err).into_response()
        }
    }
}

#[derive(Debug, Deserialize)]
pub(super) struct MfaResendRequest {
    #[serde(alias = "mfaTicket", alias = "ticket")]
    pub mfa_ticket: String,
}

pub(super) async fn auth_mfa_resend_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(body): Json<MfaResendRequest>,
) -> Response {
    let ticket = body.mfa_ticket.trim().to_string();
    if ticket.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "resent": false,
                "error": "MFA challenge ticket is required."
            })),
        )
            .into_response();
    }

    let req_meta = crate::auth_guard::extract_request_meta(&headers);
    let rl_key = format!("mfa_resend:{}:{}", req_meta.ip_address, ticket);
    if let Some(rl) = crate::auth_guard::rate_limit_exceeded(&engine, &rl_key, 5).await {
        return rl;
    }
    crate::auth_guard::rate_limit_record(&engine, &rl_key, 60).await;

    let lookup_pool = if engine.has_owner_pool().await {
        engine.get_owner_pool().await
    } else {
        engine.pool().await
    };
    let mut tenant_id = crate::auth_guard::default_tenant(&engine).await;
    if let Ok(Some(tid)) = sqlx::query_scalar::<_, Uuid>(
        "SELECT \"_tenant_id\" FROM \"user_mfa_challenge\" WHERE \"id\" = $1 LIMIT 1",
    )
    .bind(&ticket)
    .fetch_optional(&lookup_pool)
    .await
    {
        if !tid.is_nil() {
            tenant_id = tid;
        }
    }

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
                "ResendMfaChallenge",
                serde_json::json!({ "mfaTicket": ticket }),
                &ctx,
                std::collections::HashMap::new(),
            )
            .await
    })
    .await
    {
        Ok(res) => {
            let data = &res.mutated_data;
            let resent = data.get("resent").and_then(|v| v.as_bool()).unwrap_or(false);
            let delivery = data
                .get("emailDelivery")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if resent && delivery == "queued" {
                spawn_email_outbox_flush(&engine, Some(tenant_id));
            }
            let status = if resent && delivery == "queued" {
                StatusCode::OK
            } else if delivery == "unavailable" || delivery == "failed" {
                StatusCode::SERVICE_UNAVAILABLE
            } else {
                StatusCode::OK
            };
            (status, Json(data.clone())).into_response()
        }
        Err(err) => {
            tracing::warn!("AuthManager.ResendMfaChallenge failed: {}", err);
            AppError::from_runtime_error(&err).into_response()
        }
    }
}

pub(super) async fn auth_logout_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    headers: HeaderMap,
) -> Response {
    let token = crate::auth_guard::token_from_headers(&headers);
    if let Some(ref t) = token {
        let token_hash = crate::sha256_hex(t);
        let lookup_pool = if engine.has_owner_pool().await {
            engine.get_owner_pool().await
        } else {
            engine.pool().await
        };
        let mut lookup_tenant = crate::auth_guard::default_tenant(&engine).await;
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
        let lookup_ctx = SessionContext {
            tenant_id: lookup_tenant,
            company_id: Uuid::nil(),
            user_id: Uuid::nil(),
            roles: vec!["SUPER".to_string()],
        };
        let revoke_sql = "UPDATE \"user_session\" SET session_state = 'Revoked' WHERE token_hash = $1 AND session_state = 'Active'";
        let sql_result = if engine.has_owner_pool().await {
            let pool = engine.get_owner_pool().await;
            sqlx::query(revoke_sql).bind(&token_hash).execute(&pool).await
        } else {
            let pool = engine.pool().await;
            let mut tx = match pool.begin().await {
                Ok(tx) => tx,
                Err(e) => {
                    tracing::warn!("Session revoke begin failed: {e}");
                    return AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "The request could not be completed.".to_string(),
                    )
                    .with_code("SESSION_REVOKE_FAILED")
                    .into_response();
                }
            };
            let tenant_setting = if lookup_tenant.is_nil() {
                String::new()
            } else {
                lookup_tenant.to_string()
            };
            if let Err(e) = sqlx::query("SELECT set_config('bos.current_tenant_id', $1, true)")
                .bind(&tenant_setting)
                .execute(&mut *tx)
                .await
            {
                tracing::warn!("Session revoke tenant setting failed: {e}");
                return AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "The request could not be completed.".to_string(),
                )
                .with_code("SESSION_REVOKE_FAILED")
                .into_response();
            }
            let executed = sqlx::query(revoke_sql).bind(&token_hash).execute(&mut *tx).await;
            match executed {
                Ok(done) => {
                    if let Err(e) = tx.commit().await {
                        tracing::warn!("Session revoke commit failed: {e}");
                        return AppError::new(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "The request could not be completed.".to_string(),
                        )
                        .with_code("SESSION_REVOKE_FAILED")
                        .into_response();
                    }
                    Ok(done)
                }
                Err(e) => {
                    let _ = tx.rollback().await;
                    Err(e)
                }
            }
        };
        let sql_rows = match sql_result {
            Ok(done) => done.rows_affected(),
            Err(e) => {
                tracing::warn!("Session revoke failed: {e}");
                return AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "The request could not be completed.".to_string(),
                )
                .with_code("SESSION_REVOKE_FAILED")
                .into_response();
            }
        };
        let procedure_ok = match engine
            .execute_procedure_with(
                "AuthManager",
                "RevokeSession",
                serde_json::json!({ "token": t, "tokenHash": token_hash }),
                &lookup_ctx,
                std::collections::HashMap::new(),
            )
            .await
        {
            Ok(res) => res
                .mutated_data
                .get("success")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            Err(e) => {
                tracing::warn!("AuthManager.RevokeSession notice: {e}");
                false
            }
        };
        if sql_rows == 0 && !procedure_ok {
            return AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "The request could not be completed.".to_string(),
            )
            .with_code("SESSION_REVOKE_FAILED")
            .into_response();
        }
        engine.publish_session_revocation(t).await;
    }

    let mut resp = (
        StatusCode::OK,
        Json(serde_json::json!({
            "success": true,
            "message": "Logged out successfully"
        })),
    )
        .into_response();

    let cookie_val = HeaderValue::from_static("bos_session=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0");
    resp.headers_mut().insert(axum::http::header::SET_COOKIE, cookie_val);

    resp
}

pub(super) async fn auth_session_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
) -> Response {
    let token = match crate::auth_guard::token_from_headers(&headers) {
        Some(t) => t,
        None => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({
                    "authenticated": false,
                    "error": "Authentication required.",
                    "code": "UNAUTHENTICATED"
                })),
            )
                .into_response();
        }
    };

    let ctx = match crate::auth_guard::resolve_session(&engine, &headers).await {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let pool = engine.pool().await;
    let mut tx = match pool.begin().await {
        Ok(tx) => tx,
        Err(e) => {
            tracing::warn!("session profile begin failed: {e}");
            return AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "The request could not be completed.".to_string(),
            )
            .with_code("SESSION_PROFILE_FAILED")
            .into_response();
        }
    };
    if let Err(e) = engine.apply_isolation_context(&mut tx, &ctx).await {
        return AppError::from_runtime_error(&e).into_response();
    }
    let token_hash = crate::sha256_hex(&token);
    let session_username = match sqlx::query_scalar::<_, String>(
        "SELECT username FROM \"user_session\" WHERE token_hash = $1 AND session_state = 'Active' AND expires_at > now() LIMIT 1",
    )
    .bind(&token_hash)
    .fetch_optional(&mut *tx)
    .await
    {
        Ok(Some(name)) if !name.is_empty() => name,
        Ok(_) => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({
                    "authenticated": false,
                    "error": "Authentication required.",
                    "code": "UNAUTHENTICATED"
                })),
            )
                .into_response();
        }
        Err(e) => {
            tracing::warn!("session profile username failed: {e}");
            return AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "The request could not be completed.".to_string(),
            )
            .with_code("SESSION_PROFILE_FAILED")
            .into_response();
        }
    };

    let (full_name, email) = match sqlx::query_as::<_, (Option<String>, Option<String>)>(
        "SELECT full_name, email FROM \"user\" WHERE username = $1 LIMIT 1",
    )
    .bind(&session_username)
    .fetch_optional(&mut *tx)
    .await
    {
        Ok(row) => row.unwrap_or_default(),
        Err(e) => {
            tracing::warn!("session profile user lookup failed: {e}");
            return AppError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "The request could not be completed.".to_string(),
            )
            .with_code("SESSION_PROFILE_FAILED")
            .into_response();
        }
    };

    let full_name = full_name.unwrap_or_else(|| session_username.clone());
    let email = email.unwrap_or_default();

    let authorized_companies: Vec<serde_json::Value> = match sqlx::query_as::<_, (String, Option<String>, Option<bool>)>(
        "SELECT company_code, role_id, is_default FROM \"user_company_access\" WHERE username = $1",
    )
    .bind(&session_username)
    .fetch_all(&mut *tx)
    .await
    {
        Ok(rows) => rows
            .into_iter()
            .map(|(cc, role_id, is_def)| {
                serde_json::json!({
                    "code": cc,
                    "companyCode": cc,
                    "roleId": role_id.unwrap_or_default(),
                    "isDefault": is_def.unwrap_or(false)
                })
            })
            .collect(),
        Err(e) => {
            tracing::warn!("session profile company access query failed: {e}");
            return AppError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "The request could not be completed.".to_string(),
            )
            .with_code("SESSION_PROFILE_FAILED")
            .into_response();
        }
    };

    let companies: Vec<serde_json::Value> = match sqlx::query_as::<_, (Uuid, String, String, bool)>(
        "SELECT company_id, code, name, is_active FROM \"_bos_companies\" WHERE is_active = true AND tenant_id = $1",
    )
    .bind(ctx.tenant_id)
    .fetch_all(&mut *tx)
    .await
    {
        Ok(rows) => rows
            .into_iter()
            .map(|(cid, code, name, is_active)| {
                serde_json::json!({
                    "company_id": cid,
                    "code": code,
                    "name": name,
                    "is_active": is_active
                })
            })
            .collect(),
        Err(e) => {
            tracing::warn!("session profile company list failed: {e}");
            return AppError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "The request could not be completed.".to_string(),
            )
            .with_code("SESSION_PROFILE_FAILED")
            .into_response();
        }
    };
    if let Err(e) = tx.commit().await {
        tracing::warn!("session profile commit failed: {e}");
        return AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "The request could not be completed.".to_string(),
        )
        .with_code("SESSION_PROFILE_FAILED")
        .into_response();
    }

    // Database Single Source of Truth: Fail Closed if No Roles Assigned
    if ctx.roles.is_empty() {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "authenticated": false,
                "error": "Access Denied: No security roles have been assigned to your account in the database.",
                "message": "Access Denied: No security roles have been assigned to your account in the database. Please contact your system administrator.",
                "code": "NO_ROLES_ASSIGNED",
                "reason": "NO_ROLES_ASSIGNED"
            })),
        )
            .into_response();
    }

    let is_super = ctx.roles.iter().any(|r| r.to_uppercase() == "SUPER");
    let is_admin = ctx.roles.iter().any(|r| r.to_uppercase() == "ADMIN" || r.to_uppercase() == "GLOBAL ADMIN");

    // Filter companies for non-admin callers according to UserCompanyAccess
    let effective_companies: Vec<serde_json::Value> = if is_super || is_admin {
        companies
    } else {
        companies
            .into_iter()
            .filter(|c| {
                let code = c.get("code").and_then(|v| v.as_str()).unwrap_or("");
                authorized_companies.iter().any(|ac| {
                    ac.get("code").and_then(|v| v.as_str()).map(|s| s.eq_ignore_ascii_case(code)).unwrap_or(false)
                })
            })
            .collect()
    };

    // Database Single Source of Truth: Fail Closed if No Company Assigned (for non-SUPER users)
    if !is_super && authorized_companies.is_empty() {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "authenticated": false,
                "error": "Access Denied: No company access has been assigned to your account in the database.",
                "message": "Access Denied: No company access has been assigned to your account in the database. Please contact your system administrator.",
                "code": "NO_COMPANY_ASSIGNED",
                "reason": "NO_COMPANY_ASSIGNED"
            })),
        )
            .into_response();
    }

    let default_company = authorized_companies
        .iter()
        .find(|ac| ac.get("isDefault").and_then(|v| v.as_bool()).unwrap_or(false))
        .and_then(|ac| ac.get("code").and_then(|v| v.as_str()))
        .unwrap_or("MAIN");

    let menu_name = if is_super {
        "SuperAdminMenu"
    } else if is_admin {
        "SystemAdminMenu"
    } else {
        "BusinessUserMenu"
    };

    let menu_def = match engine.get_meta_object(menu_name).await {
        Ok(Some(details)) => details.definition,
        _ => serde_json::Value::Null,
    };

    let must_change_password = engine.is_password_change_required(&token);

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "authenticated": true,
            "user": {
                "id": session_username,
                "userId": ctx.user_id,
                "username": session_username,
                "name": full_name,
                "email": email,
                "roles": ctx.roles,
                "authorizedCompanies": authorized_companies
            },
            "companies": effective_companies,
            "activeCompany": default_company,
            "mustChangePassword": must_change_password,
            "menu": menu_def
        })),
    )
        .into_response()
}

pub(super) async fn workspace_is_sealed(engine: &BosEngine) -> bool {
    let pool = engine.pool().await;
    let tenants = sqlx::query_scalar::<_, i64>("SELECT COUNT(*)::bigint FROM \"_bos_tenants\"")
        .fetch_one(&pool)
        .await
        .unwrap_or(0);
    if !setup_is_sealed(tenants) {
        return false;
    }
    !crate::auth_guard::identity_state(engine)
        .await
        .needs_bootstrap()
}

#[derive(Debug, Deserialize)]
pub(super) struct ClaimVerifyRequest {
    pub token: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct ClaimConsumeRequest {
    pub token: String,
    #[serde(alias = "new_password", alias = "newPassword")]
    pub password: String,
    /// Affirmative DPDP consent collected on the claim UI (notice before/with consent).
    #[serde(default, alias = "dpdpConsent")]
    pub dpdp_consent: Option<bool>,
    #[serde(default, alias = "dpdpNoticeVersion", alias = "dpdp_notice_version")]
    pub dpdp_notice_version: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct ChangePasswordRequest {
    #[serde(default)]
    pub current_password: Option<String>,
    #[serde(alias = "newPassword")]
    pub new_password: String,
}

pub(super) async fn auth_claim_verify_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(body): Json<ClaimVerifyRequest>,
) -> Response {
    use sqlx::Row;

    let ip = crate::auth_guard::extract_client_ip(&headers);
    let rl_key = format!("claim_verify:{}", ip);
    if let Some(rl) = crate::auth_guard::rate_limit_exceeded(&engine, &rl_key, 10).await {
        return rl;
    }
    crate::auth_guard::rate_limit_record(&engine, &rl_key, 60).await;

    let raw = body.token.trim();
    if raw.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "valid": false, "reason": "MISSING_TOKEN", "error": "Activation token is required." })),
        )
            .into_response();
    }
    let token_hash = crate::sha256_hex(raw);

    let pool = if engine.has_owner_pool().await {
        engine.get_owner_pool().await
    } else {
        engine.pool().await
    };
    let row_opt = sqlx::query(
        r#"
        SELECT t."username", t."purpose", t."expires_at", t."consumed",
               u."full_name", u."email"
        FROM "user_claim_token" t
        JOIN "user" u ON u."username" = t."username" AND u."_tenant_id" = t."_tenant_id"
        WHERE t."token_hash" = $1
        LIMIT 1
        "#,
    )
    .bind(&token_hash)
    .fetch_optional(&pool)
    .await
    .ok()
    .flatten();

    let Some(row) = row_opt else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "valid": false, "reason": "INVALID_TOKEN", "error": "This activation link is invalid or has already expired." })),
        )
            .into_response();
    };
    let consumed: bool = row.try_get("consumed").unwrap_or(true);
    let expires_at: chrono::DateTime<chrono::Utc> = row
        .try_get("expires_at")
        .unwrap_or_else(|_| chrono::Utc::now() - chrono::Duration::seconds(1));
    if consumed {
        return (
            StatusCode::GONE,
            Json(serde_json::json!({ "valid": false, "reason": "TOKEN_ALREADY_USED", "error": "This activation link has already been used." })),
        )
            .into_response();
    }
    if expires_at <= chrono::Utc::now() {
        return (
            StatusCode::GONE,
            Json(serde_json::json!({ "valid": false, "reason": "TOKEN_EXPIRED", "error": "This activation link has expired. Ask your administrator for a new one." })),
        )
            .into_response();
    }
    let username: String = row.try_get("username").unwrap_or_default();
    let full_name: String = row
        .try_get::<Option<String>, _>("full_name")
        .ok()
        .flatten()
        .unwrap_or_else(|| username.clone());
    let email: String = row.try_get("email").unwrap_or_default();
    let purpose: String = row.try_get("purpose").unwrap_or_else(|_| "Invite".to_string());

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "valid": true,
            "username": username,
            "fullName": full_name,
            "email": email,
            "purpose": purpose,
            "expiresAt": expires_at.to_rfc3339()
        })),
    )
        .into_response()
}

pub(super) async fn auth_claim_consume_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(body): Json<ClaimConsumeRequest>,
) -> Response {
    use sqlx::Row;

    let req_meta = crate::auth_guard::extract_request_meta(&headers);
    let rl_key = format!("claim_consume:{}", req_meta.ip_address);
    if let Some(rl) = crate::auth_guard::rate_limit_exceeded(&engine, &rl_key, 10).await {
        return rl;
    }
    crate::auth_guard::rate_limit_record(&engine, &rl_key, 60).await;

    let raw = body.token.trim();
    if raw.is_empty() || body.password.len() < 8 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "A valid activation token and a password of at least 8 characters are required."
            })),
        )
            .into_response();
    }
    if body.dpdp_consent != Some(true) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "Affirmative privacy consent is required before activating your account.",
                "code": "DPDP_CONSENT_REQUIRED"
            })),
        )
            .into_response();
    }
    let notice_version = body
        .dpdp_notice_version
        .as_deref()
        .unwrap_or("2023-act-v1")
        .trim();
    let token_hash = crate::sha256_hex(raw);

    let pool = if engine.has_owner_pool().await {
        engine.get_owner_pool().await
    } else {
        engine.pool().await
    };
    let mut tx = match pool.begin().await {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!("claim consume begin failed: {e}");
            return AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "The request could not be completed.".to_string()).into_response();
        }
    };

    let row_opt = sqlx::query(
        r#"
        SELECT "_tenant_id", "username", "purpose"
        FROM "user_claim_token"
        WHERE "token_hash" = $1 AND "consumed" = false AND "expires_at" > NOW()
        FOR UPDATE
        "#,
    )
    .bind(&token_hash)
    .fetch_optional(&mut *tx)
    .await
    .ok()
    .flatten();

    let Some(row) = row_opt else {
        let _ = tx.rollback().await;
        return (
            StatusCode::GONE,
            Json(serde_json::json!({
                "error": "This activation link is invalid, expired, or has already been used.",
                "code": "INVALID_OR_EXPIRED_CLAIM"
            })),
        )
            .into_response();
    };

    let tenant_id: Uuid = row.try_get("_tenant_id").unwrap_or_else(|_| Uuid::nil());
    let username: String = row.try_get("username").unwrap_or_default();
    let pwd_hash = crate::hash_password_argon2(&body.password);

    if let Err(e) = sqlx::query("SELECT set_config('bos.current_tenant_id', $1, true)")
        .bind(tenant_id.to_string())
        .execute(&mut *tx)
        .await
    {
        tracing::warn!("claim consume set_config failed: {e}");
        let _ = tx.rollback().await;
        return AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "The request could not be completed.".to_string()).into_response();
    }

    if let Err(e) = sqlx::query("UPDATE \"user_claim_token\" SET \"consumed\" = true, \"_updated_at\" = NOW() WHERE \"token_hash\" = $1")
        .bind(&token_hash)
        .execute(&mut *tx)
        .await
    {
        tracing::warn!("claim consume mark token consumed failed: {e}");
        let _ = tx.rollback().await;
        return AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "The request could not be completed.".to_string()).into_response();
    }

    if let Err(e) = sqlx::query(
        r#"
        UPDATE "user"
        SET "password_hash" = $1, "status" = 'Active', "is_active" = true,
            "failed_attempts" = 0, "lockout_until" = NULL,
            "password_changed_at" = NOW(), "_updated_at" = NOW()
        WHERE "username" = $2 AND "_tenant_id" = $3
        "#,
    )
    .bind(&pwd_hash)
    .bind(&username)
    .bind(tenant_id)
    .execute(&mut *tx)
    .await
    {
        tracing::warn!("claim consume update user failed: {e}");
        let _ = tx.rollback().await;
        return AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "The request could not be completed.".to_string()).into_response();
    }

    if let Err(e) = sqlx::query(
        r#"
        UPDATE "user_security_setting"
        SET "must_change_password" = false, "_updated_at" = NOW()
        WHERE "username" = $1 AND "_tenant_id" = $2
        "#,
    )
    .bind(&username)
    .bind(tenant_id)
    .execute(&mut *tx)
    .await
    {
        tracing::warn!("claim consume update user_security_setting failed: {e}");
        let _ = tx.rollback().await;
        return AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "The request could not be completed.".to_string()).into_response();
    }

    if let Err(e) = sqlx::query(
        "UPDATE \"user_session\" SET \"session_state\" = 'Terminated' WHERE \"username\" = $1 AND \"_tenant_id\" = $2 AND \"session_state\" = 'Active'",
    )
    .bind(&username)
    .bind(tenant_id)
    .execute(&mut *tx)
    .await
    {
        tracing::warn!("claim consume terminate sessions failed: {e}");
        let _ = tx.rollback().await;
        return AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "The request could not be completed.".to_string()).into_response();
    }

    if let Err(e) = sqlx::query(
        r#"
        INSERT INTO "security_audit_log" ("id", "_id", "_tenant_id", "username", "action", "details", "is_success", "_created_at", "_updated_at")
        VALUES (gen_random_uuid(), gen_random_uuid(), $1, $2, 'PasswordChanged', 'Account activated and password set via single-use claim link.', true, NOW(), NOW())
        "#,
    )
    .bind(tenant_id)
    .bind(&username)
    .execute(&mut *tx)
    .await
    {
        tracing::warn!("claim consume audit log failed: {e}");
        let _ = tx.rollback().await;
        return AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "The request could not be completed.".to_string()).into_response();
    }

    let consent_detail = format!(
        "DPDP affirmative consent accepted on claim; notice_version={}",
        notice_version
    );
    if let Err(e) = sqlx::query(
        r#"
        INSERT INTO "security_audit_log" ("id", "_id", "_tenant_id", "username", "action", "details", "is_success", "_created_at", "_updated_at")
        VALUES (gen_random_uuid(), gen_random_uuid(), $1, $2, 'DpdpConsentAccepted', $3, true, NOW(), NOW())
        "#,
    )
    .bind(tenant_id)
    .bind(&username)
    .bind(&consent_detail)
    .execute(&mut *tx)
    .await
    {
        // Consent audit is required for India fiduciary tenants; fail closed if insert fails.
        tracing::warn!("claim consume DPDP consent audit failed: {e}");
        let _ = tx.rollback().await;
        return AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Privacy consent could not be recorded.".to_string(),
        )
        .into_response();
    }

    if let Err(e) = tx.commit().await {
        tracing::warn!("claim consume commit failed: {e}");
        return AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "The request could not be completed.".to_string()).into_response();
    }

    enqueue_password_changed_email(&engine, &pool, tenant_id, &username, &req_meta.ip_address).await;

    // Issue authenticated session for immediate login
    let auth_ctx = SessionContext {
        tenant_id,
        company_id: Uuid::nil(),
        user_id: Uuid::nil(),
        roles: vec!["SUPER".to_string()],
    };
    match engine
        .execute_procedure_with(
            "AuthManager",
            "Authenticate",
            serde_json::json!({
                "username": username,
                "password": body.password,
                "ipAddress": "127.0.0.1",
                "userAgent": "BOS-Claim-Flow"
            }),
            &auth_ctx,
            std::collections::HashMap::new(),
        )
        .await
    {
        Ok(exec_res) if exec_res.mutated_data.get("authenticated").and_then(|v| v.as_bool()).unwrap_or(false) => {
            let data = exec_res.mutated_data;
            let token = data.get("token").and_then(|v| v.as_str()).unwrap_or_default().to_string();
            let full_name = data.get("fullName").and_then(|v| v.as_str()).unwrap_or(&username).to_string();
            let email = data.get("email").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let roles = data.get("roles").cloned().unwrap_or_else(|| serde_json::json!([]));
            let authorized_companies = data.get("authorizedCompanies").cloned().unwrap_or_else(|| serde_json::json!([]));
            let default_company = data.get("defaultCompany").and_then(|v| v.as_str()).unwrap_or("MAIN");
            engine.set_must_change_password_flag(&token, false);

            let mut resp = (
                StatusCode::OK,
                Json(serde_json::json!({
                    "authenticated": true,
                    "token": token,
                    "user": {
                        "id": username,
                        "username": username,
                        "name": full_name,
                        "email": email,
                        "roles": roles,
                        "authorizedCompanies": authorized_companies
                    },
                    "companies": authorized_companies,
                    "authorizedCompanies": authorized_companies,
                    "activeCompany": default_company,
                    "expiresAt": data.get("expiresAt"),
                    "mustChangePassword": false
                })),
            )
                .into_response();
            if let Ok(hdr) = HeaderValue::from_str(&session_cookie(&token)) {
                resp.headers_mut().insert(axum::http::header::SET_COOKIE, hdr);
            }
            resp
        }
        _ => (
            StatusCode::OK,
            Json(serde_json::json!({
                "authenticated": false,
                "activated": true,
                "username": username,
                "message": "Password set successfully. Please sign in."
            })),
        )
            .into_response(),
    }
}

pub(super) async fn auth_change_password_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(body): Json<ChangePasswordRequest>,
) -> Response {
    let token = match crate::auth_guard::token_from_headers(&headers) {
        Some(t) => t,
        None => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": "Authentication required.", "code": "UNAUTHENTICATED" })),
            )
                .into_response();
        }
    };
    let ctx = match crate::auth_guard::resolve_session(&engine, &headers).await {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    if body.new_password.len() < 8 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "New password must be at least 8 characters long." })),
        )
            .into_response();
    }

    let pool = if engine.has_owner_pool().await {
        engine.get_owner_pool().await
    } else {
        engine.pool().await
    };
    let token_hash = crate::sha256_hex(&token);
    let row = sqlx::query_as::<_, (String, String)>(
        r#"
        SELECT u."username", u."password_hash"
        FROM "user_session" s
        JOIN "user" u ON u."username" = s."username" AND u."_tenant_id" = s."_tenant_id"
        WHERE s."token_hash" = $1 AND s."session_state" = 'Active'
        LIMIT 1
        "#,
    )
    .bind(&token_hash)
    .fetch_optional(&pool)
    .await
    .ok()
    .flatten();

    let Some((username, current_hash)) = row else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Active session user not found.", "code": "UNAUTHENTICATED" })),
        )
            .into_response();
    };

    let was_forced = engine.is_password_change_required(&token);
    if !was_forced {
        let cur_pwd = body.current_password.as_deref().unwrap_or("").trim();
        if cur_pwd.is_empty() || !crate::verify_password(cur_pwd, &current_hash) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Current password is required and must be correct." })),
            )
                .into_response();
        }
    } else if let Some(ref cur_pwd) = body.current_password {
        if !cur_pwd.is_empty() && !crate::verify_password(cur_pwd, &current_hash) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Current password is incorrect." })),
            )
                .into_response();
        }
    }
    if crate::verify_password(&body.new_password, &current_hash) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "New password must be different from your temporary password." })),
        )
            .into_response();
    }

    let req_meta = crate::auth_guard::extract_request_meta(&headers);
    let new_hash = crate::hash_password_argon2(&body.new_password);
    if let Err(e) = sqlx::query(
        "UPDATE \"user\" SET \"password_hash\" = $1, \"password_changed_at\" = NOW(), \"_updated_at\" = NOW() WHERE \"username\" = $2 AND \"_tenant_id\" = $3",
    )
    .bind(&new_hash)
    .bind(&username)
    .bind(ctx.tenant_id)
    .execute(&pool)
    .await
    {
        tracing::warn!("change password update user failed: {e}");
        return AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "Failed to update password.".to_string()).into_response();
    }

    if let Err(e) = sqlx::query(
        "UPDATE \"user_security_setting\" SET \"must_change_password\" = false, \"_updated_at\" = NOW() WHERE \"username\" = $1 AND \"_tenant_id\" = $2",
    )
    .bind(&username)
    .bind(ctx.tenant_id)
    .execute(&pool)
    .await
    {
        tracing::warn!("change password update user_security_setting failed: {e}");
        return AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Password was updated but security settings could not be cleared.".to_string(),
        )
        .into_response();
    }

    if let Err(e) = sqlx::query(
        "INSERT INTO \"security_audit_log\" (\"id\", \"_id\", \"_tenant_id\", \"username\", \"action\", \"details\", \"is_success\", \"_created_at\", \"_updated_at\") VALUES (gen_random_uuid(), gen_random_uuid(), $1, $2, 'PasswordChanged', 'User completed mandatory password update.', true, NOW(), NOW())",
    )
    .bind(ctx.tenant_id)
    .bind(&username)
    .execute(&pool)
    .await
    {
        tracing::warn!("change password audit log failed: {e}");
        return AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Password was updated but the security audit could not be recorded.".to_string(),
        )
        .into_response();
    }

    engine.set_must_change_password_flag(&token, false);
    enqueue_password_changed_email(&engine, &pool, ctx.tenant_id, &username, &req_meta.ip_address).await;

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "success": true,
            "username": username,
            "mustChangePassword": false,
            "message": "Password updated successfully."
        })),
    )
        .into_response()
}

pub(crate) fn spawn_email_outbox_flush(engine: &Arc<BosEngine>, tenant_filter: Option<Uuid>) {
    let eng = Arc::clone(engine);
    tokio::spawn(async move {
        if let Err(e) = eng.process_email_outbox_batch(10, tenant_filter).await {
            tracing::debug!(error = %e, "Immediate email outbox flush failed");
        }
    });
}

async fn enqueue_password_changed_email(
    engine: &Arc<BosEngine>,
    pool: &sqlx::PgPool,
    tenant_id: Uuid,
    username: &str,
    ip_address: &str,
) {
    if !crate::email_client::email_outbox_exists_on_pool(pool).await {
        return;
    }
    let user_row = sqlx::query_as::<_, (Option<String>, Option<String>)>(
        r#"SELECT "email", "full_name" FROM "user" WHERE "username" = $1 AND "_tenant_id" = $2 LIMIT 1"#,
    )
    .bind(username)
    .bind(tenant_id)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();

    let Some((Some(email), full_name)) = user_row else {
        return;
    };
    if crate::email_client::validate_email_address(&email).is_err() {
        return;
    }

    let mut vars = serde_json::Map::new();
    vars.insert(
        "fullName".to_string(),
        serde_json::json!(full_name.unwrap_or_else(|| username.to_string())),
    );
    vars.insert("username".to_string(), serde_json::json!(username));
    vars.insert("ipAddress".to_string(), serde_json::json!(ip_address));

    let ctx = SessionContext {
        tenant_id,
        company_id: Uuid::nil(),
        user_id: Uuid::nil(),
        roles: vec!["SUPER".to_string()],
    };
    if let Ok(db) = crate::DbSession::begin_with_context(pool, &ctx).await {
        let cfg = engine.email_config();
        let res = crate::email_client::enqueue_templated_in_session(
            &db,
            &ctx,
            "AUTH_PASSWORD_CHANGED",
            vec![email],
            Vec::new(),
            Vec::new(),
            vars,
            Some("SecurityAlert".to_string()),
            None,
            Some("High".to_string()),
            Vec::new(),
            std::collections::BTreeMap::new(),
            None,
            None,
            None,
            &cfg,
        )
        .await;
        if db.finish(res).await.is_ok() {
            spawn_email_outbox_flush(engine, Some(tenant_id));
        }
    }
}

#[derive(Debug, Deserialize)]
pub(super) struct ForgotPasswordRequest {
    #[serde(alias = "username", alias = "email")]
    pub identifier: String,
}

pub(super) async fn auth_forgot_password_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(body): Json<ForgotPasswordRequest>,
) -> Response {
    let req_meta = crate::auth_guard::extract_request_meta(&headers);
    let clean_ident = body.identifier.trim().to_string();
    if clean_ident.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "success": false,
                "error": "Email address or User ID is required."
            })),
        )
            .into_response();
    }

    let ip_key = format!("forgot_pwd_ip:{}", req_meta.ip_address);
    if let Some(rl) = crate::auth_guard::rate_limit_exceeded(&engine, &ip_key, 10).await {
        return rl;
    }
    crate::auth_guard::rate_limit_record(&engine, &ip_key, 60).await;

    let ident_key = format!("forgot_pwd_id:{}", clean_ident.to_ascii_lowercase());
    if let Some(rl) = crate::auth_guard::rate_limit_exceeded(&engine, &ident_key, 5).await {
        return rl;
    }
    crate::auth_guard::rate_limit_record(&engine, &ident_key, 300).await;

    let tenant_id =
        crate::auth_guard::resolve_tenant_for_identifier(&engine, Some(clean_ident.as_str())).await;

    if !tenant_id.is_nil() {
        let ctx = SessionContext {
            tenant_id,
            company_id: Uuid::nil(),
            user_id: Uuid::nil(),
            roles: vec!["SUPER".to_string()],
        };
        let proc_res = crate::with_request_meta(req_meta, async {
            engine
                .execute_procedure_with(
                    "AuthManager",
                    "RequestPasswordReset",
                    serde_json::json!({ "username": clean_ident }),
                    &ctx,
                    std::collections::HashMap::new(),
                )
                .await
        })
        .await;

        match proc_res {
            Ok(exec) => {
                let data = &exec.mutated_data;
                let user_found = data
                    .get("userFound")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let delivery = data
                    .get("emailDelivery")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if user_found && (delivery == "unavailable" || delivery == "failed") {
                    let detail = data
                        .get("message")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Outbound email is not configured or delivery failed.");
                    return (
                        StatusCode::SERVICE_UNAVAILABLE,
                        Json(serde_json::json!({
                            "success": false,
                            "code": "EMAIL_DELIVERY_UNAVAILABLE",
                            "emailDelivery": delivery,
                            "error": detail,
                            "message": detail
                        })),
                    )
                        .into_response();
                }
                if user_found && delivery == "skipped_no_address" {
                    return (
                        StatusCode::UNPROCESSABLE_ENTITY,
                        Json(serde_json::json!({
                            "success": false,
                            "code": "EMAIL_ADDRESS_MISSING",
                            "emailDelivery": delivery,
                            "error": "This account has no usable email address for password reset.",
                            "message": "This account has no usable email address for password reset. Ask an administrator to set an email or issue a reset link."
                        })),
                    )
                        .into_response();
                }
                if user_found && delivery == "queued" {
                    spawn_email_outbox_flush(&engine, Some(tenant_id));
                    return (
                        StatusCode::OK,
                        Json(serde_json::json!({
                            "success": true,
                            "emailDelivery": "queued",
                            "message": data
                                .get("message")
                                .and_then(|v| v.as_str())
                                .unwrap_or("Password reset instructions have been queued for delivery.")
                        })),
                    )
                        .into_response();
                }
                // Unknown identifier: anti-enumeration generic success.
            }
            Err(err) => {
                let msg = err.to_string();
                if msg.contains("EmailAccount")
                    || msg.contains("email could not be queued")
                    || msg.contains("EMAIL")
                    || msg.contains("Email Setup")
                {
                    tracing::warn!("AuthManager.RequestPasswordReset mail failure: {err}");
                    return (
                        StatusCode::SERVICE_UNAVAILABLE,
                        Json(serde_json::json!({
                            "success": false,
                            "code": "EMAIL_DELIVERY_UNAVAILABLE",
                            "emailDelivery": "unavailable",
                            "error": msg,
                            "message": msg
                        })),
                    )
                        .into_response();
                }
                tracing::warn!("AuthManager.RequestPasswordReset failed: {err}");
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({
                        "success": false,
                        "code": "PASSWORD_RESET_FAILED",
                        "emailDelivery": "failed",
                        "error": "Password reset could not be completed due to an internal error.",
                        "message": "Password reset could not be completed due to an internal error."
                    })),
                )
                    .into_response();
            }
        }
    }

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "success": true,
            "emailDelivery": "not_applicable",
            "message": "If an account exists for that identifier, password reset instructions have been sent."
        })),
    )
        .into_response()
}

#[cfg(feature = "dev-mailbox")]
pub(super) async fn dev_mailbox_handler() -> Response {
    if crate::auth_outbox::is_production_profile() {
        return StatusCode::NOT_FOUND.into_response();
    }
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "messages": crate::auth_outbox::list_dev_mailbox()
        })),
    )
        .into_response()
}

pub(super) fn setup_is_sealed(tenant_count: i64) -> bool {
    tenant_count > 0
}

pub(super) fn sealed_setup_body() -> serde_json::Value {
    serde_json::json!({
        "code": "SETUP_SEALED",
        "error": "This system is already set up."
    })
}

pub(super) fn sealed_setup_response() -> Response {
    (StatusCode::GONE, Json(sealed_setup_body())).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_service_health_reports_disabled_when_absent() {
        let v = page_service_health(None);
        assert_eq!(v.get("status").and_then(|s| s.as_str()), Some("disabled"));
    }

    #[test]
    fn session_cookie_respects_persistent_max_age_policy() {
        let ephemeral = super::session_cookie("tok_abc");
        assert!(ephemeral.contains("bos_session=tok_abc; Path=/; HttpOnly; SameSite=Lax"));
        assert!(!ephemeral.contains("Max-Age="));

        let remembered = super::session_cookie_with_max_age("tok_abc", Some(1209600));
        assert!(remembered.contains("Max-Age=1209600"));
    }
}

