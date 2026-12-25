//! HTTP routes for Report meta-objects and reporting runtime service.
//!
//! | Route | Purpose |
//! | :--- | :--- |
//! | `GET  /api/v1/reports/{name}/definition` | Report IR, Request Page definition, parameters and layouts |
//! | `POST /api/v1/reports/{name}/estimate`   | Fast row-count estimator with applied filters |
//! | `POST /api/v1/reports/{name}/execute`    | Run report dataset generation and formatting |

use axum::{
    Json, Router,
    extract::{Extension, Path, Query},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use std::sync::Arc;

use crate::capability::{Capability, mount};
use crate::db_session::DbSession;
use crate::report_engine::{ReportEngine, ReportExecutionRequest, ReportDataset};
use crate::report_pagination::ReportPaginator;
use crate::report_renderer::{
    render_excel_with_layout, render_pdf, render_word_with_template,
};
use crate::server::{AppError, extract_context};
use crate::{BosEngine, RuntimeError};
use std::collections::HashMap;
use std::sync::RwLock;
use sqlx::Row;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ReportJobStatus {
    pub job_id: String,
    pub report_name: String,
    pub status: String, // "queued" | "running" | "completed" | "failed"
    pub progress: u8,   // 0 - 100
    pub format: String,
    pub created_at: String,
    pub completed_at: Option<String>,
    #[serde(skip)]
    pub output_bytes: Option<Vec<u8>>,
    pub error: Option<String>,
    #[serde(skip)]
    pub tenant_id: Option<uuid::Uuid>,
    #[serde(skip)]
    pub company_id: Option<uuid::Uuid>,
    #[serde(skip)]
    pub user_id: Option<uuid::Uuid>,
}

static REPORT_JOBS: std::sync::LazyLock<RwLock<HashMap<String, ReportJobStatus>>> =
    std::sync::LazyLock::new(|| RwLock::new(HashMap::new()));

const MAX_REPORT_CACHE_BYTES: usize = 64 * 1024 * 1024; // 64 MiB total cached report bytes in RAM
const MAX_REPORT_JOB_ENTRIES: usize = 300;

/// Evicts oldest completed report payloads above the 64 MiB memory ceiling and bounds total entries.
fn prune_report_jobs_locked(jobs: &mut HashMap<String, ReportJobStatus>, keep_job_id: Option<&str>) {
    if jobs.len() > MAX_REPORT_JOB_ENTRIES {
        jobs.retain(|id, v| {
            keep_job_id == Some(id.as_str()) || v.status == "running" || v.status == "queued"
        });
    }

    let mut total_bytes: usize = jobs
        .values()
        .filter_map(|j| j.output_bytes.as_ref().map(|b| b.len()))
        .sum();
    if total_bytes <= MAX_REPORT_CACHE_BYTES {
        return;
    }

    let mut evict_order: Vec<(String, String)> = jobs
        .iter()
        .filter(|(id, j)| {
            keep_job_id != Some(id.as_str())
                && j.output_bytes.is_some()
                && j.status != "running"
                && j.status != "queued"
        })
        .map(|(id, j)| {
            let ts = j.completed_at.as_deref().unwrap_or(&j.created_at).to_string();
            (id.clone(), ts)
        })
        .collect();
    evict_order.sort_by(|a, b| a.1.cmp(&b.1));

    for (id, _) in evict_order {
        if total_bytes <= MAX_REPORT_CACHE_BYTES {
            break;
        }
        if let Some(job) = jobs.get_mut(&id) {
            if let Some(bytes) = job.output_bytes.take() {
                total_bytes = total_bytes.saturating_sub(bytes.len());
            }
        }
    }
}

static REPORT_TEMPLATES: std::sync::LazyLock<moka::sync::Cache<String, Arc<Vec<u8>>>> =
    std::sync::LazyLock::new(|| {
        moka::sync::Cache::builder()
            .max_capacity(64)
            .time_to_idle(std::time::Duration::from_secs(1800))
            .build()
    });

fn escape_csv_field(raw: &str) -> String {
    format!("\"{}\"", raw.replace('"', "\"\""))
}

fn format_csv_cell(val: &serde_json::Value) -> String {
    match val {
        serde_json::Value::Null => "\"\"".to_string(),
        serde_json::Value::String(s) => escape_csv_field(s),
        serde_json::Value::Bool(b) => escape_csv_field(if *b { "true" } else { "false" }),
        serde_json::Value::Number(n) => escape_csv_field(&n.to_string()),
        other => escape_csv_field(&other.to_string()),
    }
}

pub(crate) fn report_routes() -> Router {
    Router::new()
        .merge(crate::report_designer::designer_routes())
        .route("/api/v1/reports/{name}/definition", mount(Capability::ExecuteEntity, get(definition_handler)))
        .route("/api/v1/reports/{name}/estimate", mount(Capability::ExecuteEntity, post(estimate_handler)))
        .route("/api/v1/reports/{name}/execute", mount(Capability::ExecuteEntity, post(execute_handler)))
        .route("/api/v1/reports/{name}/schedule", mount(Capability::EnqueueJob, post(schedule_handler)))
        .route("/api/v1/reports/{name}/starter-template", mount(Capability::DesignPage, get(starter_template_handler)))
        .route("/api/v1/reports/{name}/layouts/upload", mount(Capability::DesignPage, post(upload_layout_handler)))
        .route("/api/v1/reports/jobs/{id}", mount(Capability::ExecuteEntity, get(job_status_handler)))
        .route("/api/v1/reports/jobs/{id}/download", mount(Capability::ExecuteEntity, get(job_download_handler)))
}

async fn definition_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(c) => c,
        Err(r) => return r,
    };
    match engine.check_permission(&ctx, &name, "Execute").await {
        Ok(true) => {}
        Ok(false) => {
            return AppError::new(
                StatusCode::FORBIDDEN,
                format!("Permission denied: cannot execute report '{name}'"),
            )
            .with_code("FORBIDDEN")
            .into_response();
        }
        Err(e) => {
            return AppError::from_runtime_error(&e)
                .with_code("AUTH_ERROR")
                .into_response();
        }
    }
    let report = match engine.resolve_report(&name).await {
        Ok(Some(r)) => r,
        Ok(None) => {
            return AppError::new(StatusCode::NOT_FOUND, format!("report '{}' not found", name))
                .with_code("NOT_FOUND")
                .into_response();
        }
        Err(e) => {
            return AppError::from_runtime_error(&e)
                .with_code("REPORT_ERROR")
                .into_response();
        }
    };

    Json(serde_json::json!({
        "report": report,
        "name": report.name,
        "caption": report.caption,
        "parameters": report.parameters,
        "requestPage": report.request_page,
        "layouts": report.layouts,
        "dataItems": report.data_items,
    }))
    .into_response()
}

