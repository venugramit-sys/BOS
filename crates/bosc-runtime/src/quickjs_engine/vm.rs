use super::*;

impl QuickJsEngine {
    pub fn new() -> Result<Self, RuntimeError> {
        Self::with_limits(ScriptServices::default(), ExecutionLimits::default())
    }

    pub fn with_services(
        wasm_engine: Option<Arc<WasmEngine>>,
        sidecar_host: Option<Arc<SidecarHost>>,
        event_registry: Option<Arc<EventRegistry>>,
    ) -> Result<Self, RuntimeError> {
        Self::with_limits(
            ScriptServices {
                wasm: wasm_engine,
                sidecars: sidecar_host,
                events: event_registry,
                bytecode_cache: None,
                meta_cache: None,
                prepared_statements: None,
                rules_engine: None,
                email_config: None,
            },
            ExecutionLimits::default(),
        )
    }

    pub fn with_limits(
        services: ScriptServices,
        limits: ExecutionLimits,
    ) -> Result<Self, RuntimeError> {
        let warm = checkout_warm_context()?;
        warm.runtime.set_memory_limit(limits.memory_bytes);
        warm.runtime.set_max_stack_size(limits.stack_bytes);

        let meter = Arc::new(FuelMeter::default());
        meter.reset(&limits);
        let handler_meter = meter.clone();
        warm.runtime
            .set_interrupt_handler(Some(Box::new(move || handler_meter.on_interrupt())));

        Ok(Self {
            warm: Some(warm),
            services,
            limits,
            meter,
            call_depth: 0,
            return_slot: Arc::new(Mutex::new(None)),
            ui_answers: std::collections::HashMap::new(),
            notifications: Arc::new(Mutex::new(Vec::new())),
            request_meta: crate::current_request_meta(),
        })
    }

    pub fn notifications(&self) -> Vec<crate::Notification> {
        self.notifications.lock().map(|l| l.clone()).unwrap_or_default()
    }

    pub fn limits(&self) -> ExecutionLimits {
        self.limits
    }

    /// Fuel consumed by the most recent execution, in steps (granularity: [`FUEL_STEPS_PER_TICK`]).
    pub fn fuel_used(&self) -> u64 {
        self.meter.fuel_used()
    }

    /// Run a script on a blocking worker thread inside the scope's database session.
    pub async fn run_script(
        scope: &ExecScope,
        call: ScriptCall,
    ) -> Result<ScriptRun, RuntimeError> {
        let services = scope.services.clone();
        let ctx = scope.ctx.clone();
        let db = scope.db.clone();
        let depth = scope.depth;
        let request_meta = scope.request_meta.clone();
        tokio::task::spawn_blocking(move || {
            let mut engine = Self::with_limits(services, call.limits)?
                .with_depth(depth)
                .with_request_meta(request_meta);
            engine.ui_answers = call.ui_answers;
            let mut data = call.data;
            let mut logs = Vec::new();
            engine.execute_trigger_with_bytecode(
                &call.table_name,
                &call.trigger_name,
                &call.script,
                call.bytecode.as_deref(),
                &mut data,
                call.x_rec.as_ref(),
                &ctx,
                Some(&db),
                &mut logs,
            )?;
            let return_value = engine
                .return_slot
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .take()
                .and_then(|raw| serde_json::from_str(&raw).ok());
            let notifications = engine.notifications();
            Ok(ScriptRun {
                data,
                logs,
                fuel_used: engine.fuel_used(),
                return_value,
                notifications,
            })
        })
        .await
        .map_err(|e| RuntimeError::Internal(format!("QuickJS worker thread join error: {:?}", e)))?
    }

    /// Build the SELECT used by `first`/`last`/`findMany`, returning one JSON object per row.
    pub(super) fn build_select_sql(
        meta: &TableMeta,
        scope_clause: Option<&str>,
        opts: &JsonValue,
        limit: Option<i64>,
        default_order: Option<String>,
    ) -> Result<(String, Vec<Option<String>>), RuntimeError> {
        let type_of = |c: &str| meta.type_of(c).map(|s| s.to_string());
        let (mut sql, params) =
            Self::build_filter_sql(&meta.physical, opts, &type_of, limit, default_order)?;
        if opts.get("select").is_none() && !meta.flow_fields.is_empty() {
            sql = sql.replacen(
                "SELECT to_jsonb(t.*) AS data",
                &format!("SELECT {} AS data", meta.row_json_expr()),
                1,
            );
        }
        if let Some(sc) = scope_clause.filter(|s| !s.is_empty()) {
            let from_clause = format!("FROM \"{}\" t ", meta.physical);
            if sql.contains(&format!("{}WHERE ", from_clause)) {
                sql = sql.replacen(
                    &format!("{}WHERE ", from_clause),
                    &format!("{}WHERE ({}) AND ", from_clause, sc),
                    1,
                );
            } else {
                sql = sql.replacen(&from_clause, &format!("{}WHERE {} ", from_clause, sc), 1);
            }
        }
        Ok((sql, params))
    }

    pub(super) fn build_filter_sql(
        table: &str,
        opts: &JsonValue,
        type_of: &dyn Fn(&str) -> Option<String>,
        limit: Option<i64>,
        default_order: Option<String>,
    ) -> Result<(String, Vec<Option<String>>), RuntimeError> {
        let (where_sql, params) = compile_where(opts, type_of)?;

        let mut order_parts = Vec::new();
        if let Some(order_obj) = opts.get("orderBy").and_then(|o| o.as_object()) {
            for (k, dir) in order_obj {
                let col = crate::sanitize_identifier(&column_name(k)?)?;
                let dir_sql = match dir.as_str().unwrap_or("asc").to_ascii_lowercase().as_str() {
                    "desc" => "DESC",
                    "asc" => "ASC",
                    other => {
                        return Err(RuntimeError::Internal(format!(
                            "Invalid sort direction '{}' for '{}' (expected \"asc\" or \"desc\")",
                            other, k
                        )));
                    }
                };
                order_parts.push(format!("t.\"{}\" {}", col, dir_sql));
            }
        }
        let order_sql = if !order_parts.is_empty() {
            format!("ORDER BY {}", order_parts.join(", "))
        } else if let Some(ref ord) = default_order {
            let mut safe_ord_parts = Vec::new();
            for part in ord.split(',') {
                let part = part.trim();
                let clean = part.trim_start_matches("t.").trim_matches('"');
                let (c, d) = if let Some((c, d)) = clean.split_once(' ') {
                    (c.trim().trim_matches('"'), d.trim())
                } else {
                    (clean, "ASC")
                };
                let safe_col = crate::sanitize_identifier(c)?;
                let safe_d = if d.eq_ignore_ascii_case("desc") { "DESC" } else { "ASC" };
                safe_ord_parts.push(format!("t.\"{}\" {}", safe_col, safe_d));
            }
            format!("ORDER BY {}", safe_ord_parts.join(", "))
        } else {
            String::new()
        };

        let take = opts.get("take").and_then(|t| t.as_i64());
        let limit_sql = match limit.or(take) {
            Some(n) if n >= 0 => format!("LIMIT {}", n),
            Some(n) => {
                return Err(RuntimeError::Internal(format!(
                    "'take' must not be negative (got {})",
                    n
                )));
            }
            None => format!("LIMIT {}", MAX_UNPAGED_ROWS + 1),
        };
        let offset_sql = match opts.get("skip").and_then(|s| s.as_i64()) {
            Some(n) if n >= 0 => format!("OFFSET {}", n),
            Some(n) => {
                return Err(RuntimeError::Internal(format!(
                    "'skip' must not be negative (got {})",
                    n
                )));
            }
            None => String::new(),
        };

        let projection = match opts.get("select") {
            Some(select) => match projection_pairs(select)? {
                Some(pairs) => format!("jsonb_build_object({})", pairs.join(", ")),
                None => "to_jsonb(t.*)".to_string(),
            },
            None => "to_jsonb(t.*)".to_string(),
        };

        let sql = format!(
            "SELECT {} AS data FROM \"{}\" t {} {} {} {}",
            projection, table, where_sql, order_sql, limit_sql, offset_sql
        );
        Ok((sql, params))
    }

    /// Execute a TypeScript/JavaScript trigger or method on record payload with session context.
    /// All database access goes through `db`; without a session, data access throws.
    #[allow(clippy::too_many_arguments)]
    pub fn execute_trigger(
        &self,
        table_name: &str,
        trigger_name: &str,
        script: &str,
        data: &mut JsonValue,
        x_rec: Option<&JsonValue>,
        ctx: &SessionContext,
        db: Option<&DbSession>,
        logs: &mut Vec<String>,
    ) -> Result<(), RuntimeError> {
        self.execute_trigger_with_bytecode(
            table_name,
            trigger_name,
            script,
            None,
            data,
            x_rec,
            ctx,
            db,
            logs,
        )
    }

