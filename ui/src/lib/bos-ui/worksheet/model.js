/**
 * Pure worksheet rules shared by the grid and by tests.
 * A worksheet is a high-speed record grid: one row is one record, one column is one field.
 * Handles type coercion, keyboard QuickEntry navigation, 2D range selection,
 * Excel TSV/CSV clipboard parsing/serialization, series fill extrapolation,
 * AG Grid-style distinct value extraction, semantic formatting, and BOS IR conversion.
 */

import { evaluateMath } from "../input/evaluator.js";
import { evaluateDateFormula, formatISODate, parseISODate } from "../date-picker/evaluator.js";
import { formatDecimal } from "../page-kit/decimal.js";
import { formatDate, formatDateTime } from "../page-kit/format.js";

export const NEW_ROW_KEY = "__bos_new__";

/**
 * Maps BOS and SQL data types to worksheet cell editors.
 * @param {string} dataType
 * @returns {"checkbox" | "date" | "dateTime" | "number" | "text"}
 */
export function editorForType(dataType) {
  const base = String(dataType || "").replace(/\(.*\)/, "").trim().toLowerCase();
  if (base === "boolean" || base === "bool") return "checkbox";
  if (base === "datetime" || base === "timestamp") return "dateTime";
  if (base === "date") return "date";
  if (base === "integer" || base === "bigint" || base === "decimal" || base === "number") return "number";
  return "text";
}

/**
 * Extracts precision from Decimal(p, s) data types.
 * @param {string} dataType
 * @returns {number | undefined}
 */
export function decimalsOf(dataType) {
  const match = /decimal\s*\(\s*\d+\s*,\s*(\d+)\s*\)/i.exec(String(dataType || ""));
  if (match) return Number(match[1]);
  const base = String(dataType || "").replace(/\(.*\)/, "").trim().toLowerCase();
  if (base === "integer" || base === "bigint") return 0;
  return undefined;
}

/**
 * camelCase / PascalCase → snake_case for physical row keys from `/api/entities`.
 * @param {string} name
 */
export function fieldToRowKey(name) {
  return String(name || "")
    .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
    .replace(/([A-Z]+)([A-Z][a-z])/g, "$1_$2")
    .toLowerCase();
}

/**
 * Build sheet columns from a BOS table field list.
 * Primary keys, FlowFields, and computed fields stay locked.
 * Column `key` matches API row keys (snake_case) so multi-word fields render.
 * @param {Array<Record<string, any>>} fields
 */
export function columnsFromFields(fields) {
  return (fields || [])
    .filter((field) => field && field.visible !== false)
    .map((field) => {
      const lk = field.lookup || (field.relation ? {
        sql_table: field.relation.split(".")[0].toLowerCase(),
        sql_field: field.relation.split(".")[1] || "id",
        display_fields: [field.relation.split(".")[1] || "id"]
      } : undefined);
      const editor = lk ? "lookup" : editorForType(field.dataType);
      const locked = Boolean(field.isPrimaryKey || field.flowField || field.computed || field.editable === false);
      const authored = field.name;
      const rowKey = field.sqlName || field.sql_name || fieldToRowKey(authored);
      return {
        key: rowKey,
        fieldName: authored,
        label: field.caption || authored,
        editor,
        editable: !locked,
        quickEntry: !locked,
        lookup: lk,
        valueKey: lk?.sql_field,
        labelKey: lk?.display_fields?.[0] || lk?.sql_field,
        total: field.total || (editor === "number" ? "sum" : undefined),
        decimals: editor === "number" ? decimalsOf(field.dataType) : undefined,
        width: editor === "checkbox" ? 96 : editor === "dateTime" ? 175 : 160,
        hint: field.flowField || field.computed ? "Calculated" : ""
      };
    });
}

/**
 * Converts BOS Page IR control definitions (from bosc-codegen-svelte / Repeater)
 * into Worksheet column descriptors with rich semantic controls.
 * @param {Array<Record<string, any>>} irColumns
 */
