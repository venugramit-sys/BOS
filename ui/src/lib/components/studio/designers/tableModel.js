/**
 * table.bos / table.bl.bos document model.
 * Emits `table` as structure only. Every trigger, field validate, and method
 * is emitted as `tablelogic` so the backend stores and runs them as the companion.
 * and rebuilds the same model from the meta-object definition JSON.
 */

let seq = 1;
function uid(prefix) {
  seq += 1;
  return `${prefix}${seq}`;
}

/**
 * Convert user-friendly business caption to valid camelCase identifier for fields.
 * e.g., "Tax Registration No." -> "taxRegistrationNo"
 *       "Customer Code" -> "customerCode"
 *       "Unit Price (LCY)" -> "unitPriceLcy"
 *       "Is Active?" -> "isActive"
 */
export function toCamelCaseIdentifier(text) {
  if (!text) return "";
  const cleaned = String(text)
    .trim()
    .replace(/[^a-zA-Z0-9_\s-]/g, " ")
    .split(/[\s_-]+/)
    .filter(Boolean);
  if (!cleaned.length) return "";
  const result = cleaned
    .map((word, idx) => {
      const lower = word.toLowerCase();
      if (idx === 0) return lower;
      return lower.charAt(0).toUpperCase() + lower.slice(1);
    })
    .join("");
  if (/^[0-9]/.test(result)) return `f_${result}`;
  return result;
}

/**
 * Convert user-friendly business caption to valid PascalCase identifier for tables/objects.
 * e.g., "Purchase Invoice Header" -> "PurchaseInvoiceHeader"
 */
export function toPascalCaseIdentifier(text) {
  if (!text) return "";
  const camel = toCamelCaseIdentifier(text);
  if (!camel) return "";
  return camel.charAt(0).toUpperCase() + camel.slice(1);
}

export const DATA_CLASSIFICATIONS = [
  { value: "", label: "Default (Unset)" },
  { value: "CustomerContent", label: "Customer Content" },
  { value: "EUII", label: "EUII (End-User Identifiable / PII)" },
  { value: "EUPI", label: "EUPI (Pseudonymous Identifiers)" },
  { value: "OII", label: "OII (Organization Identifiable)" },
  { value: "AccountData", label: "Account Data" },
  { value: "SystemMetadata", label: "System Metadata" },
  { value: "ToBeClassified", label: "To Be Classified" },
];

export function normalizeDataClassification(raw) {
  const text = unquote(String(raw || "").replace(/;$/, "").trim());
  if (!text) return "";
  const key = text.replace(/[^A-Za-z0-9]/g, "").toLowerCase();
  if (key === "customercontent") return "CustomerContent";
  if (key === "euii" || key === "enduseridentifiableinformation" || key === "pii") return "EUII";
  if (key === "eupi" || key === "enduserpseudonymousidentifiers") return "EUPI";
  if (key === "oii" || key === "organizationidentifiableinformation") return "OII";
  if (key === "accountdata") return "AccountData";
  if (key === "systemmetadata") return "SystemMetadata";
  if (key === "tobeclassified") return "ToBeClassified";
  return text;
}

export function createField(partial = {}) {
  const dataType = partial.dataType || "String(50)";
  const isExistingName = Boolean(partial.name && !partial.name.startsWith("field_"));
  return {
    id: partial.id || uid("f"),
    name: partial.name || "field",
    dataType,
    length: partial.length ?? lengthOf(dataType),
    caption: partial.caption || "",
    notNull: Boolean(partial.notNull),
    unique: Boolean(partial.unique),
    isPrimaryKey: Boolean(partial.isPrimaryKey),
    defaultVal: partial.defaultVal || "",
    editable: partial.editable !== false,
    visible: partial.visible !== false,
    searchable: Boolean(partial.searchable),
    mask: partial.mask || "",
    dataClassification: normalizeDataClassification(partial.dataClassification),
    foreignTable: partial.foreignTable || "",
    foreignColumn: partial.foreignColumn || "",
    onDeleteAction: partial.onDeleteAction || "Restrict",
    relationMode: partial.relationMode || (partial.relationBranches?.length ? "conditional" : "simple"),
    relationBranches: partial.relationBranches ? JSON.parse(JSON.stringify(partial.relationBranches)) : [],
    computed: partial.computed || "",
    flowField: partial.flowField || null,
    drillDownPage: partial.drillDownPage || "",
    validate: partial.validate || null,
    extras: partial.extras || [],
    _nameManuallyEdited: partial._nameManuallyEdited ?? isExistingName,
  };
}

export function createEmptyTable(name = "Table") {
  return {
    name,
    caption: "",
    description: "",
    tableType: "Normal",
    dataPerCompany: true,
    lookupPage: "",
    drillDownPage: "",
    dataClassification: "",
    obsoleteState: "",
    obsoleteReason: "",
    packageName: "",
    logicName: `${name}Logic`,
    fields: [],
    primaryKey: [],
    keys: [],
    fieldGroups: [],
    triggers: [],
    methods: [],
    extensions: [],
  };
}

export function bosTypeFromSql(sqlType) {
  const raw = String(sqlType || "").trim();
  const compact = raw.replace(/\s+/g, "").toUpperCase();
  if (!compact) return "String";
  if (compact === "UUID") return "UUID";
  if (compact === "INTEGER" || compact === "INT" || compact === "INT4" || compact === "SMALLINT" || compact === "INT2" || compact === "SERIAL") return "Integer";
  if (compact === "BIGINT" || compact === "INT8" || compact === "BIGSERIAL") return "BigInt";
  if (compact === "BOOLEAN" || compact === "BOOL") return "Boolean";
  if (compact === "DATE") return "Date";
  if (compact.startsWith("TIMESTAMP") || compact === "TIMESTAMPTZ" || compact === "TIMESTAMPWITHTIMEZONE" || compact === "TIMESTAMPWITHOUTTIMEZONE") return "DateTime";
  if (compact === "JSONB" || compact === "JSON") return "Json";
  if (compact === "BYTEA" || compact === "BLOB") return "Blob";
  if (compact === "TEXT" || compact === "VARCHAR" || compact === "CHARACTERVARYING" || compact === "BPCHAR") return "String";
  const varchar = /^(?:VARCHAR|CHARACTERVARYING|CHAR)\((\d+)\)$/.exec(compact);
  if (varchar) return `String(${varchar[1]})`;
  const str = /^STRING\((\d+)\)$/.exec(compact);
  if (str) return `String(${str[1]})`;
  if (compact === "STRING") return "String";
  const numeric = /^(?:NUMERIC|DECIMAL)\((\d+),(\d+)\)$/.exec(compact);
  if (numeric) return `Decimal(${numeric[1]}, ${numeric[2]})`;
  if (compact === "NUMERIC" || compact === "DECIMAL" || compact === "FLOAT" || compact === "REAL" || compact === "DOUBLEPRECISION") {
    return "Decimal(18, 2)";
  }
  if (/^STRING\(\d+\)$/.test(compact) || /^(UUID|INTEGER|BIGINT|BOOLEAN|DATE|DATETIME|JSON|BLOB)$/.test(compact)) {
    return raw.replace(/\s+/g, " ");
  }
  // Check known semantic sub-types with length
  const subTypeWithLen = /^(CODE|NAME|DESCRIPTION|SECRET|PASSWORDHASH)\((\d+)\)$/i.exec(compact);
  if (subTypeWithLen) {
    const canonicalName = subTypeWithLen[1].charAt(0).toUpperCase() + subTypeWithLen[1].slice(1).toLowerCase();
    return `${canonicalName}(${subTypeWithLen[2]})`;
  }
  const enumMatch = /^ENUM\(([^)]+)\)$/i.exec(raw);
  if (enumMatch) return `Enum(${enumMatch[1].trim()})`;
  if (compact.startsWith("STRING") || compact.startsWith("DECIMAL") || compact.startsWith("ENUM")) return raw;
  return raw;
}

