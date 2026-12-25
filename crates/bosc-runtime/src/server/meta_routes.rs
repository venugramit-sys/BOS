use super::*;

pub(super) async fn provision_system_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    body: Option<Json<ProvisionSystemRequest>>,
) -> Response {
    let strat = body.and_then(|b| b.storage_strategy.clone());
    match engine.provision_system(strat.as_deref()).await {
        Ok(status) => (StatusCode::OK, Json(status)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

pub(super) async fn list_storage_strategies_handler() -> Response {
    (
        StatusCode::OK,
        Json(serde_json::json!([
            {
                "id": "shared_rls",
                "name": "Shared Table + Row Level Security (RLS)",
                "description": "High-density multi-tenant SaaS layout. All tenants and companies share physical tables with database-enforced row isolation via PostgreSQL RLS policies.",
                "best_for": "SaaS startups, high tenant density, cost-optimized cloud environments",
                "isolation_level": "Logical (Row-level Security)",
                "recommended": true
            },
            {
                "id": "partitioned",
                "name": "Declarative Table Partitioning (PostgreSQL Native)",
                "description": "PostgreSQL declarative list partitions per tenant/company. Query planner prunes irrelevant partitions; instant DROP TABLE on offboarding.",
                "best_for": "Medium-to-large multi-tenant ERPs with high query throughput",
                "isolation_level": "Physical (Separate Disk Partitions per Tenant)",
                "recommended": false
            },
            {
                "id": "schema_per_company",
                "name": "Dedicated Schema-per-Company (Namespace Isolation)",
                "description": "Company-specific tables live in isolated PostgreSQL schemas (comp_<code_slug>), while global references remain in public. Independent backup/restore.",
                "best_for": "Multi-subsidiary enterprise ERPs with independent reporting and schema dumps",
                "isolation_level": "Logical / Namespace (PostgreSQL Schema Separation)",
                "recommended": false
            },
            {
                "id": "table_per_company",
                "name": "Physical Table-per-Company (Dynamics NAV/BC Pattern)",
                "description": "Physical company-prefixed tables (<company>$<table>) for transactional data. Eliminates cross-company lock contention entirely.",
                "best_for": "Statutory corporate conglomerates requiring physical separation of company ledgers",
                "isolation_level": "Physical (Separate Tables per Company)",
                "recommended": false
            }
        ])),
    )
        .into_response()
}

pub(super) async fn get_system_status_handler(Extension(engine): Extension<Arc<BosEngine>>) -> Response {
    match engine.get_system_status().await {
        Ok(status) => (StatusCode::OK, Json(status)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub(super) struct ListMetaObjectsQuery {
    #[serde(rename = "type")]
    object_type: Option<String>,
}

pub(super) async fn meta_kinds_handler() -> Response {
    (StatusCode::OK, Json(bosc_ir::object_kinds_ref())).into_response()
}

pub(super) async fn meta_dsl_schema_handler() -> Response {
    (StatusCode::OK, Json(bosc_ir::dsl_schema_ref())).into_response()
}

pub(super) async fn list_meta_objects_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Query(query): Query<ListMetaObjectsQuery>,
) -> Response {
    match engine.list_meta_objects(query.object_type.as_deref()).await {
        Ok(objs) => (StatusCode::OK, Json(objs)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

pub(super) async fn register_meta_object_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Json(req): Json<RegisterMetaObjectRequest>,
) -> Response {
    match engine.register_meta_object(req).await {
        Ok(obj) => (StatusCode::CREATED, Json(obj)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct AssignFeatureRequest {
    pub feature: Option<String>,
}

pub(super) async fn assign_meta_object_feature_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
    Json(req): Json<AssignFeatureRequest>,
) -> Response {
    match engine.assign_meta_object_feature(&name, req.feature.as_deref()).await {
        Ok(()) => (
            StatusCode::OK,
            Json(serde_json::json!({ "success": true, "name": name, "feature": req.feature })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

pub(super) async fn get_meta_object_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
) -> Response {
    match engine.get_meta_object(&name).await {
        Ok(Some(obj)) => (StatusCode::OK, Json(obj)).into_response(),
        Ok(None) => AppError::new(StatusCode::NOT_FOUND, format!("Meta-object '{}' not found", name),
        )
        .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

#[derive(Debug, Deserialize, Default)]
pub(super) struct DeleteObjectQuery {
    #[serde(default)]
    allow_destructive: bool,
    #[serde(default)]
    dry_run: bool,
    package: Option<String>,
}

pub(super) fn require_install_package(headers: &HeaderMap) -> Result<(), Response> {
    let roles = headers
        .get("x-bos-session")
        .and_then(|value| value.to_str().ok())
        .and_then(|raw| serde_json::from_str::<SessionContext>(raw).ok())
        .map(|ctx| ctx.roles)
        .unwrap_or_default();
    if crate::capability::has_capability(&roles, Capability::InstallPackage) {
        Ok(())
    } else {
        Err(AppError::new(StatusCode::FORBIDDEN, "InstallPackage is required to delete or uninstall".to_string(),
        )
        .into_response())
    }
}

pub(super) async fn delete_meta_object_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
    Query(query): Query<DeleteObjectQuery>,
) -> Response {
    if let Err(response) = require_install_package(&headers) {
        return response;
    }
    match engine
        .delete_meta_object(&name, query.allow_destructive, query.dry_run, query.package.as_deref())
        .await
    {
        Ok(body) => {
            let status = if body.deleted || body.dry_run {
                StatusCode::OK
            } else {
                StatusCode::CONFLICT
            };
            (status, Json(body)).into_response()
        }
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

#[derive(Debug, Deserialize, Default)]
pub(super) struct UninstallPackageRequest {
    #[serde(default)]
    allow_destructive: bool,
    #[serde(default)]
    dry_run: bool,
}

pub(super) async fn uninstall_package_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(id): Path<String>,
    Json(req): Json<UninstallPackageRequest>,
) -> Response {
    if let Err(response) = require_install_package(&headers) {
        return response;
    }
    match engine
        .uninstall_package(&id, req.allow_destructive, req.dry_run)
        .await
    {
        Ok(body) => {
            let status = if body.deleted || body.dry_run {
                StatusCode::OK
            } else {
                StatusCode::CONFLICT
            };
            (status, Json(body)).into_response()
        }
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

#[derive(Debug, Deserialize, Default)]
pub(super) struct ExecuteWasmPluginRequest {
    #[serde(default)]
    export: Option<String>,
    #[serde(default)]
    params: Vec<serde_json::Value>,
    #[serde(default)]
    fuel: Option<u64>,
}

pub(super) async fn execute_wasm_plugin_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
    Json(req): Json<ExecuteWasmPluginRequest>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    if let Err(resp) = require_entity_permission(&engine, &ctx, &name, "Execute").await {
        return resp;
    }
    let export_name = req.export.unwrap_or_else(|| "run".to_string());
    match engine.execute_wasm(&name, &export_name, &req.params, req.fuel).await {
        Ok(results) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "success": true,
                "module": name,
                "export": export_name,
                "results": results
            })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}