export function columnsFromIr(irColumns) {
  if (!Array.isArray(irColumns)) return [];
  return irColumns.map((c) => {
    // If it's already a formatted worksheet column, preserve it
    if (!c.field && c.key) return c;

    const f = c.field || {};
    const key = f.key || c.name || "";
    const fieldName = f.source || c.name || key;
    const label = c.caption || f.source || c.name || key;
    const lookup = f.lookup || c.lookup || (f.relation ? {
      sql_table: f.relation.split(".")[0].toLowerCase(),
      sql_field: f.relation.split(".")[1] || "id",
      display_fields: [f.relation.split(".")[1] || "id"]
    } : c.relation ? {
      sql_table: c.relation.split(".")[0].toLowerCase(),
      sql_field: c.relation.split(".")[1] || "id",
      display_fields: [c.relation.split(".")[1] || "id"]
    } : undefined);
    const editor = (f.control === "lookup" || lookup) ? "lookup" : (f.control || editorForType(f.data_type || ""));
    const locked = f.editable === false;
    const decimals = Array.isArray(f.decimals)
      ? f.decimals[0]
      : typeof f.decimals === "number"
      ? f.decimals
      : decimalsOf(f.data_type || "");
    const valueKey = lookup?.sql_field || undefined;
    const labelKey = lookup?.display_fields?.find((k) => k !== lookup.sql_field) ?? lookup?.sql_field ?? undefined;
    const lookupColumns = (lookup?.display_fields ?? []).map((k, i) => ({
      key: k,
      label: k.replace(/_/g, " "),
      primary: i === 0,
      mono: i === 0
    }));

    return {
      key,
      fieldName,
      label,
      editor,
      editable: !locked,
      quickEntry: f.quick_entry !== false && !locked,
      required: Boolean(f.required),
      isPrimaryKey: Boolean(f.is_primary_key),
      unique: Boolean(f.unique),
      min: f.min,
      max: f.max,
      minLength: f.min_length,
      maxLength: f.max_length,
      decimals,
      options: (f.options || []).map((o) => ({
        value: typeof o === "object" ? o.value : o,
        label: typeof o === "object" ? (o.label || o.caption || o.value) : o
      })),
      lookup,
      valueKey,
      labelKey,
      lookupColumns,
      total: f.total || c.total || c.properties?.total || (editor === "number" ? "sum" : undefined),
      width: c.width || (editor === "checkbox" ? 80 : editor === "date" ? 140 : editor === "dateTime" ? 175 : 160),
      hint: f.flow_field || f.computed ? "Calculated" : ""
    };
  });
}

/**
 * Returns color tone for status pill rendering.
 * @param {unknown} value
 * @returns {"success" | "warning" | "danger" | "info" | null}
 */
export function getStatusTone(value) {
  if (value == null || value === "") return null;
  const str = String(value).trim().toLowerCase();
  if (["active", "enabled", "open", "posted", "success", "approved", "completed", "paid", "true", "yes"].includes(str)) return "success";
  if (["pending", "draft", "in review", "in progress", "waiting", "warning", "attention", "medium", "low"].includes(str)) return "warning";
  if (["locked", "lockedout", "disabled", "rejected", "failed", "error", "cancelled", "blocked", "false", "no", "high", "critical"].includes(str)) return "danger";
  if (["internal", "external", "info"].includes(str)) return "info";
  return null;
}

/**
 * Checks whether a column should render as a semantic status badge pill.
 * @param {Record<string, any>} column
 */
export function isBadgeColumn(column) {
  if (!column) return false;
  if (column.badge === true) return true;
  if (column.badge === false) return false;
  const key = String(column.key || column.fieldName || "").toLowerCase();
  if (["id", "username", "user_name", "name", "email", "code", "no", "number"].includes(key) || key.endsWith("_id") || key.endsWith("_no")) {
    return false;
  }
  if (key === "status" || key.endsWith("_status") || key === "state" || key.endsWith("_state") || key === "stage") return true;
  if (column.editor === "select" && (key === "type" || key === "user_type" || key === "priority")) return true;
  return false;
}

/**
 * Calculates a sensible minimum/default width for a column so headers and contents don't clip.
 * @param {Record<string, any>} column
 * @returns {number}
 */
export function defaultColumnWidth(column) {
  if (!column) return 148;
  const labelLen = String(column.label || column.key || "").length;
  const minFromLabel = Math.max(96, Math.round(labelLen * 9.5 + 44));
  if (column.editor === "checkbox") return Math.max(80, minFromLabel);
  if (column.editor === "date") return Math.max(130, minFromLabel);
  if (column.editor === "dateTime") return Math.max(180, minFromLabel);
  if (column.editor === "number") return Math.max(120, minFromLabel);
  const key = String(column.key || "").toLowerCase();
  if (key.includes("name") || key.includes("desc") || key.includes("title")) return Math.max(220, minFromLabel);
  if (key.includes("email")) return Math.max(200, minFromLabel);
  return Math.max(148, minFromLabel);
}

/**
 * Formats a raw cell value for display based on editor type, dates, and precision.
 * @param {Record<string, any>} column
 * @param {unknown} raw
 */
