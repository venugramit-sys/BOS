use std::sync::Arc;
use bosc_ir::{ActionIR, CodeunitIR, TableIR, TriggerEventIR};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::db_session::DbSession;
use crate::quickjs_engine::{
    DEFAULT_MAX_FUEL, ExecutionLimits, QuickJsEngine, ScriptCall, ScriptServices,
    effective_codeunit_fuel,
};
use crate::{RuntimeError, SessionContext, to_snake_case};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionResult {
    pub success: bool,
    pub codeunit: String,
    pub method: String,
    pub mutated_data: serde_json::Value,
    pub logs: Vec<String>,
    #[serde(default)]
    pub messages: Vec<serde_json::Value>,
    #[serde(default)]
    pub notifications: Vec<crate::Notification>,
    /// Interpreter steps consumed by the method script (0 for action and pushdown methods).
    #[serde(default)]
    pub fuel_used: u64,
    #[serde(default)]
    pub fuel_limit: u64,
}

/// Everything one unit of work shares: the database session (single transaction), the
/// caller identity, host services for scripts, and the current nested-call depth.
#[derive(Clone)]
pub struct ExecScope {
    pub db: DbSession,
    pub ctx: SessionContext,
    pub services: ScriptServices,
    pub depth: u32,
    pub ui_answers: std::collections::HashMap<String, bool>,
    pub request_meta: crate::RequestMeta,
}

impl ExecScope {
    pub fn new(db: DbSession, ctx: SessionContext, services: ScriptServices) -> Self {
        Self {
            db,
            ctx,
            services,
            depth: 0,
            ui_answers: std::collections::HashMap::new(),
            request_meta: crate::current_request_meta(),
        }
    }
}


/// Per-table codeunit index. Key is lowercase bound table name, or `"*"` for unbound.
type CodeunitTableIndex = dashmap::DashMap<String, Arc<Vec<CodeunitIR>>>;
type TableLogicTableIndex = std::collections::HashMap<String, Arc<Vec<serde_json::Value>>>;

static CODEUNIT_CACHE: std::sync::OnceLock<CodeunitTableIndex> = std::sync::OnceLock::new();
static TABLELOGIC_CACHE: std::sync::OnceLock<
    Arc<tokio::sync::RwLock<Option<TableLogicTableIndex>>>,
> = std::sync::OnceLock::new();

pub fn get_codeunit_cache() -> &'static CodeunitTableIndex {
    CODEUNIT_CACHE.get_or_init(CodeunitTableIndex::new)
}

pub fn get_tablelogic_cache() -> &'static Arc<tokio::sync::RwLock<Option<TableLogicTableIndex>>> {
    TABLELOGIC_CACHE.get_or_init(|| Arc::new(tokio::sync::RwLock::new(None)))
}

pub async fn invalidate_execution_caches() {
    get_codeunit_cache().clear();
    let mut tl = get_tablelogic_cache().write().await;
    *tl = None;
    crate::quickjs_engine::host_bridge::invalidate_global_table_meta_cache();
}

/// Route a codeunit method: AMDP pushdown beats AOT `.qbc`, then Wasm, then QuickJS.
pub fn select_procedure_path(
    codeunit: &CodeunitIR,
    method: &bosc_ir::MethodIR,
    has_bytecode: bool,
) -> crate::procedure_metrics::ProcedurePath {
    use crate::procedure_metrics::ProcedurePath;
    if (method.is_pushdown || codeunit.is_pushdown)
        && bosc_codegen_db::pushdown::body(method).is_ok()
    {
        return ProcedurePath::Pushdown;
    }
    if has_bytecode && !method.is_wasm && !codeunit.is_wasm {
        return ProcedurePath::AotHit;
    }
    if method.is_wasm || codeunit.is_wasm {
        return ProcedurePath::Wasm;
    }
    ProcedurePath::QuickJs
}

pub struct ExecutionEngine;

async fn fetch_definitions(
    db: &DbSession,
    sql: &str,
    bind: Option<&str>,
) -> Result<Vec<(String, serde_json::Value)>, RuntimeError> {
    let mut conn = db.conn().await?;
    let mut q = sqlx::query_as::<_, (String, serde_json::Value)>(sql);
    if let Some(b) = bind {
        q = q.bind(b.to_string());
    }
    let res = q.fetch_all(&mut *conn).await;
    db.track(res)
}

async fn fetch_tablelogic_definitions(
    db: &DbSession,
) -> Result<Vec<serde_json::Value>, RuntimeError> {
    let mut conn = db.conn().await?;
    let sql = r#"SELECT object_name, object_type, definition
        FROM "_bos_meta_objects"
        WHERE object_type IN ('tablelogic', 'tablelogicextension')
          AND status = 'active'
        ORDER BY CASE WHEN object_type = 'tablelogic' THEN 0 ELSE 1 END, object_name ASC"#;
    let res = sqlx::query_as::<_, (String, String, serde_json::Value)>(sql)
        .fetch_all(&mut *conn)
        .await;
    let rows = db.track(res)?;
    Ok(rows
        .into_iter()
        .map(|(obj_name, obj_type, mut def)| {
            if let Some(obj) = def.as_object_mut() {
                obj.insert("_object_name".to_string(), serde_json::json!(obj_name));
                obj.insert("_object_type".to_string(), serde_json::json!(obj_type));
            }
            def
        })
        .collect())
}

fn aot_trigger_candidates(event: &TriggerEventIR) -> Vec<String> {
    match event {
        TriggerEventIR::OnBeforeInsert => vec!["onInsert".to_string(), "beforeInsert".to_string()],
        TriggerEventIR::OnAfterInsert => vec!["onAfterInsert".to_string(), "afterInsert".to_string()],
        TriggerEventIR::OnBeforeModify => vec!["onModify".to_string(), "beforeModify".to_string()],
        TriggerEventIR::OnAfterModify => vec!["onAfterModify".to_string(), "afterModify".to_string()],
        TriggerEventIR::OnBeforeDelete => vec!["onDelete".to_string(), "beforeDelete".to_string()],
        TriggerEventIR::OnAfterDelete => vec!["onAfterDelete".to_string(), "afterDelete".to_string()],
        TriggerEventIR::OnValidate(col) => vec![
            format!("validate_{}", col),
            format!("onValidate{}", col),
            format!("onValidate_{}", col),
        ],
        TriggerEventIR::OnDraftSave => vec!["onDraftSave".to_string()],
        TriggerEventIR::OnDraftActivate => vec!["onDraftActivate".to_string()],
        TriggerEventIR::OnDraftDiscard => vec!["onDraftDiscard".to_string()],
    }
}

fn should_skip_companion_after_base_aot(
    obj_name: &str,
    obj_type: &str,
    aot_base_name: Option<&str>,
) -> bool {
    if !obj_type.eq_ignore_ascii_case("tablelogic") {
        return false;
    }
    match aot_base_name {
        Some(base) => obj_name.is_empty() || obj_name.eq_ignore_ascii_case(base),
        None => false,
    }
}

