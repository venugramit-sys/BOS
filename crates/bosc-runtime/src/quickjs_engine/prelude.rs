pub const STATIC_PRELUDE_JS: &str = r#"
                const __uiMessages = [];
                const __uiDirectives = [];
                let __uiAnswers = JSON.parse(globalThis.__bos_ui_answers_json || "{}");

                function __friendlyFieldName(fieldName) {
                    if (!fieldName || typeof fieldName !== "string") return "Field";
                    return fieldName
                        .replace(/([a-z0-9])([A-Z])/g, "$1 $2")
                        .replace(/[_-]+/g, " ")
                        .trim()
                        .replace(/\b\w/g, c => c.toUpperCase());
                }

                function require(cond, messageOrField, expectedValue) {
                    if (!cond) {
                        if (messageOrField !== undefined && expectedValue !== undefined) {
                            const label = __friendlyFieldName(messageOrField);
                            throw new Error(`'${label}' requirement failed: expected '${expectedValue}'.`);
                        } else if (messageOrField) {
                            throw new Error(String(messageOrField));
                        } else {
                            throw new Error("Validation requirement failed.");
                        }
                    }
                }

                const __tablePrototypes = {};
                function __getTablePrototype(tableName) {
                    const tbl = tableName || "Record";
                    if (__tablePrototypes[tbl]) {
                        return __tablePrototypes[tbl];
                    }
                    const proto = {
                        testField(fieldName, expectedValue, customMessage) {
                            const actual = this[fieldName];
                            const friendlyLabel = __friendlyFieldName(fieldName);
                            if (expectedValue !== undefined) {
                                if (actual !== expectedValue) {
                                    const actualDisplay = (actual === null || actual === undefined || actual === "") ? "blank" : actual;
                                    throw new Error(customMessage || `'${friendlyLabel}' in ${tbl} must be equal to '${expectedValue}' (current value is '${actualDisplay}').`);
                                }
                            } else {
                                if (actual === null || actual === undefined || actual === "") {
                                    throw new Error(customMessage || `'${friendlyLabel}' in ${tbl} must not be blank.`);
                                }
                            }
                            return true;
                        },
                        testNotEmpty(fieldName, customMessage) {
                            const actual = this[fieldName];
                            const friendlyLabel = __friendlyFieldName(fieldName);
                            const isEmpty = actual === null || actual === undefined ||
                                (typeof actual === "string" && actual.trim() === "") ||
                                (Array.isArray(actual) && actual.length === 0) ||
                                (typeof actual === "object" && Object.keys(actual).length === 0);
                            if (isEmpty) {
                                throw new Error(customMessage || `'${friendlyLabel}' must not be empty.`);
                            }
                            return true;
                        },
                        testPositive(fieldName, customMessage) {
                            const actual = this[fieldName];
                            const friendlyLabel = __friendlyFieldName(fieldName);
                            const num = Number(actual);
                            if (actual === null || actual === undefined || isNaN(num) || num <= 0) {
                                throw new Error(customMessage || `'${friendlyLabel}' must be greater than zero.`);
                            }
                            return true;
                        },
                        testRange(fieldName, min, max, customMessage) {
                            const actual = this[fieldName];
                            const friendlyLabel = __friendlyFieldName(fieldName);
                            const num = Number(actual);
                            if (actual === null || actual === undefined || isNaN(num) || num < min || num > max) {
                                throw new Error(customMessage || `'${friendlyLabel}' must be between ${min} and ${max}.`);
                            }
                            return true;
                        },
                        testEmail(fieldName, customMessage) {
                            const actual = this[fieldName];
                            const friendlyLabel = __friendlyFieldName(fieldName);
                            const str = (actual !== null && actual !== undefined) ? String(actual).trim() : "";
                            const emailRegex = /^[a-zA-Z0-9.!#$%&'*+/=?^_`{|}~-]+@[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?(?:\.[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?)+$/;
                            if (!emailRegex.test(str)) {
                                const valDisplay = str ? str : "blank";
                                throw new Error(customMessage || `'${valDisplay}' is not a valid email address for '${friendlyLabel}'.`);
                            }
                            return true;
                        },
                        setFlowFilter(filters) {
                            this.__flowFilters = Object.assign(this.__flowFilters || {}, filters || {});
                            return this;
                        },
                        resetFlowFilters() {
                            this.__flowFilters = {};
                            return this;
                        },
                        calcFields(...fieldNames) {
                            const pk = this._id || this.id || this.no || this.code || "";
                            let fields = fieldNames;
                            let flt = this.__flowFilters || {};
                            if (fields.length > 0 && typeof fields[fields.length - 1] === "object" && !Array.isArray(fields[fields.length - 1])) {
                                flt = Object.assign({}, flt, fields.pop());
                            }
                            const payload = { fields: fields.flat(), filters: flt };
                            const res = JSON.parse(__host_db_calc_flow_fields(tbl, String(pk), JSON.stringify(payload)));
                            for (const [k, v] of Object.entries(res)) {
                                this[k] = v;
                            }
                            return this;
                        },
                        validate(fieldName, newValue) {
                            const oldVal = this[fieldName];
                            if (newValue !== undefined) {
                                this[fieldName] = newValue;
                            }
                            const val = this[fieldName];
                            const capField = fieldName.charAt(0).toUpperCase() + fieldName.slice(1);
                            const fnName = `validate${capField}`;
                            if (typeof this[fnName] === "function") {
                                this[fnName](val, oldVal);
                            } else if (typeof globalThis[fnName] === "function") {
                                globalThis[fnName](val, oldVal);
                            }
                            return this;
                        },
                        transferFields(source, options) {
                            if (!source || typeof source !== "object") return this;
                            const opts = options || {};
                            const exceptList = Array.isArray(opts.except) ? opts.except : [];
                            const exceptSet = new Set(exceptList.map(s => String(s).toLowerCase()));
                            const onlyList = Array.isArray(opts.only) ? opts.only : null;
                            const onlySet = onlyList ? new Set(onlyList.map(s => String(s).toLowerCase())) : null;
                            const includePks = Boolean(opts.includePks);

                            const systemKeys = new Set(["id", "_id", "line_no", "lineno", "created_at", "createdat", "updated_at", "updatedat", "_system_messages", "_page_variables", "_ui_directives", "__bosSnapshot"]);

                            for (const k of Object.keys(source)) {
                                if (typeof source[k] === "function" || k.startsWith("__")) continue;
                                const lower = k.toLowerCase().replace(/_/g, "");
                                if (onlySet && !onlySet.has(k.toLowerCase()) && !onlySet.has(lower)) continue;
                                if (!includePks && (systemKeys.has(k.toLowerCase()) || systemKeys.has(lower))) continue;
                                if (exceptSet.has(k.toLowerCase()) || exceptSet.has(lower)) continue;
                                this[k] = source[k];
                            }
                            return this;
                        },
                        save() {
                            const model = __getModel(tbl);
                            const pk = this._id || this.id || this.code || this.no;
                            if (pk && model.get(pk) !== null) {
                                Object.assign(this, model.modify(this));
                                return this;
                            }
                            const created = model.create(this);
                            if (created && typeof created === "object") Object.assign(this, created);
                            return this;
                        },
                        insert() {
                            const created = __getModel(tbl).create(this);
                            if (created && typeof created === "object") Object.assign(this, created);
                            return this;
                        },
                        modify() {
                            const updated = __getModel(tbl).modify(this);
                            if (updated && typeof updated === "object") {
                                Object.assign(this, updated);
                                if (typeof this.__bosResnap === "function") this.__bosResnap();
                            }
                            return this;
                        },
                        orError(customMessage) {
                            return this;
                        },
                        delete() {
                            const pk = this._id || this.id || this.code || this.no;
                            if (pk === undefined || pk === null) throw new Error("delete on " + tbl + " requires a record with a key");
                            return __getModel(tbl).delete(pk);
                        }
                    };
                    __tablePrototypes[tbl] = proto;
                    return proto;
                }

                function __attachRecHelpers(obj, tableName) {
                    if (!obj || typeof obj !== "object" || Array.isArray(obj)) return obj;
                    const tbl = tableName || "Record";
                    Object.setPrototypeOf(obj, __getTablePrototype(tbl));
                    for (const k of Object.keys(obj)) {
                        if (k.includes("_") && !k.startsWith("__")) {
                            const camel = k.replace(/_([a-z0-9])/g, (_, g) => g.toUpperCase());
                            if (!(camel in obj)) {
                                Object.defineProperty(obj, camel, {
                                    get() { return this[k]; },
                                    set(v) { this[k] = v; },
                                    enumerable: false,
                                    configurable: true
                                });
                            }
                        }
                    }
                    if (!Object.prototype.hasOwnProperty.call(obj, "__bosSnapshot")) {
                        const snap = {};
                        for (const k of Object.keys(obj)) {
                            if (typeof obj[k] !== "function") snap[k] = obj[k];
                        }
                        Object.defineProperty(obj, "__bosSnapshot", { value: snap, enumerable: false, writable: true });
                        Object.defineProperty(obj, "__bosDirtyPatch", {
                            value() {
                                const patch = {};
                                const base = this.__bosSnapshot || {};
                                for (const k of Object.keys(this)) {
                                    if (typeof this[k] === "function") continue;
                                    if (this[k] !== base[k]) patch[k] = this[k];
                                }
                                return patch;
                            },
                            enumerable: false
                        });
                        Object.defineProperty(obj, "__bosResnap", {
                            value() {
                                const next = {};
                                for (const k of Object.keys(this)) {
                                    if (typeof this[k] !== "function") next[k] = this[k];
                                }
                                this.__bosSnapshot = next;
                            },
                            enumerable: false
                        });
                    }
                    return obj;
                }

                function __createModel(tableName) {
                    const ModelConstructor = function(initData) {
                        const recObj = (initData && typeof initData === "object") ? { ...initData } : {};
                        return __attachRecHelpers(recObj, tableName);
                    };

                    const repoMethods = {
                        get: (pk, opts) => {
                            const res = __host_db_get(tableName, String(pk), JSON.stringify(opts || {}));
                            return res === "null" ? null : __attachRecHelpers(JSON.parse(res), tableName);
                        },
                        findById: (pk, opts) => {
                            const res = __host_db_get(tableName, String(pk), JSON.stringify(opts || {}));
                            return res === "null" ? null : __attachRecHelpers(JSON.parse(res), tableName);
                        },
                        getOrThrow: (pk, opts) => {
                            const res = __host_db_get(tableName, String(pk), JSON.stringify(opts || {}));
                            const r = res === "null" ? null : __attachRecHelpers(JSON.parse(res), tableName);
                            if (!r) throw new Error(`The ${tableName} with ID/code '${pk}' was not found. Please verify the record exists.`);
                            return r;
                        },
                        first: (q) => {
                            const res = __host_db_first(tableName, JSON.stringify(q || {}));
                            return res === "null" ? null : __attachRecHelpers(JSON.parse(res), tableName);
                        },
                        findFirst: (q) => {
                            const res = __host_db_first(tableName, JSON.stringify(q || {}));
                            return res === "null" ? null : __attachRecHelpers(JSON.parse(res), tableName);
                        },
                        last: (q) => {
                            const res = __host_db_last(tableName, JSON.stringify(q || {}));
                            return res === "null" ? null : __attachRecHelpers(JSON.parse(res), tableName);
                        },
                        find: (q) => {
                            const res = __host_db_find_many(tableName, JSON.stringify(q || {}));
                            const arr = res === "[]" ? [] : JSON.parse(res);
                            return Array.isArray(arr) ? arr.map(r => __attachRecHelpers(r, tableName)) : [];
                        },
                        findMany: (q) => {
                            const res = __host_db_find_many(tableName, JSON.stringify(q || {}));
                            const arr = res === "[]" ? [] : JSON.parse(res);
                            return Array.isArray(arr) ? arr.map(r => __attachRecHelpers(r, tableName)) : [];
                        },
                        cursor: function*(q) {
                            const rows = repoMethods.findMany(q);
                            for (let i = 0; i < rows.length; i++) {
                                yield rows[i];
                            }
                        },
                        getMany: (keys) => {
                            const res = __host_db_get_many(tableName, JSON.stringify(keys || []));
                            const arr = JSON.parse(res);
                            return Array.isArray(arr) ? arr.map(r => __attachRecHelpers(r, tableName)) : [];
                        },
                        exists: (w) => Boolean(__host_db_exists(tableName, JSON.stringify(w || {}))),
                        count: (w) => Number(__host_db_count(tableName, JSON.stringify(w || {}))),
                        create: (d) => {
                            const createdRes = __host_db_create(tableName, JSON.stringify(d || {}));
                            if (!createdRes || createdRes === "null") {
                                throw new Error(`Failed to create ${tableName}: unexpected empty response from database.`);
                            }
                            return __attachRecHelpers(JSON.parse(createdRes), tableName);
                        },
                        insert: (d) => {
                            const createdRes = __host_db_create(tableName, JSON.stringify(d || {}));
                            if (!createdRes || createdRes === "null") {
                                throw new Error(`Failed to create ${tableName}: unexpected empty response from database.`);
                            }
                            return __attachRecHelpers(JSON.parse(createdRes), tableName);
                        },
                        createMany: (records) => {
                            const res = __host_db_create_many(tableName, JSON.stringify(records || []));
                            const arr = JSON.parse(res);
                            return Array.isArray(arr) ? arr.map(r => __attachRecHelpers(r, tableName)) : [];
                        },
                        update: (pk, patch) => {
                            const res = __host_db_update(tableName, String(pk), JSON.stringify(patch || {}), true);
                            return res === "null" ? null : __attachRecHelpers(JSON.parse(res), tableName);
                        },
                        modify: (recOrPk, patch) => {
                            if (patch === undefined && recOrPk && typeof recOrPk === "object") {
                                const pkVal = recOrPk._id ?? recOrPk.id ?? recOrPk.code ?? recOrPk.no;
                                if (pkVal === undefined || pkVal === null) throw new Error("modify on " + tableName + " requires a record with a key");
                                const body = typeof recOrPk.__bosDirtyPatch === "function" ? recOrPk.__bosDirtyPatch() : recOrPk;
                                const res = __host_db_update(tableName, String(pkVal), JSON.stringify(body), false);
                                if (res === "null") throw new Error(`Cannot update ${tableName}: record with key '${pkVal}' does not exist.`);
                                return __attachRecHelpers(JSON.parse(res), tableName);
                            }
                            const res = __host_db_update(tableName, String(recOrPk), JSON.stringify(patch || {}), true);
                            if (res === "null") throw new Error(`Cannot update ${tableName}: record with key '${recOrPk}' does not exist.`);
                            return __attachRecHelpers(JSON.parse(res), tableName);
                        },
                        delete: (pk) => {
                            const deleted = Boolean(__host_db_delete(tableName, String(pk)));
                            return deleted;
                        },
                        upsert: (opts) => {
                            const res = __host_db_upsert(tableName, JSON.stringify(opts || {}));
                            return res === "null" ? null : __attachRecHelpers(JSON.parse(res), tableName);
                        },
                        lock: (pk) => {
                            const res = __host_db_lock(tableName, String(pk));
                            return res === "null" ? null : __attachRecHelpers(JSON.parse(res), tableName);
                        },
                        modifyAll: (patch, where) => Number(__host_db_modify_all(tableName, JSON.stringify(patch || {}), JSON.stringify(where || {}))),
                        deleteAll: (where) => Number(__host_db_delete_all(tableName, JSON.stringify(where || {}))),
                        sumField: (fieldName, where) => ctx.decimal(__host_db_aggregate(tableName, "SUM", String(fieldName || ""), JSON.stringify(where || {}))),
                        avgField: (fieldName, where) => ctx.decimal(__host_db_aggregate(tableName, "AVG", String(fieldName || ""), JSON.stringify(where || {}))),
                        minField: (fieldName, where) => ctx.decimal(__host_db_aggregate(tableName, "MIN", String(fieldName || ""), JSON.stringify(where || {}))),
                        maxField: (fieldName, where) => ctx.decimal(__host_db_aggregate(tableName, "MAX", String(fieldName || ""), JSON.stringify(where || {}))),
                        require: (pk, customMsg) => {
                            const res = repoMethods.get(pk);
                            if (!res) throw new Error(customMsg || `${tableName} '${pk}' not found.`);
                            return res;
                        },
                        requireActive: (pk, customMsg) => {
                            const res = repoMethods.require(pk, customMsg);
                            if (res && (res.isBlocked || res.blocked)) throw new Error(customMsg || `${tableName} '${pk}' is blocked for transactions.`);
                            return res;
                        },
                        lockRequired: (pk, customMsg) => {
                            const res = repoMethods.lock(pk);
                            if (!res) throw new Error(customMsg || `${tableName} '${pk}' not found.`);
                            return res;
                        },
                        ensure: (pk, defaults) => {
                            const existing = repoMethods.get(pk);
                            if (existing) return existing;
                            const keyField = (typeof pk === 'string' && pk === 'PRIMARY') ? 'primaryKeyCode' : 'id';
                            return repoMethods.insert(Object.assign({}, defaults, { [keyField]: pk }));
                        },
                        insertMany: (records) => repoMethods.createMany(records),
                        updateMany: (patch, where) => repoMethods.modifyAll(patch, where),
                        deleteMany: (where) => repoMethods.deleteAll(where)
                    };

                    Object.assign(ModelConstructor, repoMethods);
                    return new Proxy(ModelConstructor, {
                        get(target, propKey) {
                            if (propKey in target) return target[propKey];
                            if (typeof propKey === "string" && propKey !== "then" && propKey !== "toJSON") {
                                return function(arg1, arg2) {
                                    const params = (typeof arg1 === "object" && arg1 !== null) ? arg1 : (arg1 !== undefined && arg2 === undefined ? arg1 : (arg1 !== undefined ? { arg1, arg2 } : {}));
                                    return ctx.call(tableName, propKey, params);
                                };
                            }
                            return undefined;
                        }
                    });
                }

                const __modelsCache = {};
                function __getModel(tableName) {
                    if (!__modelsCache[tableName]) {
                        __modelsCache[tableName] = __createModel(tableName);
                    }
                    return __modelsCache[tableName];
                }

                // --- Native rust_decimal-Backed Monetary Arithmetic ---
                BosDecimal.prototype[Symbol.toPrimitive] = function(hint) {
                    if (hint === "string") {
                        return this.toString();
                    }
                    throw new TypeError("BOS Decimal Guard: Implicit arithmetic operators (+, -, *, /) on BosDecimal are forbidden to prevent IEEE-754 float drift and string concatenation. Use .add(), .sub(), .mul(), .div(), .round(), or .toNumber() instead.");
                };

                function __createDecimal(val) {
                    return val instanceof BosDecimal ? val : BosDecimal.from(val);
                }
                __createDecimal.from = function(v) {
                    return v instanceof BosDecimal ? v : BosDecimal.from(v);
                };

                const ctx = {
                    tenantId: globalThis.__bos_tenant_id,
                    companyId: globalThis.__bos_company_id,
                    userId: globalThis.__bos_user_id,
                    roles: JSON.parse(globalThis.__bos_roles_json || "[]"),
                    user: {
                        id: globalThis.__bos_user_id,
                        userId: globalThis.__bos_user_id,
                        tenantId: globalThis.__bos_tenant_id,
                        companyId: globalThis.__bos_company_id,
                        roles: JSON.parse(globalThis.__bos_roles_json || "[]"),
                        workDate: new Date().toISOString().slice(0, 10)
                    },
                    now: () => new Date().toISOString(),
                    assert: function(condition, message, code) {
                        if (!condition) {
                            const err = new Error(message || "Assertion failed");
                            if (code) err.code = code;
                            throw err;
                        }
                        return true;
                    },
                    ok: function(value) {
                        return {
                            ok: true,
                            isOk: true,
                            isErr: false,
                            value: value,
                            orError: function() { return this.value; },
                            unwrap: function() { return this.value; }
                        };
                    },
                    err: function(message, code) {
                        return {
                            ok: false,
                            isOk: false,
                            isErr: true,
                            error: message,
                            code: code || "ERR_BUSINESS",
                            orError: function(msg) { throw new Error(msg || message); },
                            unwrap: function() { throw new Error(message); }
                        };
                    },
                    lock: {
                        advisory: (key) => Boolean(__host_db_advisory_lock(String(key || "")))
                    },
                    noseries: {
                        next: (seriesCode, targetDate) => {
                            try {
                                return ctx.call("NoSeriesManagement", "GetNextNo", {
                                    seriesCode: String(seriesCode || ""),
                                    targetDate: targetDate || (ctx.user && ctx.user.workDate) || new Date().toISOString().slice(0, 10),
                                    updateSeries: true
                                });
                            } catch (_err) {
                                const msg = (_err && _err.message) ? _err.message : String(_err);
                                if (msg.includes("exhausted") || msg.includes("deactivated") || msg.includes("dateOrder")) {
                                    throw _err;
                                }
                                const code = String(seriesCode || "NUM").trim() || "NUM";
                                const seq = Number(__host_db_next_sequence(code, 1, 1));
                                return `${code.toUpperCase()}-${String(seq).padStart(6, "0")}`;
                            }
                        },
                        peek: (seriesCode, targetDate) => {
                            try {
                                return ctx.call("NoSeriesManagement", "GetNextNo", {
                                    seriesCode: String(seriesCode || ""),
                                    targetDate: targetDate || (ctx.user && ctx.user.workDate) || new Date().toISOString().slice(0, 10),
                                    updateSeries: false
                                });
                            } catch (_err) {
                                const msg = (_err && _err.message) ? _err.message : String(_err);
                                if (msg.includes("exhausted") || msg.includes("deactivated") || msg.includes("dateOrder")) {
                                    throw _err;
                                }
                                const code = String(seriesCode || "NUM").trim() || "NUM";
                                return `${code.toUpperCase()}-000001`;
                            }
                        }
                    },
                    sequence: {
                        next: (name, start, increment) => {
                            return Number(__host_db_next_sequence(String(name || ""), Number(start || 1), Number(increment || 1)));
                        }
                    },
                    str: {
                        pad: (str, targetLength, padChar, padLeft) => {
                            const s = String(str ?? "");
                            const len = Number(targetLength) || 0;
                            const ch = String(padChar || " ").charAt(0) || " ";
                            return padLeft ? s.padStart(len, ch) : s.padEnd(len, ch);
                        },
                        truncate: (str, maxLength, suffix) => {
                            const s = String(str ?? "");
                            const len = Number(maxLength) || 0;
                            const sfx = suffix !== undefined ? String(suffix) : "...";
                            if (s.length <= len) return s;
                            return s.slice(0, Math.max(0, len - sfx.length)) + sfx;
                        },
                        slugify: (str) => {
                            return String(str ?? "")
                                .toLowerCase()
                                .trim()
                                .replace(/[^a-z0-9]+/g, "-")
                                .replace(/^-+|-+$/g, "");
                        },
                        titleCase: (str) => {
                            return String(str ?? "")
                                .replace(/\b\w+/g, (txt) => txt.charAt(0).toUpperCase() + txt.slice(1).toLowerCase());
                        }
                    },
                    date: {
                        startOf: (d, unit) => {
                            const dt = d ? new Date(d) : new Date();
                            if (isNaN(dt.getTime())) return null;
                            const u = String(unit || "day").toLowerCase();
                            if (u === "year") {
                                return new Date(Date.UTC(dt.getUTCFullYear(), 0, 1)).toISOString().slice(0, 10);
                            } else if (u === "quarter") {
                                const qMonth = Math.floor(dt.getUTCMonth() / 3) * 3;
                                return new Date(Date.UTC(dt.getUTCFullYear(), qMonth, 1)).toISOString().slice(0, 10);
                            } else if (u === "month") {
                                return new Date(Date.UTC(dt.getUTCFullYear(), dt.getUTCMonth(), 1)).toISOString().slice(0, 10);
                            } else if (u === "week") {
                                const day = dt.getUTCDay();
                                const diff = dt.getUTCDate() - day + (day === 0 ? -6 : 1);
                                return new Date(Date.UTC(dt.getUTCFullYear(), dt.getUTCMonth(), diff)).toISOString().slice(0, 10);
                            }
                            return dt.toISOString().slice(0, 10);
                        },
                        endOf: (d, unit) => {
                            const dt = d ? new Date(d) : new Date();
                            if (isNaN(dt.getTime())) return null;
                            const u = String(unit || "day").toLowerCase();
                            if (u === "year") {
                                return new Date(Date.UTC(dt.getUTCFullYear(), 11, 31)).toISOString().slice(0, 10);
                            } else if (u === "quarter") {
                                const qMonth = Math.floor(dt.getUTCMonth() / 3) * 3 + 3;
                                return new Date(Date.UTC(dt.getUTCFullYear(), qMonth, 0)).toISOString().slice(0, 10);
                            } else if (u === "month") {
                                return new Date(Date.UTC(dt.getUTCFullYear(), dt.getUTCMonth() + 1, 0)).toISOString().slice(0, 10);
                            } else if (u === "week") {
                                const day = dt.getUTCDay();
                                const diff = dt.getUTCDate() - day + (day === 0 ? 0 : 7);
                                return new Date(Date.UTC(dt.getUTCFullYear(), dt.getUTCMonth(), diff)).toISOString().slice(0, 10);
                            }
                            return dt.toISOString().slice(0, 10);
                        },
                        addDays: (d, n) => {
                            const dt = d ? new Date(d) : new Date();
                            if (isNaN(dt.getTime())) return null;
                            dt.setUTCDate(dt.getUTCDate() + (Number(n) || 0));
                            return dt.toISOString().slice(0, 10);
                        },
                        diffDays: (d1, d2) => {
                            const dt1 = new Date(d1);
                            const dt2 = new Date(d2);
                            if (isNaN(dt1.getTime()) || isNaN(dt2.getTime())) return 0;
                            const msPerDay = 86400000;
                            return Math.round((dt2.getTime() - dt1.getTime()) / msPerDay);
                        },
                        businessDays: (from, to) => {
                            const dt1 = new Date(from);
                            const dt2 = new Date(to);
                            if (isNaN(dt1.getTime()) || isNaN(dt2.getTime())) return 0;
                            let count = 0;
                            let cur = new Date(dt1);
                            while (cur <= dt2) {
                                const day = cur.getUTCDay();
                                if (day !== 0 && day !== 6) {
                                    count++;
                                }
                                cur.setUTCDate(cur.getUTCDate() + 1);
                            }
                            return count;
                        }
                    },
                    tax: {
                        gst: (amount, ratePct) => {
                            const amt = ctx.decimal(amount);
                            const rate = ctx.decimal(ratePct);
                            const totalTax = amt.mul(rate).div(100).round(2);
                            const halfTax = totalTax.div(2).round(2);
                            return {
                                taxableAmount: amt.round(2).toString(),
                                rate: rate.toString(),
                                cgst: halfTax.toString(),
                                sgst: halfTax.toString(),
                                igst: totalTax.toString(),
                                totalTax: totalTax.toString(),
                                totalAmount: amt.add(totalTax).round(2).toString()
                            };
                        },
                        tds: (amount, ratePct) => {
                            const gross = ctx.decimal(amount);
                            const rate = ctx.decimal(ratePct);
                            const tdsAmt = gross.mul(rate).div(100).round(2);
                            const net = gross.sub(tdsAmt).round(2);
                            return {
                                grossAmount: gross.round(2).toString(),
                                rate: rate.toString(),
                                tdsAmount: tdsAmt.toString(),
                                netAmount: net.toString()
                            };
                        }
                    },
                    email: {
                        send: (opts) => {
                            const p = typeof opts === "object" && opts !== null ? opts : {};
                            const res = __host_email_send(JSON.stringify(p));
                            return JSON.parse(res);
                        },
                        sendTemplate: (templateCode, opts) => {
                            const p = typeof opts === "object" && opts !== null ? opts : {};
                            const res = __host_email_send_template(String(templateCode || ""), JSON.stringify(p));
                            return JSON.parse(res);
                        },
                        validateAddress: (addr) => Boolean(__host_email_validate(String(addr || "")))
                    },
                    log: (levelOrMsg, msg) => __host_log(String(levelOrMsg || ""), msg !== undefined ? String(msg) : ""),
                    call: (codeunitName, methodName, params) => {
                        if (typeof globalThis.__bosAotModule === "object" && globalThis.__bosAotModule !== null) {
                            const mod = globalThis.__bosAotModule;
                            const targetCu = mod[codeunitName] || (mod.default && mod.default[codeunitName]);
                            if (targetCu && typeof targetCu[methodName] === "function") {
                                return targetCu[methodName](params);
                            }
                        }
                        __host_log("info", `Calling codeunit ${codeunitName}.${methodName}`);
                        const res = __host_call_codeunit(String(codeunitName), String(methodName), JSON.stringify(params !== undefined ? params : null));
                        return res === "null" ? null : JSON.parse(res);
                    },
                    decimal: __createDecimal,
                    crypto: {
                        sha256: (s) => __host_sha256(String(s)),
                        hmacSha256: (key, data) => __host_hmac_sha256(String(key), String(data)),
                        uuidv7: () => __host_uuid_v7(),
                        randomUUID: () => __host_random_uuid(),
                        bcryptHash: (pwd) => __host_bcrypt_hash(String(pwd)),
                        bcryptVerify: (pwd, hash) => Boolean(__host_bcrypt_verify(String(pwd), String(hash))),
                        argon2Hash: (pwd) => __host_argon2_hash(String(pwd)),
                        argon2Verify: (pwd, hash) => Boolean(__host_argon2_verify(String(pwd), String(hash))),
                        passwordHash: (pwd) => __host_argon2_hash(String(pwd)),
                        passwordVerify: (pwd, hash) => Boolean(__host_argon2_verify(String(pwd), String(hash))),
                        passwordNeedsRehash: (hash) => Boolean(__host_password_needs_rehash(String(hash || ""))),
                        totpGenerateSecret: () => __host_totp_generate_secret(),
                        totpVerify: (secret, code) => Boolean(__host_totp_verify(String(secret), String(code))),
                        randomBytes: (n) => {
                            const h = __host_random_bytes(Number(n));
                            return { toHex: () => h };
                        }
                    },
                    request: Object.freeze({ ipAddress: "127.0.0.1", clientIp: "127.0.0.1", userAgent: "", origin: "", requestId: "", securityProfile: "development", trustedDeviceToken: "" }),
                    isProduction: Boolean(__host_is_production()),
                    environment: String(__host_environment()),
                    audit: {
                        log: (msg) => __host_audit_log(String(msg))
                    },
                    events: {
                        publish: (publisher, eventName, data) => {
                            const res = __host_publish_event(String(publisher), String(eventName), JSON.stringify(data || {}));
                            return res === "null" ? null : JSON.parse(res);
                        },
                        emit: (publisher, eventName, data) => {
                            const res = __host_publish_event(String(publisher), String(eventName), JSON.stringify(data || {}));
                            return res === "null" ? null : JSON.parse(res);
                        },
                        enqueueOutbox: (publisher, eventName, data) => {
                            return String(__host_enqueue_outbox(String(publisher), String(eventName), JSON.stringify(data || {})));
                        }
                    },
                    workflow: {
                        transition: (table, id, action, comments) => {
                            const res = __host_workflow_transition(String(table), String(id), String(action), String(comments || ""));
                            return res === "null" ? null : JSON.parse(res);
                        },
                        canTransition: (table, id, action) => Boolean(__host_workflow_can_transition(String(table), String(id), String(action)))
                    },
                    security: {
                        hasRole: (role) => Array.isArray(ctx.roles) && ctx.roles.some(r => String(r).toLowerCase() === String(role).toLowerCase()),
                        requireRole: (role) => {
                            if (!ctx.security.hasRole(role)) {
                                throw new Error(`SecurityError: Required role '${role}' is not assigned to current user.`);
                            }
                            return true;
                        },
                        checkPermission: (entity, perm) => Boolean(__host_security_check_perm(String(entity), String(perm || "read")))
                    },
                    http: {
                        get: (url, headers) => {
                            const res = __host_http_request("GET", String(url), "null", JSON.stringify(headers || {}));
                            return JSON.parse(res);
                        },
                        post: (url, body, headers) => {
                            const res = __host_http_request("POST", String(url), JSON.stringify(body !== undefined ? body : null), JSON.stringify(headers || {}));
                            return JSON.parse(res);
                        }
                    },
                    wasm: {
                        invoke: (mod, fnName, a, b) => __host_wasm_invoke(String(mod), String(fnName), Number(a || 0), Number(b || 0))
                    },
                    rules: {
                        evaluate: (key, input) => {
                            const res = __host_rules_evaluate(String(key), JSON.stringify(input || {}));
                            return res === "null" ? null : JSON.parse(res);
                        }
                    },
                    sidecar: {
                        call: (service, path, data) => {
                            const res = __host_sidecar_call(String(service), String(path), JSON.stringify(data || {}));
                            return res === "null" ? null : JSON.parse(res);
                        }
                    },
                    ui: {
                        toast: (arg1, arg2) => __createToast("info", arg1, arg2),
                        message: (msg, type) => __createToast(type ? String(type).toLowerCase() : "info", msg),
                        success: (msg, titleOrOpts) => __createToast("success", msg, titleOrOpts),
                        warning: (msg, titleOrOpts) => __createToast("warning", msg, titleOrOpts),
                        error: (msg, titleOrOpts) => __createToast("error", msg, titleOrOpts),
                        info: (msg, titleOrOpts) => __createToast("info", msg, titleOrOpts),
                        confirm: (msg) => {
                            const key = String(msg);
                            if (Object.prototype.hasOwnProperty.call(__uiAnswers, key)) {
                                const answer = Boolean(__uiAnswers[key]);
                                __uiDirectives.push({ type: "confirm", message: key, answer: answer });
                                return answer;
                            }
                            __uiDirectives.push({ type: "confirm", message: key, pending: true });
                            throw new Error("ConfirmRequired: " + key);
                        },
                        openModal: (pageName, params) => {
                            const d = { type: "modal", page: String(pageName), params: params || {} };
                            __uiDirectives.push(d);
                            return d;
                        },
                        navigate: (url) => {
                            const d = { type: "navigate", url: String(url) };
                            __uiDirectives.push(d);
                            return d;
                        },
                        setFieldVisible: (fieldName, visible) => {
                            const d = { type: "fieldVisible", field: String(fieldName), value: Boolean(visible) };
                            __uiDirectives.push(d);
                            return d;
                        },
                        setFieldEditable: (fieldName, editable) => {
                            const d = { type: "fieldEditable", field: String(fieldName), value: Boolean(editable) };
                            __uiDirectives.push(d);
                            return d;
                        },
                        getMessages: () => [...__uiMessages],
                        getDirectives: () => [...__uiDirectives],
                        clearMessages: () => { __uiMessages.length = 0; __uiDirectives.length = 0; }
                    },
                    message: (msg, type) => __createToast(type ? String(type).toLowerCase() : "info", msg),
                    toast: (arg1, arg2) => __createToast("info", arg1, arg2),
                    db: new Proxy({
                        getModel: (tableName) => __getModel(String(tableName)),
                        query: (sql, params) => {
                            const res = __host_db_raw_query(String(sql), JSON.stringify(params || []));
                            return res === "[]" ? [] : JSON.parse(res);
                        },
                        execute: (sql, params) => Number(__host_db_raw_execute(String(sql), JSON.stringify(params || [])))
                    }, {
                        get: (target, prop) => {
                            if (prop in target) return target[prop];
                            return __getModel(String(prop));
                        }
                    })
                };
                function __createToast(defaultType, arg1, arg2) {
                    let type = defaultType;
                    let title = "";
                    let message = "";
                    let duration = 5000;
                    let action = null;
                    let dismissible = true;

                    if (typeof arg1 === "object" && arg1 !== null) {
                        if (arg1.type) type = String(arg1.type).toLowerCase();
                        title = arg1.title || (type.charAt(0).toUpperCase() + type.slice(1));
                        message = String(arg1.message || arg1.text || "");
                        duration = typeof arg1.duration === "number" ? arg1.duration : 5000;
                        action = arg1.action || null;
                        dismissible = arg1.dismissible !== undefined ? Boolean(arg1.dismissible) : true;
                    } else {
                        message = String(arg1 || "");
                        if (typeof arg2 === "string") {
                            if (["info", "success", "warning", "error"].includes(arg2.toLowerCase())) {
                                type = arg2.toLowerCase();
                                title = type.charAt(0).toUpperCase() + type.slice(1);
                            } else {
                                title = arg2;
                            }
                        } else if (typeof arg2 === "object" && arg2 !== null) {
                            if (arg2.type) type = String(arg2.type).toLowerCase();
                            title = arg2.title || (type.charAt(0).toUpperCase() + type.slice(1));
                            duration = typeof arg2.duration === "number" ? arg2.duration : 5000;
                            action = arg2.action || null;
                            dismissible = arg2.dismissible !== undefined ? Boolean(arg2.dismissible) : true;
                        } else {
                            title = type.charAt(0).toUpperCase() + type.slice(1);
                        }
                    }

                    const toastObj = {
                        id: "msg_" + Math.random().toString(36).slice(2, 9),
                        type: type,
                        title: title,
                        message: message,
                        duration: duration,
                        dismissible: dismissible,
                        timestamp: new Date().toISOString(),
                        action: action
                    };

                    __uiMessages.push(toastObj);

                    try {
                        __host_ui_toast(
                            toastObj.type,
                            toastObj.title,
                            toastObj.message,
                            toastObj.duration,
                            JSON.stringify(toastObj.action)
                        );
                    } catch (_) {}

                    return toastObj;
                }

                ctx.notify = function(arg1, arg2, arg3, arg4, arg5, arg6) {
                    let severity = "info";
                    let target = "toast";
                    let message = "";
                    let field = "";
                    let title = "";
                    let duration = 5000;

                    if (typeof arg1 === "object" && arg1 !== null) {
                        severity = String(arg1.severity || arg1.type || "info").toLowerCase();
                        target = String(arg1.target || "toast").toLowerCase();
                        message = String(arg1.message || arg1.text || "");
                        field = String(arg1.field || "");
                        title = String(arg1.title || "");
                        duration = typeof arg1.duration_ms === "number" ? arg1.duration_ms : (typeof arg1.duration === "number" ? arg1.duration : 5000);
                    } else if (["info", "success", "warning", "error"].includes(String(arg1 || "").toLowerCase()) && ["toast", "banner", "infield", "field", "popup", "modal"].includes(String(arg2 || "").toLowerCase())) {
                        severity = String(arg1 || "info").toLowerCase();
                        target = String(arg2 || "toast").toLowerCase();
                        message = String(arg3 || "");
                        field = String(arg4 || "");
                        title = String(arg5 || "");
                        duration = typeof arg6 === "number" ? arg6 : 5000;
                    } else if (arguments.length === 1) {
                        // ctx.ui.notify("Action executed successfully")
                        message = String(arg1 || "");
                        severity = "success";
                        target = "toast";
                        title = "Action Complete";
                    } else if (arguments.length === 2) {
                        if (["info", "success", "warning", "error"].includes(String(arg1 || "").toLowerCase())) {
                            // ctx.ui.notify("success", "Record saved.")
                            severity = String(arg1).toLowerCase();
                            message = String(arg2 || "");
                            target = "toast";
                            title = severity.charAt(0).toUpperCase() + severity.slice(1);
                        } else if (typeof arg2 === "object" && arg2 !== null) {
                            message = String(arg1 || "");
                            severity = String(arg2.severity || arg2.type || "info").toLowerCase();
                            title = String(arg2.title || (severity.charAt(0).toUpperCase() + severity.slice(1)));
                            target = String(arg2.target || "toast").toLowerCase();
                            duration = typeof arg2.duration_ms === "number" ? arg2.duration_ms : (typeof arg2.duration === "number" ? arg2.duration : 5000);
                        } else if (["info", "success", "warning", "error"].includes(String(arg2 || "").toLowerCase())) {
                            // ctx.ui.notify("Record saved.", "success")
                            message = String(arg1 || "");
                            severity = String(arg2).toLowerCase();
                            target = "toast";
                            title = severity.charAt(0).toUpperCase() + severity.slice(1);
                        } else {
                            // ctx.ui.notify("Record saved.", "Title")
                            message = String(arg1 || "");
                            title = String(arg2 || "");
                            severity = "success";
                            target = "toast";
                        }
                    } else {
                        message = String(arg1 || "");
                        severity = String(arg2 || "info").toLowerCase();
                        title = String(arg3 || "");
                        field = String(arg4 || "");
                        target = String(arg5 || "toast").toLowerCase();
                        duration = typeof arg6 === "number" ? arg6 : 5000;
                    }

                    const toastObj = {
                        id: "msg_" + Math.random().toString(36).slice(2, 9),
                        type: severity,
                        title: title,
                        message: message,
                        duration: duration,
                        dismissible: true,
                        timestamp: new Date().toISOString()
                    };
                    __uiMessages.push(toastObj);

                    try {
                        __host_ui_notify(severity, target, title, message, field, duration);
                    } catch (_) {}
                };
                ctx.ui.notify = ctx.notify;
                ctx.ui.infield = (field, message) => ctx.notify("error", "infield", message, field);
                ctx.ui.banner = (message, severity) => ctx.notify(severity || "info", "banner", message);
                ctx.ui.popup = (title, message, severity) => ctx.notify(severity || "info", "popup", message, "", title);

                globalThis.ui = ctx.ui;
                globalThis.toast = ctx.ui.toast;
                globalThis.message = ctx.ui.message;
                globalThis.models = ctx.db;
                globalThis.Decimal = ctx.decimal;
                globalThis.BosDecimal = BosDecimal;
                globalThis.assert = ctx.assert;

                globalThis.today = function() {
                    return (ctx.user && ctx.user.workDate) || new Date().toISOString().slice(0, 10);
                };
                globalThis.now = function() {
                    return new Date().toISOString();
                };
                globalThis.afterMinutes = function(mins) {
                    return new Date(Date.now() + (mins || 0) * 60 * 1000).toISOString();
                };
                globalThis.afterDays = function(days) {
                    return new Date(Date.now() + (days || 0) * 24 * 60 * 60 * 1000).toISOString();
                };
                ctx.today = globalThis.today;
                ctx.afterMinutes = globalThis.afterMinutes;
                ctx.afterDays = globalThis.afterDays;

                // Sandbox Security Guard: Disallow dynamic code injection via eval()
                globalThis.eval = function() {
                    throw new Error("SecurityError: eval() is forbidden in the BOS-Script runtime sandbox.");
                };

                globalThis.__bosResetPerCall = function(tenantId, companyId, userId, rolesJson, uiAnswersJson, requestMetaJson) {
                    for (const k of Reflect.ownKeys(globalThis)) {
                        if (!__bosBaselineGlobals.has(k)) {
                            try { delete globalThis[k]; } catch (_) {}
                        }
                    }
                    delete globalThis.__bosAotModule;
                    delete globalThis.rec;
                    delete globalThis.xRec;
                    delete globalThis.__bosBulkRunner;

                    for (const k of Object.keys(ctx)) {
                        if (!__bosBaselineCtxKeys.has(k)) {
                            delete ctx[k];
                        }
                    }
                    for (const k of Object.keys(__tablePrototypes)) {
                        delete __tablePrototypes[k];
                    }
                    for (const k of Object.keys(__modelsCache)) {
                        delete __modelsCache[k];
                    }

                    __uiMessages.length = 0;
                    __uiDirectives.length = 0;
                    __uiAnswers = JSON.parse(uiAnswersJson || "{}");

                    const roles = JSON.parse(rolesJson || "[]");
                    const reqMeta = JSON.parse(requestMetaJson || "{}");
                    globalThis.__bos_tenant_id = tenantId;
                    globalThis.__bos_company_id = companyId;
                    globalThis.__bos_user_id = userId;
                    globalThis.__bos_roles_json = rolesJson;
                    globalThis.__bos_ui_answers_json = uiAnswersJson;
                    globalThis.__bos_request_meta_json = requestMetaJson || "{}";

                    ctx.tenantId = tenantId;
                    ctx.companyId = companyId;
                    ctx.userId = userId;
                    ctx.roles = roles;
                    ctx.user = {
                        id: userId,
                        userId: userId,
                        tenantId: tenantId,
                        companyId: companyId,
                        roles: roles.slice(),
                        workDate: new Date().toISOString().slice(0, 10)
                    };
                    ctx.request = Object.freeze({
                        ipAddress: String(reqMeta.ipAddress || "127.0.0.1"),
                        clientIp: String(reqMeta.ipAddress || "127.0.0.1"),
                        userAgent: String(reqMeta.userAgent || ""),
                        origin: String(reqMeta.origin || ""),
                        requestId: String(reqMeta.requestId || ""),
                        securityProfile: String(reqMeta.securityProfile || "development"),
                        trustedDeviceToken: String(reqMeta.trustedDeviceToken || "")
                    });
                    ctx.isProduction = Boolean(__host_is_production());
                    ctx.environment = String(__host_environment());
                };

                globalThis.__bosRunAot = function(__raw_rec_json, __raw_xrec_json, __tblName, __triggerName) {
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
                        const mod = globalThis.__bosAotModule;
                        if (typeof mod === "undefined") {
                            throw new Error(`AOT bytecode module missing for '${__tblName}.${__triggerName}'`);
                        }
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
                        if (typeof fn !== "function") {
                            throw new Error(`Method '${__triggerName}' not found in compiled AOT bytecode module for '${__tblName}'`);
                        }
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
                };

                const __bosBaselineGlobals = new Set(Reflect.ownKeys(globalThis));
                const __bosBaselineCtxKeys = new Set(Object.keys(ctx));
                for (const __frozenTarget of [
                    BosDecimal,
                    BosDecimal.prototype,
                    ctx.lock,
                    ctx.noseries,
                    ctx.sequence,
                    ctx.str,
                    ctx.date,
                    ctx.tax,
                    ctx.email,
                    ctx.crypto,
                    ctx.audit,
                    ctx.events,
                    ctx.workflow,
                    ctx.security,
                    ctx.http,
                    ctx.wasm,
                    ctx.rules,
                    ctx.sidecar,
                    ctx.ui
                ]) {
                    Object.freeze(__frozenTarget);
                }

                // Dynamic Global Model Proxy: Any capitalized identifier automatically resolves to a TableModel!
                // Works dynamically for ALL tables without static pre-declarations.
                Object.setPrototypeOf(globalThis, new Proxy(Object.prototype, {
                    has(target, prop) {
                        return (typeof prop === "string" && /^[A-Z][a-zA-Z0-9_]*$/.test(prop)) || (prop in target);
                    },
                    get(target, prop, receiver) {
                        if (typeof prop === "string" && /^[A-Z][a-zA-Z0-9_]*$/.test(prop) && !(prop in target)) {
                            return __getModel(prop);
                        }
                        return Reflect.get(target, prop, receiver);
                    }
                }));
                "#;