export function displayCell(column, raw) {
  if (raw == null || raw === "") return "";
  if (column?.editor === "checkbox") return raw ? "Yes" : "No";

  // Date and DateTime formatting
  if (column?.editor === "dateTime" || (typeof raw === "string" && /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}/.test(raw))) {
    return formatDateTime(raw);
  }
  if (column?.editor === "date" || (typeof raw === "string" && /^\d{4}-\d{2}-\d{2}$/.test(raw))) {
    return formatDate(raw);
  }

  // Select / Lookup
  if (column?.editor === "select" || column?.editor === "lookup") {
    const match = (column.options || []).find((option) => String(option.value) === String(raw));
    if (!match?.label) return String(raw);
    return match.label;
  }

  // Number / Decimal
  if (column?.editor === "number") return formatNumber(raw, column.decimals);

  return String(raw);
}

/**
 * Formats numbers using exact decimal formatting.
 * @param {unknown} value
 * @param {number | undefined} decimals
 */
export function formatNumber(value, decimals) {
  if (value === null || value === undefined || value === "") return "";
  if (decimals == null) {
    return formatDecimal(value, 0, 6, ",");
  }
  return formatDecimal(value, decimals, decimals, ",");
}

/**
 * Pocket-calculator math and date shorthands.
 * Supports '=1200 * 1.18', '50*12', 't' (today), 'w' (workDate), and 'cm' (closing month).
 * @param {Record<string, any>} column
 * @param {unknown} raw
 * @param {string} [workDate=""]
 * @returns {{ value: unknown, error: string }}
 */
export function coerceCell(column, raw, workDate = "") {
  if (column?.editor === "checkbox") {
    if (typeof raw === "boolean") return { value: raw, error: "" };
    const text = String(raw ?? "").trim().toLowerCase();
    if (["1", "true", "yes", "y"].includes(text)) return { value: true, error: "" };
    if (["0", "false", "no", "n", ""].includes(text)) return { value: false, error: "" };
    return { value: raw, error: "Enter yes or no" };
  }
  if (column?.editor === "date" || column?.editor === "dateTime") {
    const text = raw == null ? "" : String(raw).trim();
    if (!text) return { value: "", error: "" };
    const result = evaluateDateFormula(text, parseISODate(workDate) || new Date());
    const iso = result ? formatISODate(result.date) : "";
    if (!iso) return { value: text, error: "Enter a date" };
    return { value: result.isClosing ? `C${iso}` : iso, error: "" };
  }
  if (column?.editor === "number") {
    if (raw === "" || raw == null) return { value: "", error: "" };
    const rawClean = String(raw).replace(/,/g, "").replace(/^=/, "");
    const evaluated = evaluateMath(rawClean);
    if (evaluated == null || Number.isNaN(evaluated)) return { value: raw, error: "Enter a number" };
    return { value: evaluated, error: "" };
  }
  if (column?.editor === "select" || column?.editor === "lookup") {
    const text = raw == null ? "" : String(raw).trim();
    if (!text) return { value: "", error: "" };
    const options = column.options || [];
    const match = options.find((option) => String(option.value) === text || String(option.label).toLowerCase() === text.toLowerCase());
    if (options.length && !match) return { value: text, error: "Choose a value from the list" };
    return { value: match ? match.value : text, error: "" };
  }
  return { value: raw == null ? "" : String(raw), error: "" };
}

/**
 * @param {Record<string, any>} column
 * @param {Record<string, any> | null} row
 */
export function columnLocked(column, row) {
  if (!column) return true;
  const flag = column.editable;
  if (typeof flag === "function") return flag(row) === false;
  return flag === false;
}

/**
 * @param {Record<string, any>} column
 * @param {unknown} value
 * @param {Record<string, any> | null} row
 */
export function checkCell(column, value, row) {
  if (typeof column?.validate === "function") {
    const message = column.validate(value, row);
    if (message) return String(message);
  }
  return "";
}

/**
 * Letters typed quickly belong to one search. A pause starts a new search.
 * @param {string} previous
 * @param {string} char
 * @param {number} elapsedMs
 * @param {number} [windowMs=800]
 */
export function nextTypeQuery(previous, char, elapsedMs, windowMs = 800) {
  if (!previous || elapsedMs > windowMs) return char;
  return `${previous}${char}`;
}

/**
 * First option whose label or value starts with the typed text.
 * @param {Array<{ value?: unknown, label?: unknown }> | undefined} options
 * @param {string} query
 */
export function matchOption(options, query) {
  const needle = String(query || "").trim().toLowerCase();
  if (!needle) return "";
  const list = options || [];
  const hit = list.find((option) => String(option.label ?? option.value ?? "").toLowerCase().startsWith(needle))
    || list.find((option) => String(option.value ?? "").toLowerCase().startsWith(needle));
  return hit ? String(hit.value) : "";
}