async fn estimate_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    headers: HeaderMap,
    Path(name): Path<String>,
    Json(req): Json<ReportExecutionRequest>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(c) => c,
        Err(r) => return r,
    };

    match engine.check_permission(&ctx, &name, "Execute").await {
        Ok(true) => {}
        Ok(false) => {
            return AppError::new(StatusCode::FORBIDDEN, format!("Permission denied: cannot execute report '{}'", name))
                .with_code("FORBIDDEN")
                .into_response();
        }
        Err(e) => {
            return AppError::from_runtime_error(&e)
                .with_code("AUTH_ERROR")
                .into_response();
        }
    }

    let report = match engine.resolve_report(&name).await {
        Ok(Some(r)) => r,
        Ok(None) => {
            return AppError::new(StatusCode::NOT_FOUND, format!("report '{}' not found", name))
                .with_code("NOT_FOUND")
                .into_response();
        }
        Err(e) => {
            return AppError::from_runtime_error(&e)
                .with_code("REPORT_ERROR")
                .into_response();
        }
    };

    if let Err(e) = engine.reject_masked_report_filters(&ctx, &report, &req.filters).await {
        return AppError::from_runtime_error(&e).into_response();
    }

    let pool = engine.read_pool().await;
    let session = match DbSession::begin_with_context(&pool, &ctx).await {
        Ok(s) => s,
        Err(e) => {
            return AppError::from_runtime_error(&e)
                .with_code("SESSION_ERROR")
                .into_response();
        }
    };

    let report_engine = ReportEngine::new(&pool, &session, &ctx);
    match report_engine.estimate(&report, &req).await {
        Ok(res) => Json(res).into_response(),
        Err(e) => AppError::from_runtime_error(&e)
            .with_code("ESTIMATE_ERROR")
            .into_response()
    }
}

async fn execute_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    headers: HeaderMap,
    Path(name): Path<String>,
    Json(req): Json<ReportExecutionRequest>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(c) => c,
        Err(r) => return r,
    };

    match engine.check_permission(&ctx, &name, "Execute").await {
        Ok(true) => {}
        Ok(false) => {
            return AppError::new(StatusCode::FORBIDDEN, format!("Permission denied: cannot execute report '{}'", name))
                .with_code("FORBIDDEN")
                .into_response();
        }
        Err(e) => {
            return AppError::from_runtime_error(&e)
                .with_code("AUTH_ERROR")
                .into_response();
        }
    }

    let report = match engine.resolve_report(&name).await {
        Ok(Some(r)) => r,
        Ok(None) => {
            return AppError::new(StatusCode::NOT_FOUND, format!("report '{}' not found", name))
                .with_code("NOT_FOUND")
                .into_response();
        }
        Err(e) => {
            return AppError::from_runtime_error(&e)
                .with_code("REPORT_ERROR")
                .into_response();
        }
    };

    if let Err(e) = engine.reject_masked_report_filters(&ctx, &report, &req.filters).await {
        return AppError::from_runtime_error(&e).into_response();
    }

    let pool = engine.read_pool().await;
    let session = match DbSession::begin_with_context(&pool, &ctx).await {
        Ok(s) => s,
        Err(e) => {
            return AppError::from_runtime_error(&e)
                .with_code("SESSION_ERROR")
                .into_response();
        }
    };

    let report_engine = ReportEngine::new(&pool, &session, &ctx);
    let mut dataset = match report_engine.execute(&report, &req).await {
        Ok(ds) => ds,
        Err(e) => {
            return AppError::from_runtime_error(&e)
                .with_code("EXECUTION_ERROR")
                .into_response();
        }
    };
    if let Err(e) = hydrate_nested_subreports(
        &engine,
        &ctx,
        &report,
        &req,
        &mut dataset,
        0,
        &mut std::collections::HashSet::new(),
    )
    .await
    {
        return AppError::from_runtime_error(&e)
            .with_code("SUBREPORT_ERROR")
            .into_response();
    }

    let format = req.format.as_deref().unwrap_or("json").to_ascii_lowercase();

    match format.as_str() {
        "pdf" => {
            let doc = match ReportPaginator::paginate(&report, &dataset, req.layout_name.as_deref()) {
                Ok(d) => d,
                Err(e) => {
                    return AppError::new(StatusCode::BAD_REQUEST, e.to_string())
                        .with_code("REPORT_PAGINATION_ERROR")
                        .into_response();
                }
            };
            let pdf_bytes = match render_pdf(&doc) {
                Ok(b) => b,
                Err(e) => {
                    return AppError::new(StatusCode::BAD_REQUEST, e)
                        .with_code("REPORT_RENDER_ERROR")
                        .into_response();
                }
            };
            (
                [
                    (header::CONTENT_TYPE, "application/pdf"),
                    (
                        header::CONTENT_DISPOSITION,
                        &format!("inline; filename=\"{}.pdf\"", name),
                    ),
                ],
                pdf_bytes,
            )
                .into_response()
        }
        "xlsx" => {
            let xlsx_bytes =
                render_excel_with_layout(&dataset, &report, req.layout_name.as_deref());
            (
                [
                    (
                        header::CONTENT_TYPE,
                        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                    ),
                    (
                        header::CONTENT_DISPOSITION,
                        &format!("attachment; filename=\"{}.xlsx\"", name),
                    ),
                ],
                xlsx_bytes,
            )
                .into_response()
        }
        "docx" => {
            let tpl_key = format!("{}:word", name);
            let tpl_bytes = fetch_durable_template(&engine, &tpl_key)
                .await
                .map(Arc::new)
                .or_else(|| REPORT_TEMPLATES.get(&tpl_key));
            let docx_bytes = render_word_with_template(&dataset, &report, tpl_bytes.as_deref().map(|v| v.as_slice()));
            (
                [
                    (
                        header::CONTENT_TYPE,
                        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
                    ),
                    (
                        header::CONTENT_DISPOSITION,
                        &format!("attachment; filename=\"{}.docx\"", name),
                    ),
                ],
                docx_bytes,
            )
                .into_response()
        }
        "csv" => {
            let mut csv_out = String::new();
            if let Some(first) = dataset.flattened_rows.first() {
                if let Some(obj) = first.as_object() {
                    let headers: Vec<&str> = obj.keys().map(|k| k.as_str()).collect();
                    csv_out.push_str(&headers.join(","));
                    csv_out.push('\n');

                    for row in &dataset.flattened_rows {
                        if let Some(row_obj) = row.as_object() {
                            let values: Vec<String> = headers
                                .iter()
                                .map(|h| {
                                    let val = row_obj.get(*h).cloned().unwrap_or(serde_json::Value::Null);
                                    format!("\"{}\"", val.to_string().replace('"', "\"\""))
                                })
                                .collect();
                            csv_out.push_str(&values.join(","));
                            csv_out.push('\n');
                        }
                    }
                }
            }

            (
                [
                    (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
                    (
                        header::CONTENT_DISPOSITION,
                        &format!("attachment; filename=\"{}.csv\"", name),
                    ),
                ],
                csv_out,
            )
                .into_response()
        }
        _ => {
            let paginated = match ReportPaginator::paginate(&report, &dataset, req.layout_name.as_deref()) {
                Ok(d) => d,
                Err(e) => {
                    return AppError::new(StatusCode::BAD_REQUEST, e.to_string())
                        .with_code("REPORT_PAGINATION_ERROR")
                        .into_response();
                }
            };
            Json(serde_json::json!({
                "dataset": dataset,
                "paginated": paginated,
            }))
            .into_response()
        }
    }
}

