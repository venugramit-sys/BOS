/**
 * Live catalog context shared with Monaco providers (persisted on globalThis across HMR).
 * Updated dynamically by MonacoCodeStudio / monacoLspProvider.
 */
export const liveWorkspaceCatalog =
    globalThis.__bosLiveWorkspaceCatalog ||
    (globalThis.__bosLiveWorkspaceCatalog = {
        tables: new Map(),         // name -> { name, fields: [{ name, data_type, enum_name, is_primary_key, is_flow_field }], description }
        enums: new Map(),          // name -> { name, values: [string] }
        codeunits: new Map(),      // name -> { name, methods: [{ name, params, return_type }] }
        interfaces: new Map(),     // name -> { name, methods: [string] }
        pages: new Map(),          // name -> { name, source_table, page_type, controls, actions }
        views: new Map(),          // name -> { name, source_table, fields }
        queries: new Map(),        // name -> { name, source_table, columns }
        reports: new Map(),        // name -> { name, source_table, dataitems, parameters }
        statemachines: new Map(),  // name -> { name, target_table, field_name, states, transitions }
        permissionsets: new Map(), // name -> { name, permissions }
        navmenus: new Map()        // name -> { name, role, items }
    });

// Ensure freshly added catalog collections exist even across HMR reloads
for (const col of [
    "tables", "enums", "codeunits", "interfaces", "pages", "views",
    "queries", "reports", "statemachines", "permissionsets", "navmenus"
]) {
    if (!(liveWorkspaceCatalog[col] instanceof Map)) {
        liveWorkspaceCatalog[col] = new Map();
    }
}

export const availableIconNames =
    globalThis.__bosAvailableIconNames ||
    (globalThis.__bosAvailableIconNames = new Set());

export function setAvailableIconsForIntelliSense(icons = []) {
    availableIconNames.clear();
    if (!icons) return;
    for (const icon of icons) {
        if (typeof icon === "string" && icon.trim()) {
            availableIconNames.add(icon.trim());
        }
    }
}

/**
 * Update the live catalog context used by BOS-Script IntelliSense providers.
 * When `catalogData.replace` is true, replaces the catalog maps with only the active database's objects
 * (while preserving already-loaded field/method schemas when incoming items omit details).
 * @param {object} catalogData
 */
export function updateBosScriptCatalogContext(catalogData = {}) {
    const shouldReplace = Boolean(catalogData.replace);

    if (Array.isArray(catalogData.tables)) {
        const previousTables = new Map(liveWorkspaceCatalog.tables);
        if (shouldReplace) liveWorkspaceCatalog.tables.clear();
        for (const t of catalogData.tables) {
            if (!t || !t.name) continue;
            const existing = previousTables.get(t.name) || { name: t.name, fields: [] };
            liveWorkspaceCatalog.tables.set(t.name, {
                ...existing,
                ...t,
                fields: Array.isArray(t.fields) && t.fields.length > 0 ? t.fields : existing.fields
            });
        }
    }
    if (Array.isArray(catalogData.enums)) {
        const prev = new Map(liveWorkspaceCatalog.enums);
        if (shouldReplace) liveWorkspaceCatalog.enums.clear();
        for (const e of catalogData.enums) {
            if (!e || !e.name) continue;
            const existing = prev.get(e.name) || { name: e.name, values: [] };
            liveWorkspaceCatalog.enums.set(e.name, {
                ...existing,
                ...e,
                values: Array.isArray(e.values) && e.values.length > 0 ? e.values : existing.values
            });
        }
    }
    if (Array.isArray(catalogData.codeunits)) {
        const prev = new Map(liveWorkspaceCatalog.codeunits);
        if (shouldReplace) liveWorkspaceCatalog.codeunits.clear();
        for (const c of catalogData.codeunits) {
            if (!c || !c.name) continue;
            const existing = prev.get(c.name) || { name: c.name, methods: [] };
            liveWorkspaceCatalog.codeunits.set(c.name, {
                ...existing,
                ...c,
                methods: Array.isArray(c.methods) && c.methods.length > 0 ? c.methods : existing.methods
            });
        }
    }
    if (Array.isArray(catalogData.interfaces)) {
        if (shouldReplace) liveWorkspaceCatalog.interfaces.clear();
        for (const iface of catalogData.interfaces) {
            if (!iface || !iface.name) continue;
            liveWorkspaceCatalog.interfaces.set(iface.name, iface);
        }
    }
    if (Array.isArray(catalogData.pages)) {
        if (shouldReplace) liveWorkspaceCatalog.pages.clear();
        for (const p of catalogData.pages) {
            if (!p || !p.name) continue;
            liveWorkspaceCatalog.pages.set(p.name, {
                name: p.name,
                source_table: p.source_table || null,
                page_type: p.page_type || "Card",
                controls: Array.isArray(p.controls) ? p.controls : [],
                actions: Array.isArray(p.actions) ? p.actions : []
            });
        }
    }
    if (Array.isArray(catalogData.views)) {
        if (shouldReplace) liveWorkspaceCatalog.views.clear();
        for (const v of catalogData.views) {
            if (!v || !v.name) continue;
            liveWorkspaceCatalog.views.set(v.name, {
                name: v.name,
                source_table: v.source_table || null,
                fields: Array.isArray(v.fields) ? v.fields : []
            });
        }
    }
    if (Array.isArray(catalogData.queries)) {
        if (shouldReplace) liveWorkspaceCatalog.queries.clear();
        for (const q of catalogData.queries) {
            if (!q || !q.name) continue;
            liveWorkspaceCatalog.queries.set(q.name, {
                name: q.name,
                source_table: q.source_table || null,
                columns: Array.isArray(q.columns) ? q.columns : []
            });
        }
    }
    if (Array.isArray(catalogData.reports)) {
        if (shouldReplace) liveWorkspaceCatalog.reports.clear();
        for (const r of catalogData.reports) {
            if (!r || !r.name) continue;
            liveWorkspaceCatalog.reports.set(r.name, {
                name: r.name,
                source_table: r.source_table || null,
                dataitems: Array.isArray(r.dataitems) ? r.dataitems : [],
                parameters: Array.isArray(r.parameters) ? r.parameters : []
            });
        }
    }
    if (Array.isArray(catalogData.statemachines)) {
        if (shouldReplace) liveWorkspaceCatalog.statemachines.clear();
        for (const sm of catalogData.statemachines) {
            if (!sm || !sm.name) continue;
            liveWorkspaceCatalog.statemachines.set(sm.name, {
                name: sm.name,
                target_table: sm.target_table || null,
                field_name: sm.field_name || null,
                states: Array.isArray(sm.states) ? sm.states : [],
                transitions: Array.isArray(sm.transitions) ? sm.transitions : []
            });
        }
    }
    if (Array.isArray(catalogData.permissionsets)) {
        if (shouldReplace) liveWorkspaceCatalog.permissionsets.clear();
        for (const ps of catalogData.permissionsets) {
            if (!ps || !ps.name) continue;
            liveWorkspaceCatalog.permissionsets.set(ps.name, {
                name: ps.name,
                permissions: Array.isArray(ps.permissions) ? ps.permissions : []
            });
        }
    }
    if (Array.isArray(catalogData.navmenus)) {
        if (shouldReplace) liveWorkspaceCatalog.navmenus.clear();
        for (const nm of catalogData.navmenus) {
            if (!nm || !nm.name) continue;
            liveWorkspaceCatalog.navmenus.set(nm.name, {
                name: nm.name,
                role: nm.role || null,
                items: Array.isArray(nm.items) ? nm.items : []
            });
        }
    }
}

/**
 * Register a single table schema (e.g., from /api/meta/tables/:name/schema) into live IntelliSense.
 */
export function registerTableSchemaForIntelliSense(tableName, fields = []) {
    if (!tableName) return;
    const normalizedFields = (Array.isArray(fields) ? fields : [])
        .map((f) => {
            const rawType = f.data_type || f.field_type || f.sql_type || f.type || "any";
            const enumMatch = String(rawType).match(/^Enum\(([^)]+)\)/i) || String(rawType).match(/^([A-Za-z_][A-Za-z0-9_]*)Enum\b/);
            return {
                name: f.name || f.field_name || f.column_name,
                data_type: rawType,
                enum_name: f.enum_name || (enumMatch ? enumMatch[1].trim() : null),
                is_primary_key: Boolean(f.is_primary_key),
                is_flow_field: Boolean(f.is_flow_field || f.is_flowfield)
            };
        })
        .filter((f) => Boolean(f.name));

    const existing = liveWorkspaceCatalog.tables.get(tableName) || { name: tableName, fields: [] };
    liveWorkspaceCatalog.tables.set(tableName, {
        ...existing,
        name: tableName,
        fields: normalizedFields.length > 0 ? normalizedFields : existing.fields
    });
}

/**
 * Parse `declare interface <Table>Record { ... }`, `declare type <Enum>Enum = ...`,
 * and `declare interface <Name>Codeunit { ... }` from `/api/meta/ambient.d.ts`
 * so active database tables, enum columns, and codeunit procedures are populated immediately.
 */
export function hydrateCatalogFromAmbientDts(dtsText = "") {
    if (!dtsText || typeof dtsText !== "string") return;

    const recordRe = /(?:declare\s+)?interface\s+([A-Za-z_][A-Za-z0-9_]*)Record\s*\{([\s\S]*?)\}/g;
    let match;
    while ((match = recordRe.exec(dtsText)) !== null) {
        const tableName = match[1];
        const body = match[2] || "";
        const fields = [];
        const lines = body.split("\n");
        let lastComment = "";

        for (const rawLine of lines) {
            const line = rawLine.trim();
            if (line.startsWith("/**") && line.endsWith("*/")) {
                lastComment = line;
                continue;
            }
            const propMatch = line.match(/^(readonly\s+)?([A-Za-z_][A-Za-z0-9_]*)\??\s*:\s*([^;(]+);$/);
            if (propMatch) {
                const isReadonly = Boolean(propMatch[1]);
                const fName = propMatch[2];
                const fType = propMatch[3].trim();
                const isFlow = isReadonly || lastComment.includes("FlowField");
                const isPk = lastComment.includes("@primaryKey") || fName === "id" || fName === "code" || fName === "no";
                const bosTypeMatch = lastComment.match(/@bosType\s+([^\s*]+)/);
                const bosType = bosTypeMatch ? bosTypeMatch[1].trim() : null;
                const enumTypeMatch =
                    (bosType && bosType.match(/^Enum\(([^)]+)\)$/i)) ||
                    fType.match(/^([A-Za-z_][A-Za-z0-9_]*)Enum\b/);
                fields.push({
                    name: fName,
                    data_type: bosType || fType,
                    enum_name: enumTypeMatch ? enumTypeMatch[1].trim() : null,
                    is_primary_key: isPk,
                    is_flow_field: isFlow
                });
            }
            lastComment = "";
        }

        if (tableName && fields.length > 0) {
            registerTableSchemaForIntelliSense(tableName, fields);
        }
    }

    const enumRe = /(?:declare\s+)?type\s+([A-Za-z_][A-Za-z0-9_]*)Enum\s*=\s*([^;]+);/g;
    let enumMatch;
    while ((enumMatch = enumRe.exec(dtsText)) !== null) {
        const enumName = enumMatch[1];
        const rawVals = enumMatch[2] || "";
        const values = Array.from(rawVals.matchAll(/"([^"]+)"/g)).map((m) => m[1]);
        if (enumName && values.length > 0) {
            liveWorkspaceCatalog.enums.set(enumName, { name: enumName, values });
        }
    }

    const codeunitRe = /(?:declare\s+)?interface\s+([A-Za-z_][A-Za-z0-9_]*)Codeunit\s*\{([\s\S]*?)\}/g;
    let cuMatch;
    while ((cuMatch = codeunitRe.exec(dtsText)) !== null) {
        const cuName = cuMatch[1];
        const body = cuMatch[2] || "";
        const methods = [];
        for (const rawLine of body.split("\n")) {
            const m = rawLine.trim().match(/^([A-Za-z_][A-Za-z0-9_]*)\s*\(([^)]*)\)\s*(?::\s*([^;]+))?;/);
            if (m) {
                methods.push({
                    name: m[1],
                    params: m[2].trim(),
                    return_type: (m[3] || "any").trim()
                });
            }
        }
        const existing = liveWorkspaceCatalog.codeunits.get(cuName) || { name: cuName, methods: [] };
        liveWorkspaceCatalog.codeunits.set(cuName, {
            ...existing,
            name: cuName,
            methods: methods.length > 0 ? methods : existing.methods
        });
    }
}

