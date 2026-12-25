use super::*;

fn is_production_profile() -> bool {
    std::env::var("BOS_ENV")
        .map(|v| v.trim().eq_ignore_ascii_case("production"))
        .unwrap_or(false)
        || std::env::var("NODE_ENV")
            .map(|v| v.trim().eq_ignore_ascii_case("production"))
            .unwrap_or(false)
}

fn production_db_locked_response() -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(serde_json::json!({
            "code": "PRODUCTION_DB_LOCKED",
            "error": "Database switching and dynamic database management are disabled in production. Use Tenants for client isolation and Companies for legal entities."
        })),
    )
        .into_response()
}

pub(super) async fn detect_databases(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
) -> Response {
    if workspace_is_sealed(&engine).await {
        return sealed_setup_response();
    }
    engine.hydrate_setup_guard_from_db().await;
    if engine.setup_guard().requires_token() {
        let tok = headers
            .get("x-bos-setup-token")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if !engine.setup_guard().verify(tok) {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({
                    "code": "SETUP_TOKEN_REQUIRED",
                    "error": "Valid one-time setup token required. Open the setup URL printed in your BOS server terminal."
                })),
            )
                .into_response();
        }
    }
    let databases = DatabaseDetector::scan_all();
    (StatusCode::OK, Json(databases)).into_response()
}

