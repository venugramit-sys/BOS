/**
 * Safe, zero-eval BOS-Script condition & filter expression parser/evaluator
 * for real-time TableRelation simulation and diagnostics.
 */

const KEYWORDS = new Set(["true", "false", "null", "and", "or", "not", "in"]);

/**
 * Tokenizes a BOS-Script boolean expression.
 * Throws an Error on malformed quotes.
 */
function tokenize(expr) {
  const tokens = [];
  let i = 0;
  const len = expr.length;

  while (i < len) {
    const ch = expr[i];

    if (/\s/.test(ch)) {
      i++;
      continue;
    }

    // String literal
    if (ch === '"' || ch === "'") {
      const quote = ch;
      i++;
      let str = "";
      let closed = false;
      while (i < len) {
        if (expr[i] === "\\" && i + 1 < len) {
          str += expr[i + 1];
          i += 2;
        } else if (expr[i] === quote) {
          closed = true;
          i++;
          break;
        } else {
          str += expr[i];
          i++;
        }
      }
      if (!closed) {
        throw new Error(`Unterminated string literal (${quote})`);
      }
      tokens.push({ type: "string", value: str });
      continue;
    }

    // Two-char operators
    const two = expr.slice(i, i + 2);
    if (["==", "!=", ">=", "<=", "&&", "||"].includes(two)) {
      tokens.push({ type: "op", value: two });
      i += 2;
      continue;
    }

    // Single-char operators & punctuation
    if ("()[]!><=,".includes(ch)) {
      tokens.push({ type: ch === "(" || ch === ")" || ch === "[" || ch === "]" || ch === "," ? ch : "op", value: ch });
      i++;
      continue;
    }

    // Number literal
    if (/[0-9]/.test(ch) || (ch === "-" && i + 1 < len && /[0-9]/.test(expr[i + 1]))) {
      let numStr = ch;
      i++;
      while (i < len && /[0-9.]/.test(expr[i])) {
        numStr += expr[i];
        i++;
      }
      const num = Number(numStr);
      if (Number.isNaN(num)) {
        throw new Error(`Invalid number '${numStr}'`);
      }
      tokens.push({ type: "number", value: num });
      continue;
    }

    // Identifier or keyword (supports dotted names like rec.Type)
    if (/[a-zA-Z_]/.test(ch)) {
      let ident = ch;
      i++;
      while (i < len && /[a-zA-Z0-9_.]/.test(expr[i])) {
        ident += expr[i];
        i++;
      }
      const lower = ident.toLowerCase();
      if (lower === "true") tokens.push({ type: "boolean", value: true });
      else if (lower === "false") tokens.push({ type: "boolean", value: false });
      else if (lower === "null") tokens.push({ type: "null", value: null });
      else if (lower === "and") tokens.push({ type: "op", value: "&&" });
      else if (lower === "or") tokens.push({ type: "op", value: "||" });
      else if (lower === "not") tokens.push({ type: "op", value: "!" });
      else if (lower === "in") tokens.push({ type: "op", value: "in" });
      else tokens.push({ type: "ident", value: ident });
      continue;
    }

    throw new Error(`Unexpected character '${ch}'`);
  }

  return tokens;
}

/**
 * Extracts unique field identifiers referenced in an expression.
 */
export function extractIdentifiers(expr) {
  if (!expr?.trim()) return [];
  try {
    const tokens = tokenize(expr);
    const seen = new Set();
    for (const tok of tokens) {
      if (tok.type === "ident" && !KEYWORDS.has(tok.value.toLowerCase())) {
        seen.add(tok.value);
      }
    }
    return [...seen];
  } catch {
    return [];
  }
}

/**
 * Validates syntax of a condition or filter expression without executing it.
 */
export function validateExpression(expr) {
  const trimmed = expr?.trim() || "";
  if (!trimmed) return { valid: true, error: null, warning: null };

  try {
    const tokens = tokenize(trimmed);
    let depth = 0;
    let bracketDepth = 0;
    let hasSingleEquals = false;

    for (const tok of tokens) {
      if (tok.type === "(") depth++;
      else if (tok.type === ")") {
        depth--;
        if (depth < 0) return { valid: false, error: "Unmatched ')'", warning: null };
      } else if (tok.type === "[") bracketDepth++;
      else if (tok.type === "]") {
        bracketDepth--;
        if (bracketDepth < 0) return { valid: false, error: "Unmatched ']'", warning: null };
      } else if (tok.type === "op" && tok.value === "=") {
        hasSingleEquals = true;
      }
    }

    if (depth !== 0) return { valid: false, error: "Unclosed '('", warning: null };
    if (bracketDepth !== 0) return { valid: false, error: "Unclosed '['", warning: null };

    return {
      valid: true,
      error: null,
      warning: hasSingleEquals ? "Use '==' for equality comparison instead of '='" : null
    };
  } catch (err) {
    return { valid: false, error: err.message, warning: null };
  }
}

function resolveContextValue(context, ident) {
  if (!context) return undefined;
  if (Object.prototype.hasOwnProperty.call(context, ident)) {
    return coerceScalar(context[ident]);
  }
  const lower = ident.toLowerCase();
  for (const key of Object.keys(context)) {
    if (key.toLowerCase() === lower) {
      return coerceScalar(context[key]);
    }
  }
  return undefined;
}

export function coerceScalar(val) {
  if (typeof val !== "string") return val;
  const trimmed = val.trim();
  if (trimmed === "") return "";
  if (trimmed === "true") return true;
  if (trimmed === "false") return false;
  if (trimmed === "null") return null;
  if (/^-?\d+(\.\d+)?$/.test(trimmed)) return Number(trimmed);
  return val;
}