export const DATA_TYPES = [
  // --- Standard Primitives ---
  { id: "String", name: "String", category: "Standard", subType: false, defaultLength: "50", desc: "Variable length text up to N characters" },
  { id: "Integer", name: "Integer", category: "Standard", subType: false, desc: "32-bit signed integer (-2B to +2B)" },
  { id: "BigInt", name: "BigInt", category: "Standard", subType: false, desc: "64-bit integer for large counts / sequences" },
  { id: "Decimal", name: "Decimal", category: "Standard", subType: false, defaultPrecision: "18", defaultScale: "2", desc: "Exact fixed-point decimal (Precision, Scale)" },
  { id: "Boolean", name: "Boolean", category: "Standard", subType: false, desc: "True or False boolean flag" },
  { id: "Date", name: "Date", category: "Standard", subType: false, desc: "Calendar date (YYYY-MM-DD)" },
  { id: "DateTime", name: "DateTime", category: "Standard", subType: false, desc: "Timestamp with date and time" },
  { id: "UUID", name: "UUID", category: "Standard", subType: false, desc: "128-bit universally unique identifier (GUID)" },
  { id: "Json", name: "Json", category: "Standard", subType: false, desc: "Structured JSON / JSONB document storage" },
  { id: "Blob", name: "Blob", category: "Standard", subType: false, desc: "Binary byte array / large object storage" },
  { id: "Enum", name: "Enum", category: "Standard", subType: false, desc: "Reference to an Enum definition" },

  // --- Identity & Semantic Text Sub-Types ---
  { id: "Code", name: "Code", category: "Text Subtypes", subType: true, baseType: "String", defaultLength: "20", desc: "Uppercase alphanumeric code (ERP business key)" },
  { id: "Name", name: "Name", category: "Text Subtypes", subType: true, baseType: "String", defaultLength: "100", desc: "Entity or person name" },
  { id: "Description", name: "Description", category: "Text Subtypes", subType: true, baseType: "String", defaultLength: "250", desc: "Descriptive narrative text" },
  { id: "Id", name: "Id", category: "Text Subtypes", subType: true, baseType: "UUID", desc: "Auto-generated primary entity ID" },

  // --- Financial & Numerical Sub-Types ---
  { id: "Money", name: "Money", category: "Financial Subtypes", subType: true, baseType: "Decimal", defaultPrecision: "18", defaultScale: "2", desc: "Monetary amount with currency" },
  { id: "Amount", name: "Amount", category: "Financial Subtypes", subType: true, baseType: "Decimal", defaultPrecision: "18", defaultScale: "2", desc: "General transaction amount" },
  { id: "UnitPrice", name: "UnitPrice", category: "Financial Subtypes", subType: true, baseType: "Decimal", defaultPrecision: "18", defaultScale: "4", desc: "Unit price with high precision" },
  { id: "Quantity", name: "Quantity", category: "Financial Subtypes", subType: true, baseType: "Decimal", defaultPrecision: "18", defaultScale: "4", desc: "Item quantity with optional UOM" },
  { id: "Percent", name: "Percent", category: "Financial Subtypes", subType: true, baseType: "Decimal", defaultPrecision: "5", defaultScale: "2", desc: "Percentage value (0.00% to 100.00%)" },
  { id: "DurationMinutes", name: "DurationMinutes", category: "Financial Subtypes", subType: true, baseType: "Integer", desc: "Duration expressed in minutes" },
  { id: "Rating", name: "Rating", category: "Financial Subtypes", subType: true, baseType: "Integer", desc: "Numeric rating or score (e.g. 1..5)" },
  { id: "IntegerRange", name: "IntegerRange", category: "Financial Subtypes", subType: true, baseType: "Integer", desc: "Bounded integer range (e.g. 1..100)" },

  // --- Temporal & Audit Sub-Types ---
  { id: "PostingDate", name: "PostingDate", category: "Audit & Temporal", subType: true, baseType: "Date", desc: "ERP financial posting date" },
  { id: "CreatedAt", name: "CreatedAt", category: "Audit & Temporal", subType: true, baseType: "DateTime", desc: "Auto creation timestamp" },
  { id: "UpdatedAt", name: "UpdatedAt", category: "Audit & Temporal", subType: true, baseType: "DateTime", desc: "Auto update timestamp" },

  // --- Communication & Network Sub-Types ---
  { id: "Email", name: "Email", category: "Communication", subType: true, baseType: "String", defaultLength: "100", desc: "Validated email address" },
  { id: "Phone", name: "Phone", category: "Communication", subType: true, baseType: "String", defaultLength: "30", desc: "Telephone or mobile number" },
  { id: "Url", name: "Url", category: "Communication", subType: true, baseType: "String", defaultLength: "255", desc: "Web URL / URI hyperlink" },
  { id: "IpAddress", name: "IpAddress", category: "Communication", subType: true, baseType: "String", defaultLength: "45", desc: "IPv4 or IPv6 network address" },

  // --- Security & Cryptography Sub-Types ---
  { id: "Secret", name: "Secret", category: "Security", subType: true, baseType: "String", defaultLength: "128", desc: "Encrypted secret / credential value" },
  { id: "PasswordHash", name: "PasswordHash", category: "Security", subType: true, baseType: "String", defaultLength: "128", desc: "Cryptographic password digest (bcrypt/argon2)" },
  { id: "Hash256", name: "Hash256", category: "Security", subType: true, baseType: "String", defaultLength: "64", desc: "Fixed 256-bit SHA-256 hexadecimal hash" },
];

export const FIELD_TYPES = DATA_TYPES;

export function typeParts(dataType) {
  const normalized = bosTypeFromSql(dataType);
  const compact = String(normalized || "").replace(/\s+/g, "");
  // Check for Length in parentheses: e.g. String(50), Code(20), Name(100), Description(250), Secret(128)
  const lengthMatch = /^([A-Za-z_][A-Za-z0-9_]*)\((\d+)\)$/i.exec(compact);
  if (lengthMatch) {
    return { base: lengthMatch[1], length: lengthMatch[2], precision: "", scale: "" };
  }
  // Check for Decimal(p, s)
  const decimalMatch = /^([A-Za-z_][A-Za-z0-9_]*)\((\d+),(\d+)\)$/i.exec(compact);
  if (decimalMatch) {
    return { base: decimalMatch[1], length: "", precision: decimalMatch[2], scale: decimalMatch[3] };
  }
  // Check for Enum(Type) or other parameterized types
  const paramMatch = /^([A-Za-z_][A-Za-z0-9_]*)\(([^)]+)\)$/i.exec(compact);
  if (paramMatch) {
    return { base: paramMatch[1], param: paramMatch[2], length: "", precision: "", scale: "" };
  }
  const named = /^([A-Za-z_][A-Za-z0-9_]*)/.exec(compact);
  return { base: named ? named[1] : "String", length: "", precision: "", scale: "" };
}

export function lengthOf(dataType) {
  const parts = typeParts(dataType);
  if (parts.length) return parts.length;
  if (parts.precision || parts.scale) return [parts.precision, parts.scale].filter(Boolean).join(", ");
  return "";
}

