use super::*;

#[derive(Debug, Deserialize, Default)]
pub struct EntityQuery {
    pub fields: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    pub page: Option<i64>,
    pub sort: Option<String>,
    pub filter: Option<String>,
    pub count: Option<bool>,
    pub after: Option<String>,
    pub stream: Option<bool>,
}

pub(super) async fn query_entities(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(table): Path<String>,
    Query(query): Query<EntityQuery>,
    ResolvedSession(ctx): ResolvedSession,
) -> Response {
    if let Err(resp) = require_entity_permission(&engine, &ctx, &table, "read").await {
        return resp;
    }
    let fields_vec: Option<Vec<String>> = query.fields.as_ref().map(|s| {
        s.split(',')
            .map(|f| f.trim().to_string())
            .filter(|f| !f.is_empty())
            .collect()
    });

    let params = crate::EntityQueryParams {
        fields: fields_vec,
        limit: query.limit,
        offset: query.offset,
        page: query.page,
        sort: query.sort,
        filter: query.filter,
        count: query.count,
        after: query.after,
    };

    // Fast path: zero-copy PostgreSQL wire-pipelined JSON stream when requested and unmasked.
    if query.stream == Some(true)
        && engine
            .fields_to_mask(&ctx, &table)
            .await
            .is_ok_and(|m| m.is_empty())
    {
        match engine.query_records_stream_json(&table, &params, &ctx).await {
            Ok(raw_json) => {
                return (
                    StatusCode::OK,
                    [(axum::http::header::CONTENT_TYPE, "application/json")],
                    raw_json,
                )
                    .into_response();
            }
            Err(e) => return AppError::from_runtime_error(&e).into_response(),
        }
    }

    match engine.query_records_paginated(&table, &params, &ctx).await {
        Ok(result) => {
            let body = match sonic_rs::to_string(&result) {
                Ok(s) => s,
                Err(e) => {
                    return AppError::new(StatusCode::INTERNAL_SERVER_ERROR, format!("JSON serialization failed: {e}"),
                    )
                    .into_response();
                }
            };
            let mut response = (
                StatusCode::OK,
                [(axum::http::header::CONTENT_TYPE, "application/json")],
                body,
            )
                .into_response();
            let headers_mut = response.headers_mut();
            if let Ok(v) = HeaderValue::from_str(&result.total.to_string()) {
                headers_mut.insert("x-total-count", v);
            }
            if let Ok(v) = HeaderValue::from_str(&result.page.to_string()) {
                headers_mut.insert("x-page", v);
            }
            if let Ok(v) = HeaderValue::from_str(&result.limit.to_string()) {
                headers_mut.insert("x-limit", v);
            }
            if let Ok(v) = HeaderValue::from_str(&result.has_more.to_string()) {
                headers_mut.insert("x-has-more", v);
            }
            response
        }
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

pub(super) async fn get_entity(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path((table, id)): Path<(String, String)>,
    Query(query): Query<EntityQuery>,
    ResolvedSession(ctx): ResolvedSession,
) -> Response {
    if let Err(resp) = require_entity_permission(&engine, &ctx, &table, "read").await {
        return resp;
    }
    let id_uuid = match Uuid::parse_str(&id) {
        Ok(u) => u,
        Err(_) => {
            return AppError::new(StatusCode::BAD_REQUEST, "Invalid UUID format".to_string())
                .into_response();
        }
    };
    let fields_vec: Option<Vec<String>> = query.fields.map(|s| {
        s.split(',')
            .map(|f| f.trim().to_string())
            .filter(|f| !f.is_empty())
            .collect()
    });

    match engine
        .get_record(&table, id_uuid, fields_vec.as_deref(), &ctx)
        .await
    {
        Ok(Some(item)) => match sonic_rs::to_string(&item) {
            Ok(body) => (
                StatusCode::OK,
                [(axum::http::header::CONTENT_TYPE, "application/json")],
                body,
            )
                .into_response(),
            Err(e) => AppError::new(StatusCode::INTERNAL_SERVER_ERROR, format!("JSON serialization failed: {e}"),
            )
            .into_response(),
        },
        Ok(None) => AppError::new(StatusCode::NOT_FOUND, format!("Record not found in {}", table),
        )
        .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

pub(super) async fn get_entity_schema_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(table): Path<String>,
    ResolvedSession(ctx): ResolvedSession,
) -> Response {
    if let Err(resp) = require_entity_permission(&engine, &ctx, &table, "read").await {
        return resp;
    }
    match engine.get_entity_schema(&table, &ctx).await {
        Ok(schema) => (StatusCode::OK, Json(schema)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

fn idempotency_key_from(headers: &HeaderMap) -> Option<String> {
    headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn map_idempotency_check(check: crate::IdempotencyCheck) -> Option<Response> {
    match check {
        crate::IdempotencyCheck::Replay(status, body) => Some((status, Json(body)).into_response()),
        crate::IdempotencyCheck::Conflict => Some(
            (
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "error": "Idempotency key reused with a different request payload.",
                    "reason": "IDEMPOTENCY_CONFLICT"
                })),
            )
                .into_response(),
        ),
        crate::IdempotencyCheck::InProgress => Some(
            (
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "error": "A request with this Idempotency-Key is currently in progress.",
                    "reason": "IDEMPOTENCY_IN_PROGRESS"
                })),
            )
                .into_response(),
        ),
        crate::IdempotencyCheck::Miss => None,
    }
}

pub(super) async fn replay_idempotent(
    engine: &BosEngine,
    ctx: &SessionContext,
    headers: &HeaderMap,
    request_hash: &str,
) -> Option<Response> {
    let key = idempotency_key_from(headers)?;
    match engine
        .check_idempotency_with_hash(ctx.tenant_id, &key, request_hash)
        .await
    {
        Ok(crate::IdempotencyCheck::Miss) => {
            match engine
                .claim_idempotency_key(ctx.tenant_id, &key, request_hash)
                .await
            {
                Ok(true) => None,
                Ok(false) => {
                    if let Ok(recheck) = engine
                        .check_idempotency_with_hash(ctx.tenant_id, &key, request_hash)
                        .await
                    {
                        map_idempotency_check(recheck)
                            .or_else(|| map_idempotency_check(crate::IdempotencyCheck::InProgress))
                    } else {
                        map_idempotency_check(crate::IdempotencyCheck::InProgress)
                    }
                }
                Err(e) => {
                    tracing::warn!("Idempotency claim failed: {e}");
                    None
                }
            }
        }
        Ok(other) => map_idempotency_check(other),
        Err(e) => {
            tracing::warn!("Idempotency lookup failed: {e}");
            None
        }
    }
}

pub(super) async fn release_idempotent(engine: &BosEngine, ctx: &SessionContext, headers: &HeaderMap) {
    if let Some(key) = idempotency_key_from(headers) {
        let _ = engine.release_idempotency_claim(ctx.tenant_id, &key).await;
    }
}

pub(super) async fn store_idempotent(
    engine: &BosEngine,
    ctx: &SessionContext,
    headers: &HeaderMap,
    request_hash: &str,
    status: StatusCode,
    body: &serde_json::Value,
) {
    if let Some(key) = idempotency_key_from(headers) {
        let _ = engine
            .save_idempotency(ctx.tenant_id, &key, request_hash, status, body)
            .await;
    }
}

/// Converts a QuickJS `_system_messages` item (string or structured object) into a `Notification`.
pub(super) fn notification_from_system_message(m: &serde_json::Value) -> Option<crate::Notification> {
    if let Some(s) = m.as_str() {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return None;
        }
        return Some(crate::Notification::info(trimmed));
    }
    let obj = m.as_object()?;
    let msg_str = obj
        .get("message")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let sev = match obj
        .get("type")
        .or_else(|| obj.get("severity"))
        .and_then(|v| v.as_str())
        .unwrap_or("info")
        .to_ascii_lowercase()
        .as_str()
    {
        "error" => crate::NotificationSeverity::Error,
        "warning" => crate::NotificationSeverity::Warning,
        "success" => crate::NotificationSeverity::Success,
        _ => crate::NotificationSeverity::Info,
    };
    let mut notif = crate::Notification::new(sev, crate::NotificationTarget::Toast, msg_str);
    if let Some(title) = obj
        .get("title")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        notif.title = Some(title.to_string());
    }
    Some(notif)
}