/**
 * @param {Array<Record<string, any>>} columns
 * @param {number} index
 * @param {number} step
 * @param {"any" | "entry"} mode
 * @param {((column: Record<string, any>) => boolean) | undefined} open
 */
export function stepColumn(columns, index, step, mode, open) {
  let cursor = index;
  for (let guard = 0; guard < columns.length; guard += 1) {
    cursor += step;
    if (cursor < 0 || cursor >= columns.length) return null;
    const column = columns[cursor];
    if (mode === "any") return cursor;
    const allowed = typeof open === "function" ? open(column) : column.editable !== false && column.quickEntry !== false;
    if (allowed) return cursor;
  }
  return null;
}

/**
 * Enter walks Quick Entry fields. Tab walks every column.
 * @param {Array<Record<string, any>>} columns
 * @param {number} row
 * @param {number} col
 * @param {number} rowCount
 * @param {number} step
 * @param {"any" | "entry"} mode
 * @param {((column: Record<string, any>) => boolean) | undefined} [open]
 */
export function moveCell(columns, row, col, rowCount, step, mode, open) {
  const nextCol = stepColumn(columns, col, step, mode, open);
  if (nextCol != null) return { row, col: nextCol };
  const eligible = columns
    .map((column, index) => ({ column, index }))
    .filter(({ column }) => mode === "any" || (typeof open === "function" ? open(column) : column.editable !== false && column.quickEntry !== false));
  if (!eligible.length || rowCount <= 0) return { row, col };
  const nextRow = row + (step > 0 ? 1 : -1);
  if (nextRow < 0 || nextRow >= rowCount) return { row, col };
  const wrapped = step > 0 ? eligible[0].index : eligible[eligible.length - 1].index;
  return { row: nextRow, col: wrapped };
}

/**
 * Normalizes two cell points into a rectangular bounding range.
 * @param {{ row: number, col: number }} a
 * @param {{ row: number, col: number }} b
 */
export function normalizeRange(a, b) {
  return {
    r1: Math.min(a.row, b.row),
    r2: Math.max(a.row, b.row),
    c1: Math.min(a.col, b.col),
    c2: Math.max(a.col, b.col)
  };
}

/**
 * @param {{ r1: number, r2: number, c1: number, c2: number }} range
 * @param {number} row
 * @param {number} col
 */
export function inRange(range, row, col) {
  return row >= range.r1 && row <= range.r2 && col >= range.c1 && col <= range.c2;
}

/**
 * Computes live aggregation statistics for a selected cell matrix.
 * @param {unknown[][]} matrix
 */
export function selectionStats(matrix) {
  const numbers = [];
  let count = 0;
  for (const line of matrix || []) {
    for (const value of line || []) {
      count += 1;
      if (value === "" || value == null || typeof value === "boolean") continue;
      const number = typeof value === "number" ? value : Number(String(value).replace(/,/g, ""));
      if (Number.isFinite(number) && String(value).trim() !== "") numbers.push(number);
    }
  }
  const sum = numbers.reduce((total, value) => total + value, 0);
  return {
    count,
    numeric: numbers.length,
    sum,
    average: numbers.length ? sum / numbers.length : null,
    min: numbers.length ? Math.min(...numbers) : null,
    max: numbers.length ? Math.max(...numbers) : null
  };
}

/**
 * Formats a matrix into Tab-Separated Values for clipboard.
 * @param {unknown[][]} matrix
 */
export function toTsv(matrix) {
  return (matrix || [])
    .map((line) => line.map((value) => (value == null ? "" : String(value))).join("\t"))
    .join("\n");
}

/**
 * Parses Tab-Separated Values from clipboard.
 * @param {string} text
 */
export function parseTsv(text) {
  const source = String(text || "").replace(/\r\n/g, "\n").replace(/\n$/, "");
  if (!source) return [];
  return source.split("\n").map((line) => line.split("\t"));
}

/**
 * Plans paste operations over the grid, skipping locked columns.
 * @param {number} rowCount
 * @param {Array<Record<string, any>>} columns
 * @param {{ row: number, col: number }} anchor
 * @param {unknown[][]} matrix
 */
export function pastePlan(rowCount, columns, anchor, matrix) {
  const plans = [];
  for (let r = 0; r < matrix.length; r += 1) {
    const rowIndex = anchor.row + r;
    if (rowIndex < 0 || rowIndex >= rowCount) break;
    for (let c = 0; c < matrix[r].length; c += 1) {
      const colIndex = anchor.col + c;
      if (colIndex < 0 || colIndex >= columns.length) break;
      const column = columns[colIndex];
      if (column.editable === false) continue;
      plans.push({ rowIndex, colIndex, key: column.key, raw: matrix[r][c] });
    }
  }
  return plans;
}