export function applyBaseType(field, base) {
  const next = String(base || "String");
  const parts = typeParts(field.dataType);
  const meta = DATA_TYPES.find((t) => t.id.toLowerCase() === next.toLowerCase()) || { id: next };

  // Text types supporting length parameter
  const textTypes = ["String", "Code", "Name", "Description", "Secret", "PasswordHash", "Email", "Phone", "Url", "IpAddress", "Hash256"];
  if (textTypes.includes(meta.id)) {
    const len = parts.length || meta.defaultLength || (meta.id === "String" ? "50" : "");
    field.length = len;
    field.dataType = len ? `${meta.id}(${len})` : meta.id;
    return;
  }

  // Decimal / Financial numerical types
  if (meta.id === "Decimal") {
    const precision = parts.precision || meta.defaultPrecision || "18";
    const scale = parts.scale || meta.defaultScale || "2";
    field.length = `${precision}, ${scale}`;
    field.dataType = `Decimal(${precision}, ${scale})`;
    return;
  }

  if (meta.id === "Enum") {
    const enumName = parts.param || "Status";
    field.length = "";
    field.dataType = `Enum(${enumName})`;
    return;
  }

  field.length = "";
  field.dataType = meta.id;
}

export function applyDataType(field, dataType) {
  field.dataType = String(dataType || "").trim() || "String";
  field.length = lengthOf(field.dataType);
}

export function applyLength(field, length) {
  const digits = String(length ?? "").replace(/\D/g, "");
  const base = typeParts(field.dataType).base;
  field.length = digits;
  field.dataType = digits ? `${base}(${digits})` : base;
}

export function applyPrecision(field, precision, scale) {
  const current = typeParts(field.dataType);
  const base = current.base || "Decimal";
  const nextPrecision = String(precision ?? current.precision ?? "").replace(/\D/g, "");
  const nextScale = String(scale ?? current.scale ?? "").replace(/\D/g, "");
  field.length = [nextPrecision, nextScale].filter(Boolean).join(", ");
  if (nextPrecision && nextScale) field.dataType = `${base}(${nextPrecision}, ${nextScale})`;
  else if (nextPrecision) field.dataType = `${base}(${nextPrecision}, 2)`;
  else field.dataType = base;
}

export function syncPrimaryKey(model) {
  const pkSet = new Set(model.fields.filter((field) => field.isPrimaryKey).map((field) => field.name));
  const fieldNames = new Set(model.fields.map((field) => field.name));
  const next = [];
  for (const name of model.primaryKey || []) {
    if (fieldNames.has(name) && pkSet.has(name) && !next.includes(name)) {
      next.push(name);
    }
  }
  for (const field of model.fields) {
    if (field.isPrimaryKey && !next.includes(field.name)) {
      next.push(field.name);
    }
  }
  const same = next.length === model.primaryKey.length && next.every((name, index) => name === model.primaryKey[index]);
  if (!same) model.primaryKey = next;
  for (const field of model.fields) {
    if (field.isPrimaryKey && !field.notNull) field.notNull = true;
  }
}

export function normalizeTableModel(model) {
  syncPrimaryKey(model);
  for (const field of model.fields) {
    const next = lengthOf(field.dataType);
    if ((/^String|^Decimal/i.test(field.dataType || "")) && field.length !== next) {
      field.length = next;
    }
  }
  return model;
}

export function addField(model, partial = {}) {
  const field = createField({
    name: partial.name || `field_${model.fields.length + 1}`,
    dataType: partial.dataType || "String(50)",
    caption: partial.caption || "",
    ...partial,
  });
  model.fields = [...model.fields, field];
  return field;
}

export function addSecondaryKey(model) {
  const key = { id: uid("k"), fields: [] };
  model.keys = [...model.keys, key];
  return key;
}

export function ensureValidate(field, { home = "logic" } = {}) {
  if (field.validate) return field.validate;
  const required = field.notNull
    ? `if (val == null || val === "") {\n    throw new Error("${field.name} is required");\n}`
    : `// ${field.name}\n`;
  field.validate = { param: "val", oldParam: "", body: required, home };
  return field.validate;
}

export const TABLE_EVENTS = [
  ["onInsert", "On Insert"],
  ["onAfterInsert", "After Insert"],
  ["onModify", "On Modify"],
  ["onAfterModify", "After Modify"],
  ["onDelete", "On Delete"],
  ["onAfterDelete", "After Delete"],
  ["onDraftSave", "On Draft Save"],
  ["onDraftActivate", "On Draft Activate"],
  ["onDraftDiscard", "On Draft Discard"],
].map(([name, label]) => ({ name, label }));

export function ensureEvent(model, name) {
  const existing = model.triggers.find((trigger) => trigger.name === name);
  if (existing) return existing;
  return ensureTrigger(model, name, { home: "logic" });
}

export function eventLine(script, token) {
  const lines = String(script || "").split("\n");
  const escaped = String(token || "").replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const pattern = new RegExp(`\\b${escaped}\\s*\\(`);
  const index = lines.findIndex((line) => pattern.test(line));
  return index >= 0 ? index + 1 : 1;
}

export function ensureTrigger(model, name, { home = "logic", params = ["rec", "ctx"] } = {}) {
  const existing = model.triggers.find((trigger) => trigger.name === name && trigger.home === home);
  if (existing) return existing;
  const trigger = {
    id: uid("t"),
    name,
    params,
    body: "",
    home,
  };
  model.triggers = [...model.triggers, trigger];
  return trigger;
}

export function ensureMethod(model) {
  const method = {
    id: uid("m"),
    name: "check",
    params: "rec",
    isPublic: true,
    body: "return true;",
    home: "logic",
  };
  model.methods = [...model.methods, method];
  return method;
}

export function moveLogicToCompanion(model) {
  for (const field of model.fields) {
    if (field.validate) field.validate.home = "logic";
  }
  for (const trigger of model.triggers) trigger.home = "logic";
}

export function addDocumentStatus(model) {
  const existing = model.fields.find((field) => field.name === "status");
  if (existing) return existing;
  return addField(model, {
    name: "status",
    dataType: "String(20)",
    caption: "Status",
    notNull: true,
    defaultVal: '"Draft"',
  });
}

function skipString(src, index) {
  const quote = src[index];
  let i = index + 1;
  if (quote !== "`") {
    while (i < src.length) {
      if (src[i] === "\\") {
        i += 2;
        continue;
      }
      if (src[i] === quote) return i + 1;
      i += 1;
    }
    return i;
  }
  while (i < src.length) {
    if (src[i] === "\\") {
      i += 2;
      continue;
    }
    if (src[i] === "`") return i + 1;
    if (src[i] === "$" && src[i + 1] === "{") {
      i += 2;
      let depth = 1;
      while (i < src.length && depth > 0) {
        const ch = src[i];
        if (ch === '"' || ch === "'" || ch === "`") {
          i = skipString(src, i);
          continue;
        }
        if (ch === "{") depth += 1;
        else if (ch === "}") depth -= 1;
        i += 1;
      }
      continue;
    }
    i += 1;
  }
  return i;
}

function splitStatements(src) {
  const out = [];
  let start = 0;
  let depth = 0;
  let parenDepth = 0;
  let i = 0;
  while (i < src.length) {
    const ch = src[i];
    if (ch === "/" && src[i + 1] === "/") {
      i = src.indexOf("\n", i);
      if (i === -1) break;
      continue;
    }
    if (ch === "/" && src[i + 1] === "*") {
      const end = src.indexOf("*/", i + 2);
      i = end === -1 ? src.length : end + 2;
      continue;
    }
    if (ch === '"' || ch === "'" || ch === "`") {
      i = skipString(src, i);
      continue;
    }
    if (ch === "(") {
      parenDepth += 1;
      i += 1;
      continue;
    }
    if (ch === ")") {
      if (parenDepth > 0) parenDepth -= 1;
      i += 1;
      continue;
    }
    if (ch === "{") {
      depth += 1;
      i += 1;
      continue;
    }
    if (ch === "}") {
      if (depth > 0) depth -= 1;
      if (depth === 0 && parenDepth === 0) {
        let j = i + 1;
        while (src[j] === " " || src[j] === "\n" || src[j] === "\r" || src[j] === "\t") j += 1;
        const end = src[j] === ";" ? j + 1 : i + 1;
        const stmt = src.slice(start, end).trim();
        if (stmt) out.push(stmt);
        i = end;
        start = i;
        continue;
      }
      i += 1;
      continue;
    }
    if (ch === ";" && depth === 0 && parenDepth === 0) {
      const stmt = src.slice(start, i + 1).trim();
      if (stmt) out.push(stmt);
      i += 1;
      start = i;
      continue;
    }
    i += 1;
  }
  const tail = src.slice(start).trim();
  if (tail) out.push(tail);
  return out;
}