pub(super) async fn create_entity(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(table): Path<String>,
    ResolvedSession(ctx): ResolvedSession,
    headers: HeaderMap,
    Json(payload): Json<serde_json::Value>,
) -> Response {
    if let Err(resp) = require_entity_permission(&engine, &ctx, &table, "insert").await {
        return resp;
    }
    let req_hash = crate::json_sha256_checksum(&serde_json::json!({
        "op": "insert",
        "table": &table,
        "payload": &payload
    }));
    if let Some(replay) = replay_idempotent(&engine, &ctx, &headers, &req_hash).await {
        return replay;
    }

    match engine
        .insert_record_with_messages(&table, payload, &ctx)
        .await
    {
        Ok((id, messages)) => {
            let mut notifs = vec![crate::Notification::success(format!(
                "Record created in {}",
                table
            ))];
            for m in &messages {
                if let Some(notif) = notification_from_system_message(m) {
                    notifs.push(notif);
                }
            }
            let body = serde_json::json!({
                "success": true,
                "_id": id,
                "message": format!("Record created in {}", table),
                "messages": messages
            });
            store_idempotent(&engine, &ctx, &headers, &req_hash, StatusCode::CREATED, &body).await;
            json_response_with_notifications(StatusCode::CREATED, body, notifs)
        }
        Err(e) => {
            release_idempotent(&engine, &ctx, &headers).await;
            AppError::from_runtime_error(&e).into_response()
        }
    }
}

