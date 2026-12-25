//! Batch Mutation and CRUD Execution Engine for BosEngine.
//!
//! Provides transactional single-record and bulk mutations, before/after trigger dispatch,
//! optimistic concurrency (`_system_version`), and atomic validation cascades.

use bosc_ir::TriggerEventIR;
use uuid::Uuid;

use crate::sql_helpers::{
    bind_json_arg, cast_literal, sql_literal, typed_sql_literal, PhysicalTableRef,
    SYSTEM_WRITE_PROTECTED,
};
use crate::{
    is_deadlock_or_serialization_error, sanitize_identifier, to_snake_case, BatchOpResult,
    BatchOperation, BosEngine, ExecScope, ExecutionEngine, RuntimeError, SessionContext,
};

fn bind_sql_literal_token(
    args: &mut sqlx::postgres::PgArguments,
    param_idx: &mut usize,
    lit: &str,
) -> Result<String, RuntimeError> {
    use sqlx::Arguments;
    if lit == "NULL" {
        return Ok("NULL".to_string());
    }
    if lit == "DEFAULT" {
        return Ok("DEFAULT".to_string());
    }
    if let Some((raw, cast)) = typed_sql_literal(lit) {
        *param_idx += 1;
        let idx = *param_idx;
        let placeholder = match cast {
            "uuid" => {
                let u = Uuid::parse_str(raw).map_err(|e| RuntimeError::Internal(e.to_string()))?;
                args.add(u).map_err(|e| RuntimeError::Internal(e.to_string()))?;
                format!("${idx}::uuid")
            }
            "date" => {
                args.add(raw.to_string())
                    .map_err(|e| RuntimeError::Internal(e.to_string()))?;
                format!("${idx}::date")
            }
            _ => {
                args.add(raw.to_string())
                    .map_err(|e| RuntimeError::Internal(e.to_string()))?;
                format!("${idx}::timestamptz")
            }
        };
        return Ok(placeholder);
    }
    if let Some(uuid_lit) = lit.strip_suffix("::uuid").and_then(|s| s.strip_prefix('\'')) {
        let uuid_txt = uuid_lit.trim_end_matches('\'');
        if let Ok(u) = Uuid::parse_str(uuid_txt) {
            *param_idx += 1;
            let idx = *param_idx;
            args.add(u).map_err(|e| RuntimeError::Internal(e.to_string()))?;
            return Ok(format!("${idx}::uuid"));
        }
    }
    if let Some(json_lit) = lit.strip_suffix("::jsonb").and_then(|s| s.strip_prefix('\'')) {
        let inner = json_lit.trim_end_matches('\'').replace("''", "'");
        *param_idx += 1;
        let idx = *param_idx;
        args.add(inner).map_err(|e| RuntimeError::Internal(e.to_string()))?;
        return Ok(format!("${idx}::jsonb"));
    }

    *param_idx += 1;
    let idx = *param_idx;
    if lit == "TRUE" || lit == "FALSE" {
        args.add(lit == "TRUE")
            .map_err(|e| RuntimeError::Internal(e.to_string()))?;
    } else if lit.starts_with('\'') && lit.ends_with('\'') && lit.len() >= 2 {
        let raw = lit[1..lit.len() - 1].replace("''", "'");
        args.add(raw).map_err(|e| RuntimeError::Internal(e.to_string()))?;
    } else if let Ok(dec) = lit.parse::<rust_decimal::Decimal>() {
        args.add(dec).map_err(|e| RuntimeError::Internal(e.to_string()))?;
    } else {
        args.add(lit.to_string())
            .map_err(|e| RuntimeError::Internal(e.to_string()))?;
    }
    Ok(format!("${idx}"))
}

impl BosEngine {
    /// Validates batch operation payload integrity and permissions before execution.
    pub async fn validate_batch_mutations(
        &self,
        ops: &[serde_json::Value],
        ctx: &SessionContext,
    ) -> Result<(), RuntimeError> {
        for op in ops {
            if let Some(table) = op.get("table").and_then(|v| v.as_str()) {
                let action = op.get("op").and_then(|v| v.as_str()).unwrap_or("insert");
                let perm_action = match action.to_lowercase().as_str() {
                    "insert" | "create" => "Insert",
                    "update" | "modify" | "patch" => "Modify",
                    "delete" | "remove" => "Delete",
                    _ => "Read",
                };
                if !self.check_permission(ctx, table, perm_action).await? {
                    return Err(RuntimeError::SecurityError(format!(
                        "Permission denied for operation '{}' on table '{}'",
                        perm_action, table
                    )));
                }
            }
        }
        Ok(())
    }

    /// Insert record with tenant and audit isolation and business logic trigger dispatch.
    pub async fn insert_record(
        &self,
        table: &str,
        data: serde_json::Value,
        ctx: &SessionContext,
    ) -> Result<Uuid, RuntimeError> {
        self.insert_record_with_messages(table, data, ctx)
            .await
            .map(|(id, _)| id)
    }