/**
 * Copy of `source` with comments and string / template literals blanked (same offsets, newlines kept),
 * so object headers and braces are only recognised in real code: a header comment such as
 * "// fixture for the table and its logic" must not be read as `table and`.
 */
function maskCommentsAndStrings(source) {
  const out = source.split("");
  const blank = (from, to) => {
    for (let k = from; k < to && k < out.length; k += 1) if (out[k] !== "\n") out[k] = " ";
  };
  let i = 0;
  while (i < source.length) {
    const ch = source[i];
    const next = source[i + 1];
    if (ch === "/" && next === "/") {
      const nl = source.indexOf("\n", i);
      const stop = nl === -1 ? source.length : nl;
      blank(i, stop);
      i = stop;
    } else if (ch === "/" && next === "*") {
      const close = source.indexOf("*/", i + 2);
      const stop = close === -1 ? source.length : close + 2;
      blank(i, stop);
      i = stop;
    } else if (ch === '"' || ch === "'" || ch === "`") {
      const stop = skipString(source, i);
      blank(i + 1, stop - 1);
      i = stop;
    } else {
      i += 1;
    }
  }
  return out.join("");
}

function extractObjects(source) {
  const found = [];
  const code = maskCommentsAndStrings(source);
  const re = /\b(tablelogicextension|tablelogic|tableextension|table)\s+([A-Za-z_]\w*)/g;
  let match;
  while ((match = re.exec(code))) {
    const keyword = match[1];
    const name = match[2];
    let i = match.index + match[0].length;
    let target = "";
    const rest = code.slice(i);
    const forMatch = /^\s+for\s+([A-Za-z_]\w*)/.exec(rest);
    const extendsMatch = /^\s+extends\s+([A-Za-z_]\w*)/.exec(rest);
    if (forMatch) {
      target = forMatch[1];
      i += forMatch[0].length;
    } else if (extendsMatch) {
      target = extendsMatch[1];
      i += extendsMatch[0].length;
    }
    while (i < code.length && code[i] !== "{") i += 1;
    if (code[i] !== "{") continue;
    const open = i;
    let depth = 0;
    i += 1;
    while (i < code.length) {
      const ch = code[i];
      if (ch === "{") depth += 1;
      else if (ch === "}") {
        if (depth === 0) break;
        depth -= 1;
      }
      i += 1;
    }
    found.push({ keyword, name, target, body: source.slice(open + 1, i) });
    re.lastIndex = i + 1;
  }
  return found;
}

function parseTrigger(stmt, home) {
  const match = /^(on|before|after)([A-Za-z]\w*)\s*\(([^)]*)\)\s*\{([\s\S]*)\}\s*;?$/.exec(stmt.trim());
  if (!match) return null;
  const params = match[3].split(",").map((part) => part.trim()).filter(Boolean);
  return {
    id: uid("t"),
    name: `${match[1]}${match[2]}`,
    params: params.length ? params : [],
    body: stripIndent(match[4]),
    home,
  };
}

function parseValidate(stmt, home) {
  const match = /^validate(?:\s+([A-Za-z_]\w*))?\s*\(\s*([A-Za-z_]\w*)\s*(?:,\s*([A-Za-z_]\w*))?\s*\)\s*\{([\s\S]*)\}\s*;?$/.exec(stmt.trim());
  if (!match) return null;
  return {
    fieldName: match[1] || "",
    param: match[2],
    oldParam: match[3] || "",
    body: stripIndent(match[4]),
    home,
  };
}

export function stripIndent(body) {
  const normalized = String(body || "").replace(/\r\n/g, "\n").replace(/^\n+/, "").replace(/\s+$/, "");
  if (!normalized) return "";
  const lines = normalized.split("\n");
  if (lines.length === 1) return lines[0].trim();

  const getIndent = (line) => line.match(/^[ \t]*/)?.[0].length || 0;
  const firstIndent = getIndent(lines[0]);
  const restIndents = lines
    .slice(1)
    .filter((line) => line.trim())
    .map(getIndent);
  const restMin = restIndents.length ? Math.min(...restIndents) : 0;

  // Handle legacy DB scripts where line 0 had leading spaces stripped by `.trim()` while lines 1..N kept 8+ spaces
  if (firstIndent === 0 && restMin > 0) {
    return lines
      .map((line, idx) => {
        if (!line.trim()) return "";
        if (idx === 0) return line.trim();
        return line.slice(Math.min(restMin, getIndent(line))).trimEnd();
      })
      .join("\n");
  }

  const allIndents = lines.filter((line) => line.trim()).map(getIndent);
  const min = allIndents.length ? Math.min(...allIndents) : 0;
  return lines
    .map((line) => (line.trim() ? line.slice(Math.min(min, getIndent(line))).trimEnd() : ""))
    .join("\n");
}

function parseRelation(raw) {
  const text = raw.replace(/;$/, "").trim();
  if (text.startsWith("[") && text.endsWith("]")) {
    const inner = text.slice(1, -1).trim();
    const branches = parseRelationBranches(inner);
    return {
      relationMode: "conditional",
      relationBranches: branches,
      foreignTable: "",
      foreignColumn: "",
      onDeleteAction: "Restrict",
      raw: text,
    };
  }
  const match = /^([A-Za-z_]\w*)\.([A-Za-z_]\w*)(?:\s*\{([\s\S]*)\})?$/.exec(text);
  if (!match) return { relationMode: "simple", relationBranches: [], foreignTable: "", foreignColumn: "", onDeleteAction: "Restrict", raw: text };
  const onDelete = /onDelete\s*=\s*([A-Za-z_]\w*)/.exec(match[3] || "");
  return {
    relationMode: "simple",
    relationBranches: [],
    foreignTable: match[1],
    foreignColumn: match[2],
    onDeleteAction: onDelete?.[1] || "Restrict",
    raw: "",
  };
}

function parseRelationBranches(inner) {
  const branches = [];
  let depth = 0;
  let current = "";
  for (let i = 0; i < inner.length; i++) {
    const ch = inner[i];
    if (ch === "(" || ch === "{" || ch === "[") depth++;
    else if (ch === ")" || ch === "}" || ch === "]") depth--;
    if (ch === "," && depth === 0) {
      if (current.trim()) branches.push(current.trim());
      current = "";
    } else {
      current += ch;
    }
  }
  if (current.trim()) branches.push(current.trim());

  return branches.map((item) => {
    const whenMatch = /^when\s*\(([\s\S]*?)\)\s*=>\s*([A-Za-z_]\w*)\.([A-Za-z_]\w*)(?:\s*where\s*[\(\{]([\s\S]*?)[\)\}])?$/i.exec(item);
    if (whenMatch) {
      return {
        condition: whenMatch[1].trim(),
        table: whenMatch[2],
        field: whenMatch[3],
        filter: whenMatch[4]?.trim() || "",
      };
    }
    const defMatch = /^(?:default|else)\s*(?:=>|:)?\s*([A-Za-z_]\w*)\.([A-Za-z_]\w*)(?:\s*where\s*[\(\{]([\s\S]*?)[\)\}])?$/i.exec(item);
    if (defMatch) {
      return {
        condition: "",
        table: defMatch[1],
        field: defMatch[2],
        filter: defMatch[3]?.trim() || "",
      };
    }
    const simpleMatch = /^([A-Za-z_]\w*)\.([A-Za-z_]\w*)(?:\s*where\s*[\(\{]([\s\S]*?)[\)\}])?$/i.exec(item);
    if (simpleMatch) {
      return {
        condition: "",
        table: simpleMatch[1],
        field: simpleMatch[2],
        filter: simpleMatch[3]?.trim() || "",
      };
    }
    return { condition: "", table: "", field: "", filter: "" };
  }).filter(b => b.table && b.field);
}