fn trigger_matches(name: &str, event: &TriggerEventIR) -> bool {
    let is = |n: &str| name.eq_ignore_ascii_case(n);
    match event {
        TriggerEventIR::OnBeforeInsert => {
            is("onInsert") || is("onBeforeInsert") || is("beforeInsert")
        }
        TriggerEventIR::OnAfterInsert => is("onAfterInsert") || is("afterInsert"),
        TriggerEventIR::OnBeforeModify => {
            is("onModify") || is("onBeforeModify") || is("beforeModify")
        }
        TriggerEventIR::OnAfterModify => is("onAfterModify") || is("afterModify"),
        TriggerEventIR::OnBeforeDelete => {
            is("onDelete") || is("onBeforeDelete") || is("beforeDelete")
        }
        TriggerEventIR::OnAfterDelete => is("onAfterDelete") || is("afterDelete"),
        TriggerEventIR::OnValidate(col) => {
            name.eq_ignore_ascii_case(&format!("onValidate{}", col))
                || name.eq_ignore_ascii_case(&format!("onValidate_{}", col))
                || name.eq_ignore_ascii_case(&format!("validate_{}", col))
        }
        TriggerEventIR::OnDraftSave => is("onDraftSave"),
        TriggerEventIR::OnDraftActivate => is("onDraftActivate"),
        TriggerEventIR::OnDraftDiscard => is("onDraftDiscard"),
    }
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

impl ExecutionEngine {
    /// Register a Codeunit meta-object in the BOS catalog
    pub async fn register_codeunit(
        pool: &PgPool,
        codeunit: CodeunitIR,
    ) -> Result<Uuid, RuntimeError> {
        let pkg = if codeunit.package_name.trim().is_empty() {
            "bos.core".to_string()
        } else {
            codeunit.package_name.clone()
        };

        let def_ir = serde_json::to_value(&codeunit)
            .map_err(|e| RuntimeError::Internal(format!("Failed to serialize codeunit: {}", e)))?;

        let checksum = crate::json_sha256_checksum(&def_ir);

        let upsert_query = r#"
            INSERT INTO "_bos_meta_objects" (
                "object_type", "object_name", "package_name", "version", "caption",
                "sub_type", "definition", "checksum", "status", "updated_at"
            ) VALUES (
                'codeunit', $1, $2, '1.0.0', $3, 'Standard', $4, $5, 'active', NOW()
            )
            ON CONFLICT ("object_type", "object_name", "package_name") DO UPDATE
            SET "definition" = EXCLUDED."definition",
                "checksum" = EXCLUDED."checksum",
                "updated_at" = NOW()
            RETURNING "object_id";
        "#;

        let caption = format!("Codeunit {}", codeunit.name);

        let row = sqlx::query(upsert_query)
            .bind(&codeunit.name)
            .bind(&pkg)
            .bind(&caption)
            .bind(&def_ir)
            .bind(&checksum)
            .fetch_one(pool)
            .await?;

        let obj_id: Uuid = row.try_get("object_id")?;

        // Automatic BOS-AMDP deployment: Deploy pushdown methods as native PL/pgSQL functions
        let generator = bosc_codegen_db::PostgresGenerator::new();
        for m in &codeunit.methods {
            if (m.is_pushdown || codeunit.is_pushdown) && bosc_codegen_db::pushdown::body(m).is_ok()
            {
                let func_ddl = generator.generate_plpgsql_procedure(&codeunit.name, m);
                sqlx::raw_sql(&func_ddl).execute(pool).await.map_err(|e| {
                    RuntimeError::Internal(format!(
                        "Failed to deploy AMDP pushdown procedure for '{}.{}': {e}",
                        codeunit.name, m.name
                    ))
                })?;
            }

            // Automatically register @subscribeEvent(Publisher, "eventName") annotations into _bos_event_subscribers
            for ann in &m.annotations {
                if let Some(rest) = ann.strip_prefix("subscribeEvent(") {
                    let inner = rest.trim_end_matches(')');
                    let parts: Vec<&str> = inner
                        .split(',')
                        .map(|s| s.trim().trim_matches('"').trim_matches('\''))
                        .collect();
                    if parts.len() >= 2 && !parts[0].is_empty() && !parts[1].is_empty() {
                        if let Some(ref script) = m.script {
                            crate::EventRegistry::init_table(pool).await?;
                            sqlx::query(
                                "DELETE FROM \"_bos_event_subscribers\" WHERE LOWER(\"subscriber_name\") = LOWER($1) AND LOWER(\"method_name\") = LOWER($2)"
                            )
                            .bind(&codeunit.name)
                            .bind(&m.name)
                            .execute(pool)
                            .await?;
                            sqlx::query(
                                "INSERT INTO \"_bos_event_subscribers\" (\"id\", \"publisher\", \"event_name\", \"subscriber_name\", \"method_name\", \"priority\", \"script\", \"is_active\") VALUES ($1, $2, $3, $4, $5, 100, $6, true)"
                            )
                            .bind(Uuid::new_v4())
                            .bind(parts[0])
                            .bind(parts[1])
                            .bind(&codeunit.name)
                            .bind(&m.name)
                            .bind(script)
                            .execute(pool)
                            .await?;
                        }
                    }
                }
            }
        }

        Ok(obj_id)
    }

    /// Run one script inside the scope's transaction and return its logs and fuel consumption.
    async fn run_script(
        scope: &ExecScope,
        table: &str,
        name: &str,
        script: &str,
        data: &mut serde_json::Value,
        x_rec: Option<&serde_json::Value>,
        max_fuel: Option<u64>,
    ) -> Result<(Vec<String>, u64, Option<serde_json::Value>, Vec<crate::Notification>), RuntimeError> {
        Self::run_script_with_bytecode(scope, table, name, script, None, data, x_rec, max_fuel).await
    }

    /// Run one script or pre-compiled AOT bytecode inside the scope's transaction
    async fn run_script_with_bytecode(
        scope: &ExecScope,
        table: &str,
        name: &str,
        script: &str,
        bytecode: Option<crate::bytecode_cache::BytecodePayload>,
        data: &mut serde_json::Value,
        x_rec: Option<&serde_json::Value>,
        max_fuel: Option<u64>,
    ) -> Result<(Vec<String>, u64, Option<serde_json::Value>, Vec<crate::Notification>), RuntimeError> {
        let run = QuickJsEngine::run_script(
            scope,
            ScriptCall {
                table_name: table.to_string(),
                trigger_name: name.to_string(),
                script: script.to_string(),
                bytecode,
                data: data.clone(),
                x_rec: x_rec.cloned(),
                limits: ExecutionLimits::with_fuel(max_fuel),
                ui_answers: scope.ui_answers.clone(),
            },
        )
        .await?;
        *data = run.data;
        Ok((run.logs, run.fuel_used, run.return_value, run.notifications))
    }

    async fn run_bulk_script_with_bytecode(
        scope: &ExecScope,
        table: &str,
        name: &str,
        script: &str,
        bytecode: Option<crate::bytecode_cache::BytecodePayload>,
        records: &mut Vec<serde_json::Value>,
        max_fuel: Option<u64>,
    ) -> Result<Vec<String>, RuntimeError> {
        if records.is_empty() {
            return Ok(Vec::new());
        }
        let services = scope.services.clone();
        let ctx = scope.ctx.clone();
        let db = scope.db.clone();
        let depth = scope.depth;
        let ui_answers = scope.ui_answers.clone();
        let table = table.to_string();
        let name = name.to_string();
        let script = script.to_string();
        let limits = max_fuel
            .map(|f| {
                let mut l = ExecutionLimits::for_batch();
                l.max_fuel = f.max(1);
                l
            })
            .unwrap_or_else(ExecutionLimits::for_batch);
        let mut owned = std::mem::take(records);

        let (returned_records, outcome) = tokio::task::spawn_blocking(move || {
            let res = (|| -> Result<Vec<String>, RuntimeError> {
                let mut engine = QuickJsEngine::with_limits(services, limits)?.with_depth(depth);
                engine.set_ui_answers(ui_answers);
                let mut logs = Vec::new();
                let bytecode_ref = bytecode.as_ref().map(|b| b.as_slice());
                engine.execute_bulk_trigger_with_bytecode(
                    &table,
                    &name,
                    &script,
                    bytecode_ref,
                    &mut owned,
                    &ctx,
                    Some(&db),
                    &mut logs,
                    true,
                )?;
                Ok(logs)
            })();
            (owned, res)
        })
        .await
        .map_err(|e| RuntimeError::Internal(format!("QuickJS bulk worker join error: {:?}", e)))?;

        *records = returned_records;
        outcome
    }

    async fn try_run_aot_triggers(
        scope: &ExecScope,
        table: &str,
        artifact_bytecode: &crate::bytecode_cache::BytecodePayload,
        trigger_names: &[String],
        data: &mut serde_json::Value,
        x_rec: Option<&serde_json::Value>,
        all_logs: &mut Vec<String>,
    ) -> Result<bool, RuntimeError> {
        let mut ran = false;
        for trigger_js_name in trigger_names {
            let aot_res = Self::run_script_with_bytecode(
                scope,
                table,
                trigger_js_name,
                "",
                Some(artifact_bytecode.clone()),
                data,
                x_rec,
                None,
            )
            .await;
            match aot_res {
                Ok((logs, _, _, _)) => {
                    all_logs.extend(logs);
                    ran = true;
                }
                Err(RuntimeError::Internal(ref msg) | RuntimeError::Execution(ref msg))
                    if msg.contains("not found in compiled AOT bytecode") => {}
                Err(e) => return Err(e),
            }
        }
        Ok(ran)
    }

    async fn try_run_aot_triggers_bulk(
        scope: &ExecScope,
        table: &str,
        artifact_bytecode: &crate::bytecode_cache::BytecodePayload,
        trigger_names: &[String],
        records: &mut Vec<serde_json::Value>,
        all_logs: &mut Vec<String>,
    ) -> Result<bool, RuntimeError> {
        let mut ran = false;
        for trigger_js_name in trigger_names {
            let aot_res = Self::run_bulk_script_with_bytecode(
                scope,
                table,
                trigger_js_name,
                "",
                Some(artifact_bytecode.clone()),
                records,
                None,
            )
            .await;
            match aot_res {
                Ok(logs) => {
                    all_logs.extend(logs);
                    ran = true;
                }
                Err(RuntimeError::Internal(ref msg) | RuntimeError::Execution(ref msg))
                    if msg.contains("not found in compiled AOT bytecode") => {}
                Err(e) => return Err(e),
            }
        }
        Ok(ran)
    }

    /// Execute a codeunit procedure inside an existing unit of work. Every statement, trigger,
    /// nested codeunit call and event subscriber shares `scope.db`, so the caller decides
    /// whether the whole call commits or rolls back.
    pub async fn execute_procedure_in(
        scope: &ExecScope,
        codeunit_name: &str,
        method_name: &str,
        mut params: serde_json::Value,
    ) -> Result<ExecutionResult, RuntimeError> {
        // 1. Resolve Codeunit IR (meta cache first — still zero SQL on warm path)
        let def_ir = if let Some(ref mc) = scope.services.meta_cache {
            if let Some(entry) = mc.get(&codeunit_name.to_lowercase()) {
                entry.definition.clone()
            } else {
                let rows = fetch_definitions(
                    &scope.db,
                    "SELECT object_name, definition FROM \"_bos_meta_objects\" WHERE object_type = 'codeunit' AND LOWER(object_name) = LOWER($1) ORDER BY updated_at DESC LIMIT 1",
                    Some(codeunit_name),
                )
                .await?;
                rows.into_iter().next().map(|(_, d)| d).ok_or_else(|| {
                    RuntimeError::NotFound("Codeunit".to_string(), codeunit_name.to_string())
                })?
            }
        } else {
            let rows = fetch_definitions(
                &scope.db,
                "SELECT object_name, definition FROM \"_bos_meta_objects\" WHERE object_type = 'codeunit' AND LOWER(object_name) = LOWER($1) ORDER BY updated_at DESC LIMIT 1",
                Some(codeunit_name),
            )
            .await?;
            rows.into_iter().next().map(|(_, d)| d).ok_or_else(|| {
                RuntimeError::NotFound("Codeunit".to_string(), codeunit_name.to_string())
            })?
        };

        let codeunit: CodeunitIR = serde_json::from_value(def_ir)
            .map_err(|e| RuntimeError::Internal(format!("Failed to parse Codeunit IR: {}", e)))?;

        let method = codeunit
            .methods
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(method_name))
            .ok_or_else(|| {
                RuntimeError::NotFound(
                    "Method".to_string(),
                    format!("{}.{}", codeunit_name, method_name),
                )
            })?;

        let fuel_limit = effective_codeunit_fuel(codeunit.max_fuel);
        let has_bytecode = scope
            .services
            .bytecode_cache
            .as_ref()
            .map(|bc| bc.contains(codeunit_name))
            .unwrap_or(false);

        // Prefer AMDP over AOT when the method is pushdown-eligible (even if .qbc is cached).
        match select_procedure_path(&codeunit, method, has_bytecode) {
            crate::procedure_metrics::ProcedurePath::Pushdown => {
                crate::procedure_metrics::record(crate::procedure_metrics::ProcedurePath::Pushdown);
                let proc_name = format!(
                    "bos_proc_{}_{}",
                    codeunit_name.to_lowercase(),
                    method_name.to_lowercase()
                );
                let proc_ident = crate::sanitize_identifier(&proc_name)?;
                let ctx_json = serde_json::to_value(&scope.ctx).map_err(|e| {
                    RuntimeError::Internal(format!("Failed to serialize session context: {}", e))
                })?;
                let call_sql = format!("SELECT \"{}\"($1, $2) as res;", proc_ident);
                let res_opt = {
                    let mut conn = scope.db.conn().await?;
                    let res = sqlx::query_scalar::<_, Option<serde_json::Value>>(&call_sql)
                        .bind(&params)
                        .bind(&ctx_json)
                        .fetch_one(&mut *conn)
                        .await;
                    scope.db.track(res)?
                };

                return Ok(ExecutionResult {
                    success: true,
                    codeunit: codeunit_name.to_string(),
                    method: method_name.to_string(),
                    mutated_data: res_opt.unwrap_or(params),
                    logs: vec![format!(
                        "Executed pushdown procedure '{}' directly inside PostgreSQL engine (BOS-AMDP)",
                        proc_name
                    )],
                    messages: vec![],
                    notifications: vec![],
                    fuel_used: 0,
                    fuel_limit,
                });
            }
            crate::procedure_metrics::ProcedurePath::AotHit => {
                crate::procedure_metrics::record(crate::procedure_metrics::ProcedurePath::AotHit);
                let bytes = scope
                    .services
                    .bytecode_cache
                    .as_ref()
                    .and_then(|bc| bc.get_with_bytes(codeunit_name))
                    .map(|(_, b)| b)
                    .ok_or_else(|| {
                        RuntimeError::Internal(format!(
                            "AOT path selected but bytecode missing for '{}'",
                            codeunit_name
                        ))
                    })?;
                let (q_logs, used, returned, q_notifs) = Self::run_script_with_bytecode(
                    scope,
                    codeunit_name,
                    method_name,
                    "",
                    Some(bytes),
                    &mut params,
                    None,
                    Some(fuel_limit),
                )
                .await?;
                if let Some(value) = returned {
                    params = value;
                }
                let messages = if let Some(msgs) = params
                    .as_object_mut()
                    .and_then(|o| o.remove("_system_messages"))
                {
                    msgs.as_array().cloned().unwrap_or_default()
                } else {
                    Vec::new()
                };

                return Ok(ExecutionResult {
                    success: true,
                    codeunit: codeunit_name.to_string(),
                    method: method_name.to_string(),
                    mutated_data: params,
                    logs: q_logs,
                    messages,
                    notifications: q_notifs,
                    fuel_used: used,
                    fuel_limit,
                });
            }
            crate::procedure_metrics::ProcedurePath::Wasm
            | crate::procedure_metrics::ProcedurePath::QuickJs => {}
        }

        // Tier 2: Native WebAssembly Engine execution (zero QuickJS overhead, Wasmtime Cranelift AOT, fuel-metered)
        if method.is_wasm || codeunit.is_wasm {
            let Some(wasm_eng) = scope.services.wasm.clone() else {
                return Err(RuntimeError::Execution(format!(
                    "Codeunit '{}.{}' requires the Wasm engine; rebuild with the `wasm` Cargo feature enabled",
                    codeunit_name, method_name
                )));
            };
            crate::procedure_metrics::record(crate::procedure_metrics::ProcedurePath::Wasm);
            let cu_key = codeunit_name.to_lowercase();

            // Ensure module is loaded; surface compilation errors instead of silently falling back
            if !wasm_eng.has_module(&cu_key) {
                if let Some(ref bytes) = method.wasm_bytes {
                    wasm_eng.load_module(&cu_key, bytes)?;
                } else {
                    let bytes = bosc_analyzer::wasm_transpiler::transpile_codeunit_to_wasm(&codeunit)
                        .map_err(|e| {
                            RuntimeError::Execution(format!(
                                "Failed to transpile WASM codeunit '{}.{}': {}",
                                codeunit_name, method_name, e
                            ))
                        })?;
                    wasm_eng.load_module(&cu_key, &bytes)?;
                }
            }

            let mut wasm_params = Vec::new();
            for (p_name, p_type) in &method.params {
                let val_num = if let Some(arr) = params.as_array() {
                    let idx = wasm_params.len();
                    arr.get(idx).and_then(|v| v.as_f64()).unwrap_or(0.0)
                } else if let Some(obj) = params.as_object() {
                    obj.get(p_name).and_then(|v| v.as_f64()).unwrap_or(0.0)
                } else if let Some(n) = params.as_f64() {
                    n
                } else {
                    0.0
                };

                match p_type.to_lowercase().as_str() {
                    "i32" | "int" | "integer" | "bool" | "boolean" => {
                        wasm_params.push(crate::wasm_engine::Val::I32(val_num as i32));
                    }
                    "i64" | "bigint" => {
                        wasm_params.push(crate::wasm_engine::Val::I64(val_num as i64));
                    }
                    "f32" | "float" => {
                        wasm_params.push(crate::wasm_engine::Val::F32((val_num as f32).to_bits()));
                    }
                    _ => {
                        wasm_params.push(crate::wasm_engine::Val::F64(val_num.to_bits()));
                    }
                }
            }

            let m_name = method_name.to_string();
            let (res, fuel_used) = tokio::task::spawn_blocking(move || {
                wasm_eng.execute_with_fuel(&cu_key, &m_name, &wasm_params, Some(fuel_limit))
            })
            .await
            .map_err(|e| RuntimeError::Internal(format!("WASM worker join error: {e}")))??;

            let return_val = if let Some(first) = res.first() {
                match first {
                    crate::wasm_engine::Val::F64(v) => serde_json::json!(f64::from_bits(*v)),
                    crate::wasm_engine::Val::I32(v) => serde_json::json!(*v),
                    crate::wasm_engine::Val::I64(v) => serde_json::json!(*v),
                    crate::wasm_engine::Val::F32(v) => serde_json::json!(f32::from_bits(*v)),
                    _ => serde_json::Value::Null,
                }
            } else {
                serde_json::Value::Null
            };

            return Ok(ExecutionResult {
                success: true,
                codeunit: codeunit_name.to_string(),
                method: method_name.to_string(),
                mutated_data: return_val,
                logs: vec![format!(
                    "Executed Tier 2 WebAssembly method '{}.{}' via Wasmtime Cranelift AOT engine",
                    codeunit_name, method_name
                )],
                messages: vec![],
                notifications: vec![],
                fuel_used,
                fuel_limit,
            });
        }

        crate::procedure_metrics::record(crate::procedure_metrics::ProcedurePath::QuickJs);
        let mut logs = Vec::new();
        let mut script_notifs = Vec::new();
        let fuel_used = if let Some(ref script) = method.script {
            let wrapped_script = if !method.params.is_empty() {
                // Keep parameter binding on line 1 so author stack line numbers stay 1-based.
                let mut preamble = String::from("if (Array.isArray(rec)) { ");
                for (idx, (p, _)) in method.params.iter().enumerate() {
                    preamble.push_str(&format!("var {p} = rec[{idx}]; "));
                }
                preamble.push_str("} else if (typeof rec === 'object' && rec !== null) { ");
                for (p, _) in &method.params {
                    preamble.push_str(&format!("var {p} = rec.{p}; "));
                }
                let first_p = &method.params[0].0;
                preamble.push_str(&format!("}} else {{ var {first_p} = rec; }} "));
                format!("{preamble}{script}")
            } else {
                script.clone()
            };
            let (q_logs, used, returned, q_notifs) = Self::run_script(
                scope,
                codeunit_name,
                method_name,
                &wrapped_script,
                &mut params,
                None,
                Some(fuel_limit),
            )
            .await?;
            logs.extend(q_logs);
            script_notifs = q_notifs;
            if let Some(value) = returned {
                params = value;
            }
            used
        } else {
            let mut fuel = fuel_limit;
            Self::eval_actions(
                &method.actions,
                &mut params,
                None,
                &scope.ctx,
                Some(&scope.db),
                &mut logs,
                &mut fuel,
                0,
            )
            .await?;
            fuel_limit - fuel
        };

        let messages = if let Some(msgs) = params
            .as_object_mut()
            .and_then(|o| o.remove("_system_messages"))
        {
            msgs.as_array().cloned().unwrap_or_default()
        } else {
            Vec::new()
        };

        Ok(ExecutionResult {
            success: true,
            codeunit: codeunit_name.to_string(),
            method: method_name.to_string(),
            mutated_data: params,
            logs,
            messages,
            notifications: script_notifs,
            fuel_used,
            fuel_limit,
        })
    }

    /// Run test codeunit methods. The whole run happens inside `scope.db`, which the caller
    /// must roll back; each test additionally runs under its own savepoint and is rolled back
    /// to it afterwards, so tests never observe each other's writes and nothing is committed.
    pub async fn execute_tests(
        scope: &ExecScope,
        codeunit_filter: Option<&str>,
    ) -> Result<serde_json::Value, RuntimeError> {
        let rows = fetch_definitions(
            &scope.db,
            "SELECT object_name, definition FROM \"_bos_meta_objects\" WHERE object_type = 'codeunit' ORDER BY object_name",
            None,
        )
        .await?;

        let mut test_results = Vec::new();
        let mut total_tests = 0;
        let mut passed_tests = 0;
        let mut failed_tests = 0;

        for (cu_name, def_val) in rows {
            if let Some(filter) = codeunit_filter
                && !cu_name.to_lowercase().contains(&filter.to_lowercase())
            {
                continue;
            }

            let cu = serde_json::from_value::<CodeunitIR>(def_val).map_err(|e| {
                RuntimeError::Internal(format!(
                    "Failed to parse Codeunit IR for '{}': {}",
                    cu_name, e
                ))
            })?;
            let is_test_cu = cu.name.to_lowercase().ends_with("test")
                || cu.name.to_lowercase().ends_with("tests");
            let fuel_limit = effective_codeunit_fuel(cu.max_fuel);

            for method in &cu.methods {
                if !(is_test_cu || method.name.to_lowercase().starts_with("test")) {
                    continue;
                }

                total_tests += 1;
                let start_time = std::time::Instant::now();
                let savepoint = format!("bos_test_{}", total_tests);
                scope.db.savepoint(&savepoint).await?;

                let exec_res = if let Some(ref script) = method.script {
                    let mut data = serde_json::json!({});
                    Self::run_script(
                        scope,
                        &cu.name,
                        &method.name,
                        script,
                        &mut data,
                        None,
                        Some(fuel_limit),
                    )
                    .await
                    .map(|(logs, _, _, _)| logs)
                } else {
                    let mut logs = Vec::new();
                    let mut fuel = fuel_limit;
                    let mut test_params = serde_json::json!({});
                    Self::eval_actions(
                        &method.actions,
                        &mut test_params,
                        None,
                        &scope.ctx,
                        Some(&scope.db),
                        &mut logs,
                        &mut fuel,
                        0,
                    )
                    .await
                    .map(|_| logs)
                };

                scope.db.rollback_to_savepoint(&savepoint).await?;
                scope.db.release_savepoint(&savepoint).await?;
                let duration_ms = start_time.elapsed().as_millis();

                match exec_res {
                    Ok(logs) => {
                        passed_tests += 1;
                        test_results.push(serde_json::json!({
                            "codeunit": cu.name,
                            "test": method.name,
                            "status": "PASSED",
                            "duration_ms": duration_ms,
                            "logs": logs,
                        }));
                    }
                    Err(e) => {
                        failed_tests += 1;
                        test_results.push(serde_json::json!({
                            "codeunit": cu.name,
                            "test": method.name,
                            "status": "FAILED",
                            "duration_ms": duration_ms,
                            "error": e.to_string(),
                        }));
                    }
                }
            }
        }

        Ok(serde_json::json!({
            "total": total_tests,
            "passed": passed_tests,
            "failed": failed_tests,
            "success": failed_tests == 0,
            "results": test_results,
        }))
    }

    async fn resolve_table_ir(
        scope: &ExecScope,
        clean_table: &str,
    ) -> Result<Option<TableIR>, RuntimeError> {
        let table_ir: Option<TableIR> = if let Some(ref mc) = scope.services.meta_cache {
            if let Some(details) = mc.get(&clean_table.to_lowercase()) {
                serde_json::from_value::<TableIR>(details.definition.clone()).ok()
            } else {
                None
            }
        } else {
            None
        };
        if let Some(ir) = table_ir {
            return Ok(Some(ir));
        }

        let table_rows = fetch_definitions(
            &scope.db,
            "SELECT object_name, definition FROM \"_bos_meta_objects\" WHERE object_type = 'table' AND (LOWER(object_name) = LOWER($1) OR LOWER(definition->>'sql_table_name') = LOWER($1) OR LOWER(definition->>'name') = LOWER($1)) LIMIT 1",
            Some(clean_table),
        )
        .await?;
        if let Some((obj_name, def)) = table_rows.into_iter().next() {
            let ir = serde_json::from_value::<TableIR>(def.clone()).map_err(|e| {
                RuntimeError::Internal(format!("Failed to parse Table IR for '{}': {}", obj_name, e))
            })?;
            if let Some(ref mc) = scope.services.meta_cache {
                mc.insert(
                    clean_table.to_lowercase(),
                    crate::MetaObjectDetails {
                        summary: crate::meta_manager::MetaObjectSummary {
                            object_id: uuid::Uuid::nil(),
                            object_type: "table".to_string(),
                            object_name: obj_name,
                            package_name: "core".to_string(),
                            version: "1.0.0".to_string(),
                            caption: None,
                            sub_type: None,
                            status: "active".to_string(),
                            created_at: chrono::Utc::now(),
                            feature: None,
                            definition: Some(def.clone()),
                        },
                        object_type: "table".to_string(),
                        fields: Vec::new(),
                        relations: Vec::new(),
                        definition: def,
                        source_script: None,
                    },
                );
            }
            Ok(Some(ir))
        } else {
            Ok(None)
        }
    }

    async fn resolve_codeunits_for_table(
        scope: &ExecScope,
        clean_table: &str,
        table_key: &str,
    ) -> Result<(Arc<Vec<CodeunitIR>>, Arc<Vec<CodeunitIR>>), RuntimeError> {
        let cu_cache = get_codeunit_cache();
        if let Some(bound_ref) = cu_cache.get(table_key) {
            let bound = Arc::clone(bound_ref.value());
            let global = cu_cache
                .get("*")
                .map(|g| Arc::clone(g.value()))
                .unwrap_or_else(|| Arc::new(Vec::new()));
            return Ok((bound, global));
        }

        let cu_rows = fetch_definitions(
            &scope.db,
            r#"SELECT object_name, definition FROM "_bos_meta_objects"
               WHERE object_type = 'codeunit'
                 AND (
                   LOWER(COALESCE(definition->>'bound_table', '')) = LOWER($1)
                   OR COALESCE(definition->>'bound_table', '') = ''
                 )
               ORDER BY object_name"#,
            Some(clean_table),
        )
        .await?;
        let mut bound = Vec::new();
        let mut global = Vec::new();
        for (_cu_name, def) in cu_rows {
            if let Ok(cu) = serde_json::from_value::<CodeunitIR>(def) {
                match &cu.bound_table {
                    Some(t) if !t.trim().is_empty() => {
                        if t.eq_ignore_ascii_case(clean_table) {
                            bound.push(cu);
                        }
                    }
                    _ => global.push(cu),
                }
            }
        }
        let bound_arc = Arc::new(bound);
        cu_cache.insert(table_key.to_string(), Arc::clone(&bound_arc));

        let global_arc = {
            let mut entry = cu_cache
                .entry("*".to_string())
                .or_insert_with(|| Arc::new(Vec::new()));
            let mut updated: Option<Vec<CodeunitIR>> = None;
            for g in global {
                let already = updated
                    .as_deref()
                    .unwrap_or(entry.value().as_slice())
                    .iter()
                    .any(|e| e.name.eq_ignore_ascii_case(&g.name));
                if !already {
                    updated
                        .get_or_insert_with(|| entry.value().as_ref().clone())
                        .push(g);
                }
            }
            if let Some(vec) = updated {
                let new_arc = Arc::new(vec);
                *entry.value_mut() = Arc::clone(&new_arc);
                new_arc
            } else {
                Arc::clone(entry.value())
            }
        };
        Ok((bound_arc, global_arc))
    }

    async fn resolve_tablelogic_rows(
        scope: &ExecScope,
        table_key: &str,
    ) -> Result<Arc<Vec<serde_json::Value>>, RuntimeError> {
        let r = get_tablelogic_cache().read().await;
        if let Some(ref map) = *r {
            return Ok(map.get(table_key).cloned().unwrap_or_else(|| Arc::new(Vec::new())));
        }
        drop(r);

        let tls = fetch_tablelogic_definitions(&scope.db).await?;
        let mut grouped: std::collections::HashMap<String, Vec<serde_json::Value>> =
            std::collections::HashMap::new();
        for d in tls {
            let target = d
                .get("target_table")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            grouped.entry(target).or_default().push(d);
        }
        let indexed: TableLogicTableIndex = grouped
            .into_iter()
            .map(|(k, v)| (k, Arc::new(v)))
            .collect();
        let hit = indexed
            .get(table_key)
            .cloned()
            .unwrap_or_else(|| Arc::new(Vec::new()));
        let mut w = get_tablelogic_cache().write().await;
        *w = Some(indexed);
        Ok(hit)
    }

    fn build_companion_prelude(logic_rows: &[serde_json::Value]) -> String {
        let mut companion_members = String::new();
        for def in logic_rows {
            if let Some(fvs) = def.get("field_validations").and_then(|v| v.as_array()) {
                for fv in fvs {
                    let f_name = fv.get("field_name").and_then(|v| v.as_str()).unwrap_or("");
                    let p_name = fv
                        .get("param_name")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or("value");
                    let old_p = fv
                        .get("old_param_name")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or("oldValue");
                    let body = fv.get("script").and_then(|v| v.as_str()).unwrap_or("");
                    if !f_name.is_empty() && !body.is_empty() {
                        let params = if p_name == old_p {
                            p_name.to_string()
                        } else {
                            format!("{p_name}, {old_p}")
                        };
                        let rec_decl = if p_name == "rec" || old_p == "rec" {
                            ""
                        } else {
                            "const rec = this; "
                        };
                        companion_members.push_str(&format!(
                            "  o.validate{} = function({}) {{ {}{} }};\n",
                            capitalize(f_name), params, rec_decl, body
                        ));
                    }
                }
            }
            if let Some(methods) = def.get("methods").and_then(|v| v.as_array()) {
                for m in methods {
                    let m_name = m.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    let m_script = m.get("script").and_then(|v| v.as_str()).unwrap_or("");
                    if !m_name.is_empty() && !m_script.is_empty() {
                        let params_str = m
                            .get("params")
                            .and_then(|v| v.as_array())
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|p| {
                                        p.as_array()
                                            .and_then(|pair| pair.first())
                                            .and_then(|n| n.as_str())
                                            .or_else(|| p.get("name").and_then(|n| n.as_str()))
                                    })
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            })
                            .unwrap_or_default();
                        let has_rec_param =
                            params_str.split(',').any(|p| p.trim() == "rec");
                        let rec_decl = if has_rec_param { "" } else { "const rec = this; " };
                        companion_members.push_str(&format!(
                            "  o.{} = function({}) {{ {}{} }};\n",
                            m_name, params_str, rec_decl, m_script
                        ));
                    }
                }
            }
        }
        if companion_members.is_empty() {
            String::new()
        } else {
            format!(
                "const __attachCompanion = (o) => {{ if (!o || typeof o !== 'object') return;\n{}}};\n__attachCompanion(typeof rec !== 'undefined' ? rec : null);\n__attachCompanion(typeof xRec !== 'undefined' ? xRec : null);\n",
                companion_members
            )
        }
    }

    fn wrap_field_validation_script(
        companion_prelude: &str,
        col: &str,
        fv: &serde_json::Value,
    ) -> Option<String> {
        let body = fv
            .get("script")
            .and_then(|v| v.as_str())
            .or_else(|| fv.get("body").and_then(|v| v.as_str()))?;
        let p_name = fv
            .get("param_name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("val");
        let old_p = fv
            .get("old_param_name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("oldVal");
        let iife_params = if old_p == p_name {
            p_name.to_string()
        } else {
            format!("{p_name}, {old_p}")
        };
        Some(format!(
            r#"{companion_prelude}
const __colKey = Object.keys(rec || {{}}).find(k => k.toLowerCase() === "{col}".toLowerCase() || k.replace(/_/g, "").toLowerCase() === "{col}".replace(/_/g, "").toLowerCase());
const __colVal = (__colKey && rec) ? rec[__colKey] : undefined;
const __oldKey = Object.keys(xRec || {{}}).find(k => k.toLowerCase() === "{col}".toLowerCase() || k.replace(/_/g, "").toLowerCase() === "{col}".replace(/_/g, "").toLowerCase());
const __oldVal = (__oldKey && xRec) ? xRec[__oldKey] : undefined;
let __newVal;
(function({iife_params}) {{
try {{
{body}
}} finally {{ __newVal = {p_name}; }}
}}).call(rec, __colVal, __oldVal);
if (__colKey && rec && typeof __newVal !== "undefined") {{
    rec[__colKey] = __newVal;
}}
"#
        ))
    }

    /// Dispatch entity triggers over a batch of records in one pass (resolving table IR, codeunits,
    /// AOT bytecode, and tablelogic companions once for the whole batch and executing scripts in warm contexts).
    pub async fn dispatch_triggers_bulk(
        scope: &ExecScope,
        table: &str,
        event: &TriggerEventIR,
        records: &mut Vec<serde_json::Value>,
    ) -> Result<Vec<String>, RuntimeError> {
        if records.is_empty() {
            return Ok(Vec::new());
        }
        let started = std::time::Instant::now();
        let mut all_logs = Vec::new();
        let clean_table = table.trim().trim_matches('"');
        let table_key = clean_table.to_lowercase();

        // 1. Table IR triggers
        if let Some(table_ir) = Self::resolve_table_ir(scope, clean_table).await? {
            let mut fuel = DEFAULT_MAX_FUEL;
            for trg in table_ir
                .triggers
                .iter()
                .filter(|t| trigger_matches(&t.name, event))
            {
                if let Some(ref script) = trg.script {
                    let logs = Self::run_bulk_script_with_bytecode(
                        scope,
                        clean_table,
                        &trg.name,
                        script,
                        None,
                        records,
                        None,
                    )
                    .await?;
                    all_logs.extend(logs);
                } else {
                    for rec in records.iter_mut() {
                        Self::eval_actions(
                            &trg.actions,
                            rec,
                            None,
                            &scope.ctx,
                            Some(&scope.db),
                            &mut all_logs,
                            &mut fuel,
                            0,
                        )
                        .await?;
                    }
                }
            }
        }

        // 2. Bound / global codeunit triggers
        let (bound_cus, global_cus) =
            Self::resolve_codeunits_for_table(scope, clean_table, &table_key).await?;
        for cu in bound_cus.iter().chain(global_cus.iter()) {
            let mut fuel = effective_codeunit_fuel(cu.max_fuel);
            for m in cu
                .methods
                .iter()
                .filter(|m| m.trigger_event.as_ref() == Some(event))
            {
                if let Some(script) = &m.script {
                    let logs = Self::run_bulk_script_with_bytecode(
                        scope,
                        clean_table,
                        &m.name,
                        script,
                        None,
                        records,
                        Some(effective_codeunit_fuel(cu.max_fuel)),
                    )
                    .await?;
                    all_logs.extend(logs);
                } else {
                    for rec in records.iter_mut() {
                        Self::eval_actions(
                            &m.actions,
                            rec,
                            None,
                            &scope.ctx,
                            Some(&scope.db),
                            &mut all_logs,
                            &mut fuel,
                            0,
                        )
                        .await?;
                    }
                }
            }
        }

        // 3. Base AOT TableLogic bytecode companion
        let logic_companion_name = format!("{}Logic", clean_table);
        let aot_names = aot_trigger_candidates(event);
        let mut aot_base_name: Option<String> = None;
        if let Some(ref bc) = scope.services.bytecode_cache {
            if let Some((artifact, bytes)) = bc
                .get_with_bytes(&logic_companion_name)
                .or_else(|| bc.get_with_bytes(clean_table))
            {
                if Self::try_run_aot_triggers_bulk(
                    scope,
                    clean_table,
                    &bytes,
                    &aot_names,
                    records,
                    &mut all_logs,
                )
                .await?
                {
                    aot_base_name = Some(artifact.name.clone());
                }
            }
        }

        // 4. tablelogic / tablelogicextension companions
        let logic_rows_arc = Self::resolve_tablelogic_rows(scope, &table_key).await?;
        let companion_prelude = Self::build_companion_prelude(&logic_rows_arc);
        for def in logic_rows_arc.iter() {
            let obj_name = def
                .get("_object_name")
                .or_else(|| def.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let obj_type = def
                .get("_object_type")
                .and_then(|v| v.as_str())
                .unwrap_or("tablelogic");
            if should_skip_companion_after_base_aot(obj_name, obj_type, aot_base_name.as_deref()) {
                continue;
            }
            if !obj_name.is_empty() {
                if let Some(ref bc) = scope.services.bytecode_cache {
                    if let Some((_ext_art, ext_bytes)) = bc.get_with_bytes(obj_name) {
                        if Self::try_run_aot_triggers_bulk(
                            scope,
                            clean_table,
                            &ext_bytes,
                            &aot_names,
                            records,
                            &mut all_logs,
                        )
                        .await?
                        {
                            continue;
                        }
                    }
                }
            }

            if let TriggerEventIR::OnValidate(col) = event {
                if let Some(fvs) = def.get("field_validations").and_then(|v| v.as_array()) {
                    for fv in fvs {
                        let f_name = fv.get("field_name").and_then(|v| v.as_str()).unwrap_or("");
                        if !f_name.eq_ignore_ascii_case(col) {
                            continue;
                        }
                        if let Some(full_script) =
                            Self::wrap_field_validation_script(&companion_prelude, col, fv)
                        {
                            let logs = Self::run_bulk_script_with_bytecode(
                                scope,
                                clean_table,
                                &format!("validate_{}", col),
                                &full_script,
                                None,
                                records,
                                None,
                            )
                            .await?;
                            all_logs.extend(logs);
                        }
                    }
                }
            }

            if let Some(trgs) = def.get("triggers").and_then(|v| v.as_array()) {
                for trg_val in trgs {
                    let trg_name = trg_val.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    if matches!(event, TriggerEventIR::OnValidate(_))
                        || !trigger_matches(trg_name, event)
                    {
                        continue;
                    }
                    if let Some(script) = trg_val.get("script").and_then(|v| v.as_str()) {
                        let full_script = format!("{}\n{}", companion_prelude, script);
                        let logs = Self::run_bulk_script_with_bytecode(
                            scope,
                            clean_table,
                            trg_name,
                            &full_script,
                            None,
                            records,
                            None,
                        )
                        .await?;
                        all_logs.extend(logs);
                    }
                }
            }
        }

        let elapsed_ms = started.elapsed().as_millis();
        if elapsed_ms >= 5 {
            tracing::debug!(
                table = %clean_table,
                event = ?event,
                records = records.len(),
                elapsed_ms,
                "dispatch_triggers_bulk"
            );
            all_logs.push(format!(
                "[perf] {}. {:?} (bulk {}) took {}ms",
                clean_table,
                event,
                records.len(),
                elapsed_ms
            ));
        }
        Ok(all_logs)
    }

    /// Dispatch entity triggers (OnBeforeInsert, OnAfterInsert, OnBeforeModify, ...) inside the
    /// caller's unit of work. Any trigger failure is returned so the caller rolls back.
    pub async fn dispatch_triggers(
        scope: &ExecScope,
        table: &str,
        event: &TriggerEventIR,
        data: &mut serde_json::Value,
        x_rec: Option<&serde_json::Value>,
    ) -> Result<Vec<String>, RuntimeError> {
        let started = std::time::Instant::now();
        let mut all_logs = Vec::new();
        let clean_table = table.trim().trim_matches('"');

        // 1. Triggers declared directly on the table meta-object (L1-4: RAM meta_cache lookup)
        if let Some(table_ir) = Self::resolve_table_ir(scope, clean_table).await? {
            let mut fuel = DEFAULT_MAX_FUEL;
            for trg in table_ir
                .triggers
                .iter()
                .filter(|t| trigger_matches(&t.name, event))
            {
                if let Some(ref script) = trg.script {
                    let (logs, _, _, _) =
                        Self::run_script(scope, clean_table, &trg.name, script, data, x_rec, None)
                            .await?;
                    all_logs.extend(logs);
                } else {
                    Self::eval_actions(
                        &trg.actions,
                        data,
                        x_rec,
                        &scope.ctx,
                        Some(&scope.db),
                        &mut all_logs,
                        &mut fuel,
                        0,
                    )
                    .await?;
                }
            }
        }

        // 2. Codeunit methods bound to this table event (per-table zero-clone Arc index)
        let table_key = clean_table.to_lowercase();
        let (bound_cus, global_cus) =
            Self::resolve_codeunits_for_table(scope, clean_table, &table_key).await?;
        for cu in bound_cus.iter().chain(global_cus.iter()) {
            let mut fuel = effective_codeunit_fuel(cu.max_fuel);
            for m in cu
                .methods
                .iter()
                .filter(|m| m.trigger_event.as_ref() == Some(event))
            {
                if let Some(script) = &m.script {
                    let (logs, _, _, _) = Self::run_script(
                        scope,
                        clean_table,
                        &m.name,
                        script,
                        data,
                        x_rec,
                        Some(effective_codeunit_fuel(cu.max_fuel)),
                    )
                    .await?;
                    all_logs.extend(logs);
                } else {
                    Self::eval_actions(
                        &m.actions,
                        data,
                        x_rec,
                        &scope.ctx,
                        Some(&scope.db),
                        &mut all_logs,
                        &mut fuel,
                        0,
                    )
                    .await?;
                }
            }
        }

        // 3. Ahead-of-Time Bytecode Execution for base TableLogic companion (do not skip extensions)
        let logic_companion_name = format!("{}Logic", clean_table);
        let aot_names = aot_trigger_candidates(event);
        let mut aot_base_name: Option<String> = None;
        if let Some(ref bc) = scope.services.bytecode_cache {
            if let Some((artifact, bytes)) = bc.get_with_bytes(&logic_companion_name).or_else(|| bc.get_with_bytes(clean_table)) {
                if Self::try_run_aot_triggers(
                    scope,
                    clean_table,
                    &bytes,
                    &aot_names,
                    data,
                    x_rec,
                    &mut all_logs,
                )
                .await?
                {
                    aot_base_name = Some(artifact.name.clone());
                }
            }
        }

        // 4. tablelogicextension companions + source fallback for tablelogic (O(1) zero-clone Arc lookup)
        let logic_rows_arc = Self::resolve_tablelogic_rows(scope, &table_key).await?;
        let logic_rows: &[serde_json::Value] = &logic_rows_arc;
        let companion_prelude = Self::build_companion_prelude(logic_rows);

        for def in logic_rows {
            let obj_name = def
                .get("_object_name")
                .or_else(|| def.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let obj_type = def
                .get("_object_type")
                .and_then(|v| v.as_str())
                .unwrap_or("tablelogic");
            if should_skip_companion_after_base_aot(obj_name, obj_type, aot_base_name.as_deref()) {
                continue;
            }
            if !obj_name.is_empty() {
                if let Some(ref bc) = scope.services.bytecode_cache {
                    if let Some((_ext_art, ext_bytes)) = bc.get_with_bytes(obj_name) {
                        if Self::try_run_aot_triggers(
                            scope,
                            clean_table,
                            &ext_bytes,
                            &aot_names,
                            data,
                            x_rec,
                            &mut all_logs,
                        )
                        .await?
                        {
                            continue;
                        }
                    }
                }
            }

            if let TriggerEventIR::OnValidate(col) = event {
                if let Some(fvs) = def.get("field_validations").and_then(|v| v.as_array()) {
                    for fv in fvs {
                        let f_name = fv.get("field_name").and_then(|v| v.as_str()).unwrap_or("");
                        if !f_name.eq_ignore_ascii_case(col) {
                            continue;
                        }
                        if let Some(full_script) =
                            Self::wrap_field_validation_script(&companion_prelude, col, fv)
                        {
                            let (logs, _, _, _) = Self::run_script(
                                scope,
                                clean_table,
                                &format!("validate_{}", col),
                                &full_script,
                                data,
                                x_rec,
                                None,
                            )
                            .await?;
                            all_logs.extend(logs);
                        }
                    }
                }
            }

            if let Some(trgs) = def.get("triggers").and_then(|v| v.as_array()) {
                for trg_val in trgs {
                    let trg_name = trg_val.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    if matches!(event, TriggerEventIR::OnValidate(_))
                        || !trigger_matches(trg_name, event)
                    {
                        continue;
                    }
                    if let Some(script) = trg_val.get("script").and_then(|v| v.as_str()) {
                        let full_script = format!("{}\n{}", companion_prelude, script);
                        let (logs, _, _, _) = Self::run_script(
                            scope,
                            clean_table,
                            trg_name,
                            &full_script,
                            data,
                            x_rec,
                            None,
                        )
                        .await?;
                        all_logs.extend(logs);
                    }
                }
            }
        }

        let elapsed_ms = started.elapsed().as_millis();
        if elapsed_ms >= 5 {
            tracing::debug!(
                table = %clean_table,
                event = ?event,
                elapsed_ms,
                "dispatch_triggers"
            );
            all_logs.push(format!(
                "[perf] {}. {:?} took {}ms",
                clean_table, event, elapsed_ms
            ));
        }

        Ok(all_logs)
    }

    fn require_db<'a>(
        db: Option<&'a DbSession>,
        action: &str,
    ) -> Result<&'a DbSession, RuntimeError> {
        db.ok_or_else(|| {
            RuntimeError::Internal(format!("Action '{}' requires a database session", action))
        })
    }

    /// Parameterize `this.<field>` and `rec.<field>` placeholders into `$1..$N` SQL binds,
    /// using identifier-boundary matching so `this.id` never collides with `this.id_ext`.
    fn resolve_filter_params(filter: &str, data: &serde_json::Value) -> (String, Vec<serde_json::Value>) {
        if filter.trim().is_empty() {
            return ("TRUE".to_string(), Vec::new());
        }
        let Some(obj) = data.as_object() else {
            return (filter.to_string(), Vec::new());
        };
        let mut out = String::with_capacity(filter.len());
        let mut binds: Vec<serde_json::Value> = Vec::new();
        let bytes = filter.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            let rest = &filter[i..];
            let prefix_len = if rest.starts_with("this.") {
                Some(5)
            } else if rest.starts_with("rec.") {
                Some(4)
            } else {
                None
            };
            let prev_is_ident = i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            if let (Some(plen), false) = (prefix_len, prev_is_ident) {
                let after = &rest[plen..];
                let ident_len = after
                    .bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                    .count();
                if ident_len > 0 {
                    let field = &after[..ident_len];
                    if let Some(val) = obj.get(field) {
                        binds.push(val.clone());
                        out.push('$');
                        out.push_str(&binds.len().to_string());
                        i += plen + ident_len;
                        continue;
                    }
                }
            }
            if let Some(ch) = rest.chars().next() {
                out.push(ch);
                i += ch.len_utf8();
            } else {
                break;
            }
        }
        (out, binds)
    }

    fn bind_filter_params<'q>(
        mut q: sqlx::query::QueryScalar<'q, sqlx::Postgres, serde_json::Value, sqlx::postgres::PgArguments>,
        binds: &'q [serde_json::Value],
    ) -> sqlx::query::QueryScalar<'q, sqlx::Postgres, serde_json::Value, sqlx::postgres::PgArguments> {
        for v in binds {
            q = match v {
                serde_json::Value::String(s) => q.bind(s.as_str()),
                serde_json::Value::Number(n) if n.is_i64() => q.bind(n.as_i64()),
                serde_json::Value::Number(n) => {
                    let s = n.to_string();
                    if let Ok(dec) = s.parse::<rust_decimal::Decimal>() {
                        q.bind(dec)
                    } else {
                        q.bind(s)
                    }
                }
                serde_json::Value::Bool(b) => q.bind(*b),
                serde_json::Value::Null => q.bind(Option::<String>::None),
                other => q.bind(other.clone()),
            };
        }
        q
    }

    /// Internal procedural action evaluator with sandboxed fuel metering and Decimal arithmetic
    #[allow(clippy::too_many_arguments)]
    async fn eval_actions(
        actions: &[ActionIR],
        data: &mut serde_json::Value,
        x_rec: Option<&serde_json::Value>,
        ctx: &SessionContext,
        db: Option<&DbSession>,
        logs: &mut Vec<String>,
        fuel: &mut u64,
        depth: usize,
    ) -> Result<(), RuntimeError> {
        if depth > 32 {
            return Err(RuntimeError::Internal(
                "Execution stack depth limit exceeded (maximum 32 recursion levels)".to_string(),
            ));
        }

        for act in actions {
            if *fuel == 0 {
                return Err(RuntimeError::Internal(
                    "Execution fuel exhausted: sandboxed instruction budget exceeded (possible infinite loop)".to_string(),
                ));
            }
            *fuel = fuel.saturating_sub(1);
            match act {
                ActionIR::ValidateRequired { field, location } => {
                    let is_empty = match data
                        .as_object()
                        .and_then(|o| o.get(field).or_else(|| o.get(&to_snake_case(field))))
                    {
                        None => true,
                        Some(serde_json::Value::Null) => true,
                        Some(serde_json::Value::String(s)) => s.trim().is_empty(),
                        _ => false,
                    };
                    if is_empty {
                        let loc_str = location
                            .as_ref()
                            .map(|l| format!(" at {}:{}:{}", l.file, l.line, l.column))
                            .unwrap_or_default();
                        return Err(RuntimeError::Internal(format!(
                            "Business Rule Violation: Field '{}' is required.{}",
                            field, loc_str
                        )));
                    }
                    logs.push(format!("Validated required field: {}", field));
                }
                ActionIR::Assert {
                    condition,
                    message,
                    location,
                } => {
                    let parts: Vec<&str> = condition.split_whitespace().collect();
                    if parts.len() >= 3 {
                        let op = parts[1];
                        let (val1, val2) = if let Some(obj) = data.as_object() {
                            (
                                resolve_operand(parts[0], obj, x_rec),
                                resolve_operand(parts[2], obj, x_rec),
                            )
                        } else {
                            (None, None)
                        };

                        let passed = match (val1, val2) {
                            (Some(v1), Some(v2)) => eval_comparison(op, &v1, &v2),
                            _ => true,
                        };

                        if !passed {
                            let loc_str = location
                                .as_ref()
                                .map(|l| format!(" at {}:{}:{}", l.file, l.line, l.column))
                                .unwrap_or_default();
                            return Err(RuntimeError::Internal(format!(
                                "Business Rule Assertion Failed: {}{}",
                                message, loc_str
                            )));
                        }
                    }
                    logs.push(format!("Assertion passed: {}", condition));
                }
                ActionIR::SetField {
                    field,
                    value_expr,
                    location: _,
                } => {
                    let new_val = {
                        if let Some(obj) = data.as_object() {
                            if let Some(operand_val) = resolve_operand(value_expr, obj, x_rec) {
                                operand_val
                            } else if let Ok(d) = rust_decimal::Decimal::from_str_exact(value_expr)
                            {
                                serde_json::json!(d.to_string())
                            } else if value_expr.eq_ignore_ascii_case("true") {
                                serde_json::Value::Bool(true)
                            } else if value_expr.eq_ignore_ascii_case("false") {
                                serde_json::Value::Bool(false)
                            } else {
                                serde_json::Value::String(
                                    value_expr.trim_matches('\'').trim_matches('"').to_string(),
                                )
                            }
                        } else {
                            serde_json::Value::Null
                        }
                    };

                    if let Some(obj) = data.as_object_mut() {
                        obj.insert(field.clone(), new_val);
                    }
                    logs.push(format!("Set field '{}' = {}", field, value_expr));
                }
                ActionIR::HashPassword {
                    source_field,
                    target_field,
                    location: _,
                } => {
                    if let Some(obj) = data.as_object_mut() {
                        let plain_pwd = obj
                            .get(source_field)
                            .or_else(|| obj.get(&to_snake_case(source_field)))
                            .or_else(|| {
                                if source_field.eq_ignore_ascii_case("password") {
                                    obj.get("plainPassword")
                                        .or_else(|| obj.get("plain_password"))
                                } else {
                                    None
                                }
                            })
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());

                        if let Some(pwd) = plain_pwd {
                            if !pwd.trim().is_empty() {
                                let computed_hash = crate::hash_password(&pwd);
                                obj.insert(target_field.clone(), serde_json::json!(computed_hash));
                                obj.insert(
                                    to_snake_case(target_field),
                                    serde_json::json!(computed_hash),
                                );
                                logs.push(format!(
                                    "Hashed password from field '{}' into '{}'",
                                    source_field, target_field
                                ));
                            }
                            obj.remove(source_field);
                            obj.remove(&to_snake_case(source_field));
                            if source_field.eq_ignore_ascii_case("password") {
                                obj.remove("plainPassword");
                                obj.remove("plain_password");
                            }
                        }
                    }
                }
                ActionIR::LogAudit {
                    message,
                    location: _,
                } => {
                    let session = Self::require_db(db, "logAudit")?;
                    let insert_log = r#"
                        INSERT INTO "_system_privileged_audit_log" (
                            "table_name", "record_id", "action", "reason", "ticket_ref", "authorized_by"
                        ) VALUES ('codeunit', $1, 'EXECUTE', $2, 'RULE-ENGINE', $3);
                    "#;
                    let mut conn = session.conn().await?;
                    let res = sqlx::query(insert_log)
                        .bind(ctx.company_id)
                        .bind(message)
                        .bind(ctx.user_id.to_string())
                        .execute(&mut *conn)
                        .await;
                    session.track(res)?;
                    logs.push(format!("Logged audit: {}", message));
                }
                ActionIR::IfElse {
                    condition,
                    then_branch,
                    else_branch,
                    location: _,
                } => {
                    let cond_passed = {
                        let parts: Vec<&str> = condition.split_whitespace().collect();
                        if parts.len() >= 3 {
                            let op = parts[1];
                            if let Some(obj) = data.as_object() {
                                let val1 = resolve_operand(parts[0], obj, x_rec);
                                let val2 = resolve_operand(parts[2], obj, x_rec);
                                match (val1, val2) {
                                    (Some(v1), Some(v2)) => eval_comparison(op, &v1, &v2),
                                    _ => false,
                                }
                            } else {
                                false
                            }
                        } else {
                            false
                        }
                    };

                    if cond_passed {
                        Box::pin(Self::eval_actions(
                            then_branch,
                            data,
                            x_rec,
                            ctx,
                            db,
                            logs,
                            fuel,
                            depth + 1,
                        ))
                        .await?;
                    } else if let Some(else_b) = else_branch {
                        Box::pin(Self::eval_actions(
                            else_b,
                            data,
                            x_rec,
                            ctx,
                            db,
                            logs,
                            fuel,
                            depth + 1,
                        ))
                        .await?;
                    }
                }
                ActionIR::GetRecord {
                    table,
                    filter,
                    target_buffer,
                    location: _,
                } => {
                    let session = Self::require_db(db, "getRecord")?;
                    let table_ident = crate::sanitize_identifier(&table.to_lowercase())?;
                    let (where_sql, binds) = Self::resolve_filter_params(filter, data);
                    let query = format!(
                        "SELECT to_jsonb(t.*) as data FROM \"{}\" t WHERE {} LIMIT 1;",
                        table_ident, where_sql
                    );
                    let row_opt = {
                        let mut conn = session.conn().await?;
                        let q = Self::bind_filter_params(
                            sqlx::query_scalar::<_, serde_json::Value>(&query),
                            &binds,
                        );
                        let res = q.fetch_optional(&mut *conn).await;
                        session.track(res)?
                    };
                    if let Some(record) = row_opt {
                        if let Some(obj) = data.as_object_mut() {
                            obj.insert(target_buffer.clone(), record);
                        }
                        logs.push(format!(
                            "Prefetched record buffer '{}' from table '{}'",
                            target_buffer, table
                        ));
                    } else {
                        logs.push(format!(
                            "Record not found for buffer '{}' from table '{}'",
                            target_buffer, table
                        ));
                    }
                }
                ActionIR::ForEachRecord {
                    table,
                    filter,
                    cursor_var,
                    body,
                    location: _,
                } => {
                    let session = Self::require_db(db, "forEachRecord")?;
                    let table_ident = crate::sanitize_identifier(&table.to_lowercase())?;
                    let (where_sql, binds) = Self::resolve_filter_params(filter, data);
                    let query = format!(
                        "SELECT to_jsonb(t.*) as data FROM \"{}\" t WHERE {} LIMIT {};",
                        table_ident,
                        where_sql,
                        crate::quickjs_engine::MAX_UNPAGED_ROWS
                    );
                    let rows = {
                        let mut conn = session.conn().await?;
                        let q = Self::bind_filter_params(
                            sqlx::query_scalar::<_, serde_json::Value>(&query),
                            &binds,
                        );
                        let res = q.fetch_all(&mut *conn).await;
                        session.track(res)?
                    };
                    let count = rows.len();
                    for row_item in rows {
                        if let Some(obj) = data.as_object_mut() {
                            obj.insert(cursor_var.clone(), row_item);
                        }
                        Box::pin(Self::eval_actions(
                            body,
                            data,
                            x_rec,
                            ctx,
                            db,
                            logs,
                            fuel,
                            depth + 1,
                        ))
                        .await?;
                    }
                    logs.push(format!(
                        "Processed batch loop on table '{}' ({} rows processed)",
                        table, count
                    ));
                }
                ActionIR::CallProcedure {
                    codeunit,
                    method,
                    location: _,
                } => {
                    let session = Self::require_db(db, "callProcedure")?;
                    let rows = fetch_definitions(
                        session,
                        "SELECT object_name, definition FROM \"_bos_meta_objects\" WHERE object_type = 'codeunit' AND LOWER(object_name) = LOWER($1) LIMIT 1",
                        Some(codeunit),
                    )
                    .await?;
                    let (_, def) = rows.into_iter().next().ok_or_else(|| {
                        RuntimeError::NotFound("Codeunit".to_string(), codeunit.to_string())
                    })?;
                    let cu_ir = serde_json::from_value::<CodeunitIR>(def).map_err(|e| {
                        RuntimeError::Internal(format!(
                            "Failed to parse Codeunit IR for '{}': {}",
                            codeunit, e
                        ))
                    })?;
                    let target_method = cu_ir
                        .methods
                        .iter()
                        .find(|m| m.name.eq_ignore_ascii_case(method))
                        .ok_or_else(|| {
                            RuntimeError::NotFound(
                                codeunit.to_string(),
                                format!("Method '{}'", method),
                            )
                        })?;
                    Box::pin(Self::eval_actions(
                        &target_method.actions,
                        data,
                        x_rec,
                        ctx,
                        db,
                        logs,
                        fuel,
                        depth + 1,
                    ))
                    .await?;
                    logs.push(format!(
                        "Successfully executed procedure {}.{}",
                        codeunit, method
                    ));
                }
                ActionIR::NotLowered { kind } => {
                    return Err(RuntimeError::Internal(format!(
                        "Statement '{kind}' is not an action. The method needs a script body."
                    )));
                }
            }
        }

        Ok(())
    }
}