    /// Insert one record as a single unit of work: validation cascades, before-triggers, the
    /// INSERT, after-triggers and event subscribers all commit together or not at all.
    pub async fn insert_record_with_messages(
        &self,
        table: &str,
        data: serde_json::Value,
        ctx: &SessionContext,
    ) -> Result<(Uuid, Vec<serde_json::Value>), RuntimeError> {
        let mut last_err = None;
        for attempt in 0..3 {
            let scope = self.begin_scope(ctx).await?;
            let outcome = self.insert_in(&scope, table, data.clone()).await;
            match scope.db.finish(outcome).await {
                Ok(res) => return Ok(res),
                Err(err) if is_deadlock_or_serialization_error(&err) && attempt < 2 => {
                    tracing::warn!(
                        "Deadlock/serialization failure in insert_record_with_messages for '{}' (attempt {}), retrying scope...",
                        table,
                        attempt + 1
                    );
                    tokio::time::sleep(tokio::time::Duration::from_millis(50 * (attempt + 1) as u64)).await;
                    last_err = Some(err);
                    continue;
                }
                Err(err) => return Err(err),
            }
        }
        Err(last_err.unwrap_or_else(|| RuntimeError::Internal("insert_record_with_messages retry exhausted".to_string())))
    }

    /// Insert inside an existing unit of work.
    pub async fn insert_in(
        &self,
        scope: &ExecScope,
        table: &str,
        data: serde_json::Value,
    ) -> Result<(Uuid, Vec<serde_json::Value>), RuntimeError> {
        if table.eq_ignore_ascii_case("SecurityAuditLog") || table.eq_ignore_ascii_case("security_audit_log") {
            let mut conn = scope.db.conn().await?;
            let tid_bits = scope.ctx.tenant_id.as_u128();
            let tenant_mix = ((tid_bits >> 64) as u64) ^ (tid_bits as u64);
            let lock_key = (0x424F_535F_4155_4400u64 ^ tenant_mix) as i64;
            sqlx::query("SELECT pg_advisory_xact_lock($1::bigint)")
                .bind(lock_key)
                .execute(&mut *conn)
                .await?;
        }

        let mut payload = data;

        let is_draft_insert = payload.get("status").and_then(|v| v.as_str()) == Some("Draft")
            || payload.get("is_draft").and_then(|v| v.as_bool()) == Some(true);

        let incoming: Vec<String> = payload
            .as_object()
            .map(|o| o.keys().filter(|k| !k.starts_with('_')).cloned().collect())
            .unwrap_or_default();

        for k in incoming {
            ExecutionEngine::dispatch_triggers(
                scope,
                table,
                &TriggerEventIR::OnValidate(k),
                &mut payload,
                None,
            )
            .await?;
        }

        if is_draft_insert {
            ExecutionEngine::dispatch_triggers(
                scope,
                table,
                &TriggerEventIR::OnDraftSave,
                &mut payload,
                None,
            )
            .await?;
        }

        ExecutionEngine::dispatch_triggers(
            scope,
            table,
            &TriggerEventIR::OnBeforeInsert,
            &mut payload,
            None,
        )
        .await?;

        self.publish_record_event(scope, table, "OnBeforeInsert", &mut payload, None)
            .await?;

        let (physical_table, data_per_company) = self.resolve_table_info(table, &scope.ctx).await?;
        let phys_ref = PhysicalTableRef::parse(&physical_table)?;

        let id = payload
            .get("_id")
            .and_then(|v| v.as_str())
            .and_then(|s| Uuid::parse_str(s).ok())
            .unwrap_or_else(Uuid::now_v7);

        let obj = payload.as_object().ok_or_else(|| {
            RuntimeError::Internal(format!("Record for '{}' must be a JSON object", table))
        })?;

        let typed_columns = self.column_sql_types(table).await;
        let (columns, values) = Self::insert_tuple(obj, id, &scope.ctx, data_per_company, &typed_columns)?;
        let mut args = sqlx::postgres::PgArguments::default();
        let mut placeholders = Vec::with_capacity(values.len());
        let mut n = 0usize;
        for lit in &values {
            placeholders.push(bind_sql_literal_token(&mut args, &mut n, lit)?);
        }

        let query = format!(
            "INSERT INTO {} ({}) VALUES ({})",
            phys_ref.quoted(),
            columns.join(", "),
            placeholders.join(", ")
        );

        {
            // Release the session connection before the audit write and the after-insert triggers:
            // both take it again, and would wait on this guard forever.
            let mut conn = scope.db.conn().await?;
            let res = sqlx::query_with(&query, args).execute(&mut *conn).await;
            scope.db.track(res)?;
        }

        if let Some(o) = payload.as_object_mut() {
            o.insert("_id".to_string(), serde_json::json!(id.to_string()));
        }

        if self.is_immutable_ledger(table).await? {
            let tenant_id = if scope.ctx.tenant_id.is_nil() {
                None
            } else {
                Some(scope.ctx.tenant_id)
            };
            let company_id = if scope.ctx.company_id.is_nil() {
                None
            } else {
                Some(scope.ctx.company_id)
            };
            let audit_input = crate::AuditEventInput {
                tenant_id,
                company_id,
                r#type: "ledger.insert".to_string(),
                outcome: "success".to_string(),
                reason: None,
                actor: serde_json::json!({
                    "user_id": scope.ctx.user_id.to_string(),
                    "roles": scope.ctx.roles,
                }),
                target: serde_json::json!({
                    "table": table,
                    "id": id.to_string(),
                }),
                details: serde_json::json!({ "physical_table": physical_table }),
                request: serde_json::json!({}),
                profile: None,
            };
            let mut conn = scope.db.conn().await?;
            if let Err(e) = self
                .audit_manager
                .append_event_on(&mut conn, audit_input)
                .await
            {
                scope.db.mark_failed(e.to_string());
                return Err(e);
            }
        }

        ExecutionEngine::dispatch_triggers(
            scope,
            table,
            &TriggerEventIR::OnAfterInsert,
            &mut payload,
            None,
        )
        .await?;

        self.publish_record_event(scope, table, "OnAfterInsert", &mut payload, None)
            .await?;

        let messages = payload
            .as_object_mut()
            .and_then(|o| o.remove("_system_messages"))
            .and_then(|m| m.as_array().cloned())
            .unwrap_or_default();

        Ok((id, messages))
    }