function parseComputed(raw) {
  const text = raw.replace(/;$/, "").trim();
  const match = /^(sum|avg|average|count|min|max|lookup|exist)\(\s*([A-Za-z_]\w*)(?:\.([A-Za-z_]\w*))?\s+where\s*\{\s*([\s\S]*?)\s*\}\s*\)$/i.exec(text);
  if (!match) return { computed: text, flowField: null };
  return {
    computed: text,
    flowField: {
      method: match[1].toLowerCase() === "average" ? "avg" : match[1].toLowerCase(),
      targetTable: match[2],
      targetField: match[3] || "",
      filter: match[4].trim(),
    },
  };
}

function assignProp(field, name, value) {
  const expr = value.replace(/;$/, "").trim();
  if (name === "notNull") field.notNull = expr === "true";
  else if (name === "unique") field.unique = expr === "true";
  else if (name === "caption") field.caption = unquote(expr);
  else if (name === "default") field.defaultVal = expr;
  else if (name === "editable") field.editable = expr !== "false";
  else if (name === "visible") field.visible = expr !== "false";
  else if (name === "searchable") field.searchable = expr === "true";
  else if (name === "mask") field.mask = unquote(expr);
  else if (name === "dataClassification") field.dataClassification = normalizeDataClassification(expr);
  else if (name === "drillDownPage") field.drillDownPage = expr;
  else if (name === "onDelete") field.onDeleteAction = expr;
  else if (name === "relation") Object.assign(field, parseRelation(expr));
  else if (name === "computed") Object.assign(field, parseComputed(expr));
  else field.extras.push({ name, value: expr });
}

function parseFieldStatement(stmt) {
  const named = /^([A-Za-z_]\w*)\s*:\s*([\s\S]+)$/.exec(stmt.trim());
  if (!named) return null;
  const rest = named[2];
  let depth = 0;
  let i = 0;
  while (i < rest.length) {
    const ch = rest[i];
    if (ch === '"' || ch === "'" || ch === "`") {
      i = skipString(rest, i);
      continue;
    }
    if (ch === "(") depth += 1;
    else if (ch === ")") depth -= 1;
    else if (depth === 0 && (ch === "{" || ch === "=")) break;
    i += 1;
  }
  const field = createField({ name: named[1], dataType: rest.slice(0, i).trim().replace(/;$/, "") });
  const tail = rest.slice(i).trim();
  if (tail.startsWith("=")) {
    field.defaultVal = tail.slice(1).replace(/;$/, "").trim();
  } else if (tail.startsWith("{")) {
    const inner = tail.slice(1, tail.lastIndexOf("}"));
    for (const prop of splitStatements(inner)) {
      const validate = parseValidate(prop, "table");
      if (validate && !validate.fieldName) {
        field.validate = { param: validate.param, oldParam: validate.oldParam, body: validate.body, home: "table" };
        continue;
      }
      const assignment = /^([A-Za-z_]\w*)\s*=\s*([\s\S]+)$/.exec(prop.trim());
      if (assignment) assignProp(field, assignment[1], assignment[2]);
    }
  }
  field.length = lengthOf(field.dataType);
  return field;
}

function unquote(value) {
  const text = String(value || "").trim();
  if ((text.startsWith('"') && text.endsWith('"')) || (text.startsWith("'") && text.endsWith("'"))) {
    return text.slice(1, -1);
  }
  return text;
}

function quote(value) {
  return `"${String(value).replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`;
}

function parseMembers(body, home, model, intoExtension) {
  for (const stmt of splitStatements(body)) {
    const validate = parseValidate(stmt, home);
    if (validate?.fieldName) {
      const field = model.fields.find((item) => item.name === validate.fieldName);
      const record = { param: validate.param, oldParam: validate.oldParam, body: validate.body, home };
      if (field && !intoExtension) field.validate = record;
      else intoExtension?.validations.push({ fieldName: validate.fieldName, ...record });
      continue;
    }
    const trigger = parseTrigger(stmt, home);
    if (trigger) {
      if (intoExtension) intoExtension.triggers.push(trigger);
      else model.triggers.push(trigger);
      continue;
    }
    const method = /^(?:(public|private)\s+)?([A-Za-z_]\w*)\s*\(([^)]*)\)\s*\{([\s\S]*)\}\s*;?$/.exec(stmt.trim());
    if (method && method[2] !== "validate") {
      const record = {
        id: uid("m"),
        name: method[2],
        isPublic: method[1] !== "private",
        params: method[3].trim(),
        body: stripIndent(method[4]),
        home,
      };
      if (intoExtension) intoExtension.methods.push(record);
      else model.methods.push(record);
    }
  }
}

export function parseTableDocument(source, fallbackName = "Table") {
  const model = createEmptyTable(fallbackName);
  if (!source || !/\btable\b/.test(source)) return model;
  const objects = extractObjects(source);
  const table = objects.find((item) => item.keyword === "table" || item.keyword === "tableextension");
  if (!table) return model;
  model.name = table.keyword === "table" ? table.name : table.target || fallbackName;
  model.logicName = `${model.name}Logic`;
  for (const stmt of splitStatements(table.body)) {
    const pk = /^primaryKey\s*\(([^)]*)\)\s*;?$/.exec(stmt.trim());
    if (pk) {
      model.primaryKey = pk[1].split(",").map((part) => part.trim()).filter(Boolean);
      continue;
    }
    const key = /^key\s*\(([^)]*)\)\s*;?$/.exec(stmt.trim());
    if (key) {
      model.keys.push({ id: uid("k"), fields: key[1].split(",").map((part) => part.trim()).filter(Boolean) });
      continue;
    }
    const trigger = parseTrigger(stmt, "table");
    if (trigger) {
      model.triggers.push(trigger);
      continue;
    }
    if (/^[A-Za-z_]\w*\s*:/.test(stmt)) {
      const field = parseFieldStatement(stmt);
      if (field) model.fields.push(field);
      continue;
    }
    const prop = /^([A-Za-z_]\w*)\s*=\s*([\s\S]+)$/.exec(stmt.trim());
    if (!prop) continue;
    const value = prop[2].replace(/;$/, "").trim();
    if (prop[1] === "caption") model.caption = unquote(value);
    else if (prop[1] === "description") model.description = unquote(value);
    else if (prop[1] === "tableType") model.tableType = value;
    else if (prop[1] === "dataPerCompany") model.dataPerCompany = value !== "false";
    else if (prop[1] === "lookupPage") model.lookupPage = value;
    else if (prop[1] === "drillDownPage") model.drillDownPage = value;
    else if (prop[1] === "dataClassification") model.dataClassification = normalizeDataClassification(value);
    else if (prop[1] === "obsoleteState") model.obsoleteState = value;
    else if (prop[1] === "obsoleteReason") model.obsoleteReason = unquote(value);
  }
  for (const field of model.fields) field.isPrimaryKey = model.primaryKey.includes(field.name);

  for (const object of objects) {
    if (object.keyword === "tablelogic") {
      model.logicName = object.name || model.logicName;
      parseMembers(object.body, "logic", model, null);
    } else if (object.keyword === "tablelogicextension") {
      const extension = { name: object.name, validations: [], triggers: [], methods: [] };
      parseMembers(object.body, "extension", model, extension);
      model.extensions.push(extension);
    }
  }
  return model;
}