    /// Vectorized bulk trigger execution: strips TypeScript once, compiles the trigger runner once,
    /// and iterates over records in batch inside a single pooled warm QuickJS context and shared HostBridge.
    pub fn execute_bulk_trigger(
        &self,
        table_name: &str,
        trigger_name: &str,
        script: &str,
        records: &mut [JsonValue],
        ctx: &SessionContext,
        db: Option<&DbSession>,
        logs: &mut Vec<String>,
    ) -> Result<(), RuntimeError> {
        self.execute_bulk_trigger_with_bytecode(
            table_name,
            trigger_name,
            script,
            None,
            records,
            ctx,
            db,
            logs,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute_bulk_trigger_with_bytecode(
        &self,
        table_name: &str,
        trigger_name: &str,
        script: &str,
        bytecode: Option<&[u8]>,
        records: &mut [JsonValue],
        ctx: &SessionContext,
        db: Option<&DbSession>,
        logs: &mut Vec<String>,
        strip_ts: bool,
    ) -> Result<(), RuntimeError> {
        if records.is_empty() {
            return Ok(());
        }

        let warm = self.warm.as_ref().ok_or_else(|| {
            RuntimeError::Internal("QuickJS warm context is not available".to_string())
        })?;
        let bridge = self.new_host_bridge(table_name, ctx, db);
        let _guard = BridgeGuard::install(self, &warm.state, bridge);

        warm.context.with(|qjs_ctx| -> Result<(), RuntimeError> {
            self.meter.reset(&self.limits);
            reset_per_call_globals(&qjs_ctx, ctx, &self.ui_answers, &self.request_meta, &warm.state)?;

            let aot_loaded = if let Some(bc) = bytecode {
                load_aot_module(&qjs_ctx, table_name, trigger_name, script, bc)?
            } else {
                false
            };

            let runner_fn: Function = if aot_loaded {
                qjs_ctx.globals().get("__bosRunAot").map_err(|e| {
                    RuntimeError::Internal(format!("Missing precompiled AOT runner helper: {:?}", e))
                })?
            } else {
                let clean_script: std::borrow::Cow<'_, str> = if strip_ts && !script.trim().is_empty() {
                    std::borrow::Cow::Owned(bosc_analyzer::strip_typescript(script))
                } else {
                    std::borrow::Cow::Borrowed(script)
                };
                let runner_fn_src = build_runner_fn_source(&clean_script);
                match qjs_ctx.eval(runner_fn_src) {
                    Ok(f) => f,
                    Err(e) => {
                        return Err(format_eval_exception(
                            &qjs_ctx,
                            e,
                            &self.meter,
                            &self.limits,
                            &warm.state,
                            table_name,
                            trigger_name,
                        ));
                    }
                }
            };

            let batch_result: Result<(), RuntimeError> = (|| {
                for record in records.iter_mut() {
                    self.meter.reset(&self.limits);
                    if let Ok(mut slot) = warm.state.return_slot.lock() {
                        *slot = None;
                    }
                    let data_str = serde_json::to_string(record).unwrap_or_else(|_| "{}".to_string());
                    let result_str: String = match runner_fn.call((data_str, "null", table_name, trigger_name)) {
                        Ok(s) => s,
                        Err(e) => {
                            return Err(format_eval_exception(
                                &qjs_ctx,
                                e,
                                &self.meter,
                                &self.limits,
                                &warm.state,
                                table_name,
                                trigger_name,
                            ));
                        }
                    };
                    if self.meter.tripped() == TRIP_TIME {
                        return Err(wall_clock_exceeded(&self.limits, table_name, trigger_name));
                    }
                    *record = parse_runner_result(&result_str, table_name, trigger_name, db)?;
                }
                Ok(())
            })();

            let _ = qjs_ctx.globals().remove("__bosAotModule");
            batch_result?;
            logs.push(format!(
                "Executed bulk QuickJS trigger '{}.{}' ({} records)",
                table_name,
                trigger_name,
                records.len()
            ));
            Ok(())
        })
    }

    fn new_host_bridge(
        &self,
        table_name: &str,
        ctx: &SessionContext,
        db: Option<&DbSession>,
    ) -> Arc<HostBridge> {
        Arc::new(HostBridge {
            db: db.cloned(),
            ctx: ctx.clone(),
            services: self.services.clone(),
            limits: self.limits,
            depth: self.call_depth,
            caller_object: table_name.to_string(),
            tables: Mutex::new(HashMap::new()),
            ui_answers: self.ui_answers.clone(),
            get_counts: Mutex::new(HashMap::new()),
            request_meta: self.request_meta.clone(),
            meter: self.meter.clone(),
            platform_sql: std::sync::OnceLock::new(),
        })
    }

    /// Execute a TypeScript/JavaScript trigger or AOT pre-compiled bytecode on record payload with session context.
    #[allow(clippy::too_many_arguments)]
    pub fn execute_trigger_with_bytecode(
        &self,
        table_name: &str,
        trigger_name: &str,
        script: &str,
        bytecode: Option<&[u8]>,
        data: &mut JsonValue,
        x_rec: Option<&JsonValue>,
        ctx: &SessionContext,
        db: Option<&DbSession>,
        logs: &mut Vec<String>,
    ) -> Result<(), RuntimeError> {
        self.execute_trigger_with_bytecode_inner(
            table_name,
            trigger_name,
            script,
            bytecode,
            data,
            x_rec,
            ctx,
            db,
            logs,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn execute_trigger_with_bytecode_inner(
        &self,
        table_name: &str,
        trigger_name: &str,
        script: &str,
        bytecode: Option<&[u8]>,
        data: &mut JsonValue,
        x_rec: Option<&JsonValue>,
        ctx: &SessionContext,
        db: Option<&DbSession>,
        logs: &mut Vec<String>,
        strip_ts: bool,
    ) -> Result<(), RuntimeError> {
        self.meter.reset(&self.limits);
        if let Ok(mut slot) = self.return_slot.lock() {
            *slot = None;
        }

        let warm = self.warm.as_ref().ok_or_else(|| {
            RuntimeError::Internal("QuickJS warm context is not available".to_string())
        })?;
        let bridge = self.new_host_bridge(table_name, ctx, db);
        let _guard = BridgeGuard::install(self, &warm.state, bridge);

        let data_str = serde_json::to_string(data).unwrap_or_else(|_| "{}".to_string());
        let x_str = match x_rec {
            Some(x) => serde_json::to_string(x).unwrap_or_else(|_| "null".to_string()),
            None => "null".to_string(),
        };

        warm.context.with(|qjs_ctx| -> Result<(), RuntimeError> {
            reset_per_call_globals(&qjs_ctx, ctx, &self.ui_answers, &self.request_meta, &warm.state)?;

            // Load AOT compiled bytecode module into QuickJS context if provided (with automatic JS fallback healing on ABI mismatch)
            let aot_loaded = if let Some(bc) = bytecode {
                load_aot_module(&qjs_ctx, table_name, trigger_name, script, bc)?
            } else {
                false
            };

            let eval_res: Result<String, rquickjs::Error> = if aot_loaded {
                match qjs_ctx.globals().get::<_, Function>("__bosRunAot") {
                    Ok(runner_fn) => runner_fn.call((data_str, x_str, table_name, trigger_name)),
                    Err(e) => Err(e),
                }
            } else {
                let clean_script: std::borrow::Cow<'_, str> = if strip_ts && !script.trim().is_empty() {
                    std::borrow::Cow::Owned(bosc_analyzer::strip_typescript(script))
                } else {
                    std::borrow::Cow::Borrowed(script)
                };
                let runner_fn_src = build_runner_fn_source(&clean_script);
                match qjs_ctx.eval::<Function, _>(runner_fn_src) {
                    Ok(runner_fn) => runner_fn.call((data_str, x_str, table_name, trigger_name)),
                    Err(e) => Err(e),
                }
            };
            let _ = qjs_ctx.globals().remove("__bosAotModule");

            let result_str = match eval_res {
                Ok(s) => s,
                Err(e) => {
                    return Err(format_eval_exception(
                        &qjs_ctx,
                        e,
                        &self.meter,
                        &self.limits,
                        &warm.state,
                        table_name,
                        trigger_name,
                    ));
                }
            };
            if self.meter.tripped() == TRIP_TIME {
                return Err(wall_clock_exceeded(&self.limits, table_name, trigger_name));
            }

            *data = parse_runner_result(&result_str, table_name, trigger_name, db)?;
            logs.push(format!("Executed QuickJS trigger '{}.{}'", table_name, trigger_name));
            Ok(())
        })
    }

    /// Generate ambient TypeScript declarations (.d.ts) for Monaco Editor and IDE IntelliSense
    pub fn generate_ambient_dts() -> &'static str {
        r#"/**
 * BOS-Script Ambient Runtime Environment & Data Access Declarations
 * Compatible with Monaco Editor and TypeScript language server
 */

declare type UUID = string;
declare type Decimal = BosDecimal | number;
declare type Integer = number;
declare type BigInteger = bigint | number;
declare type Json = Record<string, any>;

declare interface BosDecimal {
    add(other: BosDecimal | number | string): BosDecimal;
    sub(other: BosDecimal | number | string): BosDecimal;
    mul(other: BosDecimal | number | string): BosDecimal;
    div(other: BosDecimal | number | string): BosDecimal;
    round(decimals?: number): BosDecimal;
    eq(other: BosDecimal | number | string): boolean;
    gt(other: BosDecimal | number | string): boolean;
    gte(other: BosDecimal | number | string): boolean;
    lt(other: BosDecimal | number | string): boolean;
    lte(other: BosDecimal | number | string): boolean;
    isZero(): boolean;
    isNegative(): boolean;
    isPositive(): boolean;
    abs(): BosDecimal;
    pct(percentage: BosDecimal | number | string): BosDecimal;
    clamp(minVal: BosDecimal | number | string, maxVal: BosDecimal | number | string): BosDecimal;
    min(...others: (BosDecimal | number | string)[]): BosDecimal;
    max(...others: (BosDecimal | number | string)[]): BosDecimal;
    cmp(other: BosDecimal | number | string): -1 | 0 | 1;
    valueOf(): string;
    toNumber(): number;
    toString(): string;
    toJSON(): string;
}

declare interface BosSessionContext {
    tenantId: string;
    companyId: string;
    userId: string;
    roles: string[];
    user: {
        id: string;
        userId: string;
        tenantId: string;
        companyId: string;
        roles: string[];
        workDate?: string;
    };
    now(): string;
    today(): string;
    afterMinutes(mins: number): string;
    afterDays(days: number): string;
    assert(condition: unknown, message?: string, code?: string): asserts condition;
    ok<T = any>(value: T): { ok: true; isOk: true; isErr: false; value: T; orError(): T; unwrap(): T };
    err(message: string, code?: string): { ok: false; isOk: false; isErr: true; error: string; code: string; orError(msg?: string): never; unwrap(): never };
    lock: {
        advisory(key: string): boolean;
    };
    noseries: {
        next(seriesCode: string, targetDate?: string): string;
        peek(seriesCode: string, targetDate?: string): string;
    };
    sequence: {
        next(name: string, start?: number, increment?: number): number;
    };
    str: {
        pad(str: any, targetLength: number, padChar?: string, padLeft?: boolean): string;
        truncate(str: any, maxLength: number, suffix?: string): string;
        slugify(str: any): string;
        titleCase(str: any): string;
    };
    date: {
        startOf(d: string | Date, unit?: "day" | "week" | "month" | "quarter" | "year"): string | null;
        endOf(d: string | Date, unit?: "day" | "week" | "month" | "quarter" | "year"): string | null;
        addDays(d: string | Date, n: number): string | null;
        diffDays(d1: string | Date, d2: string | Date): number;
        businessDays(from: string | Date, to: string | Date): number;
    };
    tax: {
        gst(amount: BosDecimal | number | string, ratePct: BosDecimal | number | string): {
            taxableAmount: string;
            rate: string;
            cgst: string;
            sgst: string;
            igst: string;
            totalTax: string;
            totalAmount: string;
        };
        tds(amount: BosDecimal | number | string, ratePct: BosDecimal | number | string): {
            grossAmount: string;
            rate: string;
            tdsAmount: string;
            netAmount: string;
        };
    };
    email: {
        send(options: {
            to: string | string[];
            cc?: string | string[];
            bcc?: string | string[];
            replyTo?: string;
            fromName?: string;
            subject: string;
            body?: string;
            html?: string;
            text?: string;
            scenario?: string;
            accountId?: string;
            priority?: "Low" | "Normal" | "High" | "Critical" | string;
            attachments?: Array<{ filename: string; contentType?: string; contentBase64: string }>;
            headers?: Record<string, string>;
            idempotencyKey?: string;
            correlationId?: string;
        }): {
            status: "queued" | "sent";
            to: string;
            subject: string;
            messageId: string;
            id?: string;
            timestamp: string;
        };
        sendTemplate(
            templateCode: string,
            options: {
                to: string | string[];
                cc?: string | string[];
                bcc?: string | string[];
                variables?: Record<string, any>;
                scenario?: string;
                accountId?: string;
                priority?: "Low" | "Normal" | "High" | "Critical" | string;
                attachments?: Array<{ filename: string; contentType?: string; contentBase64: string }>;
                headers?: Record<string, string>;
                idempotencyKey?: string;
                correlationId?: string;
            }
        ): {
            status: "queued" | "sent";
            to: string;
            templateCode: string;
            messageId: string;
            id?: string;
            timestamp: string;
        };
        validateAddress(address: string): boolean;
    };
    log(levelOrMessage: string, message?: string): void;
    call<T = any>(codeunitName: string, methodName: string, params?: any): T;
    decimal(val: number | string | bigint | BosDecimal): BosDecimal;
    notify(message: string, severity?: "info" | "success" | "warning" | "error" | string, title?: string): BosUiMessage;
    notify(options: { message: string; severity?: string; target?: string; field?: string; title?: string; duration_ms?: number }): BosUiMessage;
    notify(severity: string, target: string, message: string, field?: string, title?: string, duration?: number): BosUiMessage;
    crypto: {
        sha256(input: string): string;
        hmacSha256(key: string, data: string): string;
        uuidv7(): string;
        randomUUID(): string;
        randomBytes(length: number): { toHex(): string };
        bcryptHash(password: string): string;
        bcryptVerify(password: string, hash: string): boolean;
        argon2Hash(password: string): string;
        argon2Verify(password: string, hash: string): boolean;
        passwordHash(password: string): string;
        passwordVerify(password: string, hash: string): boolean;
        passwordNeedsRehash(hash: string): boolean;
        totpGenerateSecret(): string;
        totpVerify(secret: string, code: string): boolean;
    };
    request: {
        readonly ipAddress: string;
        readonly clientIp: string;
        readonly userAgent: string;
        readonly origin: string;
        readonly requestId: string;
        readonly securityProfile: string;
        readonly trustedDeviceToken: string;
    };
    isProduction: boolean;
    environment: string;
    audit: {
        log(message: string): void;
    };
    events: {
        publish(publisher: string, eventName: string, data?: any): any;
        emit(publisher: string, eventName: string, data?: any): any;
        enqueueOutbox(publisher: string, eventName: string, data?: any): string;
    };
    workflow: {
        transition(table: string, id: string, action: string, comments?: string): any;
        canTransition(table: string, id: string, action: string): boolean;
    };
    security: {
        hasRole(role: string): boolean;
        requireRole(role: string): boolean;
        checkPermission(entity: string, permission: "read" | "insert" | "modify" | "delete" | "execute"): boolean;
    };
    http: {
        get<T = any>(url: string, headers?: Record<string, string>): { status: number; ok: boolean; url: string; headers: Record<string, string>; data: T | null };
        post<T = any>(url: string, body?: any, headers?: Record<string, string>): { status: number; ok: boolean; url: string; headers: Record<string, string>; data: T | null };
    };
    wasm: {
        invoke(moduleName: string, funcName: string, a?: number, b?: number): number;
    };
    rules: {
        evaluate<T = any>(ruleKey: string, input: Record<string, any>): T;
    };
    sidecar: {
        call<T = any>(serviceName: string, path: string, payload?: any): T;
    };
    ui: BosUiContext;
    message(message: string, type?: "info" | "success" | "warning" | "error"): BosUiMessage;
    toast(options: BosUiToastOptions): BosUiMessage;
    toast(message: string, optionsOrTitle?: BosUiToastOptions | string): BosUiMessage;
    db: {
        [table: string]: TableModel<any> | any;
        getModel<T = any>(table: string): TableModel<T>;
        query<T = any>(sql: string, params?: any[]): T[];
        execute(sql: string, params?: any[]): number;
    };
}

declare interface BosUiToastAction {
    label: string;
    action?: string;
    url?: string;
    codeunit?: string;
    method?: string;
}

declare interface BosUiToastOptions {
    title?: string;
    message?: string;
    text?: string;
    type?: "info" | "success" | "warning" | "error";
    duration?: number;
    dismissible?: boolean;
    action?: BosUiToastAction;
}

declare interface BosUiMessage {
    id: string;
    type: "info" | "success" | "warning" | "error";
    title: string;
    message: string;
    duration: number;
    dismissible: boolean;
    timestamp: string;
    action: BosUiToastAction | null;
}

declare interface BosUiContext {
    notify(message: string, severity?: "info" | "success" | "warning" | "error" | string, title?: string): BosUiMessage;
    notify(options: { message: string; severity?: string; target?: string; field?: string; title?: string; duration_ms?: number }): BosUiMessage;
    toast(options: BosUiToastOptions): BosUiMessage;
    toast(message: string, optionsOrTitle?: BosUiToastOptions | string): BosUiMessage;
    message(message: string, type?: "info" | "success" | "warning" | "error"): BosUiMessage;
    success(message: string | BosUiToastOptions, titleOrOpts?: string | BosUiToastOptions): BosUiMessage;
    warning(message: string | BosUiToastOptions, titleOrOpts?: string | BosUiToastOptions): BosUiMessage;
    error(message: string | BosUiToastOptions, titleOrOpts?: string | BosUiToastOptions): BosUiMessage;
    info(message: string | BosUiToastOptions, titleOrOpts?: string | BosUiToastOptions): BosUiMessage;
    infield(field: string, message: string): BosUiMessage;
    banner(message: string, severity?: string): BosUiMessage;
    popup(title: string, message: string, severity?: string): BosUiMessage;
    /** Returns the answer supplied with this run. Throws ConfirmRequired when that answer is absent. */
    confirm(message: string): boolean;
    openModal(pageName: string, params?: Record<string, any>): any;
    navigate(url: string): any;
    setFieldVisible(fieldName: string, visible: boolean): any;
    setFieldEditable(fieldName: string, editable: boolean): any;
    getMessages(): BosUiMessage[];
    getDirectives(): any[];
    clearMessages(): void;
}

declare interface FieldFilter<V = any> {
    eq?: V;
    ne?: V;
    not?: V | null;
    gt?: V;
    gte?: V;
    lt?: V;
    lte?: V;
    in?: V[];
    notIn?: V[];
    contains?: string;
    startsWith?: string;
    endsWith?: string;
    ilike?: string;
    like?: string;
    isNull?: boolean;
}

declare type WhereFilter<T = any> = {
    [K in keyof T]?: T[K] | FieldFilter<T[K]> | null;
} & {
    AND?: WhereFilter<T>[];
    OR?: WhereFilter<T>[];
    [field: string]: any;
};

declare interface QueryOptions<T = any> {
    where?: WhereFilter<T>;
    select?: (keyof T)[] | { [K in keyof T]?: boolean };
    orderBy?: { [K in keyof T]?: "asc" | "desc" } & Record<string, "asc" | "desc">;
    take?: number;
    skip?: number;
}

declare interface UpsertOptions<T = any> {
    where: WhereFilter<T>;
    create: Partial<T>;
    update: Partial<T>;
}

declare interface TableModel<T = any> {
    new (initData?: Partial<T>): T;
    (initData?: Partial<T>): T;
    get(pk: string | number, options?: QueryOptions<T>): T | null;
    getOrThrow(pk: string | number, options?: QueryOptions<T>): T;
    findById(pk: string | number, options?: QueryOptions<T>): T | null;
    first(query?: QueryOptions<T> | WhereFilter<T>): T | null;
    findFirst(query?: QueryOptions<T> | WhereFilter<T>): T | null;
    last(query?: QueryOptions<T> | WhereFilter<T>): T | null;
    find(query?: QueryOptions<T> | WhereFilter<T>): T[];
    findMany(query?: QueryOptions<T> | WhereFilter<T>): T[];
    cursor(query?: QueryOptions<T> | WhereFilter<T>): Iterable<T>;
    /** One query for many primary keys. Each row includes `__bosKey`, the key that was requested. */
    getMany(keys: Array<string | number>): T[];
    exists(where?: WhereFilter<T>): boolean;
    count(where?: WhereFilter<T>): number;
    create(data: Partial<T>): T;
    insert(data: Partial<T>): T;
    createMany(records: Partial<T>[]): T[];
    insertMany(records: Partial<T>[]): T[];
    update(pk: string | number, patch: Partial<T>): T;
    modify(record: Partial<T>): T;
    delete(pk: string | number): boolean;
    upsert(options: UpsertOptions<T>): T;
    lock(pk: string | number): T | null;
    require(pk: string | number, customMsg?: string): T;
    requireActive(pk: string | number, customMsg?: string): T;
    lockRequired(pk: string | number, customMsg?: string): T;
    ensure(pk: string | number, defaults?: Partial<T>): T;
    modifyAll(patch: Partial<T>, where?: WhereFilter<T>): number;
    updateMany(patch: Partial<T>, where?: WhereFilter<T>): number;
    deleteAll(where?: WhereFilter<T>): number;
    deleteMany(where?: WhereFilter<T>): number;
    sumField(fieldName: keyof T | string, where?: WhereFilter<T>): BosDecimal;
    avgField(fieldName: keyof T | string, where?: WhereFilter<T>): BosDecimal;
    minField(fieldName: keyof T | string, where?: WhereFilter<T>): BosDecimal;
    maxField(fieldName: keyof T | string, where?: WhereFilter<T>): BosDecimal;
}

declare interface BosRecord<T = any> {
    testField(fieldName: keyof T | string, expectedValue?: any, customMessage?: string): boolean;
    testNotEmpty(fieldName: keyof T | string, customMessage?: string): boolean;
    testPositive(fieldName: keyof T | string, customMessage?: string): boolean;
    testRange(fieldName: keyof T | string, min: number, max: number, customMessage?: string): boolean;
    testEmail(fieldName: keyof T | string, customMessage?: string): boolean;
    transferFields(source: Record<string, any>, options?: { except?: string[]; only?: string[]; includePks?: boolean }): this;
    setFlowFilter(filters: Record<string, any>): this;
    resetFlowFilters(): this;
    calcFields(...fieldNames: (keyof T | string)[]): this;
    validate(fieldName: keyof T | string, newValue?: any): this;
    orError(customMessage?: string): this;
    delete(): boolean;
    save(): this;
    insert(): this;
    modify(): this;
}

declare type Context = BosSessionContext;
declare interface Context extends BosSessionContext {}

declare function Decimal(val: number | string | bigint | BosDecimal): BosDecimal;

declare const ctx: BosSessionContext;
declare function require(cond: unknown, message?: string): asserts cond;
declare function assert(condition: unknown, message?: string, code?: string): asserts condition;
declare const ui: BosUiContext;
declare function toast(message: string | BosUiToastOptions, optionsOrTitle?: BosUiToastOptions | string): BosUiMessage;
declare function message(message: string, type?: "info" | "success" | "warning" | "error"): BosUiMessage;
declare function notify(message: string, severity?: string): BosUiMessage;
declare function today(): string;
declare function now(): string;
declare function afterMinutes(mins: number): string;
declare function afterDays(days: number): string;
"#
    }
}

impl QuickJsEngine {
    pub(crate) fn with_depth(mut self, depth: u32) -> Self {
        self.call_depth = depth;
        self
    }