    pub(crate) fn insert_tuple(
        obj: &serde_json::Map<String, serde_json::Value>,
        id: Uuid,
        ctx: &SessionContext,
        data_per_company: bool,
        column_types: &std::collections::HashMap<String, String>,
    ) -> Result<(Vec<String>, Vec<String>), RuntimeError> {
        let mut added = std::collections::HashSet::new();
        let mut columns = vec!["\"_id\"".to_string(), "\"_tenant_id\"".to_string()];

        let tenant_val = if ctx.tenant_id.is_nil() {
            "NULL".to_string()
        } else {
            format!("'{}'::uuid", ctx.tenant_id)
        };

        let mut values = vec![format!("'{}'::uuid", id), tenant_val];
        added.insert("_id".to_string());
        added.insert("_tenant_id".to_string());

        if data_per_company {
            if ctx.company_id.is_nil() {
                return Err(RuntimeError::Execution(
                    "Active company is required before inserting into a per-company table. Select a company in the environment switcher and retry.".into(),
                ));
            }
            columns.push("\"_company_id\"".to_string());
            values.push(format!("'{}'::uuid", ctx.company_id));
            added.insert("_company_id".to_string());
        }

        for (k, v) in obj {
            let col_name = if k.starts_with('_') {
                k.clone()
            } else {
                to_snake_case(k)
            };

            if added.contains(&col_name)
                || col_name == "_system_messages"
                || col_name == "system_messages"
                || col_name == "_messages"
                || col_name == "messages"
            {
                continue;
            }

            if (col_name == "_created_at" || col_name == "_updated_at") && v.as_str().is_none() {
                continue;
            }
            if (col_name == "_created_by" || col_name == "_updated_by") && v.is_null() {
                continue;
            }
            if col_name == "_system_version" {
                continue;
            }

            let safe_col = sanitize_identifier(&col_name)?;
            columns.push(format!("\"{}\"", safe_col));

            let mut literal = sql_literal(v);
            if let Some(sql_type) = column_types.get(&col_name) {
                literal = cast_literal(&literal, v, sql_type);
            }
            values.push(literal);
            added.insert(col_name);
        }

        Ok((columns, values))
    }

    async fn column_sql_types(&self, table: &str) -> std::collections::HashMap<String, String> {
        let Ok(Some(details)) = self.get_meta_object(table).await else {
            return std::collections::HashMap::new();
        };
        let Ok(ir) = serde_json::from_value::<bosc_ir::TableIR>(details.definition) else {
            return std::collections::HashMap::new();
        };
        ir.columns
            .into_iter()
            .map(|column| (column.sql_name, column.sql_type))
            .collect()
    }

    /// Bulk insert records in a single multi-row statement.
    pub async fn insert_records_batch(
        &self,
        table: &str,
        records: Vec<serde_json::Value>,
        ctx: &SessionContext,
    ) -> Result<Vec<Uuid>, RuntimeError> {
        if records.is_empty() {
            return Ok(Vec::new());
        }

        let mut last_err = None;
        for attempt in 0..3 {
            let scope = self.begin_scope(ctx).await?;
            let outcome = self.insert_batch_in(&scope, table, records.clone()).await;
            match scope.db.finish(outcome).await {
                Ok(res) => return Ok(res),
                Err(err) if is_deadlock_or_serialization_error(&err) && attempt < 2 => {
                    tracing::warn!(
                        "Deadlock/serialization failure in insert_records_batch for '{}' (attempt {}), retrying scope...",
                        table,
                        attempt + 1
                    );
                    tokio::time::sleep(tokio::time::Duration::from_millis(50 * (attempt + 1) as u64)).await;
                    last_err = Some(err);
                    continue;
                }
                Err(err) => return Err(err),
            }
        }
        Err(last_err.unwrap_or_else(|| RuntimeError::Internal("insert_records_batch retry exhausted".to_string())))
    }