/**
 * Extends a series for drag-fill handle.
 * One number copies. Two or more numbers continue the linear step. Text copies.
 * @param {unknown[]} columnValues
 * @param {number} extra
 */
export function extendFill(columnValues, extra) {
  if (extra <= 0 || !columnValues.length) return [];
  const numbers = columnValues.map((value) => (typeof value === "number" ? value : Number(value)));
  const numeric = columnValues.length >= 2 && numbers.every((value) => Number.isFinite(value));
  if (numeric) {
    const delta = numbers[numbers.length - 1] - numbers[numbers.length - 2];
    let last = numbers[numbers.length - 1];
    return Array.from({ length: extra }, () => {
      last += delta;
      return last;
    });
  }
  const last = columnValues[columnValues.length - 1];
  return Array.from({ length: extra }, () => last);
}

/**
 * Extracts distinct unique values and occurrences for Excel-style checklist filtering.
 * @param {Array<Record<string, any>>} rows
 * @param {Record<string, any>} column
 * @returns {Array<{ value: unknown, label: string, count: number }>}
 */
export function distinctColumnValues(rows, column) {
  if (!Array.isArray(rows) || !column) return [];
  const counts = new Map();
  for (const row of rows) {
    const raw = row?.[column.key] ?? (column.fieldName ? row?.[column.fieldName] : undefined);
    const label = displayCell(column, raw) || "(Blanks)";
    const current = counts.get(label) || { value: raw ?? "", label, count: 0 };
    current.count += 1;
    counts.set(label, current);
  }
  return Array.from(counts.values()).sort((a, b) => {
    if (a.label === "(Blanks)") return 1;
    if (b.label === "(Blanks)") return -1;
    return a.label.localeCompare(b.label, undefined, { numeric: true, sensitivity: "base" });
  });
}

/**
 * Estimates ideal column width based on header length and content sample.
 * @param {Array<Record<string, any>>} rows
 * @param {Record<string, any>} column
 * @param {number} [maxWidth=400]
 * @param {number} [minWidth=80]
 */
export function autosizeColumnWidth(rows, column, maxWidth = 400, minWidth = 80) {
  // Gracefully handle inverted arguments (column, rows)
  if (rows && !Array.isArray(rows) && column && Array.isArray(column)) {
    const temp = rows;
    rows = column;
    column = temp;
  }
  if (!column) return 148;
  const headerLen = String(column.label || column.key || "").length;
  let maxLen = headerLen;
  const sample = Array.isArray(rows) ? rows.slice(0, 50) : [];
  for (const row of sample) {
    const raw = row?.[column.key] ?? (column.fieldName ? row?.[column.fieldName] : undefined);
    const text = displayCell(column, raw);
    if (text.length > maxLen) maxLen = text.length;
  }
  // Approximate width: 8.5px per character + 36px padding/icons
  const estimated = Math.round(maxLen * 8.5 + 36);
  return Math.max(minWidth, Math.min(maxWidth, estimated));
}

/**
 * Matches a row against current search query, column filters, and Excel checklist filters.
 * @param {Record<string, any>} row
 * @param {Array<Record<string, any>>} columns
 * @param {Record<string, string>} filters
 * @param {string} query
 * @param {Record<string, string[]>} [checklistFilters={}]
 */
export function rowMatches(row, columns, filters, query, checklistFilters = {}) {
  const needle = String(query || "").trim().toLowerCase();
  if (needle) {
    const hit = columns.some((column) => {
      const raw = row?.[column.key] ?? (column.fieldName ? row?.[column.fieldName] : undefined);
      return displayCell(column, raw).toLowerCase().includes(needle);
    });
    if (!hit) return false;
  }

  // Value checklist filters (Excel parity)
  for (const [colKey, allowedLabels] of Object.entries(checklistFilters || {})) {
    if (!Array.isArray(allowedLabels) || allowedLabels.length === 0) continue;
    const column = columns.find((c) => c.key === colKey);
    if (!column) continue;
    const raw = row?.[column.key] ?? (column.fieldName ? row?.[column.fieldName] : undefined);
    const label = displayCell(column, raw) || "(Blanks)";
    if (!allowedLabels.includes(label)) return false;
  }

  // Condition filters
  for (const column of columns) {
    const filter = String(filters?.[column.key] || "").trim();
    if (!filter) continue;
    const raw = row?.[column.key] ?? (column.fieldName ? row?.[column.fieldName] : undefined);
    if (!cellMatchesFilter(displayCell(column, raw), raw, filter)) return false;
  }
  return true;
}