function emitBlock(body) {
  const text = stripIndent(body);
  if (!text) return "{}";
  const lines = text.split("\n").map((line) => (line.trim() ? `        ${line}` : ""));
  return `{\n${lines.join("\n")}\n    }`;
}

function emitField(field) {
  const props = [];
  if (field.caption) props.push(`caption = ${quote(field.caption)};`);
  if (field.notNull) props.push("notNull = true;");
  if (field.unique) props.push("unique = true;");
  if (field.defaultVal) props.push(`default = ${field.defaultVal};`);
  if (field.editable === false) props.push("editable = false;");
  if (field.visible === false) props.push("visible = false;");
  if (field.searchable) props.push("searchable = true;");
  if (field.mask) props.push(`mask = ${quote(field.mask)};`);
  if (field.dataClassification) props.push(`dataClassification = ${field.dataClassification};`);
  if (field.relationMode === "conditional" && field.relationBranches?.length) {
    const branchLines = field.relationBranches.map((b, idx) => {
      const isLast = idx + 1 === field.relationBranches.length;
      const comma = isLast ? "" : ",";
      const filterPart = b.filter?.trim() ? ` where (${b.filter.trim()})` : "";
      if (b.condition?.trim()) {
        return `        when (${b.condition.trim()}) => ${b.table}.${b.field}${filterPart}${comma}`;
      }
      return `        default => ${b.table}.${b.field}${filterPart}${comma}`;
    });
    props.push(`relation = [\n${branchLines.join("\n")}\n    ];`);
  } else {
    if (field.foreignTable && field.foreignColumn) props.push(`relation = ${field.foreignTable}.${field.foreignColumn};`);
    if (field.onDeleteAction && field.onDeleteAction !== "Restrict" && field.foreignTable) props.push(`onDelete = ${field.onDeleteAction};`);
  }
  if (field.computed) props.push(`computed = ${field.computed.replace(/;$/, "")};`);
  if (field.drillDownPage) props.push(`drillDownPage = ${field.drillDownPage};`);
  for (const extra of field.extras || []) props.push(`${extra.name} = ${extra.value};`);
  if (!props.length && !field.defaultVal) return `    ${field.name}: ${field.dataType};`;
  if (!props.length) return `    ${field.name}: ${field.dataType} = ${field.defaultVal};`;
  return `    ${field.name}: ${field.dataType} {\n        ${props.join("\n        ")}\n    };`;
}

function emitTrigger(trigger) {
  const params = (trigger.params || []).join(", ");
  return `    ${trigger.name}(${params}) ${emitBlock(trigger.body)}`;
}

function emitValidate(fieldName, validate) {
  const params = validate.oldParam ? `${validate.param}, ${validate.oldParam}` : validate.param || "val";
  return `    validate ${fieldName}(${params}) ${emitBlock(validate.body)}`;
}

function emitMethod(method) {
  const vis = method.isPublic === false ? "private " : "public ";
  return `    ${vis}${method.name}(${method.params || ""}) ${emitBlock(method.body)}`;
}

export function emitTableScript(model) {
  const lines = [`table ${model.name} {`];
  if (model.caption) lines.push(`    caption = ${quote(model.caption)};`);
  if (model.description) lines.push(`    description = ${quote(model.description)};`);
  if (model.tableType) lines.push(`    tableType = ${model.tableType};`);
  if (model.dataPerCompany === false) lines.push("    dataPerCompany = false;");
  if (model.lookupPage) lines.push(`    lookupPage = ${model.lookupPage};`);
  if (model.drillDownPage) lines.push(`    drillDownPage = ${model.drillDownPage};`);
  if (model.dataClassification) lines.push(`    dataClassification = ${model.dataClassification};`);
  if (model.obsoleteState && model.obsoleteState !== "None") lines.push(`    obsoleteState = ${model.obsoleteState};`);
  if (model.obsoleteReason) lines.push(`    obsoleteReason = ${quote(model.obsoleteReason)};`);
  if (lines.length > 1) lines.push("");
  for (const field of model.fields) lines.push(emitField(field));
  if (model.primaryKey.length) lines.push("", `    primaryKey(${model.primaryKey.join(", ")});`);
  for (const key of model.keys) {
    const cols = (key.fields || []).filter(Boolean);
    if (cols.length) lines.push(`    key(${cols.join(", ")});`);
  }
  for (const group of model.fieldGroups || []) {
    const cols = (group.fields || []).filter(Boolean);
    if (cols.length) lines.push(`    fieldgroup ${group.name || "DropDown"}(${cols.join(", ")});`);
  }
  lines.push("}");
  return `${lines.join("\n")}\n`;
}

function emitLogicBody(model, bucket) {
  const lines = [];
  const validations = model.fields.filter((field) => field.validate).map((field) => emitValidate(field.name, field.validate));
  lines.push(...validations);
  for (const trigger of model.triggers) lines.push(emitTrigger(trigger));
  for (const method of bucket === "logic" ? model.methods : []) lines.push(emitMethod(method));
  return lines;
}

export function emitLogicScript(model) {
  const lines = emitLogicBody(model, "logic");
  if (!lines.length) return "";
  return `tablelogic ${model.logicName || `${model.name}Logic`} for ${model.name} {\n${lines.join("\n")}\n}\n`;
}

export function emitExtensionScripts(model) {
  return (model.extensions || []).map((extension) => {
    const lines = [];
    for (const validate of extension.validations || []) lines.push(emitValidate(validate.fieldName, validate));
    for (const trigger of extension.triggers || []) lines.push(emitTrigger(trigger));
    for (const method of extension.methods || []) lines.push(emitMethod(method));
    return `tablelogicextension ${extension.name} for ${model.name} {\n${lines.join("\n")}\n}\n`;
  }).join("\n");
}

export function emitDocument(model) {
  moveLogicToCompanion(model);
  const tableScript = emitTableScript(model);
  const logicScript = emitLogicScript(model);
  const extensionScript = emitExtensionScripts(model);
  return {
    tableScript,
    logicScript,
    combined: [tableScript, logicScript, extensionScript].filter(Boolean).join("\n"),
  };
}

function flowFromIr(flow, parentColumns = []) {
  if (!flow) return { computed: "", flowField: null };
  const func = String(flow.func || "Sum").toLowerCase() === "average" ? "avg" : String(flow.func || "sum").toLowerCase();
  const target = flow.target_column ? `${flow.target_table}.${flow.target_column}` : flow.target_table;
  let filter = String(flow.filter_dsl || "").trim();
  if (!filter && Array.isArray(flow.index_columns) && flow.index_columns.length) {
    const parentSet = new Set((parentColumns || []).map((c) => String(c.name || c.field_name || c).toLowerCase()));
    const validCols = parentSet.size > 0
      ? flow.index_columns.filter((col) => parentSet.has(String(col).toLowerCase()))
      : flow.index_columns;
    if (validCols.length) {
      filter = validCols.map((col) => `${col} == ${col}`).join(" && ");
    }
  }
  if (!filter) filter = "1 == 1";
  // Legacy emitters used Assign (`=`); Studio parser requires `==`.
  filter = filter.replace(/(^|[^!<>=])=(?!=)/g, "$1==");
  const computed = `${func}(${target} where { ${filter} })`;
  return parseComputed(computed);
}