    /// Atomic multi-table batch mutation (insert, update, delete).
    pub async fn mutate_batch(
        &self,
        ops: Vec<BatchOperation>,
        ctx: &SessionContext,
    ) -> Result<Vec<BatchOpResult>, RuntimeError> {
        if ops.is_empty() {
            return Ok(Vec::new());
        }

        let mut last_err = None;
        for attempt in 0..3 {
            let scope = self.begin_scope(ctx).await?;
            let ops_clone = ops.clone();
            let outcome: Result<Vec<BatchOpResult>, RuntimeError> = async {
                let mut results = Vec::with_capacity(ops_clone.len());
                let mut i = 0;
                while i < ops_clone.len() {
                    match &ops_clone[i] {
                        BatchOperation::Insert { table, .. } => {
                            let current_table = table.clone();
                            let mut chunk = Vec::new();
                            let mut j = i;
                            while j < ops_clone.len() {
                                if let BatchOperation::Insert { table: t, data } = &ops_clone[j] {
                                    if t == &current_table {
                                        chunk.push(data.clone());
                                        j += 1;
                                        continue;
                                    }
                                }
                                break;
                            }
                            if chunk.len() == 1 {
                                let single = chunk.into_iter().next().ok_or_else(|| {
                                    RuntimeError::Internal("empty insert chunk".to_string())
                                })?;
                                let (id, _) = self.insert_in(&scope, &current_table, single).await?;
                                results.push(BatchOpResult {
                                    op: "insert".to_string(),
                                    table: current_table,
                                    id: Some(id),
                                    success: true,
                                    data: None,
                                });
                            } else {
                                let ids = self.insert_batch_in(&scope, &current_table, chunk).await?;
                                for id in ids {
                                    results.push(BatchOpResult {
                                        op: "insert".to_string(),
                                        table: current_table.clone(),
                                        id: Some(id),
                                        success: true,
                                        data: None,
                                    });
                                }
                            }
                            i = j;
                        }
                        BatchOperation::Update { table, id, data } => {
                            let updated = self.update_in(&scope, table, *id, data.clone()).await?;
                            results.push(BatchOpResult {
                                op: "update".to_string(),
                                table: table.clone(),
                                id: Some(*id),
                                success: true,
                                data: Some(updated),
                            });
                            i += 1;
                        }
                        BatchOperation::Delete { table, id } => {
                            let deleted = self.delete_in(&scope, table, *id).await?;
                            results.push(BatchOpResult {
                                op: "delete".to_string(),
                                table: table.clone(),
                                id: Some(*id),
                                success: true,
                                data: Some(deleted),
                            });
                            i += 1;
                        }
                    }
                }
                Ok(results)
            }
            .await;

            match scope.db.finish(outcome).await {
                Ok(res) => return Ok(res),
                Err(err) if is_deadlock_or_serialization_error(&err) && attempt < 2 => {
                    tracing::warn!(
                        "Deadlock/serialization failure in mutate_batch (attempt {}), retrying scope...",
                        attempt + 1
                    );
                    tokio::time::sleep(tokio::time::Duration::from_millis(50 * (attempt + 1) as u64)).await;
                    last_err = Some(err);
                    continue;
                }
                Err(err) => return Err(err),
            }
        }
        Err(last_err.unwrap_or_else(|| RuntimeError::Internal("mutate_batch retry exhausted".to_string())))
    }

