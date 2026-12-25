/**
 * flowFieldModel.js
 * Microsoft Dynamics NAV / Business Central inspired CalcFormula & FlowField Engine for BOS.
 * 
 * Provides:
 * - 7 enterprise aggregation methods (Sum, Count, Avg, Min, Max, Exist, Lookup)
 * - Mix-and-match condition builder (FIELD, CONST, FILTER)
 * - Bi-directional formula parsing & generation
 * - Type inference & automatic field typing
 */

export const FLOWFIELD_METHODS = [
  {
    id: "sum",
    label: "Sum",
    description: "Total sum of a numeric column across matching records",
    requiresField: true,
    numericOnly: true,
    defaultType: "Decimal(18, 2)",
    badge: "Σ Sum",
  },
  {
    id: "count",
    label: "Count",
    description: "Total number of records matching the conditions",
    requiresField: false,
    numericOnly: false,
    defaultType: "Integer",
    badge: "# Count",
  },
  {
    id: "avg",
    label: "Average",
    description: "Arithmetic mean of a numeric column across matching records",
    requiresField: true,
    numericOnly: true,
    defaultType: "Decimal(18, 2)",
    badge: "x̄ Avg",
  },
  {
    id: "min",
    label: "Min",
    description: "Minimum value of a column across matching records",
    requiresField: true,
    numericOnly: false,
    defaultType: null, // Inherits target field's type
    badge: "↓ Min",
  },
  {
    id: "max",
    label: "Max",
    description: "Maximum value of a column across matching records",
    requiresField: true,
    numericOnly: false,
    defaultType: null, // Inherits target field's type
    badge: "↑ Max",
  },
  {
    id: "exist",
    label: "Exist",
    description: "Boolean true if at least one matching record exists",
    requiresField: false,
    numericOnly: false,
    defaultType: "Boolean",
    badge: "✓ Exist",
  },
  {
    id: "lookup",
    label: "Lookup",
    description: "Retrieves value of a field from a related record",
    requiresField: true,
    numericOnly: false,
    defaultType: null, // Inherits target field's type
    badge: "🔍 Lookup",
  },
];

export const OPERATORS = [
  { value: "==", label: "= Equals", symbol: "==" },
  { value: "!=", label: "≠ Not Equals", symbol: "!=" },
  { value: ">", label: "> Greater Than", symbol: ">" },
  { value: ">=", label: "≥ Greater or Equal", symbol: ">=" },
  { value: "<", label: "< Less Than", symbol: "<" },
  { value: "<=", label: "≤ Less or Equal", symbol: "<=" },
  { value: "LIKE", label: "≈ Contains / Like", symbol: "LIKE" },
  { value: "IN", label: "∈ In List", symbol: "IN" },
];

export const VALUE_MODES = [
  { id: "FIELD", label: "Field", tooltip: "Compare against a field in the current record (FIELD in NAV)" },
  { id: "CONST", label: "Const", tooltip: "Compare against a literal constant value (CONST in NAV)" },
  { id: "FILTER", label: "Expr", tooltip: "Custom filter expression or range (FILTER in NAV)" },
];

let condSeq = 0;
export function createCondition(partial = {}) {
  condSeq += 1;
  return {
    id: partial.id || `cond_${condSeq}_${Date.now().toString(36)}`,
    targetField: partial.targetField || "",
    operator: partial.operator || "==",
    valueMode: partial.valueMode || "FIELD", // 'FIELD' | 'CONST' | 'FILTER'
    value: partial.value !== undefined ? String(partial.value) : "",
    connector: partial.connector || "&&", // '&&' | '||'
  };
}

/**
 * Splits a filter expression into individual condition chunks respecting quotes and brackets.
 */
function splitFilterChunks(raw) {
  if (!raw || !raw.trim()) return [];
  const text = raw.trim();
  const chunks = [];
  let current = "";
  let inQuote = false;
  let quoteChar = "";
  let parenDepth = 0;
  let i = 0;

  while (i < text.length) {
    const ch = text[i];
    const next = text[i + 1] || "";

    if (inQuote) {
      current += ch;
      if (ch === quoteChar && text[i - 1] !== "\\") {
        inQuote = false;
      }
      i += 1;
      continue;
    }

    if (ch === '"' || ch === "'") {
      inQuote = true;
      quoteChar = ch;
      current += ch;
      i += 1;
      continue;
    }

    if (ch === "(" || ch === "{" || ch === "[") {
      parenDepth += 1;
      current += ch;
      i += 1;
      continue;
    }
    if (ch === ")" || ch === "}" || ch === "]") {
      parenDepth = Math.max(0, parenDepth - 1);
      current += ch;
      i += 1;
      continue;
    }

    if (parenDepth === 0) {
      if ((ch === "&" && next === "&") || (ch === "|" && next === "|")) {
        const conn = ch === "&" ? "&&" : "||";
        if (current.trim()) {
          chunks.push({ text: current.trim(), connector: conn });
        }
        current = "";
        i += 2;
        continue;
      }
    }

    current += ch;
    i += 1;
  }

  if (current.trim()) {
    chunks.push({ text: current.trim(), connector: "&&" });
  }

  return chunks;
}