#[derive(Debug, Default, serde::Deserialize)]
struct StarterTemplateQuery {
    format: Option<String>,
}

fn collect_starter_columns(items: &[bosc_ir::ReportDataItemIR], out: &mut serde_json::Map<String, serde_json::Value>) {
    for di in items {
        for col in &di.columns {
            out.insert(
                col.name.clone(),
                serde_json::Value::String(format!("{{{{{}.{}}}}}", di.name, col.name)),
            );
        }
        collect_starter_columns(&di.data_items, out);
    }
}

async fn starter_template_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
    Query(query): Query<StarterTemplateQuery>,
) -> Response {
    let report = match engine.resolve_report(&name).await {
        Ok(Some(r)) => r,
        Ok(None) => {
            return AppError::new(StatusCode::NOT_FOUND, format!("report '{}' not found", name))
                .with_code("NOT_FOUND")
                .into_response();
        }
        Err(e) => {
            return AppError::from_runtime_error(&e)
                .with_code("REPORT_ERROR")
                .into_response();
        }
    };

    let mut sample_row = serde_json::Map::new();
    for ds in &report.data_sources {
        for col in &ds.columns {
            sample_row.insert(
                col.name.clone(),
                serde_json::Value::String(format!("{{{{{}.{}}}}}", ds.name, col.name)),
            );
        }
    }
    collect_starter_columns(&report.data_items, &mut sample_row);
    if sample_row.is_empty() {
        sample_row.insert("code".to_string(), serde_json::Value::String("{{Record.code}}".to_string()));
        sample_row.insert("description".to_string(), serde_json::Value::String("{{Record.description}}".to_string()));
    }

    let starter_dataset = crate::report_engine::ReportDataset {
        report_name: report.name.clone(),
        execution_time_utc: "{{ExecutionTimeUTC}}".to_string(),
        filters_applied: HashMap::new(),
        parameters_applied: HashMap::new(),
        root_items: HashMap::new(),
        flattened_rows: vec![serde_json::Value::Object(sample_row)],
        totals: HashMap::new(),
        total_records: 1,
        warnings: Vec::new(),
        nested_docs: HashMap::new(),
    };

    let fmt = query.format.as_deref().unwrap_or("docx").to_ascii_lowercase();
    if fmt == "xlsx" {
        let xlsx_bytes =
            render_excel_with_layout(&starter_dataset, &report, None);
        (
            [
                (
                    header::CONTENT_TYPE,
                    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                ),
                (
                    header::CONTENT_DISPOSITION,
                    &format!("attachment; filename=\"{}_Starter_Template.xlsx\"", name),
                ),
            ],
            xlsx_bytes,
        )
            .into_response()
    } else {
        let docx_bytes = render_word_with_template(&starter_dataset, &report, None);
        (
            [
                (
                    header::CONTENT_TYPE,
                    "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
                ),
                (
                    header::CONTENT_DISPOSITION,
                    &format!("attachment; filename=\"{}_Starter_Template.docx\"", name),
                ),
            ],
            docx_bytes,
        )
            .into_response()
    }
}