    async fn insert_batch_in(
        &self,
        scope: &ExecScope,
        table: &str,
        records: Vec<serde_json::Value>,
    ) -> Result<Vec<Uuid>, RuntimeError> {
        let mut payloads = records;
        if payloads.is_empty() {
            return Ok(Vec::new());
        }

        ExecutionEngine::dispatch_triggers_bulk(
            scope,
            table,
            &TriggerEventIR::OnBeforeInsert,
            &mut payloads,
        )
        .await?;

        if !self
            .event_registry
            .get_subscribers(table, "OnBeforeInsert")
            .is_empty()
        {
            for payload in &mut payloads {
                self.publish_record_event(scope, table, "OnBeforeInsert", payload, None)
                    .await?;
            }
        }

        let (physical_table, data_per_company) = self.resolve_table_info(table, &scope.ctx).await?;
        let phys_ref = PhysicalTableRef::parse(&physical_table)?;

        if data_per_company && scope.ctx.company_id.is_nil() {
            return Err(RuntimeError::Execution(
                "Active company is required before inserting into a per-company table. Select a company in the environment switcher and retry.".into(),
            ));
        }

        let mut column_set = std::collections::BTreeSet::new();
        for p in &payloads {
            let obj = p.as_object().ok_or_else(|| {
                RuntimeError::Internal(format!(
                    "Every record for '{}' must be a JSON object",
                    table
                ))
            })?;
            for k in obj.keys().filter(|k| !k.starts_with('_')) {
                let sc = to_snake_case(k);
                if sc != "system_messages" && sc != "messages" {
                    column_set.insert(sc);
                }
            }
        }

        let user_columns: Vec<String> = column_set.into_iter().collect();
        let typed_columns = self.column_sql_types(table).await;

        let mut cols = vec!["\"_id\"".to_string(), "\"_tenant_id\"".to_string()];
        if data_per_company {
            cols.push("\"_company_id\"".to_string());
        }
        for c in &user_columns {
            cols.push(format!("\"{}\"", sanitize_identifier(c)?));
        }

        let mut generated_ids = Vec::with_capacity(payloads.len());
        let tenant_token = if scope.ctx.tenant_id.is_nil() {
            "NULL".to_string()
        } else {
            format!("'{}'::uuid", scope.ctx.tenant_id)
        };
        let comp_token = if scope.ctx.company_id.is_nil() {
            "NULL".to_string()
        } else {
            format!("'{}'::uuid", scope.ctx.company_id)
        };
        let cols_clause = cols.join(", ");
        let quoted_table = phys_ref.quoted();
        let chunk_size = (60_000 / cols.len().max(1)).clamp(1, 500);

        {
            let mut conn = scope.db.conn().await?;
            for chunk in payloads.chunks_mut(chunk_size) {
                let mut args = sqlx::postgres::PgArguments::default();
                let mut param_idx = 0usize;
                let mut row_tuples = Vec::with_capacity(chunk.len());

                for p in chunk.iter_mut() {
                    let id = p
                        .get("_id")
                        .and_then(|v| v.as_str())
                        .and_then(|s| Uuid::parse_str(s).ok())
                        .unwrap_or_else(Uuid::now_v7);

                    generated_ids.push(id);

                    let mut placeholders = Vec::with_capacity(cols.len());
                    placeholders.push(bind_sql_literal_token(&mut args, &mut param_idx, &format!("'{}'::uuid", id))?);
                    placeholders.push(bind_sql_literal_token(&mut args, &mut param_idx, &tenant_token)?);
                    if data_per_company {
                        placeholders.push(bind_sql_literal_token(&mut args, &mut param_idx, &comp_token)?);
                    }

                    {
                        let obj = p.as_object();
                        for c in &user_columns {
                            let v_opt = obj.and_then(|o| {
                                o.iter()
                                    .find(|(k, _)| {
                                        k.chars().any(|ch| ch.is_ascii_uppercase())
                                            && &to_snake_case(k) == c
                                    })
                                    .map(|(_, v)| v)
                                    .or_else(|| o.get(c))
                            });
                            let tok = match v_opt {
                                Some(v) => {
                                    let mut lit = sql_literal(v);
                                    if let Some(sql_type) = typed_columns.get(c) {
                                        lit = cast_literal(&lit, v, sql_type);
                                    }
                                    lit
                                }
                                None => "DEFAULT".to_string(),
                            };
                            placeholders.push(bind_sql_literal_token(&mut args, &mut param_idx, &tok)?);
                        }
                    }

                    row_tuples.push(format!("({})", placeholders.join(", ")));

                    if let Some(o) = p.as_object_mut() {
                        o.insert("_id".to_string(), serde_json::json!(id.to_string()));
                    }
                }

                let insert_query = format!(
                    "INSERT INTO {} ({}) VALUES {}",
                    quoted_table,
                    cols_clause,
                    row_tuples.join(", ")
                );
                let res = sqlx::query_with(&insert_query, args).execute(&mut *conn).await;
                scope.db.track(res)?;
            }
        }

        ExecutionEngine::dispatch_triggers_bulk(
            scope,
            table,
            &TriggerEventIR::OnAfterInsert,
            &mut payloads,
        )
        .await?;

        if !self
            .event_registry
            .get_subscribers(table, "OnAfterInsert")
            .is_empty()
        {
            for payload in &mut payloads {
                self.publish_record_event(scope, table, "OnAfterInsert", payload, None)
                    .await?;
            }
        }

        Ok(generated_ids)
    }

    /// Update one record as a single unit of work with mandatory optimistic concurrency.
    pub async fn update_record(
        &self,
        table: &str,
        record_id: Uuid,
        patch: serde_json::Value,
        ctx: &SessionContext,
    ) -> Result<serde_json::Value, RuntimeError> {
        let mut last_err = None;
        for attempt in 0..3 {
            let scope = self.begin_scope(ctx).await?;
            let outcome = self.update_in(&scope, table, record_id, patch.clone()).await;
            match scope.db.finish(outcome).await {
                Ok(mut result) => {
                    let mask = self.fields_to_mask(ctx, table).await?;
                    Self::mask_excluded_fields(&mut result, &mask);
                    return Ok(result);
                }
                Err(err) if is_deadlock_or_serialization_error(&err) && attempt < 2 => {
                    tracing::warn!(
                        "Deadlock/serialization failure in update_record for '{}' (attempt {}), retrying scope...",
                        table,
                        attempt + 1
                    );
                    tokio::time::sleep(tokio::time::Duration::from_millis(50 * (attempt + 1) as u64)).await;
                    last_err = Some(err);
                    continue;
                }
                Err(err) => return Err(err),
            }
        }
        Err(last_err.unwrap_or_else(|| RuntimeError::Internal("update_record retry exhausted".to_string())))
    }

    pub(crate) async fn lock_for_write(
        &self,
        scope: &ExecScope,
        table: &str,
        physical_table: &str,
        record_id: Uuid,
    ) -> Result<serde_json::Value, RuntimeError> {
        let phys_ref = PhysicalTableRef::parse(physical_table)?;
        let get_query = format!(
            "SELECT to_jsonb(t.*) FROM {} t WHERE t.\"_id\" = $1 FOR UPDATE",
            phys_ref.quoted()
        );
        let mut conn = scope.db.conn().await?;
        let res = sqlx::query_scalar::<_, serde_json::Value>(&get_query)
            .bind(record_id)
            .fetch_optional(&mut *conn)
            .await;

        scope
            .db
            .track(res)?
            .ok_or_else(|| RuntimeError::NotFound(table.to_string(), record_id.to_string()))
    }