/**
 * Business Central filter words: =exact, <>not, 10..20, >10, A*, and A|B.
 * @param {unknown} shown
 * @param {unknown} raw
 * @param {string} expression
 */
export function cellMatchesFilter(shown, raw, expression) {
  const expr = String(expression || "").trim();
  if (!expr) return true;
  if (expr.includes("|")) return expr.split("|").some((part) => cellMatchesFilter(shown, raw, part.trim()));
  const text = shown == null ? "" : String(shown);
  const lower = text.toLowerCase();
  if (expr.startsWith("<>") || expr.startsWith("!=")) return lower !== expr.slice(2).trim().toLowerCase();
  if (expr.startsWith("=")) return lower === expr.slice(1).trim().toLowerCase();
  if (expr.includes("..")) {
    const [start, end] = expr.split("..");
    return inFilterRange(raw, text, start.trim(), end.trim());
  }
  if (expr.includes("*") || expr.includes("?")) {
    const pattern = `^${expr.toLowerCase().replace(/[.+^${}()|[\]\\*?]/g, "\\$&").replace(/\\\*/g, ".*").replace(/\\\?/g, ".")}$`;
    return new RegExp(pattern, "i").test(text);
  }
  const operator = /^(>=|<=|>|<)/.exec(expr);
  if (operator) return compareFilterOp(raw, text, operator[1], expr.slice(operator[1].length).trim());
  return lower.includes(expr.toLowerCase());
}

/**
 * @param {unknown} raw
 * @param {string} shown
 */
function filterComparable(raw, shown) {
  if (typeof raw === "number" && Number.isFinite(raw)) return raw;
  const trimmed = String(shown ?? "").trim().replace(/,/g, "");
  if (trimmed !== "" && /^-?\d+(\.\d+)?$/.test(trimmed)) return Number(trimmed);
  return String(shown ?? "").toLowerCase();
}

/**
 * @param {unknown} raw
 * @param {string} shown
 * @param {string} start
 * @param {string} end
 */
function inFilterRange(raw, shown, start, end) {
  const value = filterComparable(raw, shown);
  if (start !== "" && value < filterComparable(start, start)) return false;
  if (end !== "" && value > filterComparable(end, end)) return false;
  return true;
}

/**
 * @param {unknown} raw
 * @param {string} shown
 * @param {string} operator
 * @param {string} bound
 */
function compareFilterOp(raw, shown, operator, bound) {
  const value = filterComparable(raw, shown);
  const other = filterComparable(bound, bound);
  if (operator === ">") return value > other;
  if (operator === ">=") return value >= other;
  if (operator === "<") return value < other;
  return value <= other;
}

/**
 * Validation check for cell value.
 * @param {Record<string, any>} column
 * @param {unknown} value
 * @param {Record<string, any> | null} row
 */
export function fieldProblem(column, value, row) {
  if (!column) return "";
  if (column.required && column.editable !== false && (value === "" || value == null)) return `${column.label || "This field"} is required`;
  if (typeof column.attention === "function") {
    const message = column.attention(value, row);
    if (message) return String(message);
  }
  if (typeof column.validate === "function") {
    const message = column.validate(value, row);
    if (message) return String(message);
  }
  return "";
}

/**
 * Collects problems across all fields in a row.
 * @param {Record<string, any>} row
 * @param {Array<Record<string, any>>} columns
 */
export function fieldProblems(row, columns) {
  const problems = [];
  for (const column of columns || []) {
    const val = row?.[column.key] ?? (column.fieldName ? row?.[column.fieldName] : undefined);
    const message = fieldProblem(column, val, row);
    if (message) problems.push({ key: column.key, label: column.label || column.key, message });
  }
  return problems;
}

/**
 * Detects duplicate primary keys (composite or single) and unique column collisions across rows.
 * @param {Array<Record<string, any>>} rows
 * @param {Array<Record<string, any>>} columns
 * @param {string[]} [primaryKeys]
 * @param {string} [rowKey]
 * @returns {Map<string, Array<{ key: string, label: string, message: string }>>}
 */