/**
 * Parses a single condition string into a structured condition object.
 * e.g., "customerId == this.id" -> { targetField: "customerId", operator: "==", valueMode: "FIELD", value: "id" }
 * e.g., "status == 'Active'" -> { targetField: "status", operator: "==", valueMode: "CONST", value: "Active" }
 * e.g., "amount > 0" -> { targetField: "amount", operator: ">", valueMode: "CONST", value: "0" }
 */
export function parseSingleCondition(str, connector = "&&") {
  const trimmed = str.trim().replace(/^\(|\)$/g, "").trim();
  if (!trimmed || trimmed === "1 == 1" || trimmed === "1=1") return null;

  // Match: identifier/member op rest
  const opMatch = /([a-zA-Z_]\w*(?:\.[a-zA-Z_]\w*)?)\s*(==|=|!=|<>|>=|<=|>|<|\bLIKE\b|\bIN\b)\s*([\s\S]+)/i.exec(trimmed);
  if (!opMatch) {
    return createCondition({
      targetField: "",
      operator: "==",
      valueMode: "FILTER",
      value: trimmed,
      connector,
    });
  }

  let [, targetField, op, val] = opMatch;
  val = val.trim();

  // Normalize operator
  if (op === "=") op = "==";
  if (op === "<>") op = "!=";
  op = op.toUpperCase() === "LIKE" ? "LIKE" : op.toUpperCase() === "IN" ? "IN" : op;

  // Remove target table prefix if present (e.g. SalesLine.customerId -> customerId)
  if (targetField.includes(".")) {
    targetField = targetField.split(".").pop();
  }

  // Detect valueMode
  let valueMode = "FIELD";
  let cleanValue = val;

  if (/^(?:this|rec)\.([a-zA-Z_]\w*)$/i.test(val)) {
    // Explicit this.fieldName
    const m = /^(?:this|rec)\.([a-zA-Z_]\w*)$/i.exec(val);
    valueMode = "FIELD";
    cleanValue = m[1];
  } else if (/^"(.*)"$/.test(val) || /^'(.*)'$/.test(val)) {
    // String literal
    valueMode = "CONST";
    cleanValue = val.slice(1, -1);
  } else if (/^(?:true|false|\d+(?:\.\d+)?)$/i.test(val)) {
    // Boolean or numeric literal
    valueMode = "CONST";
    cleanValue = val;
  } else if (/^(?:currentUserId|currentTenantId|user_id|tenant_id)$/i.test(val)) {
    valueMode = "FIELD";
    cleanValue = val;
  } else if (/^[a-zA-Z_]\w*$/.test(val)) {
    // Plain identifier -> treat as field on current table
    valueMode = "FIELD";
    cleanValue = val;
  } else {
    valueMode = "FILTER";
    cleanValue = val;
  }

  return createCondition({
    targetField,
    operator: op,
    valueMode,
    value: cleanValue,
    connector,
  });
}

/**
 * Parses the full `where { ... }` body into an array of Condition objects.
 */
export function parseConditions(filterBody) {
  if (!filterBody || !filterBody.trim()) return [];
  const chunks = splitFilterChunks(filterBody);
  const conditions = [];

  for (let i = 0; i < chunks.length; i++) {
    const chunk = chunks[i];
    const prevConnector = i > 0 ? chunks[i - 1].connector : "&&";
    const cond = parseSingleCondition(chunk.text, prevConnector);
    if (cond) conditions.push(cond);
  }

  return conditions;
}

/**
 * Formats a single condition object into BOS-Script syntax.
 */
export function formatSingleCondition(cond) {
  if (!cond) return "";
  const target = cond.targetField?.trim() || "";
  const op = cond.operator || "==";
  const val = cond.value?.trim() ?? "";

  if (cond.valueMode === "FILTER") {
    if (!target) return val || "1 == 1";
    return `${target} ${op} ${val}`;
  }

  if (cond.valueMode === "CONST") {
    if (!target) return "";
    // If number or boolean, emit unquoted
    if (/^(?:true|false|\d+(?:\.\d+)?)$/i.test(val)) {
      return `${target} ${op} ${val}`;
    }
    // Otherwise emit as double-quoted string
    return `${target} ${op} "${val.replace(/"/g, '\\"')}"`;
  }

  // FIELD mode: bind to current record
  if (!target) return "";
  const right = val.startsWith("this.") || val.startsWith("rec.") ? val : `this.${val}`;
  return `${target} ${op} ${right}`;
}

/**
 * Combines an array of condition objects into the `where { ... }` filter string.
 */