    async fn enforce_state_policy(
        &self,
        scope: &ExecScope,
        table: &str,
        x_rec: &serde_json::Value,
        policy: &str,
        label: &str,
    ) -> Result<(), RuntimeError> {
        let sm_def = {
            let mut conn = scope.db.conn().await?;
            let res = sqlx::query_scalar::<_, serde_json::Value>(
                "SELECT definition FROM \"_bos_meta_objects\" WHERE object_type = 'statemachine' AND status = 'active' AND LOWER(definition->>'target_table') IN (LOWER($1), LOWER($2)) LIMIT 1",
            )
            .bind(table)
            .bind(to_snake_case(table))
            .fetch_optional(&mut *conn)
            .await;
            scope.db.track(res)?
        };

        let Some(sm_def) = sm_def else {
            return Ok(());
        };
        let status_col = sm_def
            .get("status_field")
            .and_then(|v| v.as_str())
            .unwrap_or("status");
        let Some(cur_state) = x_rec.get(status_col).and_then(|v| v.as_str()) else {
            return Ok(());
        };

        let forbidden = sm_def
            .get("states")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .any(|st| {
                st.get("name")
                    .and_then(|v| v.as_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case(cur_state))
                    && st.get(policy).and_then(|v| v.as_bool()) == Some(false)
            });

        if forbidden {
            return Err(RuntimeError::TransitionError(format!(
                "State Machine Policy Violation: Record in table '{}' is in state '{}' which sets {} = false.",
                table, cur_state, label
            )));
        }

        Ok(())
    }