    pub fn with_request_meta(mut self, meta: crate::RequestMeta) -> Self {
        self.request_meta = meta;
        self
    }

    pub(crate) fn set_ui_answers(&mut self, answers: std::collections::HashMap<String, bool>) {
        self.ui_answers = answers;
    }
}

struct BridgeGuard<'a> {
    engine: &'a QuickJsEngine,
    state: &'a WarmContextState,
}

impl<'a> BridgeGuard<'a> {
    fn install(
        engine: &'a QuickJsEngine,
        state: &'a WarmContextState,
        bridge: Arc<HostBridge>,
    ) -> Self {
        *state.bridge.lock().unwrap_or_else(|p| p.into_inner()) = Some(bridge);
        *state.return_slot.lock().unwrap_or_else(|p| p.into_inner()) = None;
        state.notifications.lock().unwrap_or_else(|p| p.into_inner()).clear();
        Self { engine, state }
    }
}

impl Drop for BridgeGuard<'_> {
    fn drop(&mut self) {
        *self.state.bridge.lock().unwrap_or_else(|p| p.into_inner()) = None;
        let ret = self
            .state
            .return_slot
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        *self
            .engine
            .return_slot
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = ret;
        let mut drained = {
            let mut lock = self.state.notifications.lock().unwrap_or_else(|p| p.into_inner());
            std::mem::take(&mut *lock)
        };
        if !drained.is_empty() {
            self.engine
                .notifications
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .append(&mut drained);
        }
    }
}

