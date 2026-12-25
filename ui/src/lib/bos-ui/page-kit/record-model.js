/**
 * Pure record logic of compiled pages (no Svelte runes, unit-tested with node:test).
 */
import {
  parseDecimal,
  compareDecimal,
  addDecimal,
  divDecimal,
  toDecimalString,
  isDecimalType,
  toWireDecimal,
  normalizeDecimalInput
} from "./decimal.js";

/** Page types that show many records at once. */
export const LIST_TYPES = new Set(["List", "ListPart", "Worksheet", "Board", "Timeline"]);

/** Every field control of the control table `C`, in document order. */
export function fieldControls(C) {
  return C.filter((c) => c.kind === "field" || c.kind === "cue").filter((c) => c.field);
}

/** Keys the user may write to the table: bound columns that are editable or primary keys for creation. */
export function writableKeys(C) {
  return [...new Set(fieldControls(C).filter((c) => c.field.binding === "column" && (c.field.editable || c.field.is_primary_key)).map((c) => c.field.key))];
}

/** All field and FlowField keys that must be fetched by a page (D01 / D02 / H05). */
export function extractPageLoadFields(META, C) {
  const pt = META?.page_type || META?.pageType;
  const isList = pt === "List" || pt === "Worksheet";
  const boundFieldKeys = (C || [])
    .filter((c) => {
      if (!c.field) return false;
      if (c.field.binding === "column") return true;
      if (c.field.binding === "flowField") {
        // H05: live SUM / aggregates off lists by default; kept for Card/FactBox
        if (isList && c.field.calculation === "sum" && !c.field.optInList) return false;
        return true;
      }
      return false;
    })
    .map((c) => c.field.key);
  return [...new Set(["_id", "_system_version", ...(META?.load_fields ?? boundFieldKeys)])];
}

/** Typed default value of a field for a new record. */
export function typedDefault(field) {
  const raw = field.default_value;
  if (raw === undefined || raw === null) return field.control === "checkbox" || field.control === "switch" ? false : null;
  if (field.control === "checkbox" || field.control === "switch") return raw === true || String(raw).toLowerCase() === "true";
  return raw;
}

/** True when every required editable column on the page has a value. Hidden parent-link keys are supplied at insert. */
export function listRowReady(C, row) {
  for (const c of fieldControls(C)) {
    if (c.field?.binding !== "column" || !c.field.required || c.field.editable === false) continue;
    const v = row?.[c.field.key] ?? (c.field.source ? row?.[c.field.source] : undefined);
    if (v === null || v === undefined || v === "") return false;
  }
  return true;
}

/** Initial record of a new entry: table defaults, then the page filters (links) on top. */
export function newRecordValues(C, filters = {}) {
  const rec = {};
  for (const c of fieldControls(C)) {
    if (c.field.binding !== "column") continue;
    if (!(c.field.key in rec)) rec[c.field.key] = typedDefault(c.field);
  }
  for (const [k, v] of Object.entries(filters ?? {})) rec[k] = v;
  return rec;
}

/** Initial page variables (declared defaults). */
export function initialVariables(META) {
  const vars = {};
  for (const v of META.variables ?? []) {
    let value = v.default_value ?? null;
    if (/^Boolean/i.test(v.data_type)) value = value === null ? false : String(value).toLowerCase() === "true";
    vars[v.name] = value;
  }
  return vars;
}

function same(a, b, isDecimal = false) {
  if (a === b) return true;
  if ((a === null || a === undefined || a === "") && (b === null || b === undefined || b === "")) return true;
  if (typeof a === "object" || typeof b === "object") return JSON.stringify(a) === JSON.stringify(b);
  if (isDecimal) {
    const x = parseDecimal(a);
    const y = parseDecimal(b);
    if (x && y) return compareDecimal(x, y) === 0;
  }
  return String(a) === String(b);
}

/** Record keys of bound columns whose BOS type is decimal (sent and compared as exact strings). */
export function decimalKeys(C) {
  return [...new Set(fieldControls(C).filter((c) => c.field.binding === "column" && isDecimalType(c.field.data_type)).map((c) => c.field.key))];
}

/**
 * Record value for text typed into a `number` control. Decimal types keep the exact typed
 * digits as a string; integer types become JS numbers as before.
 */
export function numberFieldValue(field, raw) {
  if (raw === "" || raw === null || raw === undefined) return null;
  if (isDecimalType(field?.data_type)) return normalizeDecimalInput(raw);
  const n = Number(raw);
  return Number.isNaN(n) ? raw : n;
}