    /// Update inside an existing unit of work.
    pub async fn update_in(
        &self,
        scope: &ExecScope,
        table: &str,
        record_id: Uuid,
        patch: serde_json::Value,
    ) -> Result<serde_json::Value, RuntimeError> {
        if self.is_immutable_ledger(table).await? {
            return Err(RuntimeError::ImmutableLedger(format!(
                "Table '{}' is an immutable ledger. Updates and in-place modifications are forbidden by accounting design. Compensating or reversal entries must be posted instead.",
                table
            )));
        }

        let mut patch = patch;
        if !patch.is_object() {
            return Err(RuntimeError::Internal(format!(
                "Patch for '{}' must be a JSON object",
                table
            )));
        }

        let physical_table = self.resolve_physical_table(table, &scope.ctx).await?;
        let phys_ref = PhysicalTableRef::parse(&physical_table)?;
        let x_rec = self
            .lock_for_write(scope, table, &physical_table, record_id)
            .await?;

        let versioned = x_rec.get("_system_version").is_some();
        let expected_version = match patch.get("_system_version") {
            None | Some(serde_json::Value::Null) => None,
            Some(v) => Some(
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
                    .ok_or_else(|| {
                        RuntimeError::VersionRequired(format!(
                            "'_system_version' must be an integer, got {}",
                            v
                        ))
                    })?,
            ),
        };

        if versioned {
            let current = x_rec
                .get("_system_version")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            match expected_version {
                None => {
                    return Err(RuntimeError::VersionRequired(format!(
                        "Updates to '{}' must include the record's current '_system_version' (currently {})",
                        table, current
                    )));
                }
                Some(ver) if ver != current => {
                    return Err(RuntimeError::ConcurrencyConflict(format!(
                        "Record {} in table '{}' was changed by another user (you have version {}, current version is {})",
                        record_id, table, ver, current
                    )));
                }
                Some(_) => {}
            }
        }

        self.enforce_state_policy(scope, table, &x_rec, "allow_modify", "allowModify")
            .await?;

        let mut rec = x_rec.clone();
        let changed_fields: Vec<(String, serde_json::Value)> =
            match (patch.as_object(), x_rec.as_object()) {
                (Some(p), Some(x)) => p
                    .iter()
                    .filter(|(k, v)| !k.starts_with('_') && x.get(*k) != Some(*v))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
                _ => Vec::new(),
            };

        for (k, v) in changed_fields {
            if let Some(rec_obj) = rec.as_object_mut() {
                rec_obj.insert(k.clone(), v);
            }
            ExecutionEngine::dispatch_triggers(
                scope,
                table,
                &TriggerEventIR::OnValidate(k.clone()),
                &mut rec,
                Some(&x_rec),
            )
            .await?;
            self.publish_record_event(
                scope,
                table,
                &format!("OnValidate{}", k),
                &mut rec,
                Some(&x_rec),
            )
            .await?;
        }

        let is_draft_edit = rec.get("status").and_then(|v| v.as_str()) == Some("Draft")
            || rec.get("is_draft").and_then(|v| v.as_bool()) == Some(true);
        if is_draft_edit {
            ExecutionEngine::dispatch_triggers(
                scope,
                table,
                &TriggerEventIR::OnDraftSave,
                &mut rec,
                Some(&x_rec),
            )
            .await?;
        }

        ExecutionEngine::dispatch_triggers(
            scope,
            table,
            &TriggerEventIR::OnBeforeModify,
            &mut rec,
            Some(&x_rec),
        )
        .await?;
        self.publish_record_event(scope, table, "OnBeforeModify", &mut rec, Some(&x_rec))
            .await?;

        if let (Some(rec_obj), Some(patch_obj)) = (rec.as_object(), patch.as_object_mut()) {
            for (k, v) in rec_obj {
                let snake = to_snake_case(k);
                if SYSTEM_WRITE_PROTECTED.contains(&k.as_str())
                    || SYSTEM_WRITE_PROTECTED.contains(&snake.as_str())
                    || k.starts_with('_')
                {
                    continue;
                }
                let in_x_rec = x_rec
                    .as_object()
                    .and_then(|x| x.get(k).or_else(|| x.get(&snake)));
                if in_x_rec != Some(v) {
                    patch_obj.insert(k.clone(), v.clone());
                }
            }
            patch_obj.retain(|k, _| rec_obj.contains_key(k) || k.starts_with('_'));
        }

        use sqlx::Arguments;
        let mut set_clauses = Vec::new();
        let mut args = sqlx::postgres::PgArguments::default();
        let mut param_idx = 0usize;

        if let Some(obj) = patch.as_object() {
            for (k, v) in obj {
                let col_name = if k.starts_with('_') {
                    k.clone()
                } else {
                    to_snake_case(k)
                };
                if SYSTEM_WRITE_PROTECTED.contains(&col_name.as_str()) {
                    continue;
                }
                let safe_col = sanitize_identifier(&col_name)?;
                if v.is_null() {
                    set_clauses.push(format!("\"{safe_col}\" = NULL"));
                } else {
                    param_idx += 1;
                    bind_json_arg(&mut args, v)?;
                    set_clauses.push(format!("\"{safe_col}\" = ${param_idx}"));
                }
            }
        }

        if x_rec.get("_updated_at").is_some() {
            set_clauses.push("\"_updated_at\" = NOW()".to_string());
        }
        if x_rec.get("_updated_by").is_some() {
            param_idx += 1;
            let updated_by = if scope.ctx.user_id.is_nil() {
                None
            } else {
                Some(scope.ctx.user_id)
            };
            args.add(updated_by)
                .map_err(|e| RuntimeError::Internal(e.to_string()))?;
            set_clauses.push(format!("\"_updated_by\" = ${param_idx}"));
        }
        if versioned {
            set_clauses
                .push("\"_system_version\" = COALESCE(t.\"_system_version\", 0) + 1".to_string());
        }
        if set_clauses.is_empty() {
            return Ok(x_rec);
        }

        param_idx += 1;
        args.add(record_id)
            .map_err(|e| RuntimeError::Internal(e.to_string()))?;
        let mut where_clause = format!("t.\"_id\" = ${param_idx}");

        if let (true, Some(ver)) = (versioned, expected_version) {
            param_idx += 1;
            args.add(ver)
                .map_err(|e| RuntimeError::Internal(e.to_string()))?;
            where_clause.push_str(&format!(
                " AND COALESCE(t.\"_system_version\", 0) = ${param_idx}"
            ));
        }

        let update_query = format!(
            "UPDATE {} AS t SET {} WHERE {} RETURNING to_jsonb(t.*)",
            phys_ref.quoted(),
            set_clauses.join(", "),
            where_clause
        );

        let updated = {
            let mut conn = scope.db.conn().await?;
            let res = sqlx::query_scalar_with::<_, serde_json::Value, _>(&update_query, args)
                .fetch_optional(&mut *conn)
                .await;
            scope.db.track(res)?
        };

        let mut updated = updated.ok_or_else(|| {
            RuntimeError::ConcurrencyConflict(format!(
                "Record {} in table '{}' was modified by a concurrent transaction",
                record_id, physical_table
            ))
        })?;

        let mut after = updated.clone();
        if let (Some(a), Some(msgs)) = (after.as_object_mut(), rec.get("_system_messages")) {
            a.insert("_system_messages".to_string(), msgs.clone());
        }

        ExecutionEngine::dispatch_triggers(
            scope,
            table,
            &TriggerEventIR::OnAfterModify,
            &mut after,
            Some(&x_rec),
        )
        .await?;
        self.publish_record_event(scope, table, "OnAfterModify", &mut after, Some(&x_rec))
            .await?;

        if let (Some(u), Some(msgs)) = (updated.as_object_mut(), after.get("_system_messages")) {
            u.insert("_system_messages".to_string(), msgs.clone());
        }

        Ok(updated)
    }