#[derive(Debug, serde::Deserialize)]
#[serde(untagged)]
pub(super) enum BatchOperationsPayload {
    Direct(Vec<crate::BatchOperation>),
    Wrapped { operations: Vec<crate::BatchOperation> },
}

pub(super) async fn mutate_batch_entities(
    Extension(engine): Extension<Arc<BosEngine>>,
    ResolvedSession(ctx): ResolvedSession,
    headers: HeaderMap,
    Json(payload): Json<BatchOperationsPayload>,
) -> Response {
    let ops = match payload {
        BatchOperationsPayload::Direct(ops) => ops,
        BatchOperationsPayload::Wrapped { operations } => operations,
    };

    for op in &ops {
        let (table, perm) = match op {
            crate::BatchOperation::Insert { table, .. } => (table, "insert"),
            crate::BatchOperation::Update { table, .. } => (table, "update"),
            crate::BatchOperation::Delete { table, .. } => (table, "delete"),
        };
        if let Err(resp) = require_entity_permission(&engine, &ctx, table, perm).await {
            return resp;
        }
    }

    let req_hash = crate::json_sha256_checksum(&serde_json::json!({
        "op": "batch_mutate",
        "ops": &ops,
    }));
    if let Some(replay) = replay_idempotent(&engine, &ctx, &headers, &req_hash).await {
        return replay;
    }

    match engine.mutate_batch(ops, &ctx).await {
        Ok(results) => {
            let body = serde_json::json!({
                "success": true,
                "count": results.len(),
                "data": results,
            });
            store_idempotent(&engine, &ctx, &headers, &req_hash, StatusCode::OK, &body).await;
            (StatusCode::OK, Json(body)).into_response()
        }
        Err(e) => {
            release_idempotent(&engine, &ctx, &headers).await;
            AppError::from_runtime_error(&e).into_response()
        }
    }
}