pub(super) async fn list_databases_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
) -> Response {
    match engine.list_databases().await {
        Ok(dbs) => (StatusCode::OK, Json(dbs)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

pub(super) async fn create_database_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(req): Json<CreateDatabaseRequest>,
) -> Response {
    if is_production_profile() {
        return production_db_locked_response();
    }
    let caller_ctx = crate::auth_guard::resolve_session(&engine, &headers).await.ok();
    let caller_token = crate::auth_guard::token_from_headers(&headers);
    match engine.create_database(&req).await {
        Ok(res) => {
            if let Some(ref ctx) = caller_ctx {
                if let Err(err) = engine
                    .carry_over_dev_session(&req.name, caller_token.as_deref(), ctx)
                    .await
                {
                    tracing::warn!("Dev session carryover to '{}' failed: {err}", req.name);
                }
            }
            (StatusCode::CREATED, Json(res)).into_response()
        }
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct ListTenantsQuery {
    pub database: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ListCompaniesQuery {
    pub tenant_id: Option<Uuid>,
    pub database: Option<String>,
}

pub(super) async fn list_tenants_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Query(query): Query<ListTenantsQuery>,
) -> Response {
    match engine.list_tenants_for_db(query.database.as_deref()).await {
        Ok(tenants) => (StatusCode::OK, Json(tenants)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

pub(super) async fn list_database_tenants_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
) -> Response {
    match engine.list_tenants_for_db(Some(&name)).await {
        Ok(tenants) => (StatusCode::OK, Json(tenants)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

pub(super) async fn create_tenant_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(req): Json<CreateTenantRequest>,
) -> Response {
    match engine.create_tenant(req).await {
        Ok(t) => (StatusCode::CREATED, Json(t)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

pub(super) async fn list_companies_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Query(query): Query<ListCompaniesQuery>,
) -> Response {
    let ctx_opt = crate::auth_guard::resolve_session(&engine, &headers).await.ok();
    let mut companies = match engine
        .list_companies_for_db(query.database.as_deref(), query.tenant_id)
        .await
    {
        Ok(companies) => companies,
        Err(e) => return AppError::from_runtime_error(&e).into_response(),
    };

    if let Some(ctx) = ctx_opt {
        let is_admin = ctx.roles.iter().any(|r| {
            let u = r.to_uppercase();
            u == "SUPER" || u == "ADMIN" || u == "GLOBAL ADMIN" || u == "SYSTEM ADMINISTRATOR"
        });
        if !is_admin {
            let pool = engine.pool().await;
            let token_opt = crate::auth_guard::token_from_headers(&headers);
            let allowed_codes: Vec<String> = if let Some(token) = token_opt {
                let token_hash = crate::sha256_hex(&token);
                sqlx::query_scalar::<_, String>(
                    r#"
                    SELECT company_code FROM user_company_access
                    WHERE username = (
                        SELECT username FROM user_session 
                        WHERE token_hash = $1 AND session_state = 'Active' 
                        LIMIT 1
                    )
                    "#
                )
                .bind(&token_hash)
                .fetch_all(&pool)
                .await
                .unwrap_or_default()
            } else if !ctx.user_id.is_nil() {
                sqlx::query_scalar::<_, String>(
                    r#"
                    SELECT company_code FROM user_company_access
                    WHERE username = (
                        SELECT username FROM "user" 
                        WHERE _id = $1 
                        LIMIT 1
                    )
                    "#
                )
                .bind(ctx.user_id)
                .fetch_all(&pool)
                .await
                .unwrap_or_default()
            } else {
                Vec::new()
            };

            companies.retain(|c| {
                allowed_codes.iter().any(|code| {
                    code.eq_ignore_ascii_case(&c.code) || code.eq_ignore_ascii_case(&c.name)
                })
            });
        }
    }

    (StatusCode::OK, Json(companies)).into_response()
}

pub(super) async fn list_database_companies_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
    Query(query): Query<ListCompaniesQuery>,
) -> Response {
    match engine
        .list_companies_for_db(Some(&name), query.tenant_id)
        .await
    {
        Ok(companies) => (StatusCode::OK, Json(companies)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

async fn resolve_caller_username(
    engine: &BosEngine,
    headers: &HeaderMap,
    ctx: &SessionContext,
) -> Option<String> {
    let pool = engine.pool().await;
    if let Some(tok) = crate::auth_guard::token_from_headers(headers) {
        let token_hash = crate::sha256_hex(&tok);
        if let Ok(Some(uname)) = sqlx::query_scalar::<_, String>(
            "SELECT username FROM \"user_session\" WHERE token_hash = $1 AND session_state = 'Active' LIMIT 1",
        )
        .bind(&token_hash)
        .fetch_optional(&pool)
        .await
        {
            return Some(uname);
        }
    }
    if !ctx.user_id.is_nil() {
        if let Ok(Some(uname)) = sqlx::query_scalar::<_, String>(
            "SELECT username FROM \"user\" WHERE _id = $1 LIMIT 1",
        )
        .bind(ctx.user_id)
        .fetch_optional(&pool)
        .await
        {
            return Some(uname);
        }
    }
    None
}

pub(super) async fn create_company_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(mut req): Json<CreateCompanyRequest>,
) -> Response {
    let ctx = match crate::auth_guard::resolve_session(&engine, &headers).await {
        Ok(c) => c,
        Err(r) => return r,
    };
    if !crate::capability::has_capability(&ctx.roles, Capability::ManageDatabase) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "error": "Access denied: missing required capability 'ManageDatabase'",
                "message": "Access denied: missing required capability 'ManageDatabase'",
                "code": "FORBIDDEN",
                "required_capability": "ManageDatabase"
            })),
        )
            .into_response();
    }
    if req.creator_username.is_none() {
        req.creator_username = resolve_caller_username(&engine, &headers, &ctx).await;
    }
    if req.tenant_id.is_none() && !ctx.tenant_id.is_nil() {
        req.tenant_id = Some(ctx.tenant_id);
    }
    match engine.create_company(req).await {
        Ok(c) => (StatusCode::CREATED, Json(c)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

pub(super) async fn clone_company_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(mut req): Json<CloneCompanyRequest>,
) -> Response {
    let ctx = match crate::auth_guard::resolve_session(&engine, &headers).await {
        Ok(c) => c,
        Err(r) => return r,
    };
    if req.creator_username.is_none() {
        req.creator_username = resolve_caller_username(&engine, &headers, &ctx).await;
    }
    if req.tenant_id.is_none() && !ctx.tenant_id.is_nil() {
        req.tenant_id = Some(ctx.tenant_id);
    }
    match engine.clone_company(req).await {
        Ok(c) => (StatusCode::CREATED, Json(c)).into_response(),
        Err(e) => {
            tracing::warn!(error = %e, "clone_company failed");
            AppError::from_runtime_error(&e).into_response()
        }
    }
}

#[derive(Debug, Deserialize, Default)]
pub struct DropCompanyQuery {
    pub force_code: Option<String>,
}

pub(super) async fn archive_company_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(code): Path<String>,
) -> Response {
    match engine.archive_company(&code).await {
        Ok(res) => (StatusCode::OK, Json(res)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

pub(super) async fn drop_company_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(code): Path<String>,
    Query(query): Query<DropCompanyQuery>,
) -> Response {
    let ctx = crate::auth_guard::resolve_session(&engine, &headers).await.ok();
    let is_platform_super = ctx
        .as_ref()
        .map(|c| crate::capability::is_platform_admin_roles(&c.roles))
        .unwrap_or(false);
    match engine
        .drop_company_checked(&code, query.force_code.as_deref(), is_platform_super)
        .await
    {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => {
            tracing::warn!(error = %e, "drop_company failed");
            AppError::from_runtime_error(&e).into_response()
        }
    }
}

pub(super) async fn schema_drift_handler(Extension(engine): Extension<Arc<BosEngine>>) -> Response {
    match engine.check_schema_drift().await {
        Ok(report) => (StatusCode::OK, Json(report)).into_response(),
        Err(e) => {
            tracing::warn!(error = %e, "schema_drift check failed");
            AppError::from_runtime_error(&e).into_response()
        }
    }
}

pub(super) async fn get_current_database_handler(Extension(engine): Extension<Arc<BosEngine>>) -> Response {
    match engine.get_current_database_details().await {
        Ok(details) => (StatusCode::OK, Json(details)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

pub(super) async fn update_current_database_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(req): Json<UpdateDatabaseRequest>,
) -> Response {
    if is_production_profile() {
        return production_db_locked_response();
    }
    match engine.update_current_database(req).await {
        Ok(res) => (StatusCode::OK, Json(res)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

pub(super) async fn delete_current_database_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Query(query): Query<DropDatabaseQuery>,
) -> Response {
    if is_production_profile() {
        return production_db_locked_response();
    }
    let force = query.force.unwrap_or(true);
    match engine.delete_current_database(force).await {
        Ok(res) => (StatusCode::OK, Json(res)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

pub(super) async fn manage_current_database_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(req): Json<ManageDatabaseRequest>,
) -> Response {
    if is_production_profile() {
        return production_db_locked_response();
    }
    match engine.manage_current_database(req).await {
        Ok(res) => (StatusCode::OK, Json(res)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

pub(super) async fn get_database_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
) -> Response {
    match engine.get_database_details(&name).await {
        Ok(details) => (StatusCode::OK, Json(details)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

pub(super) async fn update_database_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
    Json(req): Json<UpdateDatabaseRequest>,
) -> Response {
    if is_production_profile() {
        return production_db_locked_response();
    }
    if let Ok(ctx) = extract_context(&headers) {
        if !is_superuser_roles(&ctx.roles) {
            return AppError::new(StatusCode::FORBIDDEN, "Forbidden: Superuser privileges required to alter or update database configuration.".to_string(),
            )
            .into_response();
        }
    }
    match engine.update_database(&name, req).await {
        Ok(res) => (StatusCode::OK, Json(res)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

pub(super) async fn drop_database_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
    Query(query): Query<DropDatabaseQuery>,
) -> Response {
    if is_production_profile() {
        return production_db_locked_response();
    }
    if let Ok(ctx) = extract_context(&headers) {
        if !is_superuser_roles(&ctx.roles) {
            return AppError::new(StatusCode::FORBIDDEN, "Forbidden: Superuser privileges required to drop or delete databases.".to_string(),
            )
            .into_response();
        }
    }
    let force = query.force.unwrap_or(true);
    match engine.drop_database(&name, force).await {
        Ok(_) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "success": true,
                "name": name,
                "active_database": engine.active_db_name().await,
                "message": format!("Database '{}' dropped successfully", name)
            })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

pub(super) async fn manage_database_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
    Json(req): Json<ManageDatabaseRequest>,
) -> Response {
    if is_production_profile() {
        return production_db_locked_response();
    }
    if let Ok(ctx) = extract_context(&headers) {
        if !is_superuser_roles(&ctx.roles) {
            return AppError::new(StatusCode::FORBIDDEN, "Forbidden: Superuser privileges required to manage database maintenance routines."
                    .to_string(),
            )
            .into_response();
        }
    }
    match engine.manage_database(&name, req).await {
        Ok(res) => (StatusCode::OK, Json(res)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

pub(super) async fn test_connection_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Extension(node_config): Extension<Arc<NodeConfig>>,
    Json(req): Json<TestConnectionRequest>,
) -> Response {
    let url = req.url.as_deref().unwrap_or_default();
    if !url.is_empty() && !connection_url_allowed(url, &node_config) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "code": "FORBIDDEN",
                "error": "That database address is not allowed."
            })),
        )
            .into_response();
    }
    let result = engine.test_connection(url).await;
    (StatusCode::OK, Json(result)).into_response()
}

fn connection_url_allowed(url: &str, cfg: &NodeConfig) -> bool {
    let db = &cfg.database;
    let allowed = [
        db.url.as_str(),
        db.get_app_url(),
        db.get_owner_url(),
        db.replica_url.as_deref().unwrap_or(""),
    ];
    allowed.iter().any(|candidate| !candidate.is_empty() && *candidate == url)
}

pub(super) async fn switch_database_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(req): Json<SwitchDatabaseRequest>,
) -> Response {
    if is_production_profile() {
        return production_db_locked_response();
    }
    // Honesty: only a verified session counts as authenticated — never extract_context alone.
    let authenticated_ctx = crate::auth_guard::resolve_session(&engine, &headers).await.ok();

    let target = req
        .name
        .as_deref()
        .or(req.url.as_deref())
        .unwrap_or("postgres");

    if target.contains("://") {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "code": "FORBIDDEN",
                "error": "Switch by database name, not by a connection address."
            })),
        )
            .into_response();
    }

    match engine.switch_database(target).await {
        Ok(new_db) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "success": true,
                "active_database": new_db,
                "authenticated": authenticated_ctx.is_some(),
                "user_id": authenticated_ctx.as_ref().map(|c| c.user_id),
                "roles": authenticated_ctx.as_ref().map(|c| c.roles.clone()),
                "message": format!("Switched active BOS database to '{}'", new_db)
            })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