/**
 * Evaluates a BOS-Script boolean expression against a record/context object.
 */
export function evaluateExpression(expr, context = {}) {
  const trimmed = expr?.trim() || "";
  if (!trimmed) return { ok: true, result: true };

  let tokens;
  try {
    tokens = tokenize(trimmed);
  } catch (err) {
    return { ok: false, result: false, error: err.message };
  }

  let pos = 0;
  const peek = () => tokens[pos];
  const consume = () => tokens[pos++];

  function parseOr() {
    let left = parseAnd();
    while (peek()?.type === "op" && peek().value === "||") {
      consume();
      const right = parseAnd();
      left = Boolean(left) || Boolean(right);
    }
    return left;
  }

  function parseAnd() {
    let left = parseNot();
    while (peek()?.type === "op" && peek().value === "&&") {
      consume();
      const right = parseNot();
      left = Boolean(left) && Boolean(right);
    }
    return left;
  }

  function parseNot() {
    if (peek()?.type === "op" && peek().value === "!") {
      consume();
      return !parseNot();
    }
    return parseComparison();
  }

  function parseComparison() {
    const left = parsePrimary();
    const tok = peek();
    if (tok?.type === "op" && ["==", "!=", "=", ">", "<", ">=", "<=", "in"].includes(tok.value)) {
      consume();
      const right = parsePrimary();
      switch (tok.value) {
        case "==":
        case "=":
          return left == right;
        case "!=":
          return left != right;
        case ">":
          return left > right;
        case "<":
          return left < right;
        case ">=":
          return left >= right;
        case "<=":
          return left <= right;
        case "in":
          return Array.isArray(right) ? right.some((item) => item == left) : false;
      }
    }
    return left;
  }

  function parsePrimary() {
    const tok = peek();
    if (!tok) throw new Error("Unexpected end of expression");

    if (tok.type === "(") {
      consume();
      const val = parseOr();
      if (peek()?.type !== ")") throw new Error("Expected ')'");
      consume();
      return val;
    }

    if (tok.type === "[") {
      consume();
      const arr = [];
      while (peek() && peek().type !== "]") {
        arr.push(parseOr());
        if (peek()?.type === ",") consume();
      }
      if (peek()?.type !== "]") throw new Error("Expected ']'");
      consume();
      return arr;
    }

    if (tok.type === "string" || tok.type === "number" || tok.type === "boolean" || tok.type === "null") {
      consume();
      return tok.value;
    }

    if (tok.type === "ident") {
      consume();
      return resolveContextValue(context, tok.value);
    }

    throw new Error(`Unexpected token '${tok.value}'`);
  }

  try {
    const value = parseOr();
    if (pos < tokens.length) {
      return { ok: false, result: false, error: `Unexpected token '${tokens[pos].value}'` };
    }
    return { ok: true, result: Boolean(value) };
  } catch (err) {
    return { ok: false, result: false, error: err.message };
  }
}

/**
 * Evaluates all branches sequentially and computes per-branch status + diagnostics.
 */
export function evaluateBranches(branches, simContext = {}) {
  let matchedIndex = -1;
  let defaultSeenAt = -1;
  const statuses = [];
  const diagnostics = [];

  for (let i = 0; i < branches.length; i++) {
    const b = branches[i];
    const hasTable = Boolean(b.table?.trim());
    const cond = b.condition?.trim() || "";
    const filter = b.filter?.trim() || "";
    const isDefault = cond === "";

    const condCheck = validateExpression(cond);
    const filterCheck = validateExpression(filter);

    if (!condCheck.valid) {
      diagnostics.push({ index: i, level: "error", message: `Condition: ${condCheck.error}` });
    } else if (condCheck.warning) {
      diagnostics.push({ index: i, level: "warning", message: `Condition: ${condCheck.warning}` });
    }

    if (!filterCheck.valid) {
      diagnostics.push({ index: i, level: "error", message: `Filter: ${filterCheck.error}` });
    } else if (filterCheck.warning) {
      diagnostics.push({ index: i, level: "warning", message: `Filter: ${filterCheck.warning}` });
    }

    if ((cond || filter) && !hasTable) {
      diagnostics.push({ index: i, level: "warning", message: "Target Table is required for this rule to apply" });
    }

    if (defaultSeenAt !== -1 && hasTable) {
      diagnostics.push({
        index: i,
        level: "warning",
        message: `Unreachable: Rule #${defaultSeenAt + 1} is already a Default Fallback`
      });
    }

    if (isDefault && hasTable && defaultSeenAt === -1) {
      defaultSeenAt = i;
    }

    if (!hasTable) {
      statuses.push({ status: "incomplete", error: null });
      continue;
    }

    if (matchedIndex !== -1) {
      statuses.push({ status: "short-circuited", error: null });
      continue;
    }

    if (!condCheck.valid) {
      statuses.push({ status: "invalid-expr", error: condCheck.error });
      continue;
    }

    if (isDefault) {
      matchedIndex = i;
      statuses.push({ status: "matched", error: null });
      continue;
    }

    const evalRes = evaluateExpression(cond, simContext);
    if (!evalRes.ok) {
      statuses.push({ status: "invalid-expr", error: evalRes.error });
    } else if (evalRes.result) {
      matchedIndex = i;
      statuses.push({ status: "matched", error: null });
    } else {
      statuses.push({ status: "false", error: null });
    }
  }

  return { matchedIndex, statuses, diagnostics };
}