fn resolve_operand(
    expr: &str,
    rec: &serde_json::Map<String, serde_json::Value>,
    x_rec: Option<&serde_json::Value>,
) -> Option<serde_json::Value> {
    let trimmed = expr.trim();
    if let Some(field) = trimmed
        .strip_prefix("xRec.")
        .or_else(|| trimmed.strip_prefix("x_rec."))
    {
        return x_rec
            .and_then(|x| x.get(field).or_else(|| x.get(to_snake_case(field))))
            .cloned();
    }
    let clean = trimmed
        .strip_prefix("this.")
        .or_else(|| trimmed.strip_prefix("rec."))
        .unwrap_or(trimmed);
    if let Some(val) = rec.get(clean).or_else(|| rec.get(&to_snake_case(clean))) {
        return Some(val.clone());
    }
    if let Some((buf_name, sub_field)) = clean.split_once('.')
        && let Some(val) = rec.get(buf_name).and_then(|buf| buf.get(sub_field))
    {
        return Some(val.clone());
    }
    if clean.eq_ignore_ascii_case("true") {
        return Some(serde_json::Value::Bool(true));
    }
    if clean.eq_ignore_ascii_case("false") {
        return Some(serde_json::Value::Bool(false));
    }
    if (clean.starts_with('\'') && clean.ends_with('\''))
        || (clean.starts_with('"') && clean.ends_with('"'))
    {
        return Some(serde_json::Value::String(
            clean[1..clean.len() - 1].to_string(),
        ));
    }
    if let Ok(d) = rust_decimal::Decimal::from_str_exact(clean) {
        return Some(serde_json::json!(d.to_string()));
    }
    Some(serde_json::Value::String(clean.to_string()))
}