/**
 * Resolve a known table name (case-insensitive) from the active catalog or current document.
 */
export function resolveKnownTableName(candidate, docSymbols = [], targetTable = null) {
    if (!candidate) return null;
    const clean = candidate.replace(/Record$/, "");
    if (liveWorkspaceCatalog.tables.has(clean)) return clean;
    if (targetTable && targetTable.toLowerCase() === clean.toLowerCase()) return targetTable;
    for (const key of liveWorkspaceCatalog.tables.keys()) {
        if (key.toLowerCase() === clean.toLowerCase()) return key;
    }
    for (const sym of docSymbols) {
        if (sym.kind === "table" && sym.name && sym.name.toLowerCase() === clean.toLowerCase()) {
            return sym.name;
        }
    }
    return null;
}

/**
 * Map a BOS-Script or SQL field type (e.g., `String(100)`, `Decimal(18, 2)`, `Integer`, `Boolean`, `DateTime`, `Json`)
 * to its corresponding primitive runtime category for IntelliSense (`string`, `decimal`, `number`, `boolean`, `date`, `json`).
 */
function inferPrimitiveKindFromFieldType(dataType = "") {
    const dt = String(dataType || "").toLowerCase().trim();
    if (!dt) return null;
    if (
        dt === "decimal" ||
        dt.startsWith("decimal(") ||
        dt.startsWith("numeric(") ||
        dt === "money" ||
        dt === "amount" ||
        dt === "unitprice" ||
        dt === "quantity" ||
        dt === "percent"
    ) {
        return "decimal";
    }
    if (
        dt === "string" ||
        dt.startsWith("string(") ||
        dt === "text" ||
        dt === "code" ||
        dt.startsWith("code(") ||
        dt === "name" ||
        dt.startsWith("name(") ||
        dt === "description" ||
        dt.startsWith("description(") ||
        dt === "uuid" ||
        dt === "id" ||
        dt === "guid" ||
        dt === "email" ||
        dt === "phone" ||
        dt === "url" ||
        dt === "secret" ||
        dt === "passwordhash" ||
        dt === "ipaddress" ||
        dt === "hash256" ||
        dt.startsWith("varchar") ||
        dt.startsWith("char")
    ) {
        return "string";
    }
    if (
        dt === "integer" ||
        dt.startsWith("integer(") ||
        dt === "int" ||
        dt === "bigint" ||
        dt === "biginteger" ||
        dt === "durationminutes" ||
        dt === "rating" ||
        dt.startsWith("rating(") ||
        dt === "number" ||
        dt === "float"
    ) {
        return "number";
    }
    if (dt === "boolean" || dt === "bool") {
        return "boolean";
    }
    if (
        dt === "date" ||
        dt === "datetime" ||
        dt === "postingdate" ||
        dt === "createdat" ||
        dt === "updatedat" ||
        dt === "time" ||
        dt.startsWith("timestamp")
    ) {
        return "date";
    }
    if (dt === "json" || dt === "jsonb" || dt === "object") {
        return "json";
    }
    return null;
}

/**
 * Look up a catalog entry case-insensitively across any `liveWorkspaceCatalog` Map.
 */
function getCatalogEntry(map, name) {
    if (!map || !name) return null;
    if (map.has(name)) return map.get(name);
    const lower = String(name).toLowerCase();
    for (const [k, v] of map.entries()) {
        if (k.toLowerCase() === lower) return v;
    }
    return null;
}

/**
 * Look up a field's declared type on a table (consulting both live catalog and current buffer `localFields`).
 */
export function resolveTableFieldPrimitiveKind(tableName, fieldName, localFields = [], targetTable = null) {
    if (!fieldName) return null;
    const fLower = fieldName.toLowerCase();
    if (!tableName || (targetTable && tableName.toLowerCase() === targetTable.toLowerCase())) {
        const localHit = localFields.find((lf) => lf.name.toLowerCase() === fLower);
        if (localHit && localHit.data_type) {
            return inferPrimitiveKindFromFieldType(localHit.data_type);
        }
    }
    const tbl = getCatalogEntry(liveWorkspaceCatalog.tables, tableName);
    if (tbl && Array.isArray(tbl.fields)) {
        const catHit = tbl.fields.find((f) => (f.name || f.column_name || "").toLowerCase() === fLower);
        if (catHit) {
            return inferPrimitiveKindFromFieldType(catHit.data_type || catHit.type);
        }
    }
    return null;
}

function advanceScanDelta(line, scanState) {
    let delta = 0;
    for (let j = 0; j < line.length; j++) {
        const ch = line[j];
        const next = j + 1 < line.length ? line[j + 1] : "";
        if (scanState.mode === "block") {
            if (ch === "*" && next === "/") {
                scanState.mode = "code";
                j++;
            }
            continue;
        }
        if (scanState.mode === "string") {
            if (ch === "\\") {
                j++;
                continue;
            }
            if (ch === scanState.quote) {
                scanState.mode = "code";
                scanState.quote = null;
            }
            continue;
        }
        if (ch === "/" && next === "/") break;
        if (ch === "/" && next === "*") {
            scanState.mode = "block";
            j++;
            continue;
        }
        if (ch === '"' || ch === "'" || ch === "`") {
            scanState.mode = "string";
            scanState.quote = ch;
            continue;
        }
        if (ch === "{") delta += 1;
        else if (ch === "}") delta -= 1;
    }
    if (scanState.mode === "string") {
        // Unclosed single/double quote doesn't leak across lines in property/header scanning unless template literal
        if (scanState.quote !== "`") {
            scanState.mode = "code";
            scanState.quote = null;
        }
    }
    return delta;
}

const META_HEADER_RE = /^\s*(table|tableextension|tablelogic|tablelogicextension|statemachine|statemachineextension|codeunit|interface|enum|enumextension|permissionset|view|query|page|pageextension|navmenu|menu|report|reportextension|custommetadata|job|wasmplugin)\s+([A-Za-z_][A-Za-z0-9_]*)(?:\s+(?:extends|for|implements)\s+([A-Za-z_][A-Za-z0-9_]*(?:\.[A-Za-z_][A-Za-z0-9_]*)?))?/;

/**
 * Parse the current editor buffer to extract meta-objects, fields, page variables, controls, actions,
 * states, methods, and local variable types (`localVarTypes`).
 * When `cursorLine` (1-based) is provided, scopes `targetTable` / `currentMetaObject` to the enclosing meta-object.
 */