async fn store_durable_job(
    engine: &BosEngine,
    job: &ReportJobStatus,
    bytes: Option<&[u8]>,
) -> Result<(), sqlx::Error> {
    let pool = engine.pool().await;
    let company_id = job.company_id.filter(|id| !id.is_nil());
    sqlx::query(
        r#"
        INSERT INTO _bos_report_jobs (id, tenant_id, company_id, user_id, report_name, format, status, progress, error, result_bytes, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, NOW())
        ON CONFLICT (id) DO UPDATE SET
            status = EXCLUDED.status,
            progress = EXCLUDED.progress,
            error = EXCLUDED.error,
            company_id = COALESCE(EXCLUDED.company_id, _bos_report_jobs.company_id),
            user_id = COALESCE(EXCLUDED.user_id, _bos_report_jobs.user_id),
            result_bytes = COALESCE(EXCLUDED.result_bytes, _bos_report_jobs.result_bytes),
            updated_at = NOW()
        "#
    )
    .bind(&job.job_id)
    .bind(job.tenant_id)
    .bind(company_id)
    .bind(job.user_id)
    .bind(&job.report_name)
    .bind(&job.format)
    .bind(&job.status)
    .bind(job.progress as i32)
    .bind(job.error.as_deref())
    .bind(bytes)
    .execute(&pool)
    .await?;
    Ok(())
}

fn record_report_store_error(job_id: &str) {
    if let Ok(mut jobs) = REPORT_JOBS.write() {
        if let Some(job) = jobs.get_mut(job_id) {
            job.error = Some("The report job could not be stored.".to_string());
        }
    }
}

async fn fetch_durable_job(
    engine: &BosEngine,
    job_id: &str,
) -> Option<ReportJobStatus> {
    let pool = engine.read_pool().await;
    let row = sqlx::query(
        "SELECT id, tenant_id, user_id, report_name, format, status, progress, error, created_at FROM _bos_report_jobs WHERE id = $1"
    )
    .bind(job_id)
    .fetch_optional(&pool)
    .await
    .ok()??;

    let id: String = row.try_get("id").ok()?;
    let tenant_id: Option<uuid::Uuid> = row.try_get("tenant_id").ok();
    let user_id: Option<uuid::Uuid> = row.try_get("user_id").ok();
    let report_name: String = row.try_get("report_name").ok()?;
    let format: String = row.try_get("format").ok()?;
    let status: String = row.try_get("status").ok()?;
    let progress: i32 = row.try_get("progress").ok().unwrap_or(0);
    let error: Option<String> = row.try_get("error").ok();
    let created_at: chrono::DateTime<chrono::Utc> = row.try_get("created_at").ok().unwrap_or_else(chrono::Utc::now);

    Some(ReportJobStatus {
        job_id: id,
        report_name,
        status,
        progress: progress as u8,
        format,
        created_at: created_at.to_rfc3339(),
        completed_at: None,
        output_bytes: None,
        error,
        tenant_id,
        company_id: None,
        user_id,
    })
}

async fn fetch_durable_job_bytes(
    engine: &BosEngine,
    job_id: &str,
) -> Option<(Vec<u8>, String, String, Option<uuid::Uuid>, Option<uuid::Uuid>)> {
    let pool = engine.read_pool().await;
    let row = sqlx::query(
        "SELECT result_bytes, format, report_name, tenant_id, user_id FROM _bos_report_jobs WHERE id = $1 AND status = 'completed'"
    )
    .bind(job_id)
    .fetch_optional(&pool)
    .await
    .ok()??;

    let bytes: Vec<u8> = row.try_get("result_bytes").ok()?;
    let format: String = row.try_get("format").ok()?;
    let report_name: String = row.try_get("report_name").ok()?;
    let tenant_id: Option<uuid::Uuid> = row.try_get("tenant_id").ok();
    let user_id: Option<uuid::Uuid> = row.try_get("user_id").ok();

    Some((bytes, format, report_name, tenant_id, user_id))
}

async fn store_durable_template(
    engine: &BosEngine,
    template_key: &str,
    template_bytes: &[u8],
) {
    let pool = engine.pool().await;
    let res = sqlx::query(
        r#"
        INSERT INTO _bos_report_templates (template_key, template_bytes, updated_at)
        VALUES ($1, $2, NOW())
        ON CONFLICT (template_key) DO UPDATE SET
            template_bytes = EXCLUDED.template_bytes,
            updated_at = NOW()
        "#
    )
    .bind(template_key)
    .bind(template_bytes)
    .execute(&pool)
    .await;

    if let Err(e) = res {
        tracing::warn!("Failed to persist durable report template {template_key}: {e}");
    }
}

async fn fetch_durable_template(
    engine: &BosEngine,
    template_key: &str,
) -> Option<Vec<u8>> {
    let pool = engine.read_pool().await;
    let row = sqlx::query(
        "SELECT template_bytes FROM _bos_report_templates WHERE template_key = $1"
    )
    .bind(template_key)
    .fetch_optional(&pool)
    .await
    .ok()??;

    row.try_get("template_bytes").ok()
}

async fn upload_layout_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    headers: HeaderMap,
    Path(name): Path<String>,
    Query(query): Query<StarterTemplateQuery>,
    body: axum::body::Bytes,
) -> Response {
    let _ctx = match extract_context(&headers) {
        Ok(c) => c,
        Err(r) => return r,
    };

    if body.is_empty() {
        return AppError::new(StatusCode::BAD_REQUEST, "Uploaded template file is empty")
            .with_code("EMPTY_FILE")
            .into_response();
    }

    let fmt = query.format.as_deref().unwrap_or("word").to_ascii_lowercase();
    let kind_key = if fmt == "xlsx" || fmt == "excel" { "excel" } else { "word" };
    let tpl_key = format!("{}:{}", name, kind_key);
    REPORT_TEMPLATES.insert(tpl_key.clone(), Arc::new(body.to_vec()));
    store_durable_template(&engine, &tpl_key, &body).await;

    Json(serde_json::json!({
        "success": true,
        "report": name,
        "format": kind_key,
        "bytes_received": body.len(),
        "message": format!("Report {} layout template uploaded and registered successfully.", kind_key)
    }))
    .into_response()
}