pub(super) async fn create_entities_batch(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(table): Path<String>,
    ResolvedSession(ctx): ResolvedSession,
    headers: HeaderMap,
    Json(records): Json<Vec<serde_json::Value>>,
) -> Response {
    if let Err(resp) = require_entity_permission(&engine, &ctx, &table, "insert").await {
        return resp;
    }
    let req_hash = crate::json_sha256_checksum(&serde_json::json!({
        "op": "batch_insert",
        "table": &table,
        "records": &records
    }));
    if let Some(replay) = replay_idempotent(&engine, &ctx, &headers, &req_hash).await {
        return replay;
    }

    match engine.insert_records_batch(&table, records, &ctx).await {
        Ok(ids) => {
            let body = serde_json::json!({
                "success": true,
                "count": ids.len(),
                "ids": ids,
                "message": format!("{} records created in {}", ids.len(), table)
            });
            store_idempotent(&engine, &ctx, &headers, &req_hash, StatusCode::CREATED, &body).await;
            (StatusCode::CREATED, Json(body)).into_response()
        }
        Err(e) => {
            release_idempotent(&engine, &ctx, &headers).await;
            AppError::from_runtime_error(&e).into_response()
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct TransitionRequest {
    pub from_state: String,
    pub to_state: String,
    pub action: String,
    pub status_column: Option<String>,
    pub comments: Option<String>,
    pub params: Option<serde_json::Value>,
}

pub(super) async fn execute_transition(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path((table, id)): Path<(String, String)>,
    ResolvedSession(ctx): ResolvedSession,
    Json(req): Json<TransitionRequest>,
) -> Response {
    if let Err(resp) = require_entity_permission(&engine, &ctx, &table, "modify").await {
        return resp;
    }
    let record_id = match Uuid::parse_str(&id) {
        Ok(u) => u,
        Err(_) => {
            return AppError::new(StatusCode::BAD_REQUEST, "Invalid UUID format".to_string())
                .into_response();
        }
    };
    let status_col = req.status_column.as_deref().unwrap_or("status");

    match engine
        .transition_state(
            &table,
            record_id,
            status_col,
            &req.from_state,
            &req.to_state,
            &req.action,
            req.comments.as_deref(),
            req.params,
            &ctx,
        )
        .await
    {
        Ok(_) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "success": true,
                "message": format!("Transitioned {} from '{}' to '{}'", record_id, req.from_state, req.to_state),
                "messages": [
                    {
                        "id": format!("msg_{}", &Uuid::new_v4().to_string().replace("-", "")[..8]),
                        "type": "success",
                        "title": "State Transitioned",
                        "message": format!("Entity {} transitioned from '{}' to '{}'", table, req.from_state, req.to_state),
                        "duration": 4000
                    }
                ]
            })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

pub(super) async fn get_state_history(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path((table, id)): Path<(String, String)>,
    ResolvedSession(ctx): ResolvedSession,
) -> Response {
    if let Err(resp) = require_entity_permission(&engine, &ctx, &table, "read").await {
        return resp;
    }
    let record_id = match Uuid::parse_str(&id) {
        Ok(u) => u,
        Err(_) => {
            return AppError::new(StatusCode::BAD_REQUEST, "Invalid UUID format".to_string())
                .into_response();
        }
    };
    let safe_table = match crate::sanitize_identifier(&crate::to_snake_case(&table)) {
        Ok(s) => s,
        Err(_) => {
            return AppError::new(StatusCode::BAD_REQUEST, "Invalid table name".to_string())
                .with_code("INVALID_TABLE")
                .into_response();
        }
    };
    let history_table = format!("{safe_table}_state_history");
    if crate::sanitize_identifier(&history_table).is_err() {
        return AppError::new(StatusCode::BAD_REQUEST, "Invalid table name".to_string())
            .with_code("INVALID_TABLE")
            .into_response();
    }

    let pool = engine.pool().await;
    let mut tx = match pool.begin().await {
        Ok(tx) => tx,
        Err(e) => return AppError::from_runtime_error(&e.into()).into_response(),
    };
    if let Err(e) = engine.apply_isolation_context(&mut tx, &ctx).await {
        return AppError::from_runtime_error(&e).into_response();
    }
    let flags = sqlx::query_as::<_, (bool, bool)>(
        "SELECT EXISTS(SELECT 1 FROM information_schema.columns WHERE table_schema = 'public' AND table_name = $1 AND column_name = '_tenant_id'), EXISTS(SELECT 1 FROM information_schema.columns WHERE table_schema = 'public' AND table_name = $1 AND column_name = '_company_id')",
    )
    .bind(&history_table)
    .fetch_one(&mut *tx)
    .await;
    let (has_tenant, has_company) = match flags {
        Ok(v) => v,
        Err(e) => {
            return AppError::from_runtime_error(&RuntimeError::DatabaseError(e)).into_response();
        }
    };

    let mut query = format!(
        "SELECT to_jsonb(h.*) FROM \"{history_table}\" h WHERE h.\"entity_id\" = $1"
    );
    let mut slot = 2;
    if has_tenant {
        if ctx.tenant_id.is_nil() {
            query.push_str(" AND h.\"_tenant_id\" IS NULL");
        } else {
            query.push_str(&format!(" AND h.\"_tenant_id\" = ${slot}"));
            slot += 1;
        }
    }
    if has_company {
        if ctx.company_id.is_nil() {
            query.push_str(" AND h.\"_company_id\" IS NULL");
        } else {
            query.push_str(&format!(" AND h.\"_company_id\" = ${slot}"));
        }
    }
    query.push_str(" ORDER BY h.\"timestamp\" ASC");
    let mut q = sqlx::query_scalar::<_, serde_json::Value>(&query).bind(record_id);
    if has_tenant && !ctx.tenant_id.is_nil() {
        q = q.bind(ctx.tenant_id);
    }
    if has_company && !ctx.company_id.is_nil() {
        q = q.bind(ctx.company_id);
    }
    match q.fetch_all(&mut *tx).await {
        Ok(rows) => {
            let _ = tx.commit().await;
            (StatusCode::OK, Json(rows)).into_response()
        }
        Err(e) => {
            let _ = tx.rollback().await;
            let missing = e
                .as_database_error()
                .and_then(|d| d.code())
                .is_some_and(|c| c == "42P01" || c == "42703");
            if missing {
                AppError::new(StatusCode::NOT_FOUND, format!("No state history for {table}"),
                )
                .with_code("HISTORY_NOT_FOUND")
                .into_response()
            } else {
                AppError::from_runtime_error(&RuntimeError::DatabaseError(e)).into_response()
            }
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct CreateWebhookDto {
    pub event_name: String,
    pub target_url: String,
    pub secret: String,
    #[serde(default = "default_webhook_retry_count_dto")]
    pub retry_count: Option<i32>,
}

fn default_webhook_retry_count_dto() -> Option<i32> {
    Some(5)
}

pub async fn register_webhook_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    ResolvedSession(ctx): ResolvedSession,
    Json(body): Json<CreateWebhookDto>,
) -> Response {
    let sub = crate::event_engine::WebhookSubscription {
        id: Uuid::now_v7(),
        tenant_id: ctx.tenant_id,
        company_id: if ctx.company_id.is_nil() { None } else { Some(ctx.company_id) },
        event_name: body.event_name,
        target_url: body.target_url,
        secret: body.secret,
        retry_count: body.retry_count.unwrap_or(5),
        is_active: true,
        created_at: chrono::Utc::now(),
    };
    let pool = engine.pool().await;
    match engine.event_registry.create_webhook(&pool, sub).await {
        Ok(id) => (
            StatusCode::CREATED,
            Json(serde_json::json!({ "id": id, "status": "active" })),
        )
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

pub async fn list_webhooks_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    ResolvedSession(ctx): ResolvedSession,
) -> Response {
    let pool = engine.pool().await;
    match engine.event_registry.list_webhooks(&pool, ctx.tenant_id).await {
        Ok(webhooks) => (StatusCode::OK, Json(webhooks)).into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}

pub async fn delete_webhook_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(id): Path<Uuid>,
    ResolvedSession(ctx): ResolvedSession,
) -> Response {
    let pool = engine.pool().await;
    match engine.event_registry.delete_webhook(&pool, id, ctx.tenant_id).await {
        Ok(true) => (StatusCode::OK, Json(serde_json::json!({ "deleted": true }))).into_response(),
        Ok(false) => AppError::new(StatusCode::NOT_FOUND, "Webhook not found".to_string())
            .with_code("WEBHOOK_NOT_FOUND")
            .into_response(),
        Err(e) => AppError::from_runtime_error(&e).into_response(),
    }
}