export function duplicateKeyProblems(rows, columns, primaryKeys = [], rowKey = "_id") {
  const map = new Map();
  const cols = columns || [];
  const pkKeys = Array.isArray(primaryKeys) && primaryKeys.length > 0
    ? primaryKeys.filter(Boolean)
    : cols.filter((c) => c.isPrimaryKey).map((c) => c.key);

  const pushProblem = (id, key, label, message) => {
    if (id == null || id === "") return;
    const k = String(id);
    if (!map.has(k)) map.set(k, []);
    map.get(k).push({ key, label, message });
  };

  const readField = (row, k) => {
    if (!row) return undefined;
    if (row[k] !== undefined) return row[k];
    const col = cols.find((c) => c.key === k || c.fieldName === k);
    return col ? (row[col.key] ?? (col.fieldName ? row[col.fieldName] : undefined)) : undefined;
  };

  if (pkKeys.length > 0) {
    const seen = new Map();
    for (const row of rows || []) {
      const id = row?.[rowKey] ?? row?._id;
      if (id == null || id === "") continue;
      const vals = pkKeys.map((k) => readField(row, k));
      if (vals.some((v) => v === null || v === undefined || v === "")) continue;
      const sig = JSON.stringify(vals.map((v) => String(v)));
      if (!seen.has(sig)) seen.set(sig, []);
      seen.get(sig).push({ id, vals });
    }
    for (const [, dups] of seen.entries()) {
      if (dups.length <= 1) continue;
      const pkCols = pkKeys.map((k) => cols.find((c) => c.key === k || c.fieldName === k));
      const pkLabel = pkCols.map((c, i) => c?.label || pkKeys[i]).join(" + ");
      const valText = dups[0].vals.join(", ");
      const msg = `Duplicate ${pkLabel}: (${valText}) already exists`;
      for (const dup of dups) {
        for (let i = 0; i < pkKeys.length; i++) {
          const c = pkCols[i];
          pushProblem(dup.id, c?.key || pkKeys[i], c?.label || pkKeys[i], msg);
        }
      }
    }
  }

  for (const col of cols) {
    if (!col.unique || pkKeys.includes(col.key)) continue;
    const seen = new Map();
    for (const row of rows || []) {
      const id = row?.[rowKey] ?? row?._id;
      if (id == null || id === "") continue;
      const val = readField(row, col.key);
      if (val === null || val === undefined || val === "") continue;
      const sig = String(val);
      if (!seen.has(sig)) seen.set(sig, []);
      seen.get(sig).push(id);
    }
    for (const [val, ids] of seen.entries()) {
      if (ids.length <= 1) continue;
      const msg = `Duplicate ${col.label || col.key}: "${val}" already exists`;
      for (const id of ids) pushProblem(id, col.key, col.label || col.key, msg);
    }
  }

  return map;
}

/**
 * Applies clerk personalization: reordering, hiding, and Quick Entry overrides.
 * @param {Array<Record<string, any>>} columns
 * @param {{ order?: string[], hidden?: string[], quickEntry?: Record<string, boolean> } | null} layout
 */
export function applyColumnLayout(columns, layout) {
  const source = columns || [];
  const hidden = new Set(layout?.hidden || []);
  const order = Array.isArray(layout?.order) ? layout.order : [];
  const quick = layout?.quickEntry || {};
  const byKey = new Map(source.map((column) => [column.key, column]));
  const ordered = [];
  for (const key of order) {
    const column = byKey.get(key);
    if (!column) continue;
    ordered.push(column);
    byKey.delete(key);
  }
  for (const column of byKey.values()) ordered.push(column);
  return ordered
    .filter((column) => column.keepVisible || !hidden.has(column.key))
    .map((column) => (quick[column.key] == null ? column : { ...column, quickEntry: Boolean(quick[column.key]) }));
}

/**
 * @param {Array<Record<string, any>>} columns
 * @param {{ hidden?: string[] } | null} layout
 */
export function hiddenSharedNote(columns, layout) {
  const hidden = new Set(layout?.hidden || []);
  const shared = (columns || []).filter((column) => column.sharedAcrossRows && !column.keepVisible && hidden.has(column.key));
  if (!shared.length) return "";
  const names = shared.map((column) => column.label || column.key).join(", ");
  return `${names} is hidden. Every line uses the same value.`;
}

/**
 * @param {number} viewportHeight
 * @param {number} rowHeight
 */
export function pageStep(viewportHeight, rowHeight) {
  const row = Number(rowHeight) || 32;
  return Math.max(1, Math.floor((Number(viewportHeight) || 0) / row) - 1);
}

/**
 * Scroll offset that brings a column into view to the right of frozen panes.
 * @param {number} scrollLeft
 * @param {number} clientWidth
 * @param {number} columnLeft
 * @param {number} columnWidth
 * @param {number} frozenWidth
 * @param {number} [pad=8]
 */