async fn schedule_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    headers: HeaderMap,
    Path(name): Path<String>,
    Json(req): Json<ReportExecutionRequest>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(c) => c,
        Err(r) => return r,
    };

    match engine.check_permission(&ctx, &name, "Execute").await {
        Ok(true) => {}
        Ok(false) => {
            return AppError::new(StatusCode::FORBIDDEN, format!("Permission denied: cannot execute report '{}'", name))
                .with_code("FORBIDDEN")
                .into_response();
        }
        Err(e) => {
            return AppError::from_runtime_error(&e)
                .with_code("AUTH_ERROR")
                .into_response();
        }
    }

    let job_id = uuid::Uuid::new_v4().to_string();
    let initial_status = ReportJobStatus {
        job_id: job_id.clone(),
        report_name: name.clone(),
        status: "queued".to_string(),
        progress: 0,
        format: req.format.clone().unwrap_or_else(|| "pdf".to_string()),
        created_at: chrono::Utc::now().to_rfc3339(),
        completed_at: None,
        output_bytes: None,
        error: None,
        tenant_id: Some(ctx.tenant_id),
        company_id: if ctx.company_id.is_nil() { None } else { Some(ctx.company_id) },
        user_id: Some(ctx.user_id),
    };

    if let Ok(mut jobs) = REPORT_JOBS.write() {
        prune_report_jobs_locked(&mut jobs, None);
        jobs.insert(job_id.clone(), initial_status.clone());
    }

    let engine_clone = Arc::clone(&engine);
    let job_id_clone = job_id.clone();
    let name_clone = name.clone();
    let req_clone = req.clone();
    let ctx_clone = ctx.clone();

    // The queued row is written before the response so another node can read it.
    if let Err(e) = store_durable_job(&engine, &initial_status, None).await {
        tracing::warn!("Failed to persist queued report job {job_id}: {e}");
        if let Ok(mut jobs) = REPORT_JOBS.write() {
            jobs.remove(&job_id);
        }
        return AppError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "The report job could not be stored.",
        )
        .with_code("JOB_STORE_FAILED")
        .into_response();
    }

    tokio::spawn(async move {
        let running = {
            let mut snapshot = None;
            if let Ok(mut jobs) = REPORT_JOBS.write() {
                if let Some(j) = jobs.get_mut(&job_id_clone) {
                    j.status = "running".to_string();
                    j.progress = 10;
                    snapshot = Some(j.clone());
                }
            }
            snapshot
        };
        if let Some(snapshot) = running {
            if let Err(e) = store_durable_job(&engine_clone, &snapshot, None).await {
                tracing::warn!("Failed to persist running report job {job_id_clone}: {e}");
                record_report_store_error(&job_id_clone);
            }
        }

        let run_res = async {
            let report = engine_clone
                .resolve_report(&name_clone)
                .await?
                .ok_or_else(|| RuntimeError::NotFound("Report".to_string(), name_clone.clone()))?;

            engine_clone.reject_masked_report_filters(&ctx_clone, &report, &req_clone.filters).await?;
            let pool = engine_clone.read_pool().await;
            let session = DbSession::begin_with_context(&pool, &ctx_clone).await?;
            let report_engine = ReportEngine::new(&pool, &session, &ctx_clone);

            if let Ok(mut jobs) = REPORT_JOBS.write() {
                if let Some(j) = jobs.get_mut(&job_id_clone) {
                    j.progress = 40;
                }
            }

            // Scheduled jobs may pull up to the hard row ceiling unless the caller set a tighter limit.
            let mut exec_req = req_clone.clone();
            if exec_req.limit.is_none() {
                exec_req.limit = Some(500_000);
            }

            let mut dataset = report_engine.execute(&report, &exec_req).await?;
            hydrate_nested_subreports(
                &engine_clone,
                &ctx_clone,
                &report,
                &exec_req,
                &mut dataset,
                0,
                &mut std::collections::HashSet::new(),
            )
            .await?;

            if dataset.total_records > 100_000 {
                tracing::warn!(
                    job_id = %job_id_clone,
                    rows = dataset.total_records,
                    "Scheduled report exceeded soft guidance of 100000 rows"
                );
            }
            for w in &dataset.warnings {
                tracing::warn!(job_id = %job_id_clone, warning = %w, "Report execution warning");
            }

            if let Ok(mut jobs) = REPORT_JOBS.write() {
                if let Some(j) = jobs.get_mut(&job_id_clone) {
                    j.progress = 70;
                }
            }

            let format = req_clone.format.as_deref().unwrap_or("pdf").to_ascii_lowercase();
            let bytes = match format.as_str() {
                "xlsx" => render_excel_with_layout(
                    &dataset,
                    &report,
                    req_clone.layout_name.as_deref(),
                ),
                "docx" => {
                    let tpl_key = format!("{}:word", name_clone);
                    let tpl_bytes = fetch_durable_template(&engine_clone, &tpl_key)
                        .await
                        .map(Arc::new)
                        .or_else(|| REPORT_TEMPLATES.get(&tpl_key));
                    render_word_with_template(&dataset, &report, tpl_bytes.as_deref().map(|v| v.as_slice()))
                }
                "csv" => {
                    let mut csv_out = String::new();
                    if let Some(first) = dataset.flattened_rows.first() {
                        if let Some(obj) = first.as_object() {
                            let headers: Vec<&str> = obj.keys().map(|k| k.as_str()).collect();
                            let header_line: Vec<String> = headers.iter().map(|h| escape_csv_field(h)).collect();
                            csv_out.push_str(&header_line.join(","));
                            csv_out.push('\n');
                            for row in &dataset.flattened_rows {
                                if let Some(row_obj) = row.as_object() {
                                    let values: Vec<String> = headers
                                        .iter()
                                        .map(|h| {
                                            row_obj
                                                .get(*h)
                                                .map(format_csv_cell)
                                                .unwrap_or_else(|| "\"\"".to_string())
                                        })
                                        .collect();
                                    csv_out.push_str(&values.join(","));
                                    csv_out.push('\n');
                                }
                            }
                        }
                    }
                    csv_out.into_bytes()
                }
                _ => {
                    let doc = ReportPaginator::paginate(&report, &dataset, req_clone.layout_name.as_deref())
                        .map_err(|e| RuntimeError::Execution(e.to_string()))?;
                    render_pdf(&doc).map_err(RuntimeError::Execution)?
                }
            };
            Ok::<Vec<u8>, RuntimeError>(bytes)
        }
        .await;

        let finished = {
            let mut persist = None;
            if let Ok(mut jobs) = REPORT_JOBS.write() {
                if let Some(j) = jobs.get_mut(&job_id_clone) {
                    match run_res {
                        Ok(bytes) => {
                            const MAX_REPORT_BYTES: usize = 50 * 1024 * 1024; // 50 MiB cap (SCL-04)
                            if bytes.len() > MAX_REPORT_BYTES {
                                j.status = "failed".to_string();
                                j.error = Some("Report output exceeded maximum allowed size (50 MiB)".to_string());
                                persist = Some((j.clone(), None));
                            } else {
                                j.status = "completed".to_string();
                                j.progress = 100;
                                j.completed_at = Some(chrono::Utc::now().to_rfc3339());
                                let snapshot = j.clone();
                                j.output_bytes = Some(bytes.clone());
                                persist = Some((snapshot, Some(bytes)));
                            }
                        }
                        Err(e) => {
                            tracing::warn!(target: "bos::reports", "report job failed: {e}");
                            j.status = "failed".to_string();
                            j.error = Some("The request could not be completed.".to_string());
                            persist = Some((j.clone(), None));
                        }
                    }
                }
                prune_report_jobs_locked(&mut jobs, Some(&job_id_clone));
            }
            persist
        };
        if let Some((snapshot, bytes)) = finished {
            if snapshot.status == "completed" {
                if let Some(ref out) = bytes {
                    if let Err(e) = email_scheduled_report_if_requested(
                        &engine_clone,
                        &ctx_clone,
                        &name_clone,
                        &req_clone,
                        out,
                    )
                    .await
                    {
                        tracing::warn!(
                            target: "bos::reports",
                            "scheduled report email failed for job {job_id_clone}: {e}"
                        );
                    }
                }
            }
            if let Err(e) = store_durable_job(&engine_clone, &snapshot, bytes.as_deref()).await {
                tracing::warn!("Failed to persist finished report job {job_id_clone}: {e}");
                record_report_store_error(&job_id_clone);
            }
        }
    });

    Json(serde_json::json!({
        "job_id": job_id,
        "status": "queued",
        "poll_url": format!("/api/v1/reports/jobs/{}", job_id),
        "download_url": format!("/api/v1/reports/jobs/{}/download", job_id),
    }))
    .into_response()
}