export function parseDocumentSymbolsAndContext(source = "", cursorLine = null) {
    const lines = source.split("\n");
    const objects = [];
    const symbols = [];
    const tableLocalFieldsMap = new Map();
    const tableLocalActionsMap = new Map();

    const SINGLE_RECORD_METHODS = new Set([
        "get", "getOrThrow", "findById", "first", "findFirst", "last",
        "create", "insert", "update", "modify", "upsert", "lock", "require", "requireActive", "lockRequired", "ensure"
    ]);
    const ARRAY_RECORD_METHODS = new Set(["find", "findMany", "createMany", "insertMany", "getMany"]);

    const fieldRe = /^\s*([A-Za-z_][A-Za-z0-9_]*)\s*:\s*([A-Za-z_][A-Za-z0-9_<>()[\]\s,|]*?)(?:\s+(?:notNull|unique|default|flowField|computed|caption|editable|visible|relation|onDelete|dataClassification|series|check|validate|;)|\s*(?:;|=|\{))/;
    const methodRe = /^\s*(?:async\s+)?(?:procedure|function)\s+([A-Za-z_][A-Za-z0-9_]*)\s*\(([^)]*)\)(?:\s*:\s*([A-Za-z_][A-Za-z0-9_<>[\]\s|]*))?/;
    const triggerRe = /^\s*(onInsert|onModify|onDelete|onRename|beforeInsert|afterInsert|beforeModify|afterModify|beforeDelete|afterDelete|onOpenPage|onAfterGetRecord|onNewRecord|onInsertRecord|onModifyRecord|onDeleteRecord|onClosePage|onValidate|onLookup|onDrillDown|onAssistEdit|onAction|onInitReport|onPreReport|onPostReport|onPreDataItem|onPostDataItem|guard|onTransition|effect)\s*\(([^)]*)\)/;
    const stateBlockRe = /^\s*(?:initial\s+)?state\s+([A-Za-z_][A-Za-z0-9_]*)/;
    const statesArrayRe = /^\s*states\s*(?:=|:)\s*\[([^\]]*)\]/;
    const transitionRe = /^\s*transition\s+([A-Za-z_][A-Za-z0-9_]*)\s+from\s+([A-Za-z_][A-Za-z0-9_]*)\s+to\s+([A-Za-z_][A-Za-z0-9_]*)/;
    const keyRe = /^\s*(primaryKey|key|fieldgroup)\s*\(([^)]*)\)/;
    const sourceTablePropRe = /^\s*(?:sourceTable|source_table|dataset|tableNo|from)\s*(?:=|:)\s*["']?([A-Za-z_][A-Za-z0-9_]*)["']?\s*(?:;|$)/;
    const pageTypePropRe = /^\s*(?:pageType|page_type|layout)\s*(?:=|:)\s*["']?([A-Za-z_][A-Za-z0-9_]*)["']?\s*(?:;|$)/;
    const dataitemRe = /^\s*dataitem\s*\(\s*([A-Za-z_][A-Za-z0-9_]*)\s*(?:;|,)\s*([A-Za-z_][A-Za-z0-9_]*)\s*\)/;
    const actionDeclRe = /^\s*action\s*\(\s*([A-Za-z_][A-Za-z0-9_]*)\s*\)/;
    const controlDeclRe = /^\s*(?:group|repeater|field|part|grid|flex|tabs|tab|card|wizardstep|container)\s*\(\s*([A-Za-z_][A-Za-z0-9_]*)(?:\s*[,;]\s*([A-Za-z_][A-Za-z0-9_]*))?/;
    const enumValueRe = /^\s*value\s*\(\s*(?:[^,;)]+\s*[,;]\s*)?([A-Za-z_][A-Za-z0-9_]*)\s*\)/;

    let activeObj = null;
    let depth = 0;
    let inVariablesBlock = false;
    let variablesBraceDepth = 0;
    const scanState = { mode: "code", quote: null };

    const createObjectState = (kind, name, related, lineNum) => {
        const normKind = kind === "menu" ? "navmenu" : kind;
        let initialTable = null;
        let initialPageType = normKind === "page" ? "Card" : null;
        if (normKind === "table") {
            initialTable = name;
        } else if (related) {
            const baseRel = related.split(".")[0];
            if (["tableextension", "tablelogic", "tablelogicextension", "page", "report"].includes(normKind)) {
                initialTable = baseRel;
            } else if (normKind === "statemachine") {
                initialTable = baseRel;
            } else if (normKind === "statemachineextension") {
                const smCat = getCatalogEntry(liveWorkspaceCatalog.statemachines, baseRel);
                const docSm = objects.find((o) => o.kind === "statemachine" && o.name === baseRel);
                initialTable = smCat?.target_table || docSm?.targetTable || null;
            } else if (normKind === "pageextension") {
                const pgCat = getCatalogEntry(liveWorkspaceCatalog.pages, baseRel);
                const docPg = objects.find((o) => o.kind === "page" && o.name === baseRel);
                initialTable = pgCat?.source_table || docPg?.targetTable || null;
                initialPageType = pgCat?.page_type || docPg?.pageType || null;
            } else if (normKind === "reportextension") {
                const rptCat = getCatalogEntry(liveWorkspaceCatalog.reports, baseRel);
                const docRpt = objects.find((o) => o.kind === "report" && o.name === baseRel);
                initialTable = rptCat?.source_table || docRpt?.targetTable || null;
            }
        }
        return {
            kind: normKind,
            name,
            related: related || null,
            line: lineNum,
            startLine: lineNum,
            endLine: Infinity,
            children: [],
            targetTable: initialTable,
            pageType: initialPageType,
            localFields: [],
            pageVariables: [],
            localStates: [],
            localActions: [],
            localControls: [],
            localMethods: [],
            localEnumValues: [],
            dataitemTables: new Map(),
            localVarTypes: new Map()
        };
    };

    for (let i = 0; i < lines.length; i++) {
        const line = lines[i];
        const lineNum = i + 1;
        const depthBefore = depth;
        const delta = advanceScanDelta(line, scanState);
        const depthAfter = Math.max(0, depthBefore + delta);

        const headerMatch = depthBefore === 0 ? line.match(META_HEADER_RE) : null;
        if (headerMatch) {
            const [, kind, name, related] = headerMatch;
            if (activeObj && activeObj.endLine === Infinity) {
                activeObj.endLine = lineNum - 1;
            }
            activeObj = createObjectState(kind, name, related, lineNum);
            objects.push(activeObj);
            symbols.push(activeObj);
            inVariablesBlock = false;
            depth = depthAfter;
            continue;
        }

        if (!activeObj) {
            depth = depthAfter;
            continue;
        }

        const localFields = activeObj.localFields;
        const localStates = activeObj.localStates;
        const localMethods = activeObj.localMethods;
        const localVarTypes = activeObj.localVarTypes;
        const targetTable = activeObj.targetTable;

        // Track `variables { ... }` / `vars { ... }` inside page/pageextension
        if (/^\s*(?:variables|vars)\s*\{/.test(line)) {
            inVariablesBlock = true;
            variablesBraceDepth = depthBefore;
        }
        if (inVariablesBlock) {
            const varDeclMatch = line.match(/^\s*([A-Za-z_][A-Za-z0-9_]*)\s*:\s*([A-Za-z_][A-Za-z0-9_<>()[\]\s,|]*?)(?:\s*=[^;]*)?\s*;/);
            if (varDeclMatch) {
                const [, vName, vType] = varDeclMatch;
                activeObj.pageVariables.push({ name: vName, data_type: vType.trim(), is_variable: true, line: lineNum });
                const prim = inferPrimitiveKindFromFieldType(vType.trim());
                if (prim) localVarTypes.set(vName, { kind: prim, dataType: vType.trim() });
                activeObj.children.push({ kind: "variable", name: vName, detail: vType.trim(), line: lineNum });
            }
            if (depthAfter <= variablesBraceDepth) {
                inVariablesBlock = false;
            }
        }

        if (depthBefore === 1) {
            const srcTblMatch = line.match(sourceTablePropRe);
            if (srcTblMatch) {
                activeObj.targetTable = srcTblMatch[1];
            }
            if (activeObj.kind === "page") {
                const ptMatch = line.match(pageTypePropRe);
                if (ptMatch && !line.trim().startsWith("layout {") && !line.trim().startsWith("layout{")) {
                    activeObj.pageType = ptMatch[1];
                }
            }
        }

        const diMatch = line.match(dataitemRe);
        if (diMatch && ["report", "reportextension", "query"].includes(activeObj.kind)) {
            const [, alias, tblName] = diMatch;
            activeObj.dataitemTables.set(alias, tblName);
            if (!activeObj.targetTable) activeObj.targetTable = tblName;
            activeObj.children.push({ kind: "dataitem", name: `${alias} (${tblName})`, detail: "DataItem", line: lineNum });
        }

        const actMatch = line.match(actionDeclRe);
        if (actMatch && ["page", "pageextension"].includes(activeObj.kind)) {
            const actName = actMatch[1];
            if (!activeObj.localActions.includes(actName)) activeObj.localActions.push(actName);
            activeObj.children.push({ kind: "action", name: actName, detail: "Action", line: lineNum });
        }

        const ctrlMatch = line.match(controlDeclRe);
        if (ctrlMatch && ["page", "pageextension"].includes(activeObj.kind)) {
            const ctrlName = ctrlMatch[1];
            if (ctrlName && !activeObj.localControls.includes(ctrlName)) {
                activeObj.localControls.push(ctrlName);
            }
        }

        if (["enum", "enumextension"].includes(activeObj.kind)) {
            const evMatch = line.match(enumValueRe);
            if (evMatch && !activeObj.localEnumValues.includes(evMatch[1])) {
                activeObj.localEnumValues.push(evMatch[1]);
                activeObj.children.push({ kind: "enum_value", name: evMatch[1], detail: "Value", line: lineNum });
            }
        }

        const statesArrMatch = line.match(statesArrayRe);
        if (statesArrMatch) {
            const rawStates = statesArrMatch[1].split(",").map((s) => s.trim().replace(/^["']|["']$/g, "")).filter(Boolean);
            for (const st of rawStates) {
                if (!localStates.includes(st)) localStates.push(st);
            }
        }

        const stateMatch = line.match(stateBlockRe);
        if (stateMatch) {
            const stName = stateMatch[1];
            if (!localStates.includes(stName)) localStates.push(stName);
            activeObj.children.push({ kind: "state", name: stName, detail: "State", line: lineNum });
            if (depthAfter === 0) {
                activeObj.endLine = lineNum;
                activeObj = null;
            }
            depth = depthAfter;
            continue;
        }

        const transMatch = line.match(transitionRe);
        if (transMatch) {
            const [, trName, fromSt, toSt] = transMatch;
            activeObj.children.push({
                kind: "transition",
                name: `${trName} (${fromSt} -> ${toSt})`,
                detail: "Transition",
                line: lineNum
            });
            if (depthAfter === 0) {
                activeObj.endLine = lineNum;
                activeObj = null;
            }
            depth = depthAfter;
            continue;
        }

        const methodMatch = line.match(methodRe);
        if (methodMatch) {
            const [, fnName, params, retType] = methodMatch;
            localMethods.push({ name: fnName, params: params.trim(), returnType: (retType || "void").trim(), line: lineNum });
            activeObj.children.push({
                kind: "method",
                name: `${fnName}(${params.trim()})`,
                detail: retType ? `: ${retType.trim()}` : "procedure",
                line: lineNum
            });
            for (const rawParam of params.split(",")) {
                const pm = rawParam.trim().match(/^([A-Za-z_][A-Za-z0-9_]*)\s*:\s*([A-Za-z_][A-Za-z0-9_]*)(\[\])?/);
                if (pm) {
                    const [, pName, pType, isArr] = pm;
                    const primKind = !isArr ? inferPrimitiveKindFromFieldType(pType) : null;
                    if (primKind) {
                        localVarTypes.set(pName, { kind: primKind, dataType: pType });
                    } else {
                        const resolvedTbl = resolveKnownTableName(pType, symbols, activeObj.targetTable) || pType;
                        localVarTypes.set(pName, {
                            kind: isArr ? "record_array" : "record",
                            table: resolvedTbl
                        });
                    }
                }
            }
            if (depthAfter === 0) {
                activeObj.endLine = lineNum;
                activeObj = null;
            }
            depth = depthAfter;
            continue;
        }

        const validateMatch = line.match(/^\s*validate\s+([A-Za-z_][A-Za-z0-9_]*)\s*\(\s*([A-Za-z_][A-Za-z0-9_]*)/);
        if (validateMatch && activeObj.targetTable) {
            const [, valFieldName, valParamName] = validateMatch;
            const fieldPrim = resolveTableFieldPrimitiveKind(activeObj.targetTable, valFieldName, localFields, activeObj.targetTable) || "string";
            localVarTypes.set(valParamName, { kind: fieldPrim, field: valFieldName, table: activeObj.targetTable });
        }

        const trigMatch = line.match(triggerRe);
        if (trigMatch) {
            const [, trigName, params] = trigMatch;
            if (!["guard", "effect", "onTransition"].includes(trigName)) {
                activeObj.children.push({
                    kind: "event",
                    name: `${trigName}(${params.trim()})`,
                    detail: "Lifecycle Trigger",
                    line: lineNum
                });
            }
            if (activeObj.targetTable) {
                const paramNames = params.split(",").map((p) => p.trim().split(":")[0].trim()).filter(Boolean);
                if (paramNames[0]) localVarTypes.set(paramNames[0], { kind: "record", table: activeObj.targetTable });
                if ((trigName === "onModify" || trigName === "onRename" || trigName === "beforeModify" || trigName === "afterModify" || trigName === "onModifyRecord") && paramNames[1]) {
                    localVarTypes.set(paramNames[1], { kind: "record", table: activeObj.targetTable });
                }
            }
            if (depthAfter === 0) {
                activeObj.endLine = lineNum;
                activeObj = null;
            }
            depth = depthAfter;
            continue;
        }

        const keyMatch = line.match(keyRe);
        if (keyMatch) {
            const [, keyKind, cols] = keyMatch;
            activeObj.children.push({
                kind: "key",
                name: `${keyKind}(${cols.trim()})`,
                detail: "Index / Key",
                line: lineNum
            });
            if (depthAfter === 0) {
                activeObj.endLine = lineNum;
                activeObj = null;
            }
            depth = depthAfter;
            continue;
        }

        const fieldMatch = line.match(fieldRe);
        if (fieldMatch && ["table", "tableextension", "custommetadata"].includes(activeObj.kind) && depthBefore === 1) {
            const [, fName, fType] = fieldMatch;
            const reservedProps = [
                "tableType", "table_type", "extensible", "dataPerCompany", "data_per_company",
                "dataClassification", "data_classification", "auditTrail", "audit_trail", "ledger",
                "renamedFrom", "onDelete", "caption", "description", "pageType", "sourceTable",
                "usageCategory", "applicationArea", "states", "initialState", "dataset",
                "columns", "filters", "orderBy", "permissions"
            ];
            if (!reservedProps.includes(fName)) {
                const trimmedType = fType.trim();
                const enumRef = trimmedType.match(/^Enum\(([^)]+)\)/i)?.[1]?.trim() || null;
                const isFlow = /\bflowField\s*\(/i.test(line) || /\bcomputed\s*\(/i.test(line);
                const fObj = { name: fName, data_type: trimmedType, enum_name: enumRef, is_flow_field: isFlow, line: lineNum };
                localFields.push(fObj);
                if (activeObj.targetTable) {
                    const list = tableLocalFieldsMap.get(activeObj.targetTable) || [];
                    list.push(fObj);
                    tableLocalFieldsMap.set(activeObj.targetTable, list);
                }
                activeObj.children.push({
                    kind: "field",
                    name: fName,
                    detail: trimmedType,
                    line: lineNum
                });
            }
            if (depthAfter === 0) {
                activeObj.endLine = lineNum;
                activeObj = null;
            }
            depth = depthAfter;
            continue;
        }

        // Infer local variable types in procedural code blocks
        const repoCallMatch = line.match(
            /\b(?:const|let|var)\s+([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(?:await\s+)?(?:(?:models|ctx\.db)\.([A-Za-z_][A-Za-z0-9_]*)|([A-Za-z_][A-Za-z0-9_]*))\.([A-Za-z_][A-Za-z0-9_]*)\s*\(/
        );
        if (repoCallMatch) {
            const [, varName, explicitTbl, directReceiver, methodName] = repoCallMatch;
            let tbl = explicitTbl || null;
            if (!tbl && directReceiver) {
                if (localVarTypes.get(directReceiver)?.kind === "model") {
                    tbl = localVarTypes.get(directReceiver).table;
                } else {
                    tbl = resolveKnownTableName(directReceiver, symbols, targetTable);
                }
            }
            if (tbl) {
                if (SINGLE_RECORD_METHODS.has(methodName)) {
                    localVarTypes.set(varName, { kind: "record", table: tbl });
                } else if (ARRAY_RECORD_METHODS.has(methodName)) {
                    localVarTypes.set(varName, { kind: "record_array", table: tbl });
                }
            }
            if (depthAfter === 0) {
                activeObj.endLine = lineNum;
                activeObj = null;
            }
            depth = depthAfter;
            continue;
        }

        const modelAliasMatch = line.match(
            /\b(?:const|let|var)\s+([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(?:(?:models|ctx\.db)\.([A-Za-z_][A-Za-z0-9_]*)|ctx\.db\.getModel\(\s*["']([A-Za-z_][A-Za-z0-9_]*)["']\s*\)|([A-Za-z_][A-Za-z0-9_]*))\s*;?\s*$/
        );
        if (modelAliasMatch) {
            const [, varName, explicitTbl, getModelTbl, bareIdent] = modelAliasMatch;
            const tbl = explicitTbl || getModelTbl || resolveKnownTableName(bareIdent, symbols, targetTable);
            if (tbl) {
                localVarTypes.set(varName, { kind: "model", table: tbl });
                if (depthAfter === 0) {
                    activeObj.endLine = lineNum;
                    activeObj = null;
                }
                depth = depthAfter;
                continue;
            }
        }

        const typedVarMatch = line.match(
            /\b(?:const|let|var)\s+([A-Za-z_][A-Za-z0-9_]*)\s*:\s*(?:TableModel<\s*([A-Za-z_][A-Za-z0-9_]*)>|([A-Za-z_][A-Za-z0-9_]*)(\[\])?)/
        );
        if (typedVarMatch) {
            const [, varName, modelGeneric, typeIdent, isArr] = typedVarMatch;
            if (modelGeneric) {
                const tbl = resolveKnownTableName(modelGeneric, symbols, targetTable) || modelGeneric.replace(/Record$/, "");
                localVarTypes.set(varName, { kind: "model", table: tbl });
                if (depthAfter === 0) {
                    activeObj.endLine = lineNum;
                    activeObj = null;
                }
                depth = depthAfter;
                continue;
            }
            if (typeIdent) {
                const primKind = !isArr ? inferPrimitiveKindFromFieldType(typeIdent) : null;
                if (primKind) {
                    localVarTypes.set(varName, { kind: primKind, dataType: typeIdent });
                    if (depthAfter === 0) {
                        activeObj.endLine = lineNum;
                        activeObj = null;
                    }
                    depth = depthAfter;
                    continue;
                }
                const tbl = resolveKnownTableName(typeIdent, symbols, targetTable);
                if (tbl) {
                    localVarTypes.set(varName, { kind: isArr ? "record_array" : "record", table: tbl });
                    if (depthAfter === 0) {
                        activeObj.endLine = lineNum;
                        activeObj = null;
                    }
                    depth = depthAfter;
                    continue;
                }
            }
        }

        const varAssignMatch = line.match(/\b(?:const|let|var)\s+([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.+?)\s*;?\s*$/);
        if (varAssignMatch && !localVarTypes.has(varAssignMatch[1])) {
            const [, varName, rhsRaw] = varAssignMatch;
            const rhs = rhsRaw.trim();

            if (/\b(?:ctx\.decimal|Decimal)\s*\(/.test(rhs)) {
                localVarTypes.set(varName, { kind: "decimal" });
            } else if (/\bnew\s+Date\s*\(/.test(rhs)) {
                localVarTypes.set(varName, { kind: "date", dataType: "Date" });
            } else if (/\bnew\s+Map\b/.test(rhs)) {
                localVarTypes.set(varName, { kind: "map", dataType: "Map" });
            } else if (/\bnew\s+Set\b/.test(rhs)) {
                localVarTypes.set(varName, { kind: "set", dataType: "Set" });
            } else {
                const newRecordMatch = rhs.match(/\bnew\s+([A-Za-z_][A-Za-z0-9_]*)\s*\(/);
                const candidateTbl = newRecordMatch ? resolveKnownTableName(newRecordMatch[1], symbols, targetTable) : null;
                if (candidateTbl) {
                    localVarTypes.set(varName, { kind: "record", table: candidateTbl });
                } else if (/\.\s*split\s*\(/.test(rhs) || /^\[.*\]$/.test(rhs) || /\bnew\s+Array\b/.test(rhs)) {
                    localVarTypes.set(varName, { kind: "array" });
                } else if (
                    /\.\s*(?:count|indexOf|lastIndexOf|toNumber)\s*\(/.test(rhs) ||
                    /\.\s*length\b/.test(rhs) ||
                    /^[-+]?\d+(?:\.\d+)?$/.test(rhs) ||
                    /\b(?:Math|Number|parseInt|parseFloat)\b/.test(rhs)
                ) {
                    localVarTypes.set(varName, { kind: "number" });
                } else if (
                    /\.\s*(?:exists|testField|testNotEmpty|testPositive|testRange|testEmail|hasRole|canTransition|includes|startsWith|endsWith|eq|gt|gte|lt|lte|isZero|isNegative|isPositive)\s*\(/.test(rhs) ||
                    /^(?:true|false)\b/.test(rhs) ||
                    /^Boolean\s*\(/.test(rhs)
                ) {
                    localVarTypes.set(varName, { kind: "boolean" });
                } else if (/\.\s*(?:add|sub|mul|div|round|abs|neg|pct|clamp)\s*\(/.test(rhs)) {
                    localVarTypes.set(varName, { kind: "decimal" });
                } else if (
                    /^["'`]/.test(rhs) ||
                    /\|\|\s*["'`]/.test(rhs) ||
                    /\?\?\s*["'`]/.test(rhs) ||
                    /\bString\s*\(/.test(rhs) ||
                    /\bctx\.(?:now|today|crypto\.sha256|tenantId|companyId|userId)\b/.test(rhs) ||
                    /\.\s*(?:trim|trimStart|trimEnd|toLowerCase|toUpperCase|slice|substring|replace|replaceAll|padStart|padEnd|toString)\s*\(/.test(rhs)
                ) {
                    localVarTypes.set(varName, { kind: "string" });
                } else {
                    const fieldAccessMatch = rhs.match(/^([A-Za-z_][A-Za-z0-9_]*)\.([A-Za-z_][A-Za-z0-9_]*)(?:\s*(?:\|\||\?\?)\s*(.+))?$/);
                    if (fieldAccessMatch) {
                        const [, recv, propName, fallbackExpr] = fieldAccessMatch;
                        let recvTable = null;
                        if (["rec", "xRec", "Rec", "this"].includes(recv)) {
                            recvTable = targetTable;
                        } else if (localVarTypes.get(recv)?.kind === "record") {
                            recvTable = localVarTypes.get(recv).table;
                        }
                        if (recvTable) {
                            const fieldPrim = resolveTableFieldPrimitiveKind(recvTable, propName, localFields, targetTable);
                            if (fieldPrim) {
                                localVarTypes.set(varName, { kind: fieldPrim, field: propName, table: recvTable });
                            } else if (fallbackExpr && /^["'`]/.test(fallbackExpr.trim())) {
                                localVarTypes.set(varName, { kind: "string" });
                            } else if (fallbackExpr && /^[-+]?\d/.test(fallbackExpr.trim())) {
                                localVarTypes.set(varName, { kind: "number" });
                            } else {
                                localVarTypes.set(varName, { kind: "string", field: propName, table: recvTable });
                            }
                        }
                    }
                }
            }
        }

        const forOfMatch = line.match(
            /\bfor\s*\(\s*(?:const|let|var)\s+([A-Za-z_][A-Za-z0-9_]*)\s+of\s+(?:(?:models|ctx\.db)\.([A-Za-z_][A-Za-z0-9_]*)\.(?:findMany|find)|([A-Za-z_][A-Za-z0-9_]*))/
        );
        if (forOfMatch) {
            const [, loopVar, explicitTbl, iterVar] = forOfMatch;
            if (explicitTbl) {
                localVarTypes.set(loopVar, { kind: "record", table: explicitTbl });
            } else if (iterVar && localVarTypes.get(iterVar)?.kind === "record_array") {
                localVarTypes.set(loopVar, { kind: "record", table: localVarTypes.get(iterVar).table });
            }
        }

        const arrayCbMatch = line.match(
            /\b([A-Za-z_][A-Za-z0-9_]*)\.(?:filter|map|find|forEach|some|every)\s*\(\s*\(?([A-Za-z_][A-Za-z0-9_]*)\)?\s*=>/
        );
        if (arrayCbMatch) {
            const [, arrVar, itemVar] = arrayCbMatch;
            if (localVarTypes.get(arrVar)?.kind === "record_array") {
                localVarTypes.set(itemVar, { kind: "record", table: localVarTypes.get(arrVar).table });
            }
        }

        const bareDeclMatch = line.match(/\b(?:const|let|var)\s+([A-Za-z_][A-Za-z0-9_]*)\b/);
        if (bareDeclMatch) {
            const varName = bareDeclMatch[1];
            if (!localVarTypes.has(varName)) {
                const matchedTable = resolveKnownTableName(varName, symbols, targetTable);
                if (matchedTable) {
                    localVarTypes.set(varName, { kind: "model_or_record", table: matchedTable });
                }
            }
        }

        if (depthAfter === 0) {
            activeObj.endLine = lineNum;
            activeObj = null;
        }
        depth = depthAfter;
    }

    // Track local page actions across the buffer for cross-object pageextension lookup
    for (const o of objects) {
        if (o.kind === "page") {
            tableLocalActionsMap.set(o.name, o.localActions);
        }
    }

    let selectedObj = null;
    if (cursorLine != null) {
        selectedObj = objects.find((o) => cursorLine >= o.startLine && cursorLine <= o.endLine) || null;
        if (!selectedObj) {
            return {
                symbols,
                objects,
                tableLocalFieldsMap,
                localFields: [],
                pageVariables: [],
                localStates: [],
                localActions: [],
                localControls: [],
                localMethods: [],
                localEnumValues: [],
                dataitemTables: new Map(),
                localVarTypes: new Map(),
                targetTable: null,
                pageType: null,
                currentMetaObject: null
            };
        }
        // Pull fields declared in a co-located `table Target { ... }` within the same file if `selectedObj` is a `page`/`tablelogic`/etc.
        const coLocatedTableFields =
            selectedObj.localFields.length > 0
                ? selectedObj.localFields
                : (selectedObj.targetTable && tableLocalFieldsMap.get(selectedObj.targetTable)) || [];
        return {
            symbols,
            objects,
            tableLocalFieldsMap,
            localFields: coLocatedTableFields,
            pageVariables: selectedObj.pageVariables,
            localStates: selectedObj.localStates,
            localActions: selectedObj.localActions,
            localControls: selectedObj.localControls,
            localMethods: selectedObj.localMethods,
            localEnumValues: selectedObj.localEnumValues,
            dataitemTables: selectedObj.dataitemTables,
            localVarTypes: selectedObj.localVarTypes,
            targetTable: selectedObj.targetTable,
            pageType: selectedObj.pageType,
            currentMetaObject: selectedObj
        };
    }

    // Legacy buffer-wide aggregation when `cursorLine` is omitted (used by Outline / existing tests)
    const fallbackObj = objects[objects.length - 1] || null;
    const aggFields = [];
    const aggVars = [];
    const aggStates = [];
    const aggActions = [];
    const aggControls = [];
    const aggMethods = [];
    const aggEnumVals = [];
    const aggDataitems = new Map();
    const aggVarTypes = new Map();
    let fallbackTargetTable = null;
    let fallbackPageType = null;

    for (const o of objects) {
        aggFields.push(...o.localFields);
        aggVars.push(...o.pageVariables);
        for (const s of o.localStates) if (!aggStates.includes(s)) aggStates.push(s);
        for (const a of o.localActions) if (!aggActions.includes(a)) aggActions.push(a);
        for (const c of o.localControls) if (!aggControls.includes(c)) aggControls.push(c);
        aggMethods.push(...o.localMethods);
        for (const e of o.localEnumValues) if (!aggEnumVals.includes(e)) aggEnumVals.push(e);
        for (const [k, v] of o.dataitemTables.entries()) aggDataitems.set(k, v);
        for (const [k, v] of o.localVarTypes.entries()) aggVarTypes.set(k, v);
        if (o.targetTable) fallbackTargetTable = o.targetTable;
        if (o.pageType) fallbackPageType = o.pageType;
    }

    return {
        symbols,
        objects,
        tableLocalFieldsMap,
        localFields: aggFields,
        pageVariables: aggVars,
        localStates: aggStates,
        localActions: aggActions,
        localControls: aggControls,
        localMethods: aggMethods,
        localEnumValues: aggEnumVals,
        dataitemTables: aggDataitems,
        localVarTypes: aggVarTypes,
        targetTable: fallbackObj?.targetTable || fallbackTargetTable,
        pageType: fallbackObj?.pageType || fallbackPageType,
        currentMetaObject: fallbackObj
    };
}

const PROCEDURAL_CONTAINER_KINDS = new Set([
    "procedure", "function", "trigger",
    "onInsert", "onModify", "onDelete", "onRename",
    "beforeInsert", "afterInsert", "beforeModify", "afterModify", "beforeDelete", "afterDelete",
    "validate", "guard", "onTransition", "effect",
    "onOpenPage", "onAfterGetRecord", "onNewRecord", "onInsertRecord",
    "onModifyRecord", "onDeleteRecord", "onClosePage",
    "onValidate", "onLookup", "onDrillDown", "onAssistEdit", "onAction",
    "onInitReport", "onPreReport", "onPostReport",
    "onPreDataItem", "onPostDataItem"
]);

const RESERVED_TABLE_PROPS = new Set([
    "tabletype", "table_type", "caption", "extensible",
    "datapercompany", "data_per_company", "dataclassification", "data_classification",
    "audittrail", "audit_trail", "ledger", "renamedfrom", "ondelete"
]);

function recordFrameProperty(frame, stmtText) {
    if (!frame || frame.isProcedural) return;
    const trimmed = stmtText.trim();
    if (!trimmed) return;
    const m = trimmed.match(/^([A-Za-z_][A-Za-z0-9_]*)\s*(=|:)\s*([\s\S]+)$/);
    if (!m) return;
    const key = m[1];
    const lowerKey = key.toLowerCase();
    // Skip column declarations like `name: String(100)` inside table root
    if ((frame.kind === "table" || frame.kind === "tableextension") && m[2] === ":" && !RESERVED_TABLE_PROPS.has(lowerKey)) {
        return;
    }
    frame.definedProps.add(lowerKey);
    const valClean = m[3].trim().replace(/;$/, "").trim().replace(/^["']|["']$/g, "");
    frame.props[lowerKey] = valClean;
}

function classifyBlockFrame(stmtText, parentFrame) {
    const trimmed = stmtText.trim();
    if (parentFrame?.isProcedural) {
        return { kind: "__js__", name: "", argsText: "", isMetaObject: false, isProcedural: true };
    }
    if (!parentFrame) {
        const mh = trimmed.match(META_HEADER_RE);
        if (mh) {
            const rawKind = mh[1] === "menu" ? "navmenu" : mh[1];
            return {
                kind: rawKind,
                name: mh[2] || "",
                argsText: mh[3] || "",
                isMetaObject: true,
                isProcedural: false
            };
        }
        return { kind: "unknown", name: "", argsText: "", isMetaObject: false, isProcedural: false };
    }

    // Table column inline `{ caption = "..."; }` modifier block
    if (parentFrame.kind === "table" || parentFrame.kind === "tableextension") {
        const colMatch = trimmed.match(/^([A-Za-z_][A-Za-z0-9_]*)\s*:\s*([\s\S]*)$/);
        if (colMatch && !PROCEDURAL_CONTAINER_KINDS.has(colMatch[1]) && !RESERVED_TABLE_PROPS.has(colMatch[1].toLowerCase())) {
            return { kind: "field", name: colMatch[1], argsText: colMatch[2], isMetaObject: false, isProcedural: false };
        }
    }

    // Procedural triggers & procedures
    const procMatch = trimmed.match(
        /^(?:@[A-Za-z0-9_().'",\s]+\s*)*(?:async\s+)?(?:trigger\s+)?(procedure|function|onInsert|onModify|onDelete|onRename|beforeInsert|afterInsert|beforeModify|afterModify|beforeDelete|afterDelete|validate|guard|onTransition|effect|onOpenPage|onAfterGetRecord|onNewRecord|onInsertRecord|onModifyRecord|onDeleteRecord|onClosePage|onValidate|onLookup|onDrillDown|onAssistEdit|onAction|onInitReport|onPreReport|onPostReport|onPreDataItem|onPostDataItem)\b(?:\s+([A-Za-z_][A-Za-z0-9_]*))?\s*\(/
    );
    if (procMatch) {
        return { kind: procMatch[1], name: procMatch[2] || procMatch[1], argsText: "", isMetaObject: false, isProcedural: true };
    }

    if (parentFrame.kind === "permissionset" && /\bpermissions\s*=?\s*$/i.test(trimmed)) {
        return { kind: "permissions", name: "permissions", argsText: "", isMetaObject: false, isProcedural: false };
    }
    if (parentFrame.kind === "permissions") {
        const pm = trimmed.match(/^([A-Za-z_][A-Za-z0-9_]*)\s*=/);
        return { kind: "permissions_table", name: pm ? pm[1] : "", argsText: trimmed, isMetaObject: false, isProcedural: false };
    }

    const smState = trimmed.match(/^(?:initial\s+)?state\s+([A-Za-z_][A-Za-z0-9_]*)/);
    if (smState) {
        return { kind: "state", name: smState[1], argsText: smState[1], isMetaObject: false, isProcedural: false };
    }
    const smTrans = trimmed.match(/^transition\s+([A-Za-z_][A-Za-z0-9_]*)/);
    if (smTrans) {
        return { kind: "transition", name: smTrans[1], argsText: trimmed, isMetaObject: false, isProcedural: false };
    }
    const tierMatch = trimmed.match(/^tier\s+([A-Za-z_][A-Za-z0-9_]*)/);
    if (tierMatch) {
        return { kind: "tier", name: tierMatch[1], argsText: tierMatch[1], isMetaObject: false, isProcedural: false };
    }
    const dsMatch = trimmed.match(/^datasource\s+([A-Za-z_][A-Za-z0-9_]*)/);
    if (dsMatch) {
        return { kind: "datasource", name: dsMatch[1], argsText: trimmed, isMetaObject: false, isProcedural: false };
    }
    const joinMatch = trimmed.match(/^(leftJoin|innerJoin)\b/);
    if (joinMatch) {
        return { kind: joinMatch[1], name: joinMatch[1], argsText: trimmed, isMetaObject: false, isProcedural: false };
    }
    const namedBandMatch = trimmed.match(/^(ReportHeader|PageHeader|TransHeader|GroupHeader|Detail|ChildBand|GroupFooter|TransFooter|ReportSummary|PageFooter|Watermark)\b/);
    if (namedBandMatch) {
        return { kind: "band", name: namedBandMatch[1], argsText: namedBandMatch[1], isMetaObject: false, isProcedural: false };
    }

    const blkMatch = trimmed.match(/^(?:[A-Za-z_][A-Za-z0-9_]*\s*=\s*)?([A-Za-z_][A-Za-z0-9_]*)(?:\s*\(([\s\S]*)\))?\s*$/);
    if (blkMatch) {
        const rawBlk = blkMatch[1];
        const normBlk = rawBlk === "commands" ? "actions"
            : rawBlk === "layouts" ? "rendering"
                : rawBlk === "sections" ? "bands"
                    : rawBlk === "vars" ? "variables"
                        : rawBlk === "requestPage" ? "requestpage"
                            : rawBlk === "fasttab" || rawBlk === "accordion" || rawBlk === "panel" ? "group"
                                : rawBlk;
        return {
            kind: normBlk,
            name: blkMatch[2] ? blkMatch[2].split(/[,;]/)[0].trim() : "",
            argsText: blkMatch[2] || "",
            isMetaObject: false,
            isProcedural: false
        };
    }

    return { kind: "__block__", name: "", argsText: "", isMetaObject: false, isProcedural: false };
}

/**
 * Cursor-aware brace/quote/comment scanner determining exact lexical & syntactic scope at `position`.
 */
export function analyzeCursorScope(model, position, docCtx = null) {
    const lineCount = Math.min(position.lineNumber, model.getLineCount ? model.getLineCount() : position.lineNumber);
    const stack = [];
    let inBlockComment = false;
    let inLineComment = false;
    let inString = false;
    let quoteChar = null;
    let parenDepth = 0;
    let bracketDepth = 0;
    let stmtText = "";

    const pushFrame = (info, lineNum) => {
        const frame = {
            ...info,
            line: lineNum,
            definedProps: new Set(),
            props: {}
        };
        stack.push(frame);
        stmtText = "";
        parenDepth = 0;
        bracketDepth = 0;
    };

    for (let ln = 1; ln <= lineCount; ln++) {
        const rawLine = model.getLineContent(ln);
        const text = ln === position.lineNumber ? rawLine.slice(0, Math.max(0, position.column - 1)) : rawLine;
        inLineComment = false;

        for (let i = 0; i < text.length; i++) {
            const ch = text[i];
            const next = i + 1 < text.length ? text[i + 1] : "";

            if (inBlockComment) {
                if (ch === "*" && next === "/") {
                    inBlockComment = false;
                    i++;
                }
                continue;
            }
            if (inLineComment) continue;

            if (inString) {
                stmtText += ch;
                if (ch === "\\") {
                    if (i + 1 < text.length) {
                        stmtText += next;
                        i++;
                    }
                    continue;
                }
                if (ch === quoteChar) {
                    inString = false;
                    quoteChar = null;
                }
                continue;
            }

            if (ch === "/" && next === "/") {
                inLineComment = true;
                break;
            }
            if (ch === "/" && next === "*") {
                inBlockComment = true;
                i++;
                continue;
            }
            if (ch === '"' || ch === "'" || ch === "`") {
                inString = true;
                quoteChar = ch;
                stmtText += ch;
                continue;
            }

            if (ch === "(") parenDepth += 1;
            else if (ch === ")" && parenDepth > 0) parenDepth -= 1;
            else if (ch === "[") bracketDepth += 1;
            else if (ch === "]" && bracketDepth > 0) bracketDepth -= 1;

            if (ch === "{") {
                const parentFrame = stack.length > 0 ? stack[stack.length - 1] : null;
                const info = classifyBlockFrame(stmtText, parentFrame);
                pushFrame(info, ln);
                continue;
            }
            if (ch === "}") {
                if (stack.length > 0) {
                    const top = stack[stack.length - 1];
                    recordFrameProperty(top, stmtText);
                    stack.pop();
                }
                stmtText = "";
                parenDepth = 0;
                bracketDepth = 0;
                continue;
            }
            if (ch === ";" && parenDepth === 0 && bracketDepth === 0) {
                if (stack.length > 0) {
                    recordFrameProperty(stack[stack.length - 1], stmtText);
                }
                stmtText = "";
                continue;
            }

            stmtText += ch;
        }

        // End of completed previous lines: flush completed `prop = val` lines when semicolons were omitted
        if (ln < lineCount) {
            if (inString && quoteChar !== "`") {
                inString = false;
                quoteChar = null;
            }
            const top = stack.length > 0 ? stack[stack.length - 1] : null;
            if (!inBlockComment && !inString && parenDepth === 0 && bracketDepth === 0 && top && !top.isProcedural) {
                const stTrim = stmtText.trim();
                if (/^[A-Za-z_][A-Za-z0-9_]*\s*(?:=|:)\s*\S[\s\S]*$/.test(stTrim) && !/[=,+\[(.:]$/.test(stTrim)) {
                    recordFrameProperty(top, stmtText);
                    stmtText = "";
                } else {
                    stmtText += "\n";
                }
            } else {
                stmtText += "\n";
            }
        }
    }

    const inComment = inBlockComment || inLineComment;
    const rootFrame = stack.length > 0 && stack[0].isMetaObject ? stack[0] : null;
    const topFrame = stack.length > 0 ? stack[stack.length - 1] : null;

    // Look ahead inside the current declarative brace frame so sibling properties written
    // below the cursor (e.g. `caption = "Users";` under `pageT|`) are excluded from suggestions.
    if (topFrame && !topFrame.isProcedural && !inComment) {
        const totalLines = model.getLineCount ? model.getLineCount() : position.lineNumber;
        let relDepth = 0;
        let aheadBlockComment = false;
        let aheadString = null;
        let aheadStmt = "";
        let doneFrame = false;

        for (let ln = position.lineNumber; ln <= totalLines && !doneFrame; ln++) {
            const fullLn = model.getLineContent(ln);
            const slice = ln === position.lineNumber ? fullLn.slice(Math.max(0, position.column - 1)) : fullLn;
            for (let i = 0; i < slice.length; i++) {
                const ch = slice[i];
                const next = i + 1 < slice.length ? slice[i + 1] : "";
                if (aheadBlockComment) {
                    if (ch === "*" && next === "/") {
                        aheadBlockComment = false;
                        i++;
                    }
                    continue;
                }
                if (aheadString) {
                    aheadStmt += ch;
                    if (ch === "\\" && i + 1 < slice.length) {
                        aheadStmt += next;
                        i++;
                        continue;
                    }
                    if (ch === aheadString) aheadString = null;
                    continue;
                }
                if (ch === "/" && next === "/") break;
                if (ch === "/" && next === "*") {
                    aheadBlockComment = true;
                    i++;
                    continue;
                }
                if (ch === '"' || ch === "'" || ch === "`") {
                    aheadString = ch;
                    aheadStmt += ch;
                    continue;
                }
                if (ch === "{") {
                    relDepth += 1;
                    aheadStmt = "";
                    continue;
                }
                if (ch === "}") {
                    if (relDepth === 0) {
                        recordFrameProperty(topFrame, aheadStmt);
                        doneFrame = true;
                        break;
                    }
                    relDepth -= 1;
                    aheadStmt = "";
                    continue;
                }
                if (ch === ";" && relDepth === 0) {
                    recordFrameProperty(topFrame, aheadStmt);
                    aheadStmt = "";
                    continue;
                }
                if (relDepth === 0) aheadStmt += ch;
            }
            if (!doneFrame && relDepth === 0 && !aheadBlockComment && !aheadString) {
                const trimmedAhead = aheadStmt.trim();
                if (/^[A-Za-z_][A-Za-z0-9_]*\s*(?:=|:)\s*\S[\s\S]*$/.test(trimmedAhead) && !/[=,+\[(.:]$/.test(trimmedAhead)) {
                    recordFrameProperty(topFrame, aheadStmt);
                }
                aheadStmt = "";
            }
            if (aheadString && aheadString !== "`") aheadString = null;
        }
    }

    const blockStack = stack.slice(rootFrame ? 1 : 0);
    const blockPath = blockStack.map((f) => f.kind).filter((k) => k && k !== "__block__" && k !== "__js__");
    const isProcedural = Boolean(topFrame?.isProcedural);

    const metaObject = rootFrame
        ? {
            kind: rootFrame.kind,
            name: rootFrame.name,
            related: rootFrame.argsText || docCtx?.currentMetaObject?.related || null,
            pageType: rootFrame.props?.pagetype || rootFrame.props?.page_type || docCtx?.pageType || (rootFrame.kind === "page" ? "Card" : null),
            targetTable: rootFrame.props?.sourcetable || rootFrame.props?.source_table || rootFrame.props?.dataset || rootFrame.props?.tableno || rootFrame.props?.from || docCtx?.targetTable || null
        }
        : null;

    const definedProps = topFrame ? new Set(topFrame.definedProps) : new Set();
    const curLineBefore = model.getLineContent(position.lineNumber).slice(0, Math.max(0, position.column - 1));
    const curStmt = stmtText.trimStart();

    if (inComment) {
        return {
            inComment: true,
            inString: false,
            quoteChar: null,
            metaObject,
            braceDepth: stack.length,
            blockStack,
            blockPath,
            isProcedural,
            definedProps,
            frameProps: topFrame?.props || {},
            positionKind: "comment",
            detail: {}
        };
    }

    if (stack.length === 0) {
        const hdrMatch = curStmt.match(
            /^(table|tableextension|tablelogic|tablelogicextension|statemachine|statemachineextension|codeunit|interface|enum|enumextension|permissionset|view|query|page|pageextension|navmenu|menu|report|reportextension|custommetadata|job|wasmplugin)\s+([A-Za-z_][A-Za-z0-9_]*)\s+([\s\S]*)$/
        );
        if (hdrMatch) {
            return {
                inComment: false,
                inString,
                quoteChar,
                metaObject: null,
                braceDepth: 0,
                blockStack: [],
                blockPath: [],
                isProcedural: false,
                definedProps,
                frameProps: {},
                positionKind: "header_clause",
                detail: {
                    metaKind: hdrMatch[1] === "menu" ? "navmenu" : hdrMatch[1],
                    objectName: hdrMatch[2],
                    clauseText: hdrMatch[3]
                }
            };
        }
        return {
            inComment: false,
            inString,
            quoteChar,
            metaObject: null,
            braceDepth: 0,
            blockStack: [],
            blockPath: [],
            isProcedural: false,
            definedProps,
            frameProps: {},
            positionKind: "top_level",
            detail: {}
        };
    }

    if (isProcedural) {
        return {
            inComment: false,
            inString,
            quoteChar,
            metaObject,
            braceDepth: stack.length,
            blockStack,
            blockPath,
            isProcedural: true,
            definedProps,
            frameProps: topFrame?.props || {},
            positionKind: "procedural",
            detail: { inString, quoteChar, stmtText: curStmt }
        };
    }

    let positionKind = "declarative_member";
    let detail = {};
    const metaKind = metaObject?.kind || "";

    // 1. Table / TableExtension column type & modifier detection at depth 1
    if ((metaKind === "table" || metaKind === "tableextension") && stack.length === 1) {
        const tblFieldMatch = curStmt.match(/^([A-Za-z_][A-Za-z0-9_]*)\s*:\s*([\s\S]*)$/);
        if (tblFieldMatch && !RESERVED_TABLE_PROPS.has(tblFieldMatch[1].toLowerCase())) {
            const rhs = tblFieldMatch[2];
            const unclosedRel = rhs.match(/\brelation\s*\(\s*([^()]*)$/);
            const unclosedOnDel = rhs.match(/\bonDelete\s*\(\s*([^()]*)$/);
            const unclosedFlow = rhs.match(/\b(?:flowField|computed)\s*\(\s*([^()]*)$/);
            const unclosedEnum = rhs.match(/^Enum\s*\(\s*([^()]*)$/);

            if (unclosedEnum) {
                positionKind = "field_type";
                detail = { fieldName: tblFieldMatch[1], subKind: "enum_arg", prefix: unclosedEnum[1] };
            } else if (unclosedRel) {
                positionKind = "field_modifier";
                detail = { subKind: "relation", argsText: unclosedRel[1] };
            } else if (unclosedOnDel) {
                positionKind = "field_modifier";
                detail = { subKind: "onDelete", argsText: unclosedOnDel[1] };
            } else if (unclosedFlow) {
                positionKind = "field_modifier";
                detail = { subKind: "flowField", argsText: unclosedFlow[1] };
            } else if (/^(?:[A-Za-z_][A-Za-z0-9_]*(?:\s*\([^)]*\)|\s*<[^>]*>)?)\s+[\s\S]*$/.test(rhs)) {
                positionKind = "field_modifier";
                detail = { subKind: "keyword", rhs };
            } else {
                positionKind = "field_type";
                detail = { fieldName: tblFieldMatch[1], prefix: rhs.trim() };
            }
            return {
                inComment: false, inString, quoteChar, metaObject, braceDepth: stack.length,
                blockStack, blockPath, isProcedural: false, definedProps,
                frameProps: topFrame?.props || {}, positionKind, detail
            };
        }
    }

    // 2. Variable / Parameter blocks (`page > variables`, `report > parameters`, `statemachine > params`)
    if (topFrame && ["variables", "vars", "parameters", "params"].includes(topFrame.kind)) {
        const varMatch = curStmt.match(/^([A-Za-z_][A-Za-z0-9_]*)\s*:\s*([\s\S]*)$/);
        if (varMatch && !["caption", "default", "required", "lookup", "lookuptable"].includes(varMatch[1].toLowerCase())) {
            const rhs = varMatch[2];
            const unclosedEnum = rhs.match(/^Enum\s*\(\s*([^()]*)$/);
            positionKind = "field_type";
            detail = unclosedEnum
                ? { fieldName: varMatch[1], subKind: "enum_arg", prefix: unclosedEnum[1] }
                : { fieldName: varMatch[1], prefix: rhs.trim() };
            return {
                inComment: false, inString, quoteChar, metaObject, braceDepth: stack.length,
                blockStack, blockPath, isProcedural: false, definedProps,
                frameProps: topFrame?.props || {}, positionKind, detail
            };
        }
    }

    // 3. Inline `table > field { ... }` modifier block
    if ((metaKind === "table" || metaKind === "tableextension") && topFrame?.kind === "field") {
        const assignMatch = curStmt.match(/^([A-Za-z_][A-Za-z0-9_]*)\s*(=|:)\s*([\s\S]*)$/);
        if (assignMatch) {
            positionKind = "property_value";
            detail = { propName: assignMatch[1], assignOp: assignMatch[2], valuePrefix: assignMatch[3], inQuotes: inString, quoteChar };
        } else {
            const relCall = curStmt.match(/\b(relation|onDelete|flowField)\s*\(\s*([^()]*)$/);
            positionKind = "field_modifier";
            detail = relCall ? { subKind: relCall[1], argsText: relCall[2] } : { subKind: "keyword", stmtText: curStmt };
        }
        return {
            inComment: false, inString, quoteChar, metaObject, braceDepth: stack.length,
            blockStack, blockPath, isProcedural: false, definedProps,
            frameProps: topFrame?.props || {}, positionKind, detail
        };
    }

    // 4. `statemachine` `transition Name from ... to ...` inline header
    if ((metaKind === "statemachine" || metaKind === "statemachineextension") && /^transition\s+[A-Za-z_][A-Za-z0-9_]*\s+[\s\S]*$/.test(curStmt)) {
        return {
            inComment: false, inString, quoteChar, metaObject, braceDepth: stack.length,
            blockStack, blockPath, isProcedural: false, definedProps,
            frameProps: topFrame?.props || {},
            positionKind: "block_arg",
            detail: { blockKind: "transition_clause", argsText: curStmt }
        };
    }

    // 5. Property assignment `propName = value` or `propName: value`
    const propAssignMatch = curStmt.match(/^([A-Za-z_][A-Za-z0-9_]*)\s*(=|:)\s*([\s\S]*)$/);
    if (propAssignMatch && !["link", "subPageLink", "runPageLink"].includes(topFrame?.kind)) {
        return {
            inComment: false, inString, quoteChar, metaObject, braceDepth: stack.length,
            blockStack, blockPath, isProcedural: false, definedProps,
            frameProps: topFrame?.props || {},
            positionKind: "property_value",
            detail: {
                propName: propAssignMatch[1],
                assignOp: propAssignMatch[2],
                valuePrefix: propAssignMatch[3],
                inQuotes: inString,
                quoteChar
            }
        };
    }

    // Link blocks (`subPageLink { childField = rec.id; }`)
    if (topFrame && ["link", "subPageLink", "runPageLink"].includes(topFrame.kind) && propAssignMatch) {
        return {
            inComment: false, inString, quoteChar, metaObject, braceDepth: stack.length,
            blockStack, blockPath, isProcedural: false, definedProps,
            frameProps: topFrame?.props || {},
            positionKind: "property_value",
            detail: {
                propName: "__link_rhs__",
                leftField: propAssignMatch[1],
                assignOp: propAssignMatch[2],
                valuePrefix: propAssignMatch[3],
                inQuotes: inString,
                quoteChar
            }
        };
    }

    // 6. Block/directive argument parens `blockKind(args...`
    const parenIdx = curLineBefore.lastIndexOf("(");
    const closeParenIdx = curLineBefore.lastIndexOf(")");
    if (parenIdx > closeParenIdx) {
        const beforeParen = curLineBefore.slice(0, parenIdx);
        const callMatch = beforeParen.match(/([A-Za-z_][A-Za-z0-9_]*)\s*$/);
        if (callMatch && !/(=|:)/.test(beforeParen)) {
            return {
                inComment: false, inString, quoteChar, metaObject, braceDepth: stack.length,
                blockStack, blockPath, isProcedural: false, definedProps,
                frameProps: topFrame?.props || {},
                positionKind: "block_arg",
                detail: {
                    blockKind: callMatch[1],
                    argsText: curLineBefore.slice(parenIdx + 1)
                }
            };
        }
    }

    // 7. Codeunit / TableLogic / Interface depth-1 declarations (`procedure`, `validate`, `onInsert`, `@...`, `tableNo`)
    if (stack.length === 1 && ["codeunit", "tablelogic", "tablelogicextension", "interface"].includes(metaKind)) {
        positionKind = "member_declaration";
    }

    return {
        inComment: false,
        inString,
        quoteChar,
        metaObject,
        braceDepth: stack.length,
        blockStack,
        blockPath,
        isProcedural: false,
        definedProps,
        frameProps: topFrame?.props || {},
        positionKind,
        detail
    };
}

/**
 * Brace-, bracket-, and property-key-aware backward scanner for `TableModel` / `ctx.db` calls.
 * Ensures zero manual property typing across `findMany`, `first`, `findFirst`, `last`, `get`,
 * `getOrThrow`, `findById`, `exists`, `count`, `create`, `insert`, `createMany`, `update`,
 * `modify`, and `upsert` at any nesting depth (including after closing nested `{ contains: ... }`
 * or inside `OR: [{ | }]`, `AND: [{ | }]`, `select: ["|"]`, or `field: |` value positions).
 */
export function analyzeEnclosingModelCallContext(model, position, docCtx) {
    const startLine = Math.max(1, position.lineNumber - 60);
    const lines = [];
    for (let ln = startLine; ln <= position.lineNumber; ln++) {
        const text = model.getLineContent(ln);
        lines.push(ln === position.lineNumber ? text.slice(0, position.column - 1) : text);
    }
    const textBefore = lines.join("\n");

    // Walk forward from the start of `textBefore` to accurately track string literals and open `(`, `{`, `[`
    // so an unclosed quote right at the cursor position (e.g. `select: ["|`) never corrupts backward parenthesis matching!
    const openParens = [];
    let scanInString = null;
    for (let i = 0; i < textBefore.length; i++) {
        const ch = textBefore[i];
        const prev = i > 0 ? textBefore[i - 1] : "";

        if (scanInString) {
            if (ch === scanInString && prev !== "\\") {
                scanInString = null;
            }
            continue;
        }
        if (ch === '"' || ch === "'" || ch === "`") {
            scanInString = ch;
            continue;
        }
        if (ch === "(") {
            openParens.push(i);
        } else if (ch === ")" && openParens.length > 0) {
            openParens.pop();
        }
    }

    let openParenIdx = -1;
    let callMatch = null;
    for (let k = openParens.length - 1; k >= 0; k--) {
        const idx = openParens[k];
        const prefixBeforeParen = textBefore.slice(0, idx);
        const m = prefixBeforeParen.match(
            /\b(?:(?:models|ctx\.db)\.([A-Za-z_][A-Za-z0-9_]*)|([A-Za-z_][A-Za-z0-9_]*))\.(findMany|getMany|first|findFirst|last|get|getOrThrow|findById|exists|count|create|insert|createMany|update|modify|upsert)\s*$/
        );
        if (m) {
            openParenIdx = idx;
            callMatch = m;
            break;
        }
    }

    if (openParenIdx === -1 || !callMatch) return null;

    const [, explicitTbl, receiverIdent, calledMethod] = callMatch;
    let queryTable = explicitTbl || null;
    if (!queryTable && receiverIdent) {
        const varInfo = docCtx.localVarTypes?.get(receiverIdent);
        if (varInfo?.table) {
            queryTable = varInfo.table;
        } else {
            queryTable = resolveKnownTableName(receiverIdent, docCtx.symbols, docCtx.targetTable);
        }
    }
    if (!queryTable) return null;

    // Now scan forward from `openParenIdx + 1` to the cursor to build the exact stack of open `{` and `[` frames!
    const argsSlice = textBefore.slice(openParenIdx + 1);
    const stack = []; // Each frame: { type: "brace" | "bracket", key: string | null, keysDefined: Set<string>, lastPropKey: string | null, afterColon: boolean }
    let fInString = null;
    let lastIdentifier = null;
    let sawColonAfterIdent = false;
    let topLevelArgIndex = 0;

    for (let i = 0; i < argsSlice.length; i++) {
        const ch = argsSlice[i];
        const prev = i > 0 ? argsSlice[i - 1] : "";

        if (fInString) {
            if (ch === fInString && prev !== "\\") {
                fInString = null;
            }
            continue;
        }
        if (ch === '"' || ch === "'" || ch === "`") {
            fInString = ch;
            continue;
        }

        if (/[A-Za-z_]/.test(ch)) {
            let j = i + 1;
            while (j < argsSlice.length && /[A-Za-z0-9_]/.test(argsSlice[j])) j++;
            const ident = argsSlice.slice(i, j);
            const top = stack[stack.length - 1];
            if (!top || !top.afterColon) {
                lastIdentifier = ident;
            }
            i = j - 1;
            continue;
        }

        if (ch === ":") {
            const top = stack[stack.length - 1];
            if (top && top.type === "brace" && !top.afterColon && lastIdentifier) {
                top.keysDefined.add(lastIdentifier);
                top.lastPropKey = lastIdentifier;
                top.afterColon = true;
                sawColonAfterIdent = true;
            }
            continue;
        }

        if (ch === ",") {
            const top = stack[stack.length - 1];
            if (!top) {
                topLevelArgIndex++;
            } else if (top.type === "brace") {
                top.afterColon = false;
                top.lastPropKey = null;
            }
            lastIdentifier = null;
            sawColonAfterIdent = false;
            continue;
        }

        if (ch === "{") {
            const parent = stack[stack.length - 1];
            let frameKey = null;
            if (parent) {
                if (parent.type === "brace" && parent.afterColon && parent.lastPropKey) {
                    frameKey = parent.lastPropKey;
                } else if (parent.type === "bracket" && parent.key) {
                    frameKey = `${parent.key}[]`;
                }
            }
            stack.push({
                type: "brace",
                key: frameKey,
                keysDefined: new Set(),
                lastPropKey: null,
                afterColon: false
            });
            lastIdentifier = null;
            sawColonAfterIdent = false;
            continue;
        }

        if (ch === "}") {
            if (stack.length > 0 && stack[stack.length - 1].type === "brace") {
                stack.pop();
            }
            lastIdentifier = null;
            sawColonAfterIdent = false;
            continue;
        }

        if (ch === "[") {
            const parent = stack[stack.length - 1];
            let frameKey = null;
            if (parent && parent.type === "brace" && parent.afterColon && parent.lastPropKey) {
                frameKey = parent.lastPropKey;
            }
            stack.push({
                type: "bracket",
                key: frameKey,
                keysDefined: new Set(),
                lastPropKey: null,
                afterColon: false
            });
            lastIdentifier = null;
            sawColonAfterIdent = false;
            continue;
        }

        if (ch === "]") {
            if (stack.length > 0 && stack[stack.length - 1].type === "bracket") {
                stack.pop();
            }
            lastIdentifier = null;
            sawColonAfterIdent = false;
            continue;
        }
    }

    return {
        queryTable,
        calledMethod,
        topLevelArgIndex,
        stack,
        inStringQuote: fInString,
        argsSlice
    };
}

export const HOVER_DOCS = {
    // Meta-Objects
    table: {
        title: "Meta-Object: `table`",
        body: "Declares a physical PostgreSQL entity table with automatic multi-tenant isolation (`tenant_id`, `company_id`), optimistic concurrency (`$system_version`), FlowFields, and constraints. Lifecycle scripts belong in `tablelogic`.\n\n```bos\ntable Customer {\n    tableType = Normal;\n    id: UUID notNull;\n    name: String(100) notNull;\n    primaryKey(id);\n}\n```"
    },
    tableextension: {
        title: "Meta-Object: `tableextension`",
        body: "Non-invasively appends new columns, secondary indexes, or field validation rules onto an existing base `table` without modifying base package source.\n\n```bos\ntableextension CustomerCrmExt extends Customer {\n    loyalty_tier: String(20) default(\"Standard\");\n}\n```"
    },
    tablelogic: {
        title: "Meta-Object: `tablelogic`",
        body: "Holds every executable script for one table: field `validate field(val)`, lifecycle triggers (`onInsert`, `onModify`, `onDelete`, `before*` / `after*`, draft hooks), and record methods. The table file stays structural."
    },
    codeunit: {
        title: "Meta-Object: `codeunit`",
        body: "Encapsulates transactional domain procedures, ledger posting routines, and event handlers (`@businessEvent`, `@subscribeEvent`, `@pushdown`). Executed in the QuickJS sandbox or compiled to PL/pgSQL."
    },
    statemachine: {
        title: "Meta-Object: `statemachine`",
        body: "Defines a deterministic finite-state workflow governing a table's lifecycle states, transitions, guards, and side effects.\n\n```bos\nstatemachine SalesOrderWorkflow for SalesHeader.status {\n    initial state Draft { allowModify: true; allowDelete: true; }\n    state Released { allowModify: false; }\n    transition release from Draft to Released {}\n}\n```"
    },
    page: {
        title: "Meta-Object: `page`",
        body: "Declarative UI layout definition (`Card`, `List`, `Document`, `RoleCenter`, `Worksheet`) bound to a `sourceTable` with `layout` groups/repeaters and header `actions`."
    },
    pageextension: {
        title: "Meta-Object: `pageextension`",
        body: "Extends an existing `page` with additional fields, groups, or ribbon actions."
    },
    view: {
        title: "Meta-Object: `view`",
        body: "Declares a database SQL view (`CREATE OR REPLACE VIEW`) for high-speed analytical projection."
    },
    query: {
        title: "Meta-Object: `query`",
        body: "Read-only multi-table analytical query meta-object supporting joins, aggregations (`sum`, `count`, `average`), filters, and ordering."
    },
    enum: {
        title: "Meta-Object: `enum`",
        body: "Strongly-typed enumeration of domain values (`extensible: true | false`)."
    },
    interface: {
        title: "Meta-Object: `interface`",
        body: "Polymorphic contract defining method signatures that one or more `codeunit` objects can implement."
    },
    permissionset: {
        title: "Meta-Object: `permissionset`",
        body: "Role-Based Access Control (RBAC) matrix granting `read`, `insert`, `modify`, `delete`, `execute` rights and RLS row filters."
    },
    report: {
        title: "Meta-Object: `report`",
        body: "Structured document/analytical report bound to a `dataset` table with columns, filters, and pre/post triggers."
    },
    custommetadata: {
        title: "Meta-Object: `custommetadata`",
        body: "Deployable configuration records and application settings shipped inside a `.bospkg` bundle."
    },
    // Types
    UUID: { title: "Type: `UUID`", body: "128-bit universally unique identifier (`UUID` in PostgreSQL, `string` in TypeScript)." },
    Decimal: { title: "Type: `Decimal(precision, scale)`", body: "Exact fixed-point currency/quantity number (`NUMERIC(p, s)` in PostgreSQL). Avoids IEEE-754 floating-point rounding bugs." },
    String: { title: "Type: `String(maxLength)`", body: "Variable-length UTF-8 string up to `maxLength` characters (`VARCHAR(n)` in PostgreSQL)." },
    Text: { title: "Type: `Text`", body: "Unlimited-length UTF-8 string (`TEXT` in PostgreSQL)." },
    Integer: { title: "Type: `Integer`", body: "32-bit signed integer (`INTEGER` in PostgreSQL)." },
    BigInteger: { title: "Type: `BigInteger`", body: "64-bit signed integer (`BIGINT` in PostgreSQL)." },
    Boolean: { title: "Type: `Boolean`", body: "Logical `true` / `false` (`BOOLEAN` in PostgreSQL)." },
    Date: { title: "Type: `Date`", body: "Calendar date without time (`DATE` in PostgreSQL, `YYYY-MM-DD`)." },
    DateTime: { title: "Type: `DateTime`", body: "UTC timestamp with timezone (`TIMESTAMPTZ` in PostgreSQL)." },
    Json: { title: "Type: `Json`", body: "Binary indexed JSON document (`JSONB` in PostgreSQL)." },
    // FlowFields & Triggers
    flowField: {
        title: "Property: `flowField(...)`",
        body: "Declarative virtual calculated field evaluated at query time via SQL subquery.\nSupported formulas: `sum`, `count`, `average`, `min`, `max`, `lookup`, `exist`.\n\n```bos\nbalance: Decimal(18, 2) flowField(sum(CustomerLedgerEntry.amount where (customer_id == this.id)));\n```"
    },
    onInsert: {
        title: "Trigger: `onInsert(rec)`",
        body: "Executed inside the database transaction immediately before a new record is inserted. Mutate `rec.<field>` or call `ctx.ui.toast(...)` / `error(...)` to abort."
    },
    onModify: {
        title: "Trigger: `onModify(rec, xRec)`",
        body: "Executed before an existing record is updated. `rec` holds the new values; `xRec` holds the prior committed snapshot."
    },
    onDelete: {
        title: "Trigger: `onDelete(rec)`",
        body: "Executed before a record is deleted. Throw an error or call `error(...)` to prevent deletion."
    },
    validate: {
        title: "Field Trigger: `validate(val)`",
        body: "Executed whenever the field value is modified via UI or codeunit. `val` is the incoming value; `this` / `rec` references the current record."
    },
    ctx: {
        title: "Runtime Context: `ctx: BosSessionContext`",
        body: "Global transactional execution context providing:\n- `ctx.db`: Parameterized SQL & ORM operations\n- `ctx.request`: Server-verified HTTP request metadata (`ipAddress`, `userAgent`, `origin`, `requestId`, `trustedDeviceToken`)\n- `ctx.ui`: Toast notifications, dialogs, dynamic field visibility\n- `ctx.events`: Transactional outbox event publishing (`publish`, `emit`, `enqueueOutbox`)\n- `ctx.crypto`: Native SHA-256, HMAC, Argon2id (`passwordHash`, `passwordVerify`, `passwordNeedsRehash`), TOTP & CSPRNG utilities\n- `ctx.audit`: System audit log recording\n- `ctx.workflow`: State machine transitions\n- `ctx.security`: Permission & role checks\n- `ctx.lock` / `ctx.noseries` / `ctx.sequence`: Concurrency locks & numbering\n- `ctx.str` / `ctx.date` / `ctx.tax` / `ctx.email` (`send`, `sendTemplate`, `validateAddress`) / `ctx.rules`: Domain helpers\n- `ctx.http` / `ctx.wasm` / `ctx.sidecar`: External integrations"
    },
    models: {
        title: "Typed ORM Registry: `models`",
        body: "Strongly-typed repository access for all registered BOS tables.\n\n```ts\nconst cust = models.Customer.findById(rec.customer_id);\nconst openOrders = models.SalesHeader.findMany({ status: \"Draft\" });\n```"
    },
    // Page & PageExtension Keywords
    pageType: {
        title: "Page Property: `pageType = Archetype`",
        body: "Archetype layout style for the page.\nSupported: `Card`, `List`, `Document`, `ListPart`, `CardPart`, `Worksheet`, `StandardDialog`, `ConfirmationDialog`, `NavigatePage`, `RoleCenter`, `Api`, `Board`, `Timeline`, `Custom`."
    },
    sourceTable: {
        title: "Page Property: `sourceTable = TableName`",
        body: "Binds the page directly to a underlying database table entity.\nCan also be specified concisely in the header: `page CustomerCard for Customer { ... }`."
    },
    layout: {
        title: "Page Section: `layout { ... }`",
        body: "Defines the visual hierarchy of areas, groups, repeater grids, and data fields."
    },
    area: {
        title: "Page Container: `area(AreaName) { ... }`",
        body: "Top-level layout region.\nCommon areas: `Content` (main form/body), `FactBoxes` (right sidebar insights), `Processing` (actions ribbon)."
    },
    group: {
        title: "Page Container: `group(GroupName) { ... }`",
        body: "Collapsible card section or card panel grouping related fields together."
    },
    repeater: {
        title: "Page Container: `repeater(RepeaterName) { ... }`",
        body: "Data grid table rendering multiple records (such as subform document lines or list items)."
    },
    part: {
        title: "Page Part: `part(PartName, TargetPage) { ... }`",
        body: "Embeds another page (e.g. subform lines or factbox) with parent-child link synchronization.\n\n```bos\npart(Lines, SalesLinesSubform) {\n    subFormLink = [document_id == this.id];\n}\n```"
    },
    subFormLink: {
        title: "Part Property: `subFormLink = [...] `",
        body: "Array of expressions that filter and bind embedded part records to the active parent header record.\nExample: `subFormLink = [customer_id == this.id];`."
    },
    actions: {
        title: "Page Section: `actions { ... }`",
        body: "Declares actionable toolbar commands, dialog buttons, and state machine transition triggers."
    },
    action: {
        title: "Page Action: `action(ActionName) { ... }`",
        body: "Defines an actionable button or command with a caption, icon, and `onAction(rec, ctx) { ... }` handler."
    },
    onAction: {
        title: "Action Trigger: `onAction(rec, ctx) { ... }`",
        body: "Transactional client/server routine executed when the user invokes the action button.\n\n```bos\naction(Post) {\n    caption = \"Post Document\";\n    onAction(rec, ctx) {\n        ctx.ui.toast(\"Posted\", \"success\");\n    }\n}\n```"
    },
    addFirst: {
        title: "Extension Directive: `addFirst(TargetContainer) { ... }`",
        body: "Places new controls or groups at the very start of the specified target container."
    },
    addLast: {
        title: "Extension Directive: `addLast(TargetContainer) { ... }`",
        body: "Appends new controls or groups to the end of the specified target container."
    },
    addAfter: {
        title: "Extension Directive: `addAfter(TargetControl) { ... }`",
        body: "Inserts new controls immediately following the specified sibling control."
    },
    addBefore: {
        title: "Extension Directive: `addBefore(TargetControl) { ... }`",
        body: "Inserts new controls immediately preceding the specified sibling control."
    },
    modify: {
        title: "Extension Directive: `modify(TargetControl) { ... }`",
        body: "Non-invasively changes properties (such as `caption`, `visible`, `editable`, `importance`) of an existing base control."
    },
    drillDown: {
        title: "Field Property: `drillDown = true`",
        body: "Enables interactive drill-down navigation clicking on calculated FlowFields or ledger balances."
    },
    promoted: {
        title: "Action/Field Property: `promoted = true`",
        body: "Highlights the item prominently in the ribbon toolbar or summary card header."
    },
    publicAccess: {
        title: "Page Property: `publicAccess = true`",
        body: "Marks a page as publicly reachable before authentication (e.g. `LoginPage` or onboarding portals) under public route rate limiting."
    },
    usercontrol: {
        title: "Layout Control: `usercontrol(ControlType) { ... }`",
        body: "Embeds a built-in interactive `@bos/page-kit` control (`PasskeyTrigger`, `OtpCodeInput`, `OidcProviderList`, `NumericPinPad`, `BrandHeroIllustration`)."
    }
};

export function dedupeCompletionResult(result) {
    if (!result || !Array.isArray(result.suggestions)) return result;
    const seen = new Set();
    const unique = [];
    for (const item of result.suggestions) {
        if (!item) continue;
        const labelStr = typeof item.label === "object" && item.label !== null ? item.label.label : String(item.label ?? "");
        const key = `${labelStr}`;
        if (seen.has(key)) continue;
        seen.add(key);
        unique.push(item);
    }
    return {
        ...result,
        incomplete: false,
        suggestions: unique
    };
}