/** Keys whose value differs between the loaded record and the edited one. */
export function changedKeys(original, current, keys, decKeys = []) {
  const dec = new Set(decKeys);
  return keys.filter((k) => !same(original?.[k], current?.[k], dec.has(k)));
}

function wireValue(k, v, dec) {
  if (v === "") return null;
  return dec.has(k) ? toWireDecimal(v) : v;
}

/** PATCH body: changed writable fields plus the optimistic-concurrency version. Decimal keys go out as strings. */
export function buildPatch(original, current, keys, decKeys = []) {
  const dec = new Set(decKeys);
  const body = {};
  for (const k of changedKeys(original, current, keys, decKeys)) body[k] = wireValue(k, current[k], dec);
  if (original && original._system_version !== undefined) body._system_version = original._system_version;
  return body;
}

/** POST body: every writable field that has a value. Decimal keys go out as strings. */
export function buildInsert(current, keys, decKeys = []) {
  const dec = new Set(decKeys);
  const body = {};
  for (const k of keys) {
    const v = current?.[k];
    if (v !== undefined && v !== null && v !== "") body[k] = wireValue(k, v, dec);
  }
  return body;
}

function snakeToCamel(name) {
  return String(name).replace(/_([a-z0-9])/g, (_, ch) => ch.toUpperCase());
}

/** Read a field from a record under authored, camelCase, or SQL names. */
function recordEntry(current, name) {
  if (!current || !name) return null;
  if (Object.prototype.hasOwnProperty.call(current, name)) return { key: name, value: current[name] };
  const snake = toSnakeCase(name);
  if (Object.prototype.hasOwnProperty.call(current, snake)) return { key: snake, value: current[snake] };
  const camel = snakeToCamel(snake);
  if (Object.prototype.hasOwnProperty.call(current, camel)) return { key: camel, value: current[camel] };
  return null;
}

/**
 * Parent-link / exact-filter values that a ListPart hides from the grid.
 * Operator objects contribute `$eq` only.
 */
export function linkInsertValues(filters = {}) {
  const out = {};
  for (const [k, v] of Object.entries(filters ?? {})) {
    if (!k || k.startsWith("_")) continue;
    let value = v;
    if (value && typeof value === "object" && !Array.isArray(value)) {
      if (!(Object.keys(value).length === 1 && Object.prototype.hasOwnProperty.call(value, "$eq"))) continue;
      value = value.$eq;
    }
    if (value === undefined || value === null || value === "") continue;
    out[k] = value;
  }
  return out;
}

/**
 * Keys written on insert: page writable columns, plus hidden parent-link fields
 * and primary-key fields the row already carries.
 */
export function insertKeys(keys, current, filters = {}, primaryKey = []) {
  const out = [...(keys ?? [])];
  const add = (name) => {
    const hit = recordEntry(current, name);
    const key = hit?.key ?? name;
    if (key && !out.includes(key)) out.push(key);
  };
  for (const k of Object.keys(linkInsertValues(filters))) add(k);
  for (const k of primaryKey ?? []) add(k);
  return out;
}

/** Insert payload for cards and list parts, including hidden parent-link / PK fields. */
export function insertRecord(current, keys, filters = {}, primaryKey = [], decKeys = []) {
  const linked = { ...(current ?? {}) };
  for (const [k, v] of Object.entries(linkInsertValues(filters))) {
    if (linked[k] === undefined || linked[k] === null || linked[k] === "") linked[k] = v;
  }
  return buildInsert(linked, insertKeys(keys, linked, filters, primaryKey), decKeys);
}

/** Exact-match entity filter from link values (`{ key: { $eq: value } }`), skipping unset values and preserving operator objects. */
export function exactFilter(values) {
  const filter = {};
  for (const [k, v] of Object.entries(values ?? {})) {
    if (v === undefined) continue;
    if (v === null) {
      filter[k] = null;
    } else if (typeof v === "object" && !Array.isArray(v) && Object.keys(v).some((op) => op.startsWith("$"))) {
      filter[k] = v;
    } else {
      filter[k] = { $eq: v };
    }
  }
  return filter;
}

function toSnakeCase(name) {
  return String(name)
    .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
    .replace(/([A-Z]+)([A-Z][a-z])/g, "$1_$2")
    .toLowerCase();
}

function splitAndClauses(dsl) {
  const parts = [];
  let cur = "";
  let quote = null;
  for (let i = 0; i < dsl.length; i++) {
    const ch = dsl[i];
    if (quote) {
      if (ch === quote && dsl[i - 1] !== "\\") quote = null;
      cur += ch;
    } else if (ch === '"' || ch === "'") {
      quote = ch;
      cur += ch;
    } else if (ch === "&" && dsl[i + 1] === "&") {
      if (cur.trim()) parts.push(cur.trim());
      cur = "";
      i++;
    } else {
      cur += ch;
    }
  }
  if (cur.trim()) parts.push(cur.trim());
  return parts;
}