    /// Delete one record as a single unit of work (triggers, delete and subscribers together).
    pub async fn delete_record(
        &self,
        table: &str,
        record_id: Uuid,
        ctx: &SessionContext,
    ) -> Result<serde_json::Value, RuntimeError> {
        let mut last_err = None;
        for attempt in 0..3 {
            let scope = self.begin_scope(ctx).await?;
            let outcome = self.delete_in(&scope, table, record_id).await;
            match scope.db.finish(outcome).await {
                Ok(mut result) => {
                    let mask = self.fields_to_mask(ctx, table).await?;
                    Self::mask_excluded_fields(&mut result, &mask);
                    return Ok(result);
                }
                Err(err) if is_deadlock_or_serialization_error(&err) && attempt < 2 => {
                    tracing::warn!(
                        "Deadlock/serialization failure in delete_record for '{}' (attempt {}), retrying scope...",
                        table,
                        attempt + 1
                    );
                    tokio::time::sleep(tokio::time::Duration::from_millis(50 * (attempt + 1) as u64)).await;
                    last_err = Some(err);
                    continue;
                }
                Err(err) => return Err(err),
            }
        }
        Err(last_err.unwrap_or_else(|| RuntimeError::Internal("delete_record retry exhausted".to_string())))
    }

    /// Delete inside an existing unit of work.
    pub async fn delete_in(
        &self,
        scope: &ExecScope,
        table: &str,
        record_id: Uuid,
    ) -> Result<serde_json::Value, RuntimeError> {
        if self.is_immutable_ledger(table).await? {
            return Err(RuntimeError::ImmutableLedger(format!(
                "Table '{}' is an immutable ledger. Deletions are strictly prohibited. Correcting or reversal entries must be posted instead.",
                table
            )));
        }

        let physical_table = self.resolve_physical_table(table, &scope.ctx).await?;
        let phys_ref = PhysicalTableRef::parse(&physical_table)?;
        let x_rec = self
            .lock_for_write(scope, table, &physical_table, record_id)
            .await?;

        self.enforce_state_policy(scope, table, &x_rec, "allow_delete", "allowDelete")
            .await?;

        let mut data = x_rec.clone();
        let is_draft = x_rec.get("status").and_then(|v| v.as_str()) == Some("Draft")
            || x_rec.get("is_draft").and_then(|v| v.as_bool()) == Some(true);
        if is_draft {
            ExecutionEngine::dispatch_triggers(
                scope,
                table,
                &TriggerEventIR::OnDraftDiscard,
                &mut data,
                Some(&x_rec),
            )
            .await?;
        }

        ExecutionEngine::dispatch_triggers(
            scope,
            table,
            &TriggerEventIR::OnBeforeDelete,
            &mut data,
            Some(&x_rec),
        )
        .await?;
        self.publish_record_event(scope, table, "OnBeforeDelete", &mut data, Some(&x_rec))
            .await?;

        let del_query = format!("DELETE FROM {} WHERE \"_id\" = $1", phys_ref.quoted());
        let affected = {
            let mut conn = scope.db.conn().await?;
            let res = sqlx::query(&del_query)
                .bind(record_id)
                .execute(&mut *conn)
                .await;
            scope.db.track(res)?.rows_affected()
        };

        if affected == 0 {
            return Err(RuntimeError::NotFound(
                table.to_string(),
                record_id.to_string(),
            ));
        }

        ExecutionEngine::dispatch_triggers(
            scope,
            table,
            &TriggerEventIR::OnAfterDelete,
            &mut data,
            Some(&x_rec),
        )
        .await?;
        self.publish_record_event(scope, table, "OnAfterDelete", &mut data, Some(&x_rec))
            .await?;

        Ok(x_rec)
    }

    async fn publish_record_event(
        &self,
        scope: &ExecScope,
        table: &str,
        event: &str,
        data: &mut serde_json::Value,
        x_rec: Option<&serde_json::Value>,
    ) -> Result<(), RuntimeError> {
        if self.event_registry.get_subscribers(table, event).is_empty() {
            return Ok(());
        }
        let (out, _) = self
            .event_registry
            .dispatch_in(table, event, data.clone(), x_rec.cloned(), scope)
            .await?;
        *data = out;
        Ok(())
    }

    /// Privileged update for immutable ledger records.
    pub async fn update_privileged(
        &self,
        table: &str,
        record_id: Uuid,
        column: &str,
        new_value: &str,
        reason: &str,
        ticket: &str,
        authorizer: &str,
        ctx: &SessionContext,
    ) -> Result<(), RuntimeError> {
        let pool = self.pool_fast();
        let mut tx = pool.begin().await?;
        self.apply_isolation_context(&mut tx, ctx).await?;

        let physical_table = self.resolve_physical_table(table, ctx).await?;
        let phys_ref = PhysicalTableRef::parse(&physical_table)?;

        sqlx::query(
            "SELECT set_config('bos.privileged_override', 'true', true), \
                    set_config('bos.privileged_reason', $1, true), \
                    set_config('bos.privileged_ticket', $2, true), \
                    set_config('bos.privileged_authorizer', $3, true)",
        )
        .bind(reason)
        .bind(ticket)
        .bind(authorizer)
        .execute(&mut *tx)
        .await?;

        let safe_col = sanitize_identifier(column)?;
        let rows = sqlx::query(&format!(
            "UPDATE {} SET \"{}\" = $1, \"_updated_at\" = NOW() WHERE \"_id\" = $2",
            phys_ref.quoted(),
            safe_col
        ))
        .bind(new_value)
        .bind(record_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        if rows == 0 {
            return Err(RuntimeError::NotFound(
                table.to_string(),
                record_id.to_string(),
            ));
        }

        tx.commit().await?;
        Ok(())
    }
}