export function buildFilterString(conditions) {
  if (!conditions || conditions.length === 0) return "1 == 1";
  const valid = conditions.filter((c) => c.targetField?.trim() || c.valueMode === "FILTER");
  if (valid.length === 0) return "1 == 1";

  let out = "";
  for (let i = 0; i < valid.length; i++) {
    const cond = valid[i];
    const formatted = formatSingleCondition(cond);
    if (!formatted) continue;

    if (i === 0) {
      out = formatted;
    } else {
      const conn = cond.connector === "||" ? " || " : " && ";
      out += `${conn}${formatted}`;
    }
  }

  return out || "1 == 1";
}

/**
 * Parses a full FlowField formula string.
 * Supports:
 * - `sum(Table.field where { ... })`
 * - `count(Table where { ... })`
 * - `avg(Table.field where { ... })`
 * - `min(Table.field where { ... })`
 * - `max(Table.field where { ... })`
 * - `lookup(Table.field where { ... })`
 * - `exist(Table where { ... })`
 */
export function parseFlowFieldFormula(expr) {
  if (!expr || typeof expr !== "string") return null;
  const text = expr.trim().replace(/;$/, "").trim();

  const regex = /^([a-zA-Z_]+)\s*\(\s*([a-zA-Z0-9_]+)(?:\.([a-zA-Z0-9_]+))?(?:\s+where\s*\{([\s\S]*?)\}|\s+where\s*\(([\s\S]*?)\))?\s*\)$/i;
  const match = regex.exec(text);
  if (!match) return null;

  const rawMethod = match[1].toLowerCase();
  const method = rawMethod === "average" ? "avg" : rawMethod;
  const targetTable = match[2];
  const targetField = match[3] || "";
  const filterBody = (match[4] || match[5] || "").trim();

  const conditions = parseConditions(filterBody);

  return {
    method,
    targetTable,
    targetField,
    filter: filterBody || "1 == 1",
    conditions: conditions.length > 0 ? conditions : [createCondition({ valueMode: "FIELD" })],
    raw: text,
  };
}

/**
 * Builds the canonical BOS FlowField formula.
 */
export function buildFlowFieldFormula({ method = "sum", targetTable = "", targetField = "", conditions = [], rawFilter = "", useRaw = false }) {
  if (!targetTable) return "";
  const m = method.toLowerCase() === "average" ? "avg" : method.toLowerCase();
  const methodDef = FLOWFIELD_METHODS.find((def) => def.id === m) || FLOWFIELD_METHODS[0];

  // If method doesn't require targetField (count, exist), omit dot targetField unless user provided one
  let target = targetTable;
  if (methodDef.requiresField && targetField) {
    target = `${targetTable}.${targetField}`;
  } else if (targetField && targetField !== "*") {
    target = `${targetTable}.${targetField}`;
  }

  const filter = useRaw && rawFilter ? rawFilter.trim() : buildFilterString(conditions);
  return `${m}(${target} where { ${filter} })`;
}

/**
 * Determines whether a field type is numeric (ideal for sum/avg).
 */
export function isNumericType(dataType) {
  if (!dataType) return false;
  const lower = String(dataType).toLowerCase();
  return (
    lower.startsWith("decimal") ||
    lower.startsWith("integer") ||
    lower.startsWith("bigint") ||
    lower.startsWith("money") ||
    lower.startsWith("currency") ||
    lower === "int" ||
    lower === "number" ||
    lower === "float"
  );
}

/**
 * Suggests default conditions when linking current table with target table.
 * e.g., if target table has a foreign key or column referencing current table.
 */
export function suggestLinkConditions(currentTableName, currentTableFields = [], targetTableFields = []) {
  if (!currentTableName || !targetTableFields.length) return [];
  const suggestions = [];

  const currLower = currentTableName.toLowerCase();
  const currPk = currentTableFields.find((f) => f.isPrimaryKey)?.name || "id";

  // Check if target table has customerId, companyId, documentId, etc.
  const fkCandidates = [
    `${currLower}id`,
    `${currLower}_id`,
    `${currLower}code`,
    `${currLower}_code`,
    `${currLower}no`,
    `${currLower}_no`,
  ];

  for (const tf of targetTableFields) {
    const tfName = tf.name || tf.field_name || "";
    const tfLower = tfName.toLowerCase();
    if (fkCandidates.includes(tfLower) || tfLower === "parentid" || tfLower === "headerid") {
      suggestions.push(
        createCondition({
          targetField: tfName,
          operator: "==",
          valueMode: "FIELD",
          value: currPk,
        })
      );
      break;
    }
  }

  // If no exact match, fallback to id == this.id or first condition
  if (suggestions.length === 0) {
    suggestions.push(
      createCondition({
        targetField: targetTableFields[0]?.name || "id",
        operator: "==",
        valueMode: "FIELD",
        value: currPk,
      })
    );
  }

  return suggestions;
}