export function documentFromDetails(name, details, companions = []) {
  const definition = details?.definition || {};
  const summary = details?.summary || {};
  const model = createEmptyTable(summary.object_name || name);
  model.caption = definition.caption || summary.caption || "";
  if (model.caption === model.name) model.caption = "";
  const tableType = definition.table_type || summary.sub_type || "Normal";
  model.tableType = typeof tableType === "string" ? tableType : "Normal";
  model.dataPerCompany = definition.data_per_company !== false;
  model.dataClassification = normalizeDataClassification(definition.data_classification || summary.data_classification);
  model.packageName = summary.package_name || "";
  model.logicName = `${model.name}Logic`;

  const primary = new Set((definition.primary_key || []).map(String));
  const relations = new Map((details?.relations || []).map((relation) => [relation.from_column, relation]));
  const flows = new Map((definition.flow_fields || []).map((flow) => [flow.name, flow]));
  const columns = Array.isArray(definition.columns) && definition.columns.length
    ? definition.columns
    : (details?.fields || []).map((field) => ({
        name: field.field_name,
        sql_type: field.sql_type || field.field_type,
        data_type: field.field_type,
        is_nullable: field.is_nullable,
        is_unique: field.is_unique,
        is_primary_key: field.is_primary_key,
        default_val: field.default_val,
        caption: field.caption,
        data_classification: field.data_classification,
      }));

  model.fields = columns.map((column) => {
    const columnName = column.name || column.field_name;
    const relation = relations.get(columnName) || column.foreign_key;
    const flow = flowFromIr(flows.get(columnName), columns);
    const caption = column.caption && column.caption !== columnName ? column.caption : "";
    const conditionalBranches = (column.conditional_relation || []).map((b) => ({
      condition: b.condition || "",
      table: b.target_table,
      field: b.target_column,
      filter: b.table_filter || "",
    }));
    const relationMode = conditionalBranches.length ? "conditional" : "simple";
    return createField({
      name: columnName,
      dataType: bosTypeFromSql(column.data_type || column.field_type || column.sql_type),
      notNull: column.is_nullable === false || primary.has(columnName) || column.is_primary_key,
      unique: Boolean(column.is_unique),
      isPrimaryKey: primary.has(columnName) || Boolean(column.is_primary_key),
      defaultVal: column.default_val || column.default_value || "",
      caption,
      dataClassification: normalizeDataClassification(column.data_classification),
      foreignTable: relation?.to_table || relation?.target_table || "",
      foreignColumn: relation?.to_column || relation?.target_column || "",
      onDeleteAction: normalizeDelete(relation?.on_delete),
      relationMode,
      relationBranches: conditionalBranches,
      computed: flow.computed,
      flowField: flow.flowField,
    });
  });
  // FlowFields live outside `columns` in IR — append any that were not merged onto a column.
  for (const [flowName, flowIr] of flows) {
    if (model.fields.some((field) => field.name === flowName)) continue;
    const flow = flowFromIr(flowIr, columns);
    model.fields.push(
      createField({
        name: flowName,
        dataType: "Integer",
        caption: flowName,
        computed: flow.computed,
        flowField: flow.flowField,
        editable: false,
      })
    );
  }
  const pkFieldNames = new Set(model.fields.filter((field) => field.isPrimaryKey).map((field) => field.name));
  const orderedPk = (definition.primary_key || [])
    .map(String)
    .filter((col) => pkFieldNames.has(col));
  for (const field of model.fields) {
    if (field.isPrimaryKey && !orderedPk.includes(field.name)) orderedPk.push(field.name);
  }
  model.primaryKey = orderedPk;

  for (const index of definition.indexes || []) {
    const fields = index.columns || [];
    const sameAsPk = fields.length === model.primaryKey.length && fields.every((col, i) => col === model.primaryKey[i]);
    if (!sameAsPk && fields.length) model.keys.push({ id: uid("k"), fields: [...fields] });
  }

  for (const group of definition.field_groups || []) {
    const fields = group.fields || group.columns || [];
    if (fields.length) {
      model.fieldGroups.push({ id: uid("g"), name: group.name || "DropDown", fields: [...fields] });
    }
  }

  for (const trigger of definition.triggers || []) {
    const synthesized = String(trigger.name || "").match(/^onValidate_(.+)$/i);
    if (synthesized) {
      const raw = synthesized[1].toLowerCase();
      const field = model.fields.find((candidate) => {
        const snake = candidate.name.replace(/[A-Z]/g, (letter) => `_${letter.toLowerCase()}`).replace(/^_/, "").toLowerCase();
        return candidate.name.toLowerCase() === raw || snake === raw;
      });
      if (field && !field.validate) {
        field.validate = {
          param: trigger.params?.[0] || "val",
          oldParam: "",
          body: stripIndent(trigger.script || ""),
          home: "logic",
        };
      }
      continue;
    }
    model.triggers.push({
      id: uid("t"),
      name: trigger.name,
      params: trigger.params?.length ? trigger.params : ["rec", "ctx"],
      body: stripIndent(trigger.script || ""),
      home: "logic",
    });
  }

  for (const companion of companions) {
    const def = companion.details?.definition || companion.definition || companion;
    const kind = companion.kind || "tablelogic";
    if (kind === "tablelogicextension") {
      const extension = {
        name: def.name || companion.details?.summary?.object_name || "Extension",
        validations: (def.field_validations || []).map((item) => ({
          fieldName: item.field_name,
          param: item.param_name || "val",
          oldParam: item.old_param_name || "",
          body: stripIndent(item.script || ""),
          home: "extension",
        })),
        triggers: (def.triggers || []).map((trigger) => ({
          id: uid("t"),
          name: trigger.name,
          params: trigger.params?.length ? trigger.params : ["rec", "ctx"],
          body: stripIndent(trigger.script || ""),
          home: "extension",
        })),
        methods: (def.methods || []).map((method) => ({
          id: uid("m"),
          name: method.name,
          isPublic: method.is_public !== false,
          params: Array.isArray(method.params) ? method.params.map((param) => param[0] || param).join(", ") : "",
          body: stripIndent(method.script || ""),
          home: "extension",
        })),
      };
      model.extensions.push(extension);
      continue;
    }
    model.logicName = def.name || companion.details?.summary?.object_name || model.logicName;
    for (const item of def.field_validations || []) {
      const field = model.fields.find((candidate) => candidate.name === item.field_name);
      const validate = {
        param: item.param_name || "val",
        oldParam: item.old_param_name || "",
        body: stripIndent(item.script || ""),
        home: "logic",
      };
      if (field) field.validate = validate;
    }
    for (const trigger of def.triggers || []) {
      const existing = model.triggers.find((item) => item.name === trigger.name);
      const next = {
        id: existing?.id || uid("t"),
        name: trigger.name,
        params: trigger.params?.length ? trigger.params : ["rec", "ctx"],
        body: stripIndent(trigger.script || existing?.body || ""),
        home: "logic",
      };
      if (existing) Object.assign(existing, next);
      else model.triggers.push(next);
    }
    for (const method of def.methods || []) {
      model.methods.push({
        id: uid("m"),
        name: method.name,
        isPublic: method.is_public !== false,
        params: Array.isArray(method.params) ? method.params.map((param) => (Array.isArray(param) ? param[0] : param)).join(", ") : "",
        body: stripIndent(method.script || ""),
        home: "logic",
      });
    }
  }
  return model;
}

function normalizeDelete(value) {
  const text = String(value || "Restrict").toLowerCase();
  if (text.includes("cascade")) return "Cascade";
  if (text.includes("null")) return "SetNull";
  return "Restrict";
}

export function adoptModel(target, next) {
  target.name = next.name;
  target.caption = next.caption;
  target.description = next.description;
  target.tableType = next.tableType;
  target.dataPerCompany = next.dataPerCompany;
  target.lookupPage = next.lookupPage;
  target.drillDownPage = next.drillDownPage;
  target.dataClassification = next.dataClassification;
  target.obsoleteState = next.obsoleteState;
  target.obsoleteReason = next.obsoleteReason;
  target.packageName = next.packageName;
  target.logicName = next.logicName;
  target.fields = next.fields;
  target.primaryKey = next.primaryKey;
  target.keys = next.keys;
  target.fieldGroups = next.fieldGroups || [];
  target.triggers = next.triggers;
  target.methods = next.methods;
  target.extensions = next.extensions;
}