impl WarmQuickJsContext {
    pub(super) fn build_fresh() -> Result<Self, RuntimeError> {
        let runtime = Runtime::new().map_err(|e| {
            RuntimeError::Internal(format!("Failed to initialize QuickJS runtime: {:?}", e))
        })?;
        let context = Context::full(&runtime).map_err(|e| {
            RuntimeError::Internal(format!("Failed to create QuickJS context: {:?}", e))
        })?;
        let state = Arc::new(WarmContextState::new());

        context.with(|qjs_ctx| -> Result<(), RuntimeError> {
            register_warm_globals(&qjs_ctx, &state)?;
            qjs_ctx
                .eval::<(), _>(super::prelude::STATIC_PRELUDE_JS)
                .map_err(|e| {
                    let ex = qjs_ctx.catch();
                    let msg = ex.as_exception().and_then(|x| x.message()).unwrap_or_default();
                    let stack = ex.as_exception().and_then(|x| x.stack()).unwrap_or_default();
                    RuntimeError::Internal(format!(
                        "Failed to initialize QuickJS prelude: {:?} (msg: {}, stack: {})",
                        e, msg, stack
                    ))
                })
        })?;

        Ok(Self {
            runtime,
            context,
            state,
        })
    }
}

fn register_warm_globals(
    qjs_ctx: &Ctx<'_>,
    state: &Arc<WarmContextState>,
) -> Result<(), RuntimeError> {
    let globals = qjs_ctx.globals();
    let fn_err = |e: rquickjs::Error| {
        RuntimeError::Internal(format!("Failed to register host function: {:?}", e))
    };

    Class::<decimal::BosDecimal>::define(&globals).map_err(fn_err)?;

    // 1. Static host primitives
    let sha256_fn = Function::new(qjs_ctx.clone(), |input: String| -> String {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(input.as_bytes());
        format!("{:x}", hasher.finalize())
    })
    .map_err(fn_err)?;
    globals.set("__host_sha256", sha256_fn).map_err(fn_err)?;

    let uuid_v7_fn = Function::new(qjs_ctx.clone(), || -> String { Uuid::now_v7().to_string() })
        .map_err(fn_err)?;
    globals.set("__host_uuid_v7", uuid_v7_fn).map_err(fn_err)?;

    let random_uuid_fn =
        Function::new(qjs_ctx.clone(), || -> String { Uuid::new_v4().to_string() })
            .map_err(fn_err)?;
    globals
        .set("__host_random_uuid", random_uuid_fn)
        .map_err(fn_err)?;

    let hmac_sha256_fn = Function::new(qjs_ctx.clone(), |key: String, data: String| -> String {
        compute_hmac_sha256(key.as_bytes(), data.as_bytes())
    })
    .map_err(fn_err)?;
    globals
        .set("__host_hmac_sha256", hmac_sha256_fn)
        .map_err(fn_err)?;

    let random_bytes_fn = Function::new(qjs_ctx.clone(), |len: u32| -> String {
        let len = (len as usize).min(65536);
        let mut hex = String::with_capacity(len * 2);
        let mut written = 0usize;
        while written < len {
            let raw = Uuid::new_v4().into_bytes();
            for (idx, b) in raw.into_iter().enumerate() {
                if idx == 6 || idx == 8 {
                    continue;
                }
                if written < len {
                    hex.push_str(&format!("{:02x}", b));
                    written += 1;
                }
            }
        }
        hex
    })
    .map_err(fn_err)?;
    globals
        .set("__host_random_bytes", random_bytes_fn)
        .map_err(fn_err)?;

    let bcrypt_hash_fn =
        Function::new(qjs_ctx.clone(), |_c: Ctx<'_>, password: String| -> rquickjs::Result<String> {
            Ok(crate::hash_password_bcrypt(&password))
        })
        .map_err(fn_err)?;
    globals
        .set("__host_bcrypt_hash", bcrypt_hash_fn)
        .map_err(fn_err)?;

    let argon2_hash_fn =
        Function::new(qjs_ctx.clone(), |_c: Ctx<'_>, password: String| -> rquickjs::Result<String> {
            Ok(crate::hash_password_argon2(&password))
        })
        .map_err(fn_err)?;
    globals
        .set("__host_argon2_hash", argon2_hash_fn)
        .map_err(fn_err)?;

    let bcrypt_verify_fn =
        Function::new(qjs_ctx.clone(), |password: String, hash_str: String| -> bool {
            crate::verify_password(&password, &hash_str)
        })
        .map_err(fn_err)?;
    globals
        .set("__host_bcrypt_verify", bcrypt_verify_fn.clone())
        .map_err(fn_err)?;
    globals
        .set("__host_argon2_verify", bcrypt_verify_fn)
        .map_err(fn_err)?;

    let needs_rehash_fn =
        Function::new(qjs_ctx.clone(), |hash_str: String| -> bool {
            crate::password_needs_rehash(&hash_str)
        })
        .map_err(fn_err)?;
    globals
        .set("__host_password_needs_rehash", needs_rehash_fn)
        .map_err(fn_err)?;

    let totp_gen_fn =
        Function::new(qjs_ctx.clone(), || -> String { crate::totp::generate_totp_secret() })
            .map_err(fn_err)?;
    globals
        .set("__host_totp_generate_secret", totp_gen_fn)
        .map_err(fn_err)?;

    let totp_verify_fn =
        Function::new(qjs_ctx.clone(), |secret: String, code: String| -> bool {
            crate::totp::verify_totp_code(&secret, &code, 1)
        })
        .map_err(fn_err)?;
    globals
        .set("__host_totp_verify", totp_verify_fn)
        .map_err(fn_err)?;

    let is_prod_fn = Function::new(qjs_ctx.clone(), || -> bool {
        std::env::var("BOS_ENV")
            .map(|v| v.eq_ignore_ascii_case("production"))
            .unwrap_or(false)
            || std::env::var("NODE_ENV")
                .map(|v| v.eq_ignore_ascii_case("production"))
                .unwrap_or(false)
    })
    .map_err(fn_err)?;
    globals
        .set("__host_is_production", is_prod_fn)
        .map_err(fn_err)?;

    let env_fn = Function::new(qjs_ctx.clone(), || -> String {
        std::env::var("BOS_ENV")
            .or_else(|_| std::env::var("NODE_ENV"))
            .unwrap_or_else(|_| "development".to_string())
    })
    .map_err(fn_err)?;
    globals.set("__host_environment", env_fn).map_err(fn_err)?;

    let audit_fn = Function::new(qjs_ctx.clone(), |msg: String| {
        tracing::info!(target: "bos::audit", "{}", msg);
    })
    .map_err(fn_err)?;
    globals.set("__host_audit_log", audit_fn).map_err(fn_err)?;

    let host_log_fn = Function::new(qjs_ctx.clone(), |level_or_msg: String, msg: String| {
        if msg.is_empty() {
            tracing::info!(target: "bos::script", "{}", level_or_msg);
        } else {
            tracing::info!(target: "bos::script", level = %level_or_msg, "{}", msg);
        }
    })
    .map_err(fn_err)?;
    globals.set("__host_log", host_log_fn).map_err(fn_err)?;

    let st = Arc::clone(state);
    let host_email_fn = Function::new(
        qjs_ctx.clone(),
        move |c: Ctx<'_>, opts_json: String| -> rquickjs::Result<String> {
            if let Ok(bridge) = st.current_bridge() {
                if bridge.session().is_ok() {
                    return bridge.enqueue_email(&opts_json).map_err(|e| js_error(&c, e));
                }
            }
            Err(js_error(
                &c,
                RuntimeError::Execution(
                    "Outbound email requires an active database session; standalone QuickJS cannot queue mail.".to_string(),
                ),
            ))
        },
    )
    .map_err(fn_err)?;
    globals
        .set("__host_email_send", host_email_fn)
        .map_err(fn_err)?;

    let st = Arc::clone(state);
    let host_email_tpl_fn = Function::new(
        qjs_ctx.clone(),
        move |c: Ctx<'_>, template_code: String, opts_json: String| -> rquickjs::Result<String> {
            if let Ok(bridge) = st.current_bridge() {
                if bridge.session().is_ok() {
                    return bridge
                        .enqueue_templated_email(&template_code, &opts_json)
                        .map_err(|e| js_error(&c, e));
                }
            }
            let _ = (template_code, opts_json);
            Err(js_error(
                &c,
                RuntimeError::Execution(
                    "Templated email requires an active database session; standalone QuickJS cannot queue mail.".to_string(),
                ),
            ))
        },
    )
    .map_err(fn_err)?;
    globals
        .set("__host_email_send_template", host_email_tpl_fn)
        .map_err(fn_err)?;

    let host_email_validate_fn = Function::new(qjs_ctx.clone(), |addr: String| -> bool {
        crate::email_client::validate_email_address(&addr).is_ok()
    })
    .map_err(fn_err)?;
    globals
        .set("__host_email_validate", host_email_validate_fn)
        .map_err(fn_err)?;

    // 2. Per-call state writers (UI notifications & return slot)
    let st = Arc::clone(state);
    let ui_toast_fn = Function::new(
        qjs_ctx.clone(),
        move |msg_type: String, title: String, message: String, duration: u32, action_json: String| {
            let sev = match msg_type.to_lowercase().as_str() {
                "success" => crate::NotificationSeverity::Success,
                "warning" => crate::NotificationSeverity::Warning,
                "error" => crate::NotificationSeverity::Error,
                _ => crate::NotificationSeverity::Info,
            };
            let mut notif = crate::Notification::new(sev, crate::NotificationTarget::Toast, &message);
            if !title.is_empty() {
                notif.title = Some(title.clone());
            }
            if duration > 0 {
                notif.duration_ms = Some(duration as u64);
            }
            tracing::info!(
                target: "bos::ui::toast",
                toast_type = %msg_type,
                title = %title,
                duration = %duration,
                action = %action_json,
                "{}",
                message
            );
            if let Ok(mut lock) = st.notifications.lock() {
                lock.push(notif);
            }
        },
    )
    .map_err(fn_err)?;
    globals.set("__host_ui_toast", ui_toast_fn).map_err(fn_err)?;

    let st = Arc::clone(state);
    let ui_notify_fn = Function::new(
        qjs_ctx.clone(),
        move |severity: String, target: String, title: String, message: String, field: String, duration: u32| {
            let sev = match severity.to_lowercase().as_str() {
                "success" => crate::NotificationSeverity::Success,
                "warning" => crate::NotificationSeverity::Warning,
                "error" => crate::NotificationSeverity::Error,
                _ => crate::NotificationSeverity::Info,
            };
            let tgt = match target.to_lowercase().as_str() {
                "popup" | "modal" => crate::NotificationTarget::Popup,
                "infield" | "field" => crate::NotificationTarget::Infield,
                "banner" => crate::NotificationTarget::Banner,
                _ => crate::NotificationTarget::Toast,
            };
            let mut notif = crate::Notification::new(sev, tgt, &message);
            if !title.is_empty() {
                notif.title = Some(title);
            }
            if !field.is_empty() {
                notif.field = Some(field);
            }
            if duration > 0 {
                notif.duration_ms = Some(duration as u64);
            }
            if let Ok(mut lock) = st.notifications.lock() {
                lock.push(notif);
            }
        },
    )
    .map_err(fn_err)?;
    globals
        .set("__host_ui_notify", ui_notify_fn)
        .map_err(fn_err)?;

    let st = Arc::clone(state);
    let set_ret_fn = Function::new(qjs_ctx.clone(), move |value: String| {
        if let Ok(mut guard) = st.return_slot.lock() {
            *guard = Some(value);
        }
    })
    .map_err(fn_err)?;
    globals
        .set("__host_set_return", set_ret_fn)
        .map_err(fn_err)?;

    // 3. Database & host service bridges reading state.current_bridge() dynamically per call
    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, sql: String, params: String| -> rquickjs::Result<String> {
        st.current_bridge().and_then(|b| b.guarded_query(&sql, &params)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_db_raw_query", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, sql: String, params: String| -> rquickjs::Result<f64> {
        st.current_bridge().and_then(|b| b.raw_execute(&sql, &params)).map(|n| n as f64).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_db_raw_execute", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, table: String, pk: String, opts: String| -> rquickjs::Result<String> {
        st.current_bridge().and_then(|b| b.get(&table, &pk, &opts)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_db_get", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, table: String, keys: String| -> rquickjs::Result<String> {
        st.current_bridge().and_then(|b| b.get_many(&table, &keys)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_db_get_many", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, table: String, pk: String, fields: String| -> rquickjs::Result<String> {
        st.current_bridge().and_then(|b| b.calc_flow_fields(&table, &pk, &fields)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_db_calc_flow_fields", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, table: String, query: String| -> rquickjs::Result<String> {
        st.current_bridge().and_then(|b| b.first(&table, &query, false)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_db_first", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, table: String, query: String| -> rquickjs::Result<String> {
        st.current_bridge().and_then(|b| b.first(&table, &query, true)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_db_last", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, table: String, query: String| -> rquickjs::Result<String> {
        st.current_bridge().and_then(|b| b.find_many(&table, &query)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_db_find_many", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, table: String, filter: String| -> rquickjs::Result<bool> {
        st.current_bridge().and_then(|b| b.exists(&table, &filter)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_db_exists", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, table: String, filter: String| -> rquickjs::Result<f64> {
        st.current_bridge().and_then(|b| b.count(&table, &filter)).map(|n| n as f64).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_db_count", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, table: String, data: String| -> rquickjs::Result<String> {
        st.current_bridge().and_then(|b| b.create(&table, &data)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_db_create", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, table: String, records: String| -> rquickjs::Result<String> {
        st.current_bridge().and_then(|b| b.create_many(&table, &records)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_db_create_many", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, table: String, pk: String, patch: String, strict: bool| -> rquickjs::Result<String> {
        st.current_bridge().and_then(|b| b.update(&table, &pk, &patch, strict)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_db_update", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, table: String, pk: String| -> rquickjs::Result<bool> {
        st.current_bridge().and_then(|b| b.delete(&table, &pk)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_db_delete", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, table: String, options: String| -> rquickjs::Result<String> {
        st.current_bridge().and_then(|b| b.upsert(&table, &options)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_db_upsert", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, table: String, pk: String| -> rquickjs::Result<String> {
        st.current_bridge().and_then(|b| b.lock(&table, &pk)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_db_lock", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, key: String| -> rquickjs::Result<bool> {
        st.current_bridge().and_then(|b| b.advisory_lock(&key)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_db_advisory_lock", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, series_code: String, start_val: f64, inc: f64| -> rquickjs::Result<f64> {
        st.current_bridge()
            .and_then(|b| b.next_sequence(&series_code, start_val as i64, inc as i64))
            .map(|v| v as f64)
            .map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_db_next_sequence", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, table: String, patch: String, filter: String| -> rquickjs::Result<f64> {
        st.current_bridge().and_then(|b| b.modify_all(&table, &patch, &filter)).map(|n| n as f64).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_db_modify_all", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, table: String, filter: String| -> rquickjs::Result<f64> {
        st.current_bridge().and_then(|b| b.delete_all(&table, &filter)).map(|n| n as f64).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_db_delete_all", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, table: String, op: String, field: String, filter: String| -> rquickjs::Result<String> {
        st.current_bridge().and_then(|b| b.aggregate(&table, &op, &field, &filter)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_db_aggregate", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, table: String, pk: String, action: String| -> rquickjs::Result<bool> {
        st.current_bridge().and_then(|b| b.can_transition(&table, &pk, &action)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_workflow_can_transition", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, table: String, pk: String, action: String, comments: String| -> rquickjs::Result<String> {
        st.current_bridge().and_then(|b| b.transition(&table, &pk, &action, &comments)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_workflow_transition", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, entity: String, perm: String| -> rquickjs::Result<bool> {
        st.current_bridge().and_then(|b| b.check_permission(&entity, &perm)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_security_check_perm", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let http_req_fn = Function::new(
        qjs_ctx.clone(),
        move |c: Ctx<'_>, method: String, url: String, body_str: String, headers_json: String| -> rquickjs::Result<String> {
            let bridge_http = st.current_bridge().map_err(|e| js_error(&c, e))?;
            let url_trimmed = url.trim().to_string();
            if let Err(reason) = refuse_unreal_http(&url_trimmed) {
                return Err(js_error(&c, RuntimeError::SecurityError(reason)));
            }
            if let Ok(sess) = bridge_http.session() {
                if sess.has_open_transaction() {
                    return Err(js_error(&c, RuntimeError::TransactionError(
                        "CalloutException: ctx.http cannot be called while holding an open database transaction. Use ctx.events.enqueueOutbox() or defer callouts to prevent DB pool starvation.".to_string()
                    )));
                }
            }
            let headers_map: serde_json::Map<String, JsonValue> =
                serde_json::from_str(&headers_json).unwrap_or_default();
            let handle = tokio::runtime::Handle::try_current().map_err(|_| {
                js_error(&c, RuntimeError::Internal("ctx.http needs the server runtime".to_string()))
            })?;
            let m_upper = method.trim().to_ascii_uppercase();
            let u_clone = url_trimmed.clone();
            let b_clone = body_str;
            let h_clone = headers_map;
            let http_res: Result<String, String> = tokio::task::block_in_place(|| {
                handle.block_on(async move {
                    let host = extract_host_from_url(&u_clone);
                    if is_circuit_open(&host) {
                        return Err(format!(
                            "Circuit open for host '{host}': too many consecutive outbound failures."
                        ));
                    }

                    tracing::warn!(
                        target: "bos::runtime::http",
                        url = %u_clone,
                        "ctx.http executed synchronously during trigger execution; for high-concurrency external integrations prefer ctx.events.enqueueOutbox to avoid locking DB connections"
                    );
                    let method = match m_upper.as_str() {
                        "POST" => reqwest::Method::POST,
                        "PUT" => reqwest::Method::PUT,
                        "DELETE" => reqwest::Method::DELETE,
                        _ => reqwest::Method::GET,
                    };
                    let mut headers: Vec<(String, String)> = h_clone
                        .iter()
                        .filter_map(|(hk, hv)| hv.as_str().map(|hs| (hk.clone(), hs.to_string())))
                        .collect();
                    let body = if m_upper == "POST" || m_upper == "PUT" {
                        headers.push(("Content-Type".to_string(), "application/json".to_string()));
                        Some(b_clone)
                    } else {
                        None
                    };
                    let timeout = bridge_http
                        .meter
                        .remaining()
                        .map(|r| r.min(OUTBOUND_HTTP_TIMEOUT))
                        .unwrap_or(OUTBOUND_HTTP_TIMEOUT);
                    if timeout.is_zero() {
                        return Err("script wall-clock deadline reached before the request".to_string());
                    }
                    let resp = match send_pinned(method, &u_clone, &headers, body, timeout).await {
                        Ok(r) => r,
                        Err(e) => {
                            record_circuit_failure(&host);
                            return Err(e.to_string());
                        }
                    };
                    let status = resp.status().as_u16();
                    let ok = resp.status().is_success();

                    const MAX_PAYLOAD_BYTES: usize = 5 * 1024 * 1024;
                    if let Some(len) = resp.content_length() {
                        if len > MAX_PAYLOAD_BYTES as u64 {
                            record_circuit_failure(&host);
                            return Err(format!("Response payload size {len} exceeds 5 MB cap"));
                        }
                    }
                    let bytes = match resp.bytes().await {
                        Ok(b) => b,
                        Err(e) => {
                            record_circuit_failure(&host);
                            return Err(e.to_string());
                        }
                    };
                    if bytes.len() > MAX_PAYLOAD_BYTES {
                        record_circuit_failure(&host);
                        return Err(format!("Response payload size {} exceeds 5 MB cap", bytes.len()));
                    }

                    record_circuit_success(&host);
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    let data: JsonValue =
                        serde_json::from_str(&text).unwrap_or(JsonValue::String(text));
                    Ok(serde_json::json!({
                        "status": status,
                        "ok": ok,
                        "url": u_clone,
                        "headers": h_clone,
                        "data": data
                    })
                    .to_string())
                })
            });
            http_res.map_err(|reason| {
                js_error(
                    &c,
                    RuntimeError::Internal(format!("ctx.http failed for {url_trimmed}: {reason}")),
                )
            })
        },
    )
    .map_err(fn_err)?;
    globals
        .set("__host_http_request", http_req_fn)
        .map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, module: String, func: String, a: f64, bv: f64| -> rquickjs::Result<f64> {
        st.current_bridge().and_then(|b| b.wasm_invoke(&module, &func, a, bv)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_wasm_invoke", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, key: String, input: String| -> rquickjs::Result<String> {
        st.current_bridge().and_then(|b| b.rules_evaluate(&key, &input)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_rules_evaluate", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, service: String, path: String, payload: String| -> rquickjs::Result<String> {
        st.current_bridge().and_then(|b| b.sidecar_call(&service, &path, &payload)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_sidecar_call", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, publisher: String, event_name: String, data: String| -> rquickjs::Result<String> {
        st.current_bridge().and_then(|b| b.publish_event(&publisher, &event_name, &data)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_publish_event", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, publisher: String, event_name: String, data: String| -> rquickjs::Result<String> {
        st.current_bridge().and_then(|b| b.enqueue_outbox(&publisher, &event_name, &data)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_enqueue_outbox", f).map_err(fn_err)?;

    let st = Arc::clone(state);
    let f = Function::new(qjs_ctx.clone(), move |c: Ctx<'_>, codeunit: String, method: String, params: String| -> rquickjs::Result<String> {
        st.current_bridge().and_then(|b| b.call_codeunit(&codeunit, &method, &params)).map_err(|e| js_error(&c, e))
    }).map_err(fn_err)?;
    globals.set("__host_call_codeunit", f).map_err(fn_err)?;

    // Placeholder session globals for initial one-time prelude eval; __bosResetPerCall populates real values per call.
    globals.set("__bos_ui_answers_json", "{}").map_err(fn_err)?;
    globals.set("__bos_tenant_id", "").map_err(fn_err)?;
    globals.set("__bos_company_id", "").map_err(fn_err)?;
    globals.set("__bos_user_id", "").map_err(fn_err)?;
    globals.set("__bos_roles_json", "[]").map_err(fn_err)?;
    globals.set("__bos_request_meta_json", "{}").map_err(fn_err)?;

    Ok(())
}

fn reset_per_call_globals(
    qjs_ctx: &Ctx<'_>,
    ctx: &SessionContext,
    ui_answers: &std::collections::HashMap<String, bool>,
    request_meta: &crate::RequestMeta,
    warm_state: &WarmContextState,
) -> Result<(), RuntimeError> {
    let globals = qjs_ctx.globals();
    let reset_fn: Function = globals.get("__bosResetPerCall").map_err(|e| {
        warm_state.poisoned.store(true, Ordering::SeqCst);
        RuntimeError::Internal(format!("Missing warm context reset helper: {:?}", e))
    })?;
    let roles_json = serde_json::to_string(&ctx.roles).unwrap_or_else(|_| "[]".to_string());
    let ui_answers_json = serde_json::to_string(ui_answers).unwrap_or_else(|_| "{}".to_string());
    let request_meta_json = serde_json::to_string(request_meta).unwrap_or_else(|_| "{}".to_string());
    reset_fn
        .call::<_, ()>((
            ctx.tenant_id.to_string(),
            ctx.company_id.to_string(),
            ctx.user_id.to_string(),
            roles_json,
            ui_answers_json,
            request_meta_json,
        ))
        .map_err(|e| {
            warm_state.poisoned.store(true, Ordering::SeqCst);
            RuntimeError::Internal(format!("Failed to reset QuickJS warm context: {:?}", e))
        })?;
    Ok(())
}

fn load_aot_module(
    qjs_ctx: &Ctx<'_>,
    table_name: &str,
    trigger_name: &str,
    script: &str,
    bc: &[u8],
) -> Result<bool, RuntimeError> {
    let globals = qjs_ctx.globals();
    let load_res = (|| -> Result<(), String> {
        let module = unsafe { rquickjs::Module::load(qjs_ctx.clone(), bc) }
            .map_err(|e| format!("Failed to load AOT bytecode module: {:?}", e))?;
        let (eval_mod, _) = module
            .eval()
            .map_err(|e| format!("Failed to evaluate AOT bytecode module: {:?}", e))?;
        let ns = eval_mod
            .namespace()
            .map_err(|e| format!("Failed to get AOT module namespace: {:?}", e))?;
        globals
            .set("__bosAotModule", ns)
            .map_err(|e| format!("Failed to bind __bosAotModule: {:?}", e))?;
        Ok(())
    })();
    if let Err(err_msg) = load_res {
        if !script.trim().is_empty() {
            tracing::warn!(
                target: "bos::quickjs",
                table = %table_name,
                trigger = %trigger_name,
                "AOT bytecode ABI mismatch or load failure ({}); auto-healing via JS source fallback",
                err_msg
            );
            return Ok(false);
        } else {
            return Err(RuntimeError::Internal(err_msg));
        }
    }
    Ok(true)
}

const RUNNER_PREFIX: &str = r#"
        ((__raw_rec_json, __raw_xrec_json, __tblName, __triggerName) => {
            let rec = JSON.parse(__raw_rec_json);
            let xRec = __raw_xrec_json === "null" ? null : JSON.parse(__raw_xrec_json);
            globalThis.rec = rec;
            globalThis.xRec = xRec;
            if (rec && typeof rec === "object") {
                rec._system_messages = Array.isArray(rec._system_messages) ? rec._system_messages : [];
            }
            if (typeof ctx.ui === "object" && typeof ctx.ui.clearMessages === "function") {
                ctx.ui.clearMessages();
            }

            __attachRecHelpers(rec, __tblName);
            if (xRec && typeof xRec === "object") {
                __attachRecHelpers(xRec, __tblName);
            }

            let __execErr = null;
            let __bosReturned;
            try {
                if (typeof globalThis.__bosAotModule !== "undefined") {
                    const mod = globalThis.__bosAotModule;
                    const target = mod.default || mod[__tblName] || mod;
                    let fn = target[__triggerName] || mod[__triggerName];
                    if (typeof fn !== "function") {
                        for (const k of Object.keys(target)) {
                            if (k.toLowerCase() === __triggerName.toLowerCase() && typeof target[k] === "function") {
                                fn = target[k];
                                break;
                            }
                        }
                    }
                    if (typeof fn === "function") {
                        const __isLifecycle = /^(on|before|after)(Insert|Modify|Delete|Rename)$/i.test(__triggerName);
                        const __isValidate = /^(validate_|onValidate_)/i.test(__triggerName);
                        if (__isValidate) {
                            const __col = __triggerName.replace(/^(validate_|onValidate_)/i, "");
                            const __prop = Object.keys(rec || {}).find(k => k.toLowerCase() === __col.toLowerCase() || k.replace(/_/g, "").toLowerCase() === __col.replace(/_/g, "").toLowerCase());
                            const __val = (__prop && rec) ? rec[__prop] : undefined;
                            const __oldProp = Object.keys(xRec || {}).find(k => k.toLowerCase() === __col.toLowerCase() || k.replace(/_/g, "").toLowerCase() === __col.replace(/_/g, "").toLowerCase());
                            const __oldVal = (__oldProp && xRec) ? xRec[__oldProp] : undefined;
                            if (fn.length === 1) {
                                __bosReturned = fn(__val);
                            } else if (fn.length === 2) {
                                __bosReturned = fn(__val, __oldVal);
                            } else {
                                __bosReturned = fn(rec, __val, __oldVal, ctx);
                            }
                        } else {
                            __bosReturned = (__isLifecycle && fn.length === 2) ? fn(rec, ctx) : fn(rec, xRec, ctx);
                        }
                    } else {
                        throw new Error(`Method '${__triggerName}' not found in compiled AOT bytecode module for '${__tblName}'`);
                    }
                } else {
                    __bosReturned = ((rec, xRec, ctx) => {
                        const __isValTrig = /^(validate_|onValidate_)/i.test(__triggerName);
                        let val = undefined;
                        let value = undefined;
                        let oldVal = undefined;
                        let oldValue = undefined;
                        if (__isValTrig) {
                            const __col = __triggerName.replace(/^(validate_|onValidate_)/i, "");
                            const __prop = Object.keys(rec || {}).find(k => k.toLowerCase() === __col.toLowerCase() || k.replace(/_/g, "").toLowerCase() === __col.replace(/_/g, "").toLowerCase());
                            val = (__prop && rec) ? rec[__prop] : undefined;
                            value = val;
                            const __oldProp = Object.keys(xRec || {}).find(k => k.toLowerCase() === __col.toLowerCase() || k.replace(/_/g, "").toLowerCase() === __col.replace(/_/g, "").toLowerCase());
                            oldVal = (__oldProp && xRec) ? xRec[__oldProp] : undefined;
                            oldValue = oldVal;
                        }
"#;

const RUNNER_SUFFIX: &str = r#"
                    })(rec, xRec, ctx);
                }
            } catch (__e) {
                __execErr = {
                    __bos_error: true,
                    name: (__e && __e.name) ? String(__e.name) : "Error",
                    message: (__e && __e.message) ? String(__e.message) : String(__e),
                    stack: (__e && __e.stack) ? String(__e.stack) : ""
                };
            } finally {
                delete globalThis.rec;
                delete globalThis.xRec;
            }

            if (!__execErr && typeof __bosReturned !== "undefined") {
                try { __host_set_return(JSON.stringify(__bosReturned)); } catch (_) {}
            }
            if (__execErr) {
                return JSON.stringify(__execErr);
            }
            if (rec && typeof rec === "object" && typeof ctx.ui === "object") {
                const __collected = ctx.ui.getMessages();
                if (!Array.isArray(rec._system_messages)) {
                    rec._system_messages = [];
                }
                for (const m of __collected) {
                    if (!rec._system_messages.some(ex => ex.id === m.id)) {
                        rec._system_messages.push(m);
                    }
                }
            }
            return JSON.stringify(rec);
        })
        "#;

pub(super) fn runner_script_line_offset() -> usize {
    RUNNER_PREFIX.bytes().filter(|&b| b == b'\n').count()
}

/// Remap QuickJS wrapper eval stack line numbers back to 1-based user script line numbers.
pub(super) fn remap_runner_stack(stack: &str, line_offset: usize) -> (String, Option<usize>) {
    let mut out = String::with_capacity(stack.len());
    let mut first_author_line = None;

    for (idx, line) in stack.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let rewritten = remap_stack_frame_line(line, line_offset, &mut first_author_line);
        out.push_str(&rewritten);
    }

    (out, first_author_line)
}

fn remap_stack_frame_line<'a>(
    line: &'a str,
    line_offset: usize,
    first_author_line: &mut Option<usize>,
) -> std::borrow::Cow<'a, str> {
    for tag in ["<eval>:", "anonymous:"] {
        if let Some(pos) = line.find(tag) {
            let num_start = pos + tag.len();
            let rest = &line[num_start..];
            let digit_len = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
            if digit_len > 0 {
                if let Ok(raw_line) = rest[..digit_len].parse::<usize>() {
                    if raw_line > line_offset {
                        let author_line = raw_line - line_offset;
                        if first_author_line.is_none() {
                            *first_author_line = Some(author_line);
                        }
                        let mut buf = String::with_capacity(line.len());
                        buf.push_str(&line[..num_start]);
                        buf.push_str(&author_line.to_string());
                        buf.push_str(&rest[digit_len..]);
                        return std::borrow::Cow::Owned(buf);
                    }
                }
            }
        }
    }
    std::borrow::Cow::Borrowed(line)
}

fn build_runner_fn_source(clean_script: &str) -> String {
    let mut out =
        String::with_capacity(RUNNER_PREFIX.len() + clean_script.len() + RUNNER_SUFFIX.len());
    out.push_str(RUNNER_PREFIX);
    out.push_str(clean_script);
    out.push_str(RUNNER_SUFFIX);
    out
}

fn format_eval_exception(
    qjs_ctx: &Ctx<'_>,
    err: rquickjs::Error,
    meter: &FuelMeter,
    limits: &ExecutionLimits,
    warm_state: &WarmContextState,
    table_name: &str,
    trigger_name: &str,
) -> RuntimeError {
    warm_state.poisoned.store(true, Ordering::SeqCst);
    let val = qjs_ctx.catch();
    let mut first_author_line = None;
    let detail = if let Some(ex) = val.as_exception() {
        let msg = ex.message().unwrap_or_default();
        let stack = ex.stack().unwrap_or_default();
        if !stack.trim().is_empty() {
            let (remapped_stack, line_opt) =
                remap_runner_stack(&stack, runner_script_line_offset());
            first_author_line = line_opt;
            tracing::debug!(target: "bos.quickjs", "trigger exception stack: {}", remapped_stack);
        }
        if msg.trim().is_empty() {
            format!("{}", ex)
        } else {
            msg
        }
    } else {
        format!("{:?} ({:?})", err, val)
    };
    let line_suffix = first_author_line
        .map(|l| format!(" (at line {l})"))
        .unwrap_or_default();
    match meter.tripped() {
        TRIP_FUEL => RuntimeError::Internal(format!(
            "Execution fuel exhausted in '{}.{}': exceeded the budget of {} steps (possible infinite loop)",
            table_name, trigger_name, limits.max_fuel
        )),
        TRIP_TIME => wall_clock_exceeded(limits, table_name, trigger_name),
        _ => RuntimeError::Execution(format!(
            "Business logic exception in '{}.{}': {}{}",
            table_name, trigger_name, detail, line_suffix
        )),
    }
}

fn wall_clock_exceeded(limits: &ExecutionLimits, table_name: &str, trigger_name: &str) -> RuntimeError {
    RuntimeError::Internal(format!(
        "Execution time limit exceeded in '{}.{}': ran longer than {} ms (host calls included)",
        table_name,
        trigger_name,
        limits.max_wall_time.as_millis()
    ))
}

fn parse_runner_result(
    result_str: &str,
    table_name: &str,
    trigger_name: &str,
    db: Option<&DbSession>,
) -> Result<JsonValue, RuntimeError> {
    let mutated = serde_json::from_str::<JsonValue>(result_str).map_err(|_| {
        RuntimeError::Internal(format!(
            "Script '{}.{}' did not produce a valid record",
            table_name, trigger_name
        ))
    })?;
    if mutated.get("__bos_error").and_then(|v| v.as_bool()) == Some(true) {
        let err_name = mutated
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("Error");
        let err_msg = mutated
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown runtime error");
        let err_stack = mutated.get("stack").and_then(|v| v.as_str()).unwrap_or("");
        if !err_stack.trim().is_empty() {
            let (remapped_stack, _) =
                remap_runner_stack(err_stack, runner_script_line_offset());
            tracing::debug!(
                target: "bos.quickjs",
                "Business logic stack in '{}.{}': {}",
                table_name,
                trigger_name,
                remapped_stack.lines().next().unwrap_or("").trim()
            );
        }
        let clean = err_msg.trim();
        if clean.contains("not found in compiled AOT bytecode") {
            return Err(RuntimeError::Internal(clean.to_string()));
        }
        return Err(RuntimeError::Execution(if clean.is_empty() {
            format!(
                "Business logic exception in '{}.{}' ({})",
                table_name, trigger_name, err_name
            )
        } else {
            clean.to_string()
        }));
    }
    if let Some(msg) = db.and_then(|s| s.failure()) {
        return Err(RuntimeError::TransactionAborted(msg));
    }
    Ok(mutated)
}