async fn job_status_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(c) => c,
        Err(r) => return r,
    };

    let job = if let Some(j) = fetch_durable_job(&engine, &id).await {
        Some(j)
    } else {
        REPORT_JOBS.read().ok().and_then(|m| m.get(&id).cloned())
    };

    match job {
        Some(j) => {
            if !ctx.tenant_id.is_nil() && j.tenant_id.is_some() && j.tenant_id != Some(ctx.tenant_id) {
                return AppError::new(StatusCode::FORBIDDEN, "Access denied to report job")
                    .with_code("FORBIDDEN")
                    .into_response();
            }
            if !crate::is_privileged_role(&ctx.roles) && j.user_id.is_some() && j.user_id != Some(ctx.user_id) {
                return AppError::new(StatusCode::FORBIDDEN, "Access denied to report job")
                    .with_code("FORBIDDEN")
                    .into_response();
            }
            Json(j).into_response()
        }
        None => AppError::new(StatusCode::NOT_FOUND, format!("Job {} not found", id))
            .with_code("NOT_FOUND")
            .into_response(),
    }
}

async fn job_download_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(c) => c,
        Err(r) => return r,
    };

    // 1. Check durable PostgreSQL store (multi-node shared storage)
    if let Some((bytes, format, report_name, tenant_id, user_id)) = fetch_durable_job_bytes(&engine, &id).await {
        if !ctx.tenant_id.is_nil() && tenant_id.is_some() && tenant_id != Some(ctx.tenant_id) {
            return AppError::new(StatusCode::FORBIDDEN, "Access denied to report job")
                .with_code("FORBIDDEN")
                .into_response();
        }
        if !crate::is_privileged_role(&ctx.roles) && user_id.is_some() && user_id != Some(ctx.user_id) {
            return AppError::new(StatusCode::FORBIDDEN, "Access denied to report job")
                .with_code("FORBIDDEN")
                .into_response();
        }
        let content_type = match format.as_str() {
            "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            "csv" => "text/csv; charset=utf-8",
            _ => "application/pdf",
        };
        let filename = format!("{}_{}.{}", report_name, id, format);
        return (
            [
                (header::CONTENT_TYPE, content_type),
                (
                    header::CONTENT_DISPOSITION,
                    &format!("attachment; filename=\"{}\"", filename),
                ),
            ],
            bytes,
        )
            .into_response();
    }

    // 2. Fall back to local memory store (for unit tests / detached engines)
    let job = REPORT_JOBS.read().ok().and_then(|m| m.get(&id).cloned());
    match job {
        Some(j) if j.status == "completed" => {
            if !ctx.tenant_id.is_nil() && j.tenant_id.is_some() && j.tenant_id != Some(ctx.tenant_id) {
                return AppError::new(StatusCode::FORBIDDEN, "Access denied to report job")
                    .with_code("FORBIDDEN")
                    .into_response();
            }
            if !crate::is_privileged_role(&ctx.roles) && j.user_id.is_some() && j.user_id != Some(ctx.user_id) {
                return AppError::new(StatusCode::FORBIDDEN, "Access denied to report job")
                    .with_code("FORBIDDEN")
                    .into_response();
            }
            let bytes = j.output_bytes.unwrap_or_default();
            let content_type = match j.format.as_str() {
                "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
                "csv" => "text/csv; charset=utf-8",
                _ => "application/pdf",
            };
            let filename = format!("{}_{}.{}", j.report_name, j.job_id, j.format);
            (
                [
                    (header::CONTENT_TYPE, content_type),
                    (
                        header::CONTENT_DISPOSITION,
                        &format!("attachment; filename=\"{}\"", filename),
                    ),
                ],
                bytes,
            )
                .into_response()
        }
        Some(j) => AppError::new(
            StatusCode::BAD_REQUEST,
            format!("Job {} is not completed yet (status: {})", id, j.status),
        )
        .with_code("JOB_NOT_READY")
        .into_response(),
        None => AppError::new(StatusCode::NOT_FOUND, format!("Job {} not found", id))
            .with_code("NOT_FOUND")
            .into_response(),
    }
}