export function revealColumnScroll(scrollLeft, clientWidth, columnLeft, columnWidth, frozenWidth, pad = 8) {
  const view = Math.max(0, Number(clientWidth) || 0);
  const frozen = Math.max(0, Math.min(view, Number(frozenWidth) || 0));
  const left = Number(columnLeft) || 0;
  const width = Math.max(0, Number(columnWidth) || 0);
  const gap = Math.max(0, Number(pad) || 0);
  const right = left + width;
  const room = view - frozen;
  let next = Number(scrollLeft) || 0;
  if (width + gap <= room) {
    if (right + gap > next + view) next = right + gap - view;
    if (left < next + frozen) next = left - frozen;
  } else if (left < next + frozen || right > next + view) {
    next = left - frozen;
  }
  return Math.max(0, next);
}

/**
 * Compares two rows on a specific column for sorting.
 * @param {Record<string, any>} left
 * @param {Record<string, any>} right
 * @param {Record<string, any>} column
 * @param {"asc" | "desc"} direction
 */
export function compareCells(left, right, column, direction) {
  const sign = direction === "desc" ? -1 : 1;
  const a = left?.[column.key] ?? (column.fieldName ? left?.[column.fieldName] : undefined);
  const b = right?.[column.key] ?? (column.fieldName ? right?.[column.fieldName] : undefined);
  if (column.editor === "number") {
    const an = a === "" || a == null ? Number.NEGATIVE_INFINITY : Number(a);
    const bn = b === "" || b == null ? Number.NEGATIVE_INFINITY : Number(b);
    return (an - bn) * sign;
  }
  return String(a ?? "").localeCompare(String(b ?? ""), undefined, { numeric: true, sensitivity: "base" }) * sign;
}

/**
 * Compares two rows across multiple hierarchical sort rules.
 * @param {Record<string, any>} left
 * @param {Record<string, any>} right
 * @param {Array<Record<string, any>>} columns
 * @param {Array<{ key: string, dir: "asc" | "desc" }>} sortRules
 */
export function multiColumnCompare(left, right, columns, sortRules) {
  if (!Array.isArray(sortRules) || sortRules.length === 0) return 0;
  for (const rule of sortRules) {
    const col = columns.find((c) => c.key === rule.key);
    if (!col) continue;
    const res = compareCells(left, right, col, rule.dir);
    if (res !== 0) return res;
  }
  return 0;
}

/**
 * Cleans an empty draft object before committing.
 * @param {Record<string, unknown>} draft
 */
export function draftPayload(draft) {
  /** @type {Record<string, unknown>} */
  const payload = {};
  for (const [key, value] of Object.entries(draft || {})) {
    if (value === "" || value == null) continue;
    payload[key] = value;
  }
  return payload;
}

/**
 * Calculates sum totals for numeric columns.
 * @param {Array<Record<string, any>>} rows
 * @param {Record<string, any>} column
 */
export function columnTotal(rows, column) {
  return columnAggregate(rows, column, "sum");
}

/**
 * Calculates flexible aggregations for footer rows.
 * @param {Array<Record<string, any>>} rows
 * @param {Record<string, any>} column
 * @param {"sum" | "avg" | "min" | "max" | "count"} [operation="sum"]
 */
export function columnAggregate(rows, column, operation = "sum") {
  if (!column || !Array.isArray(rows) || rows.length === 0) return null;
  const numbers = [];
  for (const row of rows) {
    const raw = row?.[column.key] ?? (column.fieldName ? row?.[column.fieldName] : undefined);
    if (raw === "" || raw == null) continue;
    const num = typeof raw === "number" ? raw : Number(String(raw).replace(/,/g, ""));
    if (Number.isFinite(num)) numbers.push(num);
  }
  if (!numbers.length) {
    if (operation === "count") return rows.length;
    return null;
  }
  switch (operation) {
    case "sum":
      return numbers.reduce((a, b) => a + b, 0);
    case "avg":
      return numbers.reduce((a, b) => a + b, 0) / numbers.length;
    case "min":
      return Math.min(...numbers);
    case "max":
      return Math.max(...numbers);
    case "count":
      return numbers.length;
    default:
      return numbers.reduce((a, b) => a + b, 0);
  }
}

/**
 * Serializes visible rows and columns into CSV format.
 * @param {Array<Record<string, any>>} rows
 * @param {Array<Record<string, any>>} columns
 */
export function exportToCsv(rows, columns) {
  const visibleCols = (columns || []).filter((c) => c && c.visible !== false);
  const header = visibleCols.map((c) => `"${String(c.label || c.key).replace(/"/g, '""')}"`).join(",");
  const lines = (rows || []).map((row) =>
    visibleCols
      .map((c) => {
        const val = displayCell(c, row?.[c.key] ?? (c.fieldName ? row?.[c.fieldName] : undefined));
        return `"${String(val ?? "").replace(/"/g, '""')}"`;
      })
      .join(",")
  );
  return [header, ...lines].join("\r\n");
}