function resolveDrillDownValue(rhs, rec) {
  const s = rhs.trim();
  if ((s.startsWith('"') && s.endsWith('"')) || (s.startsWith("'") && s.endsWith("'"))) {
    return s.slice(1, -1);
  }
  if (s === "true") return true;
  if (s === "false") return false;
  if (s === "null") return null;
  if (/^-?\d+(?:\.\d+)?$/.test(s)) return Number(s);
  if (s === "now()") return new Date().toISOString();
  if (s === "today()") return new Date().toISOString().slice(0, 10);
  const key = s.startsWith("rec.") ? s.slice(4) : s;
  if (rec && key in rec) return rec[key];
  const snake = toSnakeCase(key);
  if (rec && snake in rec) return rec[snake];
  return undefined;
}

const OP_MAP = {
  "==": "$eq",
  "!=": "$ne",
  ">=": "$gte",
  "<=": "$lte",
  ">": "$gt",
  "<": "$lt"
};

/** Evaluates a FlowField `filter_dsl` (e.g. `username == username && sessionState == "Active" && expiresAt > now()`) against a parent record, falling back to `primaryKey` when no DSL is present. */
export function evalDrillDownFilters(filterDsl, rec, primaryKey = []) {
  const filters = {};
  if (filterDsl) {
    for (const rawClause of splitAndClauses(filterDsl)) {
      const clause = rawClause.replace(/^\((.*)\)$/, "$1").trim();
      const m = clause.match(/^([A-Za-z_][A-Za-z0-9_]*)\s*(==|!=|>=|<=|>|<)\s*(.+)$/);
      if (!m) continue;
      const [, lhs, op, rhs] = m;
      const val = resolveDrillDownValue(rhs, rec);
      if (val === undefined) continue;
      const mongoOp = OP_MAP[op];
      if (val === null && op === "==") {
        filters[lhs] = null;
      } else if (mongoOp) {
        filters[lhs] = { ...(typeof filters[lhs] === "object" && filters[lhs] !== null ? filters[lhs] : {}), [mongoOp]: val };
      }
    }
  }
  if (Object.keys(filters).length === 0 && primaryKey && rec) {
    for (const k of primaryKey) {
      if (rec[k] !== undefined) filters[k] = rec[k];
    }
  }
  return filters;
}

/** Evaluates `[{ field, value: (rec, page) => any }]` link functions. */
export function evaluateLinks(links, rec, vars) {
  const out = {};
  for (const l of links ?? []) {
    try {
      out[l.field] = l.value(rec ?? {}, vars ?? {});
    } catch {
      out[l.field] = undefined;
    }
  }
  return out;
}

/** True when every link value is known (a part shows nothing until its parent record exists). */
export function linksComplete(values) {
  return Object.values(values).every((v) => v !== undefined && v !== null && v !== "");
}