#[derive(Clone)]
struct SubreportHydrateSpec {
    name: String,
    param_map: Option<serde_json::Value>,
}

fn collect_subreport_specs(report: &bosc_ir::CompiledReportIR) -> Vec<SubreportHydrateSpec> {
    let mut specs: Vec<SubreportHydrateSpec> = Vec::new();
    for layout in &report.layouts {
        for band in &layout.bands {
            for ctrl in &band.controls {
                if ctrl.kind != bosc_ir::ReportControlKind::Subreport {
                    continue;
                }
                let Some(n) = ctrl
                    .properties
                    .get("reportName")
                    .or_else(|| ctrl.properties.get("report_name"))
                    .and_then(|v| v.as_str())
                    .or(ctrl.source_expr.as_deref())
                else {
                    continue;
                };
                let n = n.trim().trim_start_matches('=').to_string();
                if n.is_empty() || specs.iter().any(|s: &SubreportHydrateSpec| s.name == n) {
                    continue;
                }
                let param_map = ctrl
                    .properties
                    .get("paramMap")
                    .or_else(|| ctrl.properties.get("param_map"))
                    .cloned()
                    .and_then(|v| {
                        if let Some(s) = v.as_str() {
                            serde_json::from_str(s).ok()
                        } else if v.is_object() {
                            Some(v)
                        } else {
                            None
                        }
                    });
                specs.push(SubreportHydrateSpec {
                    name: n,
                    param_map,
                });
            }
        }
    }
    specs
}

/// Map child←parent parameters. Values may be parent param names, `=Parameters!X.Value`, or literals.
fn apply_subreport_param_map(
    parent_req: &ReportExecutionRequest,
    param_map: Option<&serde_json::Value>,
) -> std::collections::HashMap<String, serde_json::Value> {
    let mut child = parent_req.parameters.clone();
    let Some(obj) = param_map.and_then(|v| v.as_object()) else {
        return child;
    };
    for (child_key, src) in obj {
        if let Some(raw) = src.as_str() {
            let s = raw.trim();
            let from_param = s
                .strip_prefix('=')
                .unwrap_or(s)
                .trim()
                .strip_prefix("Parameters!")
                .map(|rest| rest.trim_end_matches(".Value").trim().to_string())
                .or_else(|| {
                    if parent_req.parameters.contains_key(s) {
                        Some(s.to_string())
                    } else {
                        None
                    }
                });
            if let Some(pname) = from_param {
                if let Some(v) = parent_req.parameters.get(&pname) {
                    child.insert(child_key.clone(), v.clone());
                    continue;
                }
            }
            child.insert(child_key.clone(), serde_json::Value::String(s.to_string()));
        } else {
            child.insert(child_key.clone(), src.clone());
        }
    }
    child
}

/// Resolve/execute/paginate nested subreports into `dataset.nested_docs` (depth ≤ 3, cycle-safe).
async fn hydrate_nested_subreports(
    engine: &BosEngine,
    ctx: &crate::SessionContext,
    report: &bosc_ir::CompiledReportIR,
    req: &ReportExecutionRequest,
    dataset: &mut ReportDataset,
    depth: u8,
    stack: &mut std::collections::HashSet<String>,
) -> Result<(), RuntimeError> {
    if depth >= 3 {
        return Ok(());
    }
    for spec in collect_subreport_specs(report) {
        let child_name = spec.name.clone();
        if !stack.insert(child_name.clone()) {
            return Err(RuntimeError::Execution(format!(
                "Subreport cycle detected at '{child_name}' (hydrate failed)"
            )));
        }
        let child = engine
            .resolve_report(&child_name)
            .await?
            .ok_or_else(|| {
                RuntimeError::NotFound("Report".to_string(), child_name.clone())
            })?;
        engine.reject_masked_report_filters(ctx, &child, &req.filters).await?;
        let pool = engine.read_pool().await;
        let session = DbSession::begin_with_context(&pool, ctx).await?;
        let child_engine = ReportEngine::new(&pool, &session, ctx);
        let mut child_req = req.clone();
        child_req.parameters = apply_subreport_param_map(req, spec.param_map.as_ref());
        let mut child_ds = child_engine.execute(&child, &child_req).await.map_err(|e| {
            RuntimeError::Execution(format!(
                "Subreport '{child_name}' hydrate failed: {e}"
            ))
        })?;
        Box::pin(hydrate_nested_subreports(
            engine,
            ctx,
            &child,
            &child_req,
            &mut child_ds,
            depth + 1,
            stack,
        ))
        .await?;
        let doc = ReportPaginator::paginate(&child, &child_ds, child_req.layout_name.as_deref())
            .map_err(|e| {
                RuntimeError::Execution(format!(
                    "Subreport '{child_name}' pagination failed: {e}"
                ))
            })?;
        dataset.nested_docs.insert(child_name.clone(), doc);
        stack.remove(&child_name);
        let _ = session.commit().await;
    }
    Ok(())
}