export const FIELD_PRESETS = [
  {
    id: "audit_stamp",
    name: "Audit Stamp",
    description: "Tracking fields for created/modified timestamps and user IDs",
    fields: [
      { name: "createdAt", caption: "Created At", dataType: "DateTime", notNull: true, defaultVal: "now()" },
      { name: "createdBy", caption: "Created By", dataType: "String(50)", notNull: true },
      { name: "modifiedAt", caption: "Modified At", dataType: "DateTime" },
      { name: "modifiedBy", caption: "Modified By", dataType: "String(50)" },
    ],
  },
  {
    id: "address_block",
    name: "Address Block",
    description: "Standard postal address fields",
    fields: [
      { name: "addressLine1", caption: "Address Line 1", dataType: "String(100)" },
      { name: "addressLine2", caption: "Address Line 2", dataType: "String(100)" },
      { name: "city", caption: "City", dataType: "String(50)" },
      { name: "stateOrProvince", caption: "State / Province", dataType: "String(50)" },
      { name: "postalCode", caption: "Postal Code", dataType: "String(20)" },
      { name: "countryCode", caption: "Country Code", dataType: "String(10)" },
    ],
  },
  {
    id: "contact_details",
    name: "Contact Details",
    description: "Communication channels for phone, email, and web",
    fields: [
      { name: "contactName", caption: "Contact Name", dataType: "String(100)" },
      { name: "phoneNo", caption: "Phone No.", dataType: "String(30)" },
      { name: "mobilePhoneNo", caption: "Mobile Phone No.", dataType: "String(30)" },
      { name: "email", caption: "Email", dataType: "String(100)" },
      { name: "websiteUrl", caption: "Website", dataType: "String(255)" },
    ],
  },
  {
    id: "financial_line",
    name: "Financial Line",
    description: "Standard commercial quantity, rate, discount, and amount fields",
    fields: [
      { name: "quantity", caption: "Quantity", dataType: "Decimal(18, 4)", defaultVal: "0" },
      { name: "unitPrice", caption: "Unit Price", dataType: "Decimal(18, 4)", defaultVal: "0" },
      { name: "discountPercent", caption: "Discount %", dataType: "Decimal(5, 2)", defaultVal: "0" },
      { name: "lineAmount", caption: "Line Amount", dataType: "Decimal(18, 2)", defaultVal: "0" },
    ],
  },
  {
    id: "status_workflow",
    name: "Status & Workflow",
    description: "Document state, posting flag and date",
    fields: [
      { name: "status", caption: "Status", dataType: "Enum(DocumentStatus)", defaultVal: '"Draft"' },
      { name: "posted", caption: "Posted", dataType: "Boolean", defaultVal: "false" },
      { name: "postingDate", caption: "Posting Date", dataType: "Date" },
    ],
  },
];

export function parseSpreadsheetFields(text) {
  if (!text || typeof text !== "string") return [];
  const lines = text.split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
  const results = [];
  for (const line of lines) {
    let parts;
    if (line.includes("\t")) {
      parts = line.split("\t").map((p) => p.trim());
    } else if (line.includes(";")) {
      parts = line.split(";").map((p) => p.trim());
    } else if (line.includes(",")) {
      parts = line.split(",").map((p) => p.trim());
    } else {
      parts = [line.trim()];
    }

    if (!parts.length || !parts[0]) continue;
    const rawFirst = parts[0];
    let caption = rawFirst;
    let name = toCamelCaseIdentifier(rawFirst);
    let rawType = parts[1] || "String(50)";
    let paramLen = parts[2] || "";

    if (/^\d+$/.test(rawType)) {
      paramLen = rawType;
      rawType = "String";
    }

    let finalType = bosTypeFromSql(rawType);
    const textLenTypes = /^(String|Code|Name|Description|Secret|PasswordHash|Email|Phone|Url|IpAddress|Hash256)$/i;
    const numTypes = /^(Decimal|Money|Amount|Quantity|UnitPrice|Percent)$/i;

    if (paramLen && textLenTypes.test(finalType) && !finalType.includes("(")) {
      finalType = `${finalType}(${paramLen})`;
    } else if (paramLen && numTypes.test(finalType) && !finalType.includes("(")) {
      finalType = `${finalType}(${paramLen.includes(",") ? paramLen : `${paramLen}, 2`})`;
    }

    results.push({
      name: name || `field_${results.length + 1}`,
      caption: caption || name,
      dataType: finalType,
      notNull: parts.some((p) => /^(required|not\s*null|true)$/i.test(p)),
      unique: parts.some((p) => /^(unique)$/i.test(p)),
      defaultVal: "",
    });
  }
  return results;
}

export function generateCompanionPages(table) {
  const tableName = table.name || "Table";
  const tableCaption = table.caption || tableName;
  const fields = table.fields?.length ? table.fields : [{ name: "code", caption: "Code" }];

  const listFields = fields
    .filter((f) => !/^(password|secret|hash|salt|token)/i.test(f.name))
    .slice(0, 10);

  const listFieldEntries = listFields
    .map((f) => `                field(${f.name}) {\n                    caption = "${(f.caption || f.name).replace(/"/g, '\\"')}";\n                }`)
    .join("\n");

  const auditFieldNames = new Set(["createdAt", "createdBy", "modifiedAt", "modifiedBy"]);
  const nonAuditFields = fields.filter((f) => !auditFieldNames.has(f.name));
  const auditFields = fields.filter((f) => auditFieldNames.has(f.name));

  const generalFields = nonAuditFields.slice(0, 8);
  const detailFields = nonAuditFields.slice(8);

  const cardGeneralEntries = generalFields
    .map((f) => `                field(${f.name}) {\n                    caption = "${(f.caption || f.name).replace(/"/g, '\\"')}";\n                }`)
    .join("\n");

  let cardDetailsSection = "";
  if (detailFields.length > 0) {
    const detailEntries = detailFields
      .map((f) => `                field(${f.name}) {\n                    caption = "${(f.caption || f.name).replace(/"/g, '\\"')}";\n                }`)
      .join("\n");
    cardDetailsSection = `\n            group(Details) {\n                caption = "Details";\n${detailEntries}\n            }`;
  }

  let cardAuditSection = "";
  if (auditFields.length > 0) {
    const auditEntries = auditFields
      .map((f) => `                field(${f.name}) {\n                    caption = "${(f.caption || f.name).replace(/"/g, '\\"')}";\n                }`)
      .join("\n");
    cardAuditSection = `\n            group(Audit) {\n                caption = "Audit Trail";\n${auditEntries}\n            }`;
  }

  const listPageCode = `page ${tableName}List for ${tableName} {
    pageType = Worksheet;
    cardPage = ${tableName}Card;
    caption = "${tableCaption.replace(/"/g, '\\"')} List";

    layout {
        area(Content) {
            repeater(${tableName}Repeater) {
${listFieldEntries}
            }
        }
    }
}`;

  const cardPageCode = `page ${tableName}Card for ${tableName} {
    pageType = Card;
    caption = "${tableCaption.replace(/"/g, '\\"')} Card";

    layout {
        area(Content) {
            group(General) {
                caption = "General";
${cardGeneralEntries}
            }${cardDetailsSection}${cardAuditSection}
        }
    }
}`;

  return {
    listPageName: `${tableName}List`,
    cardPageName: `${tableName}Card`,
    listPageCode,
    cardPageCode,
    combinedCode: `${listPageCode}\n\n${cardPageCode}\n`,
  };
}