/** Question of an unanswered `ctx.ui.confirm`, from a structured 409 or a codeunit error message. */
export function pendingConfirm(error) {
  if (!error) return null;
  if (error.code === "CONFIRM_REQUIRED" && error.confirm) return error.confirm;
  const m = /ConfirmRequired: (.+?)(?: \[stack:|$)/.exec(String(error.message ?? ""));
  return m ? m[1].trim() : null;
}

/** Maps a server toast (`ctx.ui`) to a bos-ui toast tone. */
export function toastTone(type) {
  switch (String(type ?? "").toLowerCase()) {
    case "success":
      return "success";
    case "warning":
      return "warning";
    case "error":
    case "danger":
      return "danger";
    default:
      return "info";
  }
}

/** Normalizes `ctx.ui` directives returned by a trigger. */
export function normalizeDirectives(list) {
  return (Array.isArray(list) ? list : []).filter((d) => d && typeof d.type === "string" && !d.pending);
}

function toSnake(s) {
  return String(s).replace(/([a-z0-9])([A-Z])/g, "$1_$2").toLowerCase();
}
function toCamel(s) {
  return String(s).replace(/_([a-z0-9])/g, (_, c) => c.toUpperCase());
}

/** Strip QuickJS / Rust stacks so operators see the business message only. */
export function sanitizeErrorMessage(raw) {
  let msg = String(raw ?? "").trim();
  msg = msg.replace(/\r/g, "");
  const stackBracket = msg.search(/\s*\[stack:/i);
  if (stackBracket >= 0) msg = msg.slice(0, stackBracket).trim();
  const stackIdx = msg.search(/\n\s*at\s+/);
  if (stackIdx >= 0) msg = msg.slice(0, stackIdx).trim();
  const biz = /Business logic exception in '[^']+'\s*(?:\([^)]*\))?:\s*/i.exec(msg);
  if (biz) msg = msg.slice(biz.index + biz[0].length).trim();
  msg = msg.replace(/^[A-Za-z_][\w.]*:\s*/g, (prefix) =>
    /\.(on|before|after)[A-Za-z]+/i.test(prefix) ? "" : prefix
  );
  return msg.trim() || String(raw ?? "Unknown error");
}

/** Classifies a save error for the page frame. */
export function classifySaveError(error) {
  const raw = String(error?.message ?? error ?? "");
  const msg = sanitizeErrorMessage(raw);
  if (error?.status === 409) return { kind: "conflict", message: msg };
  if (error?.status === 428) return { kind: "version", message: msg };

  const fields = {};
  if (error?.fieldErrors && typeof error.fieldErrors === "object") {
    for (const [k, v] of Object.entries(error.fieldErrors)) {
      const cleaned = sanitizeErrorMessage(v);
      fields[k] = cleaned;
      fields[toSnake(k)] = cleaned;
      fields[toCamel(k)] = cleaned;
    }
  }

  // Extract field mentions from business logic / tablelogic errors
  const m =
    /Field ['"]?(\w+)['"]? is required/i.exec(msg) ||
    /Validation Failed:\s*Field ['"]?(\w+)['"]?/i.exec(msg) ||
    /['"]?(\w+)['"]? cannot be blank/i.exec(msg) ||
    /column ['"]?(\w+)['"]? of relation/i.exec(msg) ||
    /\b([A-Za-z_]\w*)\b(?:\s+is required|\s+must be|\s+invalid)/i.exec(msg);
  if (m) {
    const rawKey = m[1];
    fields[rawKey] = msg;
    fields[toSnake(rawKey)] = msg;
    fields[toCamel(rawKey)] = msg;
  }

  if (Object.keys(fields).length) {
    return { kind: "fields", message: msg, fields };
  }
  return { kind: "error", message: msg };
}

/** Values of `data_caption_fields`, joined for the page header ("C1000 · Adatum"). */
export function dataCaption(META, rec) {
  return (META.data_caption_fields ?? [])
    .map((k) => rec?.[k])
    .filter((v) => v !== null && v !== undefined && v !== "")
    .join(" · ");
}

/** Required fields of `controls` that are still empty (wizard step / save validation). */
export function missingRequired(controls, rec, vars) {
  return controls
    .filter((c) => c.field?.required)
    .filter((c) => {
      const v = c.field.binding === "variable" ? vars?.[c.field.key] : rec?.[c.field.key];
      return v === null || v === undefined || v === "";
    })
    .map((c) => c.caption || c.name);
}

/**
 * Evaluates a SQL scalar check constraint (e.g. `("quantity" > 0)`) synchronously on the client.
 * Returns `null` when valid or unrecognized (letting PostgreSQL enforce complex rules), or an error message string.
 */
export function evaluateCheckConstraintExpr(raw, value, label = "Field") {
  if (!raw || value === null || value === undefined || value === "") return null;
  let expr = String(raw).trim();
  while (expr.startsWith("(") && expr.endsWith(")")) {
    let depth = 0;
    let balanced = true;
    for (let i = 0; i < expr.length - 1; i++) {
      if (expr[i] === "(") depth++;
      else if (expr[i] === ")") {
        depth--;
        if (depth === 0) {
          balanced = false;
          break;
        }
      }
    }
    if (!balanced) break;
    expr = expr.slice(1, -1).trim();
  }
  const m = /^"?[A-Za-z_][A-Za-z0-9_]*"?\s*(>=|<=|<>|!=|>|<|=)\s*(-?\d+(?:\.\d+)?|'[^']*'|TRUE|FALSE|true|false)$/.exec(expr);
  if (!m) return null;
  const [, op, rhsRaw] = m;
  let lhs = value;
  let rhs;
  if (rhsRaw.startsWith("'")) {
    rhs = rhsRaw.slice(1, -1);
    lhs = String(value);
  } else if (/^(true|false)$/i.test(rhsRaw)) {
    rhs = rhsRaw.toLowerCase() === "true";
    lhs = Boolean(value);
  } else {
    const x = parseDecimal(value);
    const y = parseDecimal(rhsRaw);
    if (!x || !y) return null;
    // Exact comparison mapped onto -1/0/1 so the operator switch below stays numeric.
    lhs = compareDecimal(x, y);
    rhs = 0;
  }
  let ok = true;
  switch (op) {
    case ">": ok = lhs > rhs; break;
    case ">=": ok = lhs >= rhs; break;
    case "<": ok = lhs < rhs; break;
    case "<=": ok = lhs <= rhs; break;
    case "=": ok = lhs === rhs; break;
    case "<>":
    case "!=": ok = lhs !== rhs; break;
  }
  return ok ? null : `${label} must satisfy ${expr.replace(/"/g, "")}`;
}

/** Exact -1/0/1 ordering of two decimal values; NaN when either side is not a number. */
function numericOrder(a, b) {
  const x = parseDecimal(a);
  const y = parseDecimal(b);
  return x && y ? compareDecimal(x, y) : NaN;
}

function matchesFlowFilter(row, filter) {
  if (!filter || typeof filter !== "object") return true;
  for (const [key, expected] of Object.entries(filter)) {
    const val = row?.[key];
    if (expected === null) {
      if (val !== null && val !== undefined && val !== "") return false;
    } else if (typeof expected === "object" && !Array.isArray(expected)) {
      if ("$eq" in expected && val != expected.$eq) return false;
      if ("$ne" in expected && val == expected.$ne) return false;
      if ("$gt" in expected && !(numericOrder(val, expected.$gt) > 0)) return false;
      if ("$gte" in expected && !(numericOrder(val, expected.$gte) >= 0)) return false;
      if ("$lt" in expected && !(numericOrder(val, expected.$lt) < 0)) return false;
      if ("$lte" in expected && !(numericOrder(val, expected.$lte) <= 0)) return false;
    } else if (val != expected) {
      return false;
    }
  }
  return true;
}

/**
 * Computes a FlowField aggregate (sum, count, avg, min, max, exist, lookup) client-side in 0 ms.
 *
 * @param {any[]} rows Child record rows (e.g. lines of a document or repeater)
 * @param {object} flowFieldDef FlowField definition from control/field metadata
 * @param {object} [parentRec] Optional parent record context for evaluating filter DSL
 * @returns {number|boolean|any} Aggregated scalar value
 */
export function computeFlowFieldDelta(rows, flowFieldDef, parentRec = null) {
  if (!Array.isArray(rows) || !flowFieldDef) return 0;

  const calc = String(
    flowFieldDef.calculation || flowFieldDef.func || flowFieldDef.method || ""
  ).toLowerCase();
  const col =
    flowFieldDef.flow_column ||
    flowFieldDef.target_column ||
    flowFieldDef.source_field ||
    flowFieldDef.field ||
    flowFieldDef.key ||
    "";
  const filterDsl = flowFieldDef.drill_down?.filter_dsl || flowFieldDef.filter_dsl || "";

  let filter = null;
  if (filterDsl && parentRec) {
    try {
      filter = evalDrillDownFilters(filterDsl, parentRec);
    } catch {}
  } else if (flowFieldDef.filter && typeof flowFieldDef.filter === "object") {
    filter = flowFieldDef.filter;
  }

  const matchingRows = filter ? rows.filter((r) => matchesFlowFilter(r, filter)) : rows;

  // Aggregates run on exact decimals. Rows from nodes that send NUMERIC as strings get a
  // string result; legacy numeric rows keep a number result.
  const values = [];
  let stringSource = false;
  for (const r of matchingRows) {
    const v = r?.[col];
    const d = parseDecimal(v);
    if (d) {
      values.push(d);
      if (typeof v === "string") stringSource = true;
    }
  }
  const out = (d) => {
    const s = toDecimalString(d);
    return stringSource ? s : Number(s);
  };
  const zero = { int: 0n, scale: 0 };

  switch (calc) {
    case "count":
      return matchingRows.length;
    case "exist":
      return matchingRows.length > 0;
    case "sum":
      return out(values.reduce(addDecimal, zero));
    case "average":
    case "avg": {
      if (values.length === 0) return out(zero);
      return out(divDecimal(values.reduce(addDecimal, zero), { int: BigInt(values.length), scale: 0 }));
    }
    case "min":
      return out(values.reduce((m, d) => (m === null || compareDecimal(d, m) < 0 ? d : m), null) ?? zero);
    case "max":
      return out(values.reduce((m, d) => (m === null || compareDecimal(d, m) > 0 ? d : m), null) ?? zero);
    case "lookup": {
      return matchingRows.length > 0 ? (matchingRows[0]?.[col] ?? null) : null;
    }
    default:
      return 0;
  }
}