fn eval_comparison(op: &str, v1: &serde_json::Value, v2: &serde_json::Value) -> bool {
    // If both can be parsed as Decimal, use exact 128-bit Decimal arithmetic
    let d1 = match v1 {
        serde_json::Value::Number(n) => rust_decimal::Decimal::from_str_exact(&n.to_string()).ok(),
        serde_json::Value::String(s) => rust_decimal::Decimal::from_str_exact(s).ok(),
        _ => None,
    };
    let d2 = match v2 {
        serde_json::Value::Number(n) => rust_decimal::Decimal::from_str_exact(&n.to_string()).ok(),
        serde_json::Value::String(s) => rust_decimal::Decimal::from_str_exact(s).ok(),
        _ => None,
    };

    if let (Some(num1), Some(num2)) = (d1, d2) {
        return match op {
            ">" => num1 > num2,
            ">=" => num1 >= num2,
            "<" => num1 < num2,
            "<=" => num1 <= num2,
            "==" => num1 == num2,
            "!=" => num1 != num2,
            _ => true,
        };
    }

    if let (Some(b1), Some(b2)) = (v1.as_bool(), v2.as_bool()) {
        return match op {
            "==" => b1 == b2,
            "!=" => b1 != b2,
            _ => true,
        };
    }

    let s1 = match v1 {
        serde_json::Value::String(s) => s.as_str(),
        _ => "",
    };
    let s2 = match v2 {
        serde_json::Value::String(s) => s.as_str(),
        _ => "",
    };

    match op {
        "==" => s1 == s2,
        "!=" => s1 != s2,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn before_insert_alias_matches_on_insert() {
        assert!(trigger_matches("beforeInsert", &TriggerEventIR::OnBeforeInsert));
        assert!(trigger_matches("onInsert", &TriggerEventIR::OnBeforeInsert));
        assert!(trigger_matches("beforeModify", &TriggerEventIR::OnBeforeModify));
        assert!(trigger_matches("beforeDelete", &TriggerEventIR::OnBeforeDelete));
        assert!(!trigger_matches("beforeInsert", &TriggerEventIR::OnBeforeModify));
    }

    #[test]
    fn test_decimal_exact_comparison() {
        // Test standard floating-point precision hazards are avoided
        let val1 = serde_json::json!("100.0000000000000001");
        let val2 = serde_json::json!("100.0000000000000002");
        assert!(eval_comparison("<", &val1, &val2));
        assert!(eval_comparison("!=", &val1, &val2));
        assert!(!eval_comparison("==", &val1, &val2));

        // Test decimal numbers formatted as numbers or strings
        let val3 = serde_json::json!(50.25);
        let val4 = serde_json::json!("50.25");
        assert!(eval_comparison("==", &val3, &val4));
    }

    #[test]
    fn test_resolve_operand_with_xrec_and_rec() {
        let mut rec_map = serde_json::Map::new();
        rec_map.insert("credit_limit".to_string(), serde_json::json!("50000.00"));
        rec_map.insert("status".to_string(), serde_json::json!("Released"));

        let mut x_rec_map = serde_json::Map::new();
        x_rec_map.insert("credit_limit".to_string(), serde_json::json!("25000.00"));
        x_rec_map.insert("status".to_string(), serde_json::json!("Open"));
        let x_rec_val = serde_json::Value::Object(x_rec_map);

        // Access current record (rec / this)
        let rec_credit = resolve_operand("this.credit_limit", &rec_map, Some(&x_rec_val));
        assert_eq!(rec_credit, Some(serde_json::json!("50000.00")));

        // Access prior record (xRec)
        let prior_credit = resolve_operand("xRec.credit_limit", &rec_map, Some(&x_rec_val));
        assert_eq!(prior_credit, Some(serde_json::json!("25000.00")));
    }

    #[tokio::test]
    async fn test_sandboxed_fuel_exhaustion() {
        let ctx = SessionContext::default();
        let mut data = serde_json::json!({ "field": "val" });
        let mut logs = Vec::new();
        let actions = vec![
            ActionIR::ValidateRequired {
                field: "field".to_string(),
                location: None,
            },
            ActionIR::ValidateRequired {
                field: "field".to_string(),
                location: None,
            },
        ];
        let mut fuel = 1; // Only 1 fuel unit allocated
        let res = ExecutionEngine::eval_actions(
            &actions, &mut data, None, &ctx, None, &mut logs, &mut fuel, 0,
        )
        .await;
        assert!(res.is_err());
        assert!(res.unwrap_err().to_string().contains("fuel exhausted"));
    }

    #[tokio::test]
    async fn test_call_depth_limit() {
        let ctx = SessionContext::default();
        let mut data = serde_json::json!({});
        let mut logs = Vec::new();
        let mut fuel = 1000;
        let actions = vec![];
        let res = ExecutionEngine::eval_actions(
            &actions, &mut data, None, &ctx, None, &mut logs, &mut fuel, 33,
        )
        .await;
        assert!(res.is_err());
        assert!(
            res.unwrap_err()
                .to_string()
                .contains("stack depth limit exceeded")
        );
    }

    #[tokio::test]
    async fn test_hash_password_action() {
        let ctx = SessionContext::default();
        let mut data = serde_json::json!({
            "username": "alice",
            "password": "SuperSecret123!"
        });
        let mut logs = Vec::new();
        let mut fuel = 1000;
        let actions = vec![
            ActionIR::ValidateRequired {
                field: "username".to_string(),
                location: None,
            },
            ActionIR::HashPassword {
                source_field: "password".to_string(),
                target_field: "passwordHash".to_string(),
                location: None,
            },
            ActionIR::ValidateRequired {
                field: "passwordHash".to_string(),
                location: None,
            },
        ];
        let res = ExecutionEngine::eval_actions(
            &actions, &mut data, None, &ctx, None, &mut logs, &mut fuel, 0,
        )
        .await;
        assert!(res.is_ok());

        // Verify plain password removed
        assert!(data.get("password").is_none());

        // Verify passwordHash computed
        let hash = data.get("passwordHash").and_then(|v| v.as_str()).unwrap();
        assert!(hash.starts_with("$argon2id$"), "expected Argon2id PHC hash, got {hash}");

        // Verify verification works
        assert!(crate::verify_password("SuperSecret123!", hash));
        assert!(!crate::verify_password("WrongPassword", hash));
    }

    #[test]
    fn test_aot_tablelogic_and_extension_selection_and_execution() {
        assert!(should_skip_companion_after_base_aot(
            "CustomerLogic",
            "tablelogic",
            Some("CustomerLogic")
        ));
        assert!(!should_skip_companion_after_base_aot(
            "CustomerAuditExt",
            "tablelogicextension",
            Some("CustomerLogic")
        ));
        assert!(!should_skip_companion_after_base_aot(
            "CustomerLogic",
            "tablelogic",
            None
        ));

        let base_tl = bosc_ir::TableLogicIR {
            name: "CustomerLogic".to_string(),
            package_name: "pkg.base".to_string(),
            target_table: "Customer".to_string(),
            sql_table_name: "customer".to_string(),
            field_validations: vec![],
            triggers: vec![bosc_ir::TriggerIR {
                name: "onInsert".to_string(),
                params: vec!["rec".to_string(), "ctx".to_string()],
                actions: vec![],
                script: Some("rec.baseExecuted = true;".to_string()),
                ..Default::default()
            }],
            methods: vec![],
        };
        let ext_tl = bosc_ir::TableLogicExtensionIR {
            name: "CustomerAuditExt".to_string(),
            package_name: "pkg.ext".to_string(),
            target_table: "Customer".to_string(),
            sql_table_name: "customer".to_string(),
            field_validations: vec![],
            triggers: vec![bosc_ir::TriggerIR {
                name: "onInsert".to_string(),
                params: vec!["rec".to_string(), "ctx".to_string()],
                actions: vec![],
                script: Some("rec.extExecuted = true;".to_string()),
                ..Default::default()
            }],
            methods: vec![],
        };

        let base_art = bosc_analyzer::BytecodeCompiler::compile_tablelogic(&base_tl)
            .expect("compile base tablelogic");
        let ext_art = bosc_analyzer::BytecodeCompiler::compile_tablelogic_extension(&ext_tl)
            .expect("compile tablelogic extension");

        let cache = crate::BytecodeCache::new();
        cache.register(base_art);
        cache.register(ext_art);

        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({ "name": "Acme" });
        let mut logs = Vec::new();
        let ctx = SessionContext::default();

        let base_cached = cache.get("CustomerLogic").expect("base cached");
        engine
            .execute_trigger_with_bytecode(
                "Customer",
                "onInsert",
                "",
                Some(&base_cached.bytecode),
                &mut data,
                None,
                &ctx,
                None,
                &mut logs,
            )
            .expect("base aot execution");

        let ext_cached = cache.get("CustomerAuditExt").expect("ext cached");
        engine
            .execute_trigger_with_bytecode(
                "Customer",
                "onInsert",
                "",
                Some(&ext_cached.bytecode),
                &mut data,
                None,
                &ctx,
                None,
                &mut logs,
            )
            .expect("ext aot execution");

        assert_eq!(data.get("baseExecuted").and_then(|v| v.as_bool()), Some(true));
        assert_eq!(data.get("extExecuted").and_then(|v| v.as_bool()), Some(true));

        cache.invalidate("CustomerLogic");
        assert!(!cache.contains("CustomerLogic"));
        assert!(cache.contains("CustomerAuditExt"));
        cache.clear();
        assert_eq!(cache.count(), 0);
    }

    #[test]
    fn select_procedure_path_prefers_pushdown_over_aot() {
        let method = bosc_ir::MethodIR {
            name: "postOk".into(),
            is_pushdown: true,
            pushdown_body: vec![bosc_ir::PushdownStmtIR::SetField {
                field: "status".into(),
                value: bosc_ir::PushdownValueIR::Text("Posted".into()),
            }],
            ..Default::default()
        };
        let cu = CodeunitIR {
            name: "Poster".into(),
            package_name: String::new(),
            bound_table: None,
            is_exposed: false,
            is_transactional: false,
            is_pushdown: false,
            is_wasm: false,
            wasm_bytes: None,
            execution_mode: None,
            max_fuel: None,
            methods: vec![method.clone()],
        };
        assert_eq!(
            select_procedure_path(&cu, &method, true),
            crate::procedure_metrics::ProcedurePath::Pushdown
        );
    }

    #[test]
    fn select_procedure_path_uses_aot_when_not_pushdown() {
        let method = bosc_ir::MethodIR {
            name: "mark".into(),
            is_pushdown: false,
            ..Default::default()
        };
        let cu = CodeunitIR {
            name: "Poster".into(),
            package_name: String::new(),
            bound_table: None,
            is_exposed: false,
            is_transactional: false,
            is_pushdown: false,
            is_wasm: false,
            wasm_bytes: None,
            execution_mode: None,
            max_fuel: None,
            methods: vec![method.clone()],
        };
        assert_eq!(
            select_procedure_path(&cu, &method, true),
            crate::procedure_metrics::ProcedurePath::AotHit
        );
        assert_eq!(
            select_procedure_path(&cu, &method, false),
            crate::procedure_metrics::ProcedurePath::QuickJs
        );
    }

    #[test]
    fn test_resolve_filter_params_prevents_prefix_collision_and_binds_values() {
        let data = serde_json::json!({
            "id": 42,
            "id_ext": "EXT-99",
            "name": "O'Reilly"
        });
        let (sql, binds) = ExecutionEngine::resolve_filter_params(
            "t.id = this.id AND t.id_ext = this.id_ext AND t.name = rec.name",
            &data,
        );
        assert_eq!(sql, "t.id = $1 AND t.id_ext = $2 AND t.name = $3");
        assert_eq!(
            binds,
            vec![
                serde_json::json!(42),
                serde_json::json!("EXT-99"),
                serde_json::json!("O'Reilly")
            ]
        );
    }
}