async fn email_scheduled_report_if_requested(
    engine: &BosEngine,
    ctx: &crate::SessionContext,
    report_name: &str,
    req: &ReportExecutionRequest,
    bytes: &[u8],
) -> Result<(), RuntimeError> {
    if req.email_to.is_empty() {
        return Ok(());
    }
    use base64::Engine as _;
    let fmt = req.format.as_deref().unwrap_or("pdf").to_ascii_lowercase();
    let (ext, content_type) = match fmt.as_str() {
        "xlsx" => (
            "xlsx",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        ),
        "docx" => (
            "docx",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        ),
        "csv" => ("csv", "text/csv"),
        _ => ("pdf", "application/pdf"),
    };
    let filename = format!("{report_name}.{ext}");
    let subject = req
        .email_subject
        .clone()
        .unwrap_or_else(|| format!("BOS Report: {report_name}"));
    let attachment = crate::email_client::EmailAttachment {
        filename,
        content_type: content_type.to_string(),
        content_base64: base64::engine::general_purpose::STANDARD.encode(bytes),
    };
    let outbound = crate::email_client::OutboundEmailRequest {
        to: req.email_to.clone(),
        cc: Vec::new(),
        bcc: Vec::new(),
        reply_to: None,
        from_name: None,
        subject,
        text_body: Some(format!(
            "Attached is the scheduled BOS report '{report_name}' ({ext})."
        )),
        html_body: Some(format!(
            "<p>Attached is the scheduled BOS report <strong>{}</strong> ({}).</p>",
            report_name, ext
        )),
        scenario: "ReportDelivery".to_string(),
        account_id: None,
        template_code: None,
        priority: "Normal".to_string(),
        attachments: vec![attachment],
        headers: Default::default(),
        idempotency_key: Some(format!("report:{report_name}:{}", uuid::Uuid::new_v4())),
        correlation_id: None,
        queued_by: None,
    };
    let pool = engine.pool().await;
    let session = DbSession::begin_with_context(&pool, ctx).await?;
    let cfg = engine.email_config();
    crate::email_client::enqueue_in_session(&session, ctx, outbound, cfg.as_ref()).await?;
    session.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_completed_job(id: &str, completed_at: &str, size: usize) -> ReportJobStatus {
        ReportJobStatus {
            job_id: id.to_string(),
            report_name: "Test".to_string(),
            status: "completed".to_string(),
            progress: 100,
            format: "pdf".to_string(),
            created_at: completed_at.to_string(),
            completed_at: Some(completed_at.to_string()),
            output_bytes: Some(vec![0u8; size]),
            error: None,
            tenant_id: None,
            company_id: None,
            user_id: None,
        }
    }

    #[test]
    fn report_job_pruning_caps_cached_output_bytes() {
        let mut jobs = HashMap::new();
        // 3 x 30 MiB = 90 MiB > 64 MiB ceiling
        jobs.insert("j1".to_string(), dummy_completed_job("j1", "2026-11-14T01:00:00Z", 30 * 1024 * 1024));
        jobs.insert("j2".to_string(), dummy_completed_job("j2", "2026-11-14T02:00:00Z", 30 * 1024 * 1024));
        jobs.insert("j3".to_string(), dummy_completed_job("j3", "2026-11-14T03:00:00Z", 30 * 1024 * 1024));

        prune_report_jobs_locked(&mut jobs, Some("j3"));

        let total: usize = jobs.values().filter_map(|j| j.output_bytes.as_ref().map(|b| b.len())).sum();
        assert!(total <= MAX_REPORT_CACHE_BYTES, "total cached bytes {total} exceeded cap");
        // Oldest job payload evicted first; newest kept
        assert!(jobs["j1"].output_bytes.is_none());
        assert!(jobs["j3"].output_bytes.is_some());
    }

    #[test]
    fn csv_cell_formatting_follows_rfc4180_without_double_quoting() {
        assert_eq!(format_csv_cell(&serde_json::Value::Null), "\"\"");
        assert_eq!(format_csv_cell(&serde_json::json!("Acme Corp")), "\"Acme Corp\"");
        assert_eq!(format_csv_cell(&serde_json::json!("a\"b")), "\"a\"\"b\"");
        assert_eq!(format_csv_cell(&serde_json::json!(42)), "\"42\"");
        assert_eq!(format_csv_cell(&serde_json::json!(true)), "\"true\"");
    }

    #[test]
    fn subreport_param_map_copies_parent_and_parameters_bang() {
        let mut parent = ReportExecutionRequest::default();
        parent
            .parameters
            .insert("FromDate".into(), serde_json::json!("2026-01-01"));
        parent
            .parameters
            .insert("Company".into(), serde_json::json!("ACME"));
        let map = serde_json::json!({
            "ChildFrom": "=Parameters!FromDate.Value",
            "Co": "Company",
            "Literal": "fixed"
        });
        let child = apply_subreport_param_map(&parent, Some(&map));
        assert_eq!(child.get("ChildFrom").and_then(|v| v.as_str()), Some("2026-01-01"));
        assert_eq!(child.get("Co").and_then(|v| v.as_str()), Some("ACME"));
        assert_eq!(child.get("Literal").and_then(|v| v.as_str()), Some("fixed"));
    }
}
