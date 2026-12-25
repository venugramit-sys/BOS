/**
 * BOS-Script Custom Language Definition & Full IntelliSense Suite for Monaco Editor
 * Supports all 14 BOS Meta-Objects, embedded TypeScript, live Catalog completion,
 * Hover documentation, Signature Help, Document Symbols, Code Actions, and Formatting.
 */

import { formatBosScriptSource, formatRangeText, formatTypeScriptSource } from "./bosPrettier.js";

const registeredDisposablesByMonaco =
    globalThis.__bosMonacoRegisteredDisposables ||
    (globalThis.__bosMonacoRegisteredDisposables = new WeakMap());

let openObjectCallback = null;

/**
 * Register a callback invoked when the user triggers Go-To-Definition (`F12` / `Ctrl+Click`)
 * on a catalog meta-object defined outside the current editor buffer.
 * @param {(name: string, mode: string, type: string) => void} handler
 */
export function setBosScriptOpenObjectHandler(handler) {
    openObjectCallback = typeof handler === "function" ? handler : null;
}


import {
    liveWorkspaceCatalog,
    availableIconNames,
    setAvailableIconsForIntelliSense,
    updateBosScriptCatalogContext,
    registerTableSchemaForIntelliSense,
    hydrateCatalogFromAmbientDts,
    parseDocumentSymbolsAndContext,
    analyzeEnclosingModelCallContext,
    analyzeCursorScope,
    resolveKnownTableName,
    resolveTableFieldPrimitiveKind,
    HOVER_DOCS,
    dedupeCompletionResult,
} from "./bosScriptContext.js";

import {
    getDslSchema,
    getMetaObjectSchema,
    getBlockSchema,
    resolvePropertySchema,
    getAllowedControlsForPageType,
    getSchemaHoverDoc,
} from "./bosDslSchema.js";

export {
    updateBosScriptCatalogContext,
    registerTableSchemaForIntelliSense,
    hydrateCatalogFromAmbientDts,
    parseDocumentSymbolsAndContext,
    analyzeEnclosingModelCallContext,
    analyzeCursorScope,
    setAvailableIconsForIntelliSense,
};

export function registerBosScriptLanguage(monaco) {
    if (!monaco || !monaco.languages) return;

    // Dispose any previously registered providers on this monaco.languages singleton (including across Vite HMR reloads)
    const keyObj = monaco.languages || monaco;
    const prevDisposables = registeredDisposablesByMonaco.get(keyObj) || globalThis.__bosLastMonacoDisposables;
    if (Array.isArray(prevDisposables)) {
        for (const d of prevDisposables) {
            try {
                if (d && typeof d.dispose === "function") d.dispose();
            } catch (_) {}
        }
    }
    const disposables = [];
    const track = (disposable) => {
        if (disposable && typeof disposable.dispose === "function") {
            disposables.push(disposable);
        }
        return disposable;
    };
    registeredDisposablesByMonaco.set(keyObj, disposables);
    globalThis.__bosLastMonacoDisposables = disposables;

    const alreadyRegisteredLang =
        typeof monaco.languages.getLanguages === "function" &&
        monaco.languages.getLanguages().some((l) => l.id === "bos-script");
    if (!alreadyRegisteredLang) {
        monaco.languages.register({
            id: "bos-script",
            extensions: [".bos"],
            aliases: ["BOS-Script", "bos", "bos-script"]
        });
    }

    // 1. Monarch Tokenizer for all 21 Meta-Objects + Embedded TypeScript
    track(monaco.languages.setMonarchTokensProvider("bos-script", {
        defaultToken: "",
        tokenPostfix: ".bos",

        metaObjectKeywords: [
            "table", "tableextension", "tablelogic", "tablelogicextension",
            "statemachine", "statemachineextension", "codeunit", "interface",
            "enum", "enumextension", "permissionset", "view", "query",
            "page", "pageextension", "navmenu", "menu", "report",
            "reportextension", "custommetadata", "job", "wasmplugin"
        ],

        keywords: [
            "extends", "implements", "for", "where", "from", "to", "initial",
            "state", "states", "transition", "guard", "effect", "onTransition",
            "procedure", "function", "async", "await", "validate",
            "onInsert", "onModify", "onDelete", "onRename",
            "beforeInsert", "afterInsert", "beforeModify", "afterModify", "beforeDelete", "afterDelete",
            "onOpenPage", "onAfterGetRecord", "onNewRecord", "onInsertRecord",
            "onModifyRecord", "onDeleteRecord", "onClosePage", "onAction",
            "onValidate", "onLookup", "onDrillDown", "onAssistEdit",
            "onInitReport", "onPreReport", "onPostReport", "onPreDataItem", "onPostDataItem",
            "primaryKey", "key", "fieldgroup", "indexes",
            "flowField", "notNull", "unique", "default", "caption", "description",
            "relation", "onDelete", "dataClassification", "series", "check", "copyFrom",
            "editable", "visible", "tableType", "extensible", "dataPerCompany",
            "pageType", "sourceTable", "usageCategory", "applicationArea",
            "layout", "area", "group", "repeater", "part", "field", "actions",
            "action", "actionref", "separator", "views", "variables", "vars", "triggers",
            "style", "responsive", "subPageLink", "runPageLink", "link",
            "addFirst", "addLast", "addBefore", "addAfter", "modify",
            "moveFirst", "moveLast", "moveBefore", "moveAfter", "replace", "hide", "wrap",
            "dataset", "dataitem", "datasource", "columns", "column", "parameters", "params",
            "requestpage", "rendering", "bands", "band", "elements", "record", "item",
            "filters", "orderBy", "permissions", "tabledata", "execute", "exclude",
            "leftJoin", "innerJoin", "value", "timeout", "approvalMatrix", "tier",
            "return", "if", "else", "for", "while", "do", "switch", "case",
            "break", "continue", "let", "const", "var", "new", "throw", "try",
            "catch", "finally", "typeof", "instanceof", "in", "of", "as"
        ],

        typeKeywords: [
            "Id", "UUID", "String", "Code", "Name", "Description", "Text",
            "Integer", "BigInt", "BigInteger", "Decimal", "Money", "Amount",
            "UnitPrice", "Quantity", "Percent", "Boolean", "Date", "DateTime",
            "PostingDate", "CreatedAt", "UpdatedAt", "DurationMinutes", "Rating",
            "Email", "Phone", "Url", "Secret", "PasswordHash", "IpAddress", "Hash256",
            "Enum", "Json", "Blob", "FlowFilter",
            "Normal", "Document", "Ledger", "Temporal", "Temporary", "Virtual", "Setup",
            "Card", "List", "Document", "ListPart", "CardPart", "Worksheet",
            "StandardDialog", "ConfirmationDialog", "NavigatePage", "RoleCenter",
            "Api", "Board", "Timeline", "Custom",
            "CustomerContent", "EUII", "EUPI", "OII", "AccountData", "SystemMetadata", "ToBeClassified",
            "void", "any", "string", "number", "boolean", "Record", "Promise", "Array", "BosDecimal", "TableModel"
        ],

        builtinFunctions: [
            "sum", "count", "average", "min", "max", "lookup", "exist",
            "isEmpty", "isNotEmpty", "workDate", "len", "lower", "upper", "trim",
            "contains", "startsWith", "endsWith", "round", "abs", "coalesce",
            "error", "calcFields", "testField", "testNotEmpty", "testPositive",
            "testRange", "testEmail", "transferFields", "orError", "validate",
            "today", "now", "afterMinutes", "afterDays", "require", "assert",
            "requireActive", "lockRequired", "ensure", "insertMany", "toast", "message", "notify"
        ],

        contextVariables: [
            "this", "rec", "xRec", "Rec", "ctx", "models", "vars", "true", "false", "null", "undefined", "Math", "JSON", "Date", "console"
        ],

        operators: [
            "=", ">", "<", "!", "~", "?", ":", "==", "<=", ">=", "!=",
            "===", "!==", "&&", "||", "??", "++", "--", "+", "-", "*", "/",
            "&", "|", "^", "%", "<<", ">>", ">>>", "+=", "-=", "*=", "/=",
            "=>", "?."
        ],

        symbols: /[=><!~?:&|+\-*\/\^%]+/,
        escapes: /\\(?:[abfnrtv\\"']|x[0-9A-Fa-f]{1,4}|u[0-9A-Fa-f]{4}|U[0-9A-Fa-f]{8})/,

        tokenizer: {
            root: [
                [/@[a-zA-Z_]\w*/, "annotation"],

                [/[a-zA-Z_$][\w$]*/, {
                    cases: {
                        "@metaObjectKeywords": "keyword.declaration",
                        "@keywords": "keyword",
                        "@typeKeywords": "type",
                        "@builtinFunctions": "predefined",
                        "@contextVariables": "variable.predefined",
                        "@default": "identifier"
                    }
                }],

                { include: "@whitespace" },

                [/[{}()\[\]]/, "@brackets"],
                [/[<>](?!@symbols)/, "@brackets"],
                [/@symbols/, {
                    cases: {
                        "@operators": "operator",
                        "@default": ""
                    }
                }],

                [/\d*\.\d+([eE][\-+]?\d+)?/, "number.float"],
                [/0[xX][0-9a-fA-F]+/, "number.hex"],
                [/\d+/, "number"],

                [/[;,.]/, "delimiter"],

                [/"([^"\\]|\\.)*$/, "string.invalid"],
                [/'([^'\\]|\\.)*$/, "string.invalid"],
                [/"/, "string", "@string_double"],
                [/'/, "string", "@string_single"],
                [/`/, "string", "@string_backtick"]
            ],

            whitespace: [
                [/[ \t\r\n]+/, "white"],
                [/\/\*/, "comment", "@comment"],
                [/\/\/.*$/, "comment"]
            ],

            comment: [
                [/[^\/*]+/, "comment"],
                [/\*\//, "comment", "@pop"],
                [/[\/*]/, "comment"]
            ],

            string_double: [
                [/[^\\"]+/, "string"],
                [/@escapes/, "string.escape"],
                [/\\./, "string.escape.invalid"],
                [/"/, "string", "@pop"]
            ],

            string_single: [
                [/[^\\']+/, "string"],
                [/@escapes/, "string.escape"],
                [/\\./, "string.escape.invalid"],
                [/'/, "string", "@pop"]
            ],

            string_backtick: [
                [/\$\{/, { token: "delimiter.bracket", next: "@bracketCounting" }],
                [/[^\\`$]+/, "string"],
                [/@escapes/, "string.escape"],
                [/\\./, "string.escape.invalid"],
                [/`/, "string", "@pop"]
            ],

            bracketCounting: [
                [/\{/, "delimiter.bracket", "@bracketCounting"],
                [/\}/, "delimiter.bracket", "@pop"],
                { include: "root" }
            ]
        }
    }));

    // 2. Language Configuration (auto-closing pairs, brackets, folding, indentation)
    track(monaco.languages.setLanguageConfiguration("bos-script", {
        comments: {
            lineComment: "//",
            blockComment: ["/*", "*/"]
        },
        brackets: [
            ["{", "}"],
            ["[", "]"],
            ["(", ")"]
        ],
        autoClosingPairs: [
            { open: "{", close: "}" },
            { open: "[", close: "]" },
            { open: "(", close: ")" },
            { open: '"', close: '"', notIn: ["string"] },
            { open: "'", close: "'", notIn: ["string", "comment"] },
            { open: "`", close: "`", notIn: ["string", "comment"] }
        ],
        surroundingPairs: [
            { open: "{", close: "}" },
            { open: "[", close: "]" },
            { open: "(", close: ")" },
            { open: '"', close: '"' },
            { open: "'", close: "'" },
            { open: "`", close: "`" }
        ],
        indentationRules: {
            increaseIndentPattern: /^((?!\/\/).)*(\{[^}"'`]*|\([^)"'`]*|\[[^\]"'`]*)$/,
            decreaseIndentPattern: /^\s*(\}|\)|\])$/
        }
    }));

    const FALLBACK_LUCIDE_ICONS = [
        "Users", "User", "UserPlus", "UserCheck", "UserCog", "Shield", "ShieldCheck", "Key", "Lock", "Unlock",
        "Settings", "Sliders", "FileText", "Files", "Folder", "FolderOpen", "LayoutDashboard", "LayoutGrid",
        "List", "Table", "Plus", "PlusCircle", "Check", "CheckCircle", "CheckCircle2", "X", "XCircle",
        "Trash2", "Edit", "Pencil", "Save", "Send", "Download", "Upload", "Search", "Filter", "RefreshCw",
        "Mail", "Phone", "Globe", "Building", "Building2", "Package", "Box", "Boxes", "ShoppingCart",
        "Receipt", "CreditCard", "Wallet", "Banknote", "DollarSign", "Percent", "Calculator",
        "Calendar", "Clock", "History", "AlertTriangle", "AlertCircle", "Info", "HelpCircle", "Bell",
        "Star", "Bookmark", "Tag", "Tags", "Eye", "EyeOff", "Link", "ExternalLink", "Copy",
        "ArrowRight", "ArrowLeft", "ChevronRight", "ChevronDown", "Database", "Server", "Cpu",
        "Activity", "BarChart3", "PieChart", "TrendingUp", "Printer", "Play", "Pause", "Workflow",
        "Sparkles", "Zap", "Layers", "Archive", "ClipboardList", "BookOpen", "Briefcase"
    ];

    // 3. Context-Aware Completion Item Provider
    const rawProvideCompletionItems = (model, position) => {
            const word = model.getWordUntilPosition(position);
            const range = {
                startLineNumber: position.lineNumber,
                endLineNumber: position.lineNumber,
                startColumn: word.startColumn,
                endColumn: word.endColumn
            };

            const fullLine = model.getLineContent(position.lineNumber);
            const linePrefix = fullLine.slice(0, position.column - 1);
            const lineSuffix = fullLine.slice(position.column - 1);
            const fullSource = model.getValue();
            const docCtx = parseDocumentSymbolsAndContext(fullSource, position.lineNumber);
            const scope = analyzeCursorScope(model, position, docCtx);

            if (scope.inComment) {
                return { suggestions: [] };
            }

            const activeTargetTable = scope.metaObject?.targetTable || docCtx.targetTable;
            const activePageType = scope.metaObject?.pageType || docCtx.pageType || "Card";
            const dslSchema = getDslSchema();

            const lookupCatalogEntry = (map, name) => {
                if (!map || !name) return null;
                if (map.has(name)) return map.get(name);
                const lower = String(name).toLowerCase();
                for (const [k, v] of map.entries()) {
                    if (k.toLowerCase() === lower) return v;
                }
                return null;
            };

            const collectCatalogNames = (map, docKind = null) => {
                const names = new Set(map ? map.keys() : []);
                if (docKind) {
                    for (const sym of docCtx.symbols) {
                        if (sym.kind === docKind && sym.name) names.add(sym.name);
                    }
                }
                return Array.from(names).sort();
            };

            // Resolve all fields for a table (merging live catalog + buffer table definitions + local unsaved fields)
            const getFieldsForTable = (tblName) => {
                const merged = new Map();
                const resolvedName = resolveKnownTableName(tblName, docCtx.symbols, activeTargetTable) || tblName;
                const catalogTbl = lookupCatalogEntry(liveWorkspaceCatalog.tables, resolvedName);
                if (catalogTbl && Array.isArray(catalogTbl.fields)) {
                    for (const f of catalogTbl.fields) {
                        const fName = f.name || f.column_name;
                        if (fName) {
                            merged.set(fName, {
                                name: fName,
                                data_type: f.data_type || f.type || "any",
                                enum_name: f.enum_name || null,
                                is_primary_key: Boolean(f.is_primary_key),
                                is_flow_field: Boolean(f.is_flow_field)
                            });
                        }
                    }
                }
                const docTblFields = resolvedName ? docCtx.tableLocalFieldsMap?.get(resolvedName) : null;
                if (Array.isArray(docTblFields)) {
                    for (const lf of docTblFields) {
                        merged.set(lf.name, {
                            name: lf.name,
                            data_type: lf.data_type || "any",
                            enum_name: lf.enum_name || null,
                            is_primary_key: false,
                            is_flow_field: Boolean(lf.is_flow_field)
                        });
                    }
                }
                if (!resolvedName || resolvedName === activeTargetTable) {
                    for (const lf of docCtx.localFields) {
                        merged.set(lf.name, {
                            name: lf.name,
                            data_type: lf.data_type || "any",
                            enum_name: lf.enum_name || null,
                            is_primary_key: false,
                            is_flow_field: Boolean(lf.is_flow_field)
                        });
                    }
                }
                return Array.from(merged.values());
            };

            const getRepoMethodSuggestions = (tblName, targetRange = range) => {
                const fields = getFieldsForTable(tblName);
                const pkField = fields.find((f) => f.is_primary_key)?.name || fields[0]?.name || "id";
                const sampleField = fields.find((f) => !f.is_primary_key)?.name || pkField;
                const repoMethods = [
                    { label: "get", insert: `get(\${1:${pkField}})`, detail: `(pk) => ${tblName}Record | null`, doc: `Fetch a single \`${tblName}\` record by primary key or return null.` },
                    { label: "getOrThrow", insert: `getOrThrow(\${1:${pkField}})`, detail: `(pk) => ${tblName}Record`, doc: `Fetch a single \`${tblName}\` record by primary key or throw an error.` },
                    { label: "findById", insert: `findById(\${1:${pkField}})`, detail: `(pk) => ${tblName}Record | null`, doc: `Fetch a single \`${tblName}\` record by primary key.` },
                    { label: "first", insert: `first({ where: { \${1:${sampleField}}: \${2:val} } })`, detail: `(query?) => ${tblName}Record | null`, doc: `Find the first \`${tblName}\` record matching filter criteria.` },
                    { label: "findFirst", insert: `findFirst({ where: { \${1:${sampleField}}: \${2:val} } })`, detail: `(query?) => ${tblName}Record | null`, doc: `Find the first \`${tblName}\` record matching filter criteria.` },
                    { label: "last", insert: `last({ where: { \${1:${sampleField}}: \${2:val} } })`, detail: `(query?) => ${tblName}Record | null`, doc: `Find the last \`${tblName}\` record matching filter criteria.` },
                    { label: "find", insert: `find({ where: { \${1:${sampleField}}: \${2:val} } })`, detail: `(query?) => ${tblName}Record[]`, doc: `Query an array of \`${tblName}\` records.` },
                    { label: "findMany", insert: `findMany({ where: { \${1:${sampleField}}: \${2:val} } })`, detail: `(query?) => ${tblName}Record[]`, doc: `Query an array of \`${tblName}\` records matching filter criteria.` },
                    {
                        label: "findMany (Filter Operators & Sort)",
                        insert: `findMany({\n    where: { \${1:${sampleField}}: { \${2|contains,eq,ne,gt,gte,lt,lte,startsWith,endsWith,in|}: \${3:val} } },\n    orderBy: { \${4:${pkField}}: "\${5|asc,desc|}" },\n    take: \${6:50}\n})`,
                        detail: `Advanced Filter + Sort + Pagination`,
                        doc: `Query \`${tblName}\` records using comparison/text operators (\`contains\`, \`gt\`, \`lte\`, \`in\`, etc.), \`orderBy\`, and \`take\`/\`skip\`.`
                    },
                    { label: "cursor", insert: `cursor({ where: { \${1:${sampleField}}: \${2:val} } })`, detail: `(query?) => Iterable<${tblName}Record>`, doc: `Stream \`${tblName}\` records lazily via a batched SQL cursor.` },
                    { label: "getMany", insert: `getMany([\${1:key}])`, detail: `(keys[]) => ${tblName}Record[]`, doc: `Load many \`${tblName}\` rows by primary key in one query.` },
                    { label: "create", insert: `create({ \${1:${sampleField}}: \${2:val} })`, detail: `(data) => ${tblName}Record`, doc: `Insert a new \`${tblName}\` record (runs validations & onInsert).` },
                    { label: "insert", insert: `insert({ \${1:${sampleField}}: \${2:val} })`, detail: `(data) => ${tblName}Record`, doc: `Insert a new \`${tblName}\` record (runs validations & onInsert).` },
                    { label: "createMany", insert: `createMany([{ \${1:${sampleField}}: \${2:val} }])`, detail: `(records[]) => ${tblName}Record[]`, doc: `Insert many \`${tblName}\` records in one SQL statement.` },
                    { label: "insertMany", insert: `insertMany([{ \${1:${sampleField}}: \${2:val} }])`, detail: `(records[]) => ${tblName}Record[]`, doc: `Batch-insert \`${tblName}\` records.` },
                    { label: "update", insert: `update(\${1:rec.${pkField}}, { \${2:${sampleField}}: \${3:val} })`, detail: `(pk, patch) => ${tblName}Record`, doc: `Update an existing \`${tblName}\` record by primary key.` },
                    { label: "modify", insert: "modify(${1:rec})", detail: `(record) => ${tblName}Record`, doc: `Update an existing \`${tblName}\` record (runs onModify & OCC check).` },
                    { label: "upsert", insert: `upsert({ where: { \${1:${pkField}}: \${2:val} }, create: { \${3} }, update: { \${4} } })`, detail: `(options) => ${tblName}Record`, doc: `Insert or update a \`${tblName}\` record atomically.` },
                    { label: "delete", insert: `delete(\${1:rec.${pkField}})`, detail: `(pk) => boolean`, doc: `Delete a \`${tblName}\` record by primary key.` },
                    { label: "exists", insert: `exists({ \${1:${sampleField}}: \${2:val} })`, detail: `(where?) => boolean`, doc: `Return true if at least one \`${tblName}\` record matches the filter.` },
                    { label: "count", insert: `count({ \${1:${sampleField}}: \${2:val} })`, detail: `(where?) => number`, doc: `Count \`${tblName}\` records matching optional filter.` },
                    { label: "lock", insert: `lock(\${1:rec.${pkField}})`, detail: `(pk) => ${tblName}Record | null`, doc: `Acquire a row-level \`FOR UPDATE\` lock on a \`${tblName}\` record.` },
                    { label: "require", insert: `require(\${1:rec.${pkField}})`, detail: `(pk, customMsg?) => ${tblName}Record`, doc: `Fetch \`${tblName}\` by primary key or throw NotFound.` },
                    { label: "requireActive", insert: `requireActive(\${1:rec.${pkField}})`, detail: `(pk, customMsg?) => ${tblName}Record`, doc: `Fetch non-blocked/active \`${tblName}\` record or throw.` },
                    { label: "lockRequired", insert: `lockRequired(\${1:rec.${pkField}})`, detail: `(pk, customMsg?) => ${tblName}Record`, doc: `Acquire a mandatory \`FOR UPDATE\` row lock or throw.` },
                    { label: "ensure", insert: `ensure(\${1:pk}, { \${2:${sampleField}}: \${3:val} })`, detail: `(pk, defaults?) => ${tblName}Record`, doc: `Return existing \`${tblName}\` record or create one with defaults.` },
                    { label: "modifyAll", insert: `modifyAll({ \${1:${sampleField}}: \${2:val} }, { \${3:${sampleField}}: \${4:filterVal} })`, detail: `(patch, where?) => number`, doc: `Set-based bulk SQL UPDATE across matching \`${tblName}\` records.` },
                    { label: "updateMany", insert: `updateMany({ \${1:${sampleField}}: \${2:val} }, { \${3:${sampleField}}: \${4:filterVal} })`, detail: `(patch, where?) => number`, doc: `Alias for \`modifyAll\`: bulk update matching records.` },
                    { label: "deleteAll", insert: `deleteAll({ \${1:${sampleField}}: \${2:filterVal} })`, detail: `(where?) => number`, doc: `Set-based bulk SQL DELETE across matching \`${tblName}\` records.` },
                    { label: "deleteMany", insert: `deleteMany({ \${1:${sampleField}}: \${2:filterVal} })`, detail: `(where?) => number`, doc: `Alias for \`deleteAll\`: bulk delete matching records.` },
                    { label: "sumField", insert: `sumField("\${1:${sampleField}}", { \${2} })`, detail: `(fieldName, where?) => BosDecimal`, doc: `Compute exact SQL \`SUM(field)\` across matching \`${tblName}\` records.` },
                    { label: "avgField", insert: `avgField("\${1:${sampleField}}", { \${2} })`, detail: `(fieldName, where?) => BosDecimal`, doc: `Compute exact SQL \`AVG(field)\` across matching \`${tblName}\` records.` },
                    { label: "minField", insert: `minField("\${1:${sampleField}}", { \${2} })`, detail: `(fieldName, where?) => BosDecimal`, doc: `Compute SQL \`MIN(field)\` across matching \`${tblName}\` records.` },
                    { label: "maxField", insert: `maxField("\${1:${sampleField}}", { \${2} })`, detail: `(fieldName, where?) => BosDecimal`, doc: `Compute SQL \`MAX(field)\` across matching \`${tblName}\` records.` }
                ];
                return repoMethods.map((m) => ({
                    label: m.label,
                    kind: monaco.languages.CompletionItemKind.Method,
                    insertText: m.insert,
                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                    detail: m.detail,
                    documentation: m.doc,
                    range: targetRange
                }));
            };

            const getRecordMemberSuggestions = (tblName, targetRange = range) => {
                const fields = getFieldsForTable(tblName);
                const firstField = fields[0]?.name || "field_name";
                const fieldItems = fields.map((f) => ({
                    label: f.name,
                    kind: monaco.languages.CompletionItemKind.Field,
                    insertText: f.name,
                    detail: `${tblName || "Record"}.${f.name}: ${f.data_type}${f.is_primary_key ? " (PK)" : ""}${f.is_flow_field ? " (FlowField)" : ""}`,
                    documentation: `Field \`${f.name}\` (${f.data_type}) on table \`${tblName || activeTargetTable || "CurrentTable"}\`.`,
                    range: targetRange
                }));
                const recordHelpers = [
                    {
                        label: "testField",
                        kind: monaco.languages.CompletionItemKind.Method,
                        insertText: `testField("\${1:${firstField}}")`,
                        insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                        detail: `(fieldName, expectedValue?, customMessage?) => boolean`,
                        documentation: "Assert that a field on this record is non-blank (or equals `expectedValue`).",
                        range: targetRange
                    },
                    {
                        label: "testNotEmpty",
                        kind: monaco.languages.CompletionItemKind.Method,
                        insertText: `testNotEmpty("\${1:${firstField}}")`,
                        insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                        detail: `(fieldName, customMessage?) => boolean`,
                        documentation: "Assert that a field is non-null and non-empty.",
                        range: targetRange
                    },
                    {
                        label: "testPositive",
                        kind: monaco.languages.CompletionItemKind.Method,
                        insertText: `testPositive("\${1:${firstField}}")`,
                        insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                        detail: `(fieldName, customMessage?) => boolean`,
                        documentation: "Assert that a numeric/decimal field is strictly > 0.",
                        range: targetRange
                    },
                    {
                        label: "testRange",
                        kind: monaco.languages.CompletionItemKind.Method,
                        insertText: `testRange("\${1:${firstField}}", \${2:0}, \${3:100})`,
                        insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                        detail: `(fieldName, min, max, customMessage?) => boolean`,
                        documentation: "Assert that a numeric field lies within `[min, max]`.",
                        range: targetRange
                    },
                    {
                        label: "testEmail",
                        kind: monaco.languages.CompletionItemKind.Method,
                        insertText: `testEmail("\${1:email}")`,
                        insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                        detail: `(fieldName, customMessage?) => boolean`,
                        documentation: "Assert that a field contains a valid email address.",
                        range: targetRange
                    },
                    {
                        label: "transferFields",
                        kind: monaco.languages.CompletionItemKind.Method,
                        insertText: `transferFields(\${1:sourceRec})`,
                        insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                        detail: `(source, options?) => this`,
                        documentation: "Copy matching column values from `source` record (with optional `{ except, only, includePks }`).",
                        range: targetRange
                    },
                    {
                        label: "setFlowFilter",
                        kind: monaco.languages.CompletionItemKind.Method,
                        insertText: `setFlowFilter({ \${1:date_filter}: \${2:ctx.today()} })`,
                        insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                        detail: `(filters) => this`,
                        documentation: "Apply dynamic FlowFilter dimensions before calling `calcFields(...)`.",
                        range: targetRange
                    },
                    {
                        label: "resetFlowFilters",
                        kind: monaco.languages.CompletionItemKind.Method,
                        insertText: "resetFlowFilters()",
                        detail: `() => this`,
                        documentation: "Clear all active FlowFilter dimensions on this record.",
                        range: targetRange
                    },
                    {
                        label: "calcFields",
                        kind: monaco.languages.CompletionItemKind.Method,
                        insertText: `calcFields("\${1:${firstField}}")`,
                        insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                        detail: `(...fieldNames) => this`,
                        documentation: "Evaluate declarative FlowFields on this record via SQL subqueries.",
                        range: targetRange
                    },
                    {
                        label: "validate",
                        kind: monaco.languages.CompletionItemKind.Method,
                        insertText: `validate("\${1:${firstField}}", \${2:newValue})`,
                        insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                        detail: `(fieldName, newValue?) => this`,
                        documentation: "Assign a field value and trigger its field-level `validate` handler.",
                        range: targetRange
                    },
                    {
                        label: "orError",
                        kind: monaco.languages.CompletionItemKind.Method,
                        insertText: `orError("\${1:Record not found}")`,
                        insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                        detail: `(customMessage?) => this`,
                        documentation: "Return this record or throw an error if missing.",
                        range: targetRange
                    },
                    {
                        label: "delete",
                        kind: monaco.languages.CompletionItemKind.Method,
                        insertText: "delete()",
                        detail: `() => boolean`,
                        documentation: `Delete this \`${tblName || "Record"}\` instance from PostgreSQL.`,
                        range: targetRange
                    },
                    {
                        label: "save",
                        kind: monaco.languages.CompletionItemKind.Method,
                        insertText: "save()",
                        detail: `() => this`,
                        documentation: `Persist this \`${tblName || "Record"}\` instance to PostgreSQL (inserts if new, updates if existing).`,
                        range: targetRange
                    },
                    {
                        label: "insert",
                        kind: monaco.languages.CompletionItemKind.Method,
                        insertText: "insert()",
                        detail: `() => this`,
                        documentation: `Insert this \`${tblName || "Record"}\` instance into PostgreSQL.`,
                        range: targetRange
                    },
                    {
                        label: "modify",
                        kind: monaco.languages.CompletionItemKind.Method,
                        insertText: "modify()",
                        detail: `() => this`,
                        documentation: `Update this \`${tblName || "Record"}\` instance in PostgreSQL.`,
                        range: targetRange
                    }
                ];
                return [...fieldItems, ...recordHelpers];
            };

            const getArrayMemberSuggestions = (tblName, targetRange = range) => {
                const fields = getFieldsForTable(tblName);
                const sampleField = fields[0]?.name || "id";
                const arrMethods = [
                    { label: "filter", insert: `filter((item) => item.\${1:${sampleField}} === \${2:val})`, detail: `(predicate) => ${tblName}Record[]`, doc: `Filter the array of \`${tblName}\` records in memory.` },
                    { label: "map", insert: `map((item) => item.\${1:${sampleField}})`, detail: `(mapper) => any[]`, doc: `Transform each \`${tblName}\` record in the array.` },
                    { label: "find", insert: `find((item) => item.\${1:${sampleField}} === \${2:val})`, detail: `(predicate) => ${tblName}Record | undefined`, doc: `Find the first matching \`${tblName}\` element in the array.` },
                    { label: "forEach", insert: `forEach((item) => {\n    \${1}\n})`, detail: `(callback) => void`, doc: `Iterate over each \`${tblName}\` record.` },
                    { label: "some", insert: `some((item) => item.\${1:${sampleField}} === \${2:val})`, detail: `(predicate) => boolean`, doc: `Return true if at least one \`${tblName}\` record satisfies the predicate.` },
                    { label: "every", insert: `every((item) => Boolean(item.\${1:${sampleField}}))`, detail: `(predicate) => boolean`, doc: `Return true if all \`${tblName}\` records satisfy the predicate.` },
                    { label: "reduce", insert: `reduce((sum, item) => sum + (item.\${1:${sampleField}} || 0), 0)`, detail: `(reducer, initialValue) => any`, doc: `Aggregate values across \`${tblName}\` records.` },
                    { label: "length", insert: "length", kind: monaco.languages.CompletionItemKind.Property, detail: "number", doc: `Number of \`${tblName}\` records in the array.` }
                ];
                return arrMethods.map((m) => ({
                    label: m.label,
                    kind: m.kind || monaco.languages.CompletionItemKind.Method,
                    insertText: m.insert,
                    insertTextRules: m.insert.includes("$") ? monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet : undefined,
                    detail: m.detail,
                    documentation: m.doc,
                    range: targetRange
                }));
            };

            const getPrimitiveMemberSuggestions = (primKind, targetRange = range) => {
                if (primKind === "decimal") {
                    const decMethods = [
                        { label: "add", insert: "add(${1:other})", detail: "(other: Decimal | number | string) => BosDecimal", doc: "Exact fixed-point addition (`this + other`)." },
                        { label: "sub", insert: "sub(${1:other})", detail: "(other: Decimal | number | string) => BosDecimal", doc: "Exact fixed-point subtraction (`this - other`)." },
                        { label: "mul", insert: "mul(${1:other})", detail: "(other: Decimal | number | string) => BosDecimal", doc: "Exact fixed-point multiplication (`this * other`)." },
                        { label: "div", insert: "div(${1:other})", detail: "(other: Decimal | number | string) => BosDecimal", doc: "Exact fixed-point division (`this / other`)." },
                        { label: "round", insert: "round(${1:2})", detail: "(scale?: number) => BosDecimal", doc: "Round to `scale` decimal places." },
                        { label: "abs", insert: "abs()", detail: "() => BosDecimal", doc: "Return the absolute value of this Decimal." },
                        { label: "neg", insert: "neg()", detail: "() => BosDecimal", doc: "Negate this Decimal (`-this`)." },
                        { label: "pct", insert: "pct(${1:18})", detail: "(percentage) => BosDecimal", doc: "Compute `this * (percentage / 100)` with exact fixed-point arithmetic." },
                        { label: "clamp", insert: "clamp(${1:0}, ${2:100})", detail: "(minVal, maxVal) => BosDecimal", doc: "Clamp this Decimal into `[minVal, maxVal]`." },
                        { label: "min", insert: "min(${1:other})", detail: "(...others) => BosDecimal", doc: "Return the smallest Decimal among `this` and `others`." },
                        { label: "max", insert: "max(${1:other})", detail: "(...others) => BosDecimal", doc: "Return the largest Decimal among `this` and `others`." },
                        { label: "cmp", insert: "cmp(${1:other})", detail: "(other) => -1 | 0 | 1", doc: "Three-way comparison (`-1`, `0`, or `1`)." },
                        { label: "eq", insert: "eq(${1:other})", detail: "(other) => boolean", doc: "Return true if equal to `other`." },
                        { label: "gt", insert: "gt(${1:other})", detail: "(other) => boolean", doc: "Return true if strictly greater than `other`." },
                        { label: "gte", insert: "gte(${1:other})", detail: "(other) => boolean", doc: "Return true if greater than or equal to `other`." },
                        { label: "lt", insert: "lt(${1:other})", detail: "(other) => boolean", doc: "Return true if strictly less than `other`." },
                        { label: "lte", insert: "lte(${1:other})", detail: "(other) => boolean", doc: "Return true if less than or equal to `other`." },
                        { label: "isZero", insert: "isZero()", detail: "() => boolean", doc: "Return true if this Decimal equals zero." },
                        { label: "isNegative", insert: "isNegative()", detail: "() => boolean", doc: "Return true if this Decimal is strictly negative (`< 0`)." },
                        { label: "isPositive", insert: "isPositive()", detail: "() => boolean", doc: "Return true if this Decimal is strictly positive (`> 0`)." },
                        { label: "valueOf", insert: "valueOf()", detail: "() => number", doc: "Numeric value coercion helper." },
                        { label: "toNumber", insert: "toNumber()", detail: "() => number", doc: "Convert this Decimal to a JavaScript number." },
                        { label: "toFixed", insert: "toFixed(${1:2})", detail: "(fractionDigits?: number) => string", doc: "Format this Decimal with a fixed number of decimal places." },
                        { label: "toString", insert: "toString()", detail: "() => string", doc: "Return the exact string representation of this Decimal." },
                        { label: "toJSON", insert: "toJSON()", detail: "() => number", doc: "JSON serialization representation." }
                    ];
                    return decMethods.map((m) => ({
                        label: m.label,
                        kind: monaco.languages.CompletionItemKind.Method,
                        insertText: m.insert,
                        insertTextRules: m.insert.includes("$") ? monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet : undefined,
                        detail: m.detail,
                        documentation: m.doc,
                        range: targetRange
                    }));
                }

                if (primKind === "number") {
                    const numMethods = [
                        { label: "toFixed", insert: "toFixed(${1:2})", detail: "(fractionDigits?: number) => string", doc: "Format a number using fixed-point notation." },
                        { label: "toString", insert: "toString()", detail: "(radix?: number) => string", doc: "Return a string representation of the number." },
                        { label: "toLocaleString", insert: "toLocaleString()", detail: "() => string", doc: "Return a locale-sensitive representation of the number." },
                        { label: "toPrecision", insert: "toPrecision(${1:4})", detail: "(precision?: number) => string", doc: "Return a string containing the number represented to the specified precision." }
                    ];
                    return numMethods.map((m) => ({
                        label: m.label,
                        kind: monaco.languages.CompletionItemKind.Method,
                        insertText: m.insert,
                        insertTextRules: m.insert.includes("$") ? monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet : undefined,
                        detail: m.detail,
                        documentation: m.doc,
                        range: targetRange
                    }));
                }

                if (primKind === "boolean") {
                    return [
                        {
                            label: "toString",
                            kind: monaco.languages.CompletionItemKind.Method,
                            insertText: "toString()",
                            detail: "() => string",
                            documentation: 'Return `"true"` or `"false"`.',
                            range: targetRange
                        }
                    ];
                }

                if (primKind === "array") {
                    const arrMembers = [
                        { label: "length", insert: "length", kind: monaco.languages.CompletionItemKind.Property, detail: "number", doc: "The number of elements in the array." },
                        { label: "join", insert: 'join("${1:, }")', detail: "(separator?: string) => string", doc: "Adds all the elements of an array into a string, separated by the specified separator string." },
                        { label: "includes", insert: "includes(${1:searchElement})", detail: "(searchElement: any) => boolean", doc: "Determines whether an array includes a certain element." },
                        { label: "map", insert: "map((item) => ${1:item})", detail: "(callbackfn) => any[]", doc: "Calls a defined callback function on each element of an array, and returns an array that contains the results." },
                        { label: "filter", insert: "filter((item) => ${1:Boolean(item)})", detail: "(predicate) => any[]", doc: "Returns the elements of an array that meet the condition specified in a callback function." },
                        { label: "find", insert: "find((item) => ${1:Boolean(item)})", detail: "(predicate) => any | undefined", doc: "Returns the value of the first element in the array where predicate is true." },
                        { label: "forEach", insert: "forEach((item) => {\n    ${1}\n})", detail: "(callbackfn) => void", doc: "Performs the specified action for each element in an array." },
                        { label: "some", insert: "some((item) => ${1:Boolean(item)})", detail: "(predicate) => boolean", doc: "Determines whether the specified callback function returns true for any element of an array." },
                        { label: "every", insert: "every((item) => ${1:Boolean(item)})", detail: "(predicate) => boolean", doc: "Determines whether all the members of an array satisfy the specified test." },
                        { label: "reduce", insert: "reduce((acc, item) => ${1:acc}, ${2:initialValue})", detail: "(callbackfn, initialValue) => any", doc: "Calls the specified callback function for all the elements in an array." },
                        { label: "slice", insert: "slice(${1:0}, ${2:5})", detail: "(start?: number, end?: number) => any[]", doc: "Returns a copy of a section of an array." },
                        { label: "push", insert: "push(${1:item})", detail: "(...items) => number", doc: "Appends new elements to the end of an array." }
                    ];
                    return arrMembers.map((m) => ({
                        label: m.label,
                        kind: m.kind || monaco.languages.CompletionItemKind.Method,
                        insertText: m.insert,
                        insertTextRules: m.insert.includes("$") ? monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet : undefined,
                        detail: m.detail,
                        documentation: m.doc,
                        range: targetRange
                    }));
                }

                if (primKind === "date") {
                    const dateMethods = [
                        { label: "toISOString", insert: "toISOString()", detail: "() => string", doc: "Return the date in ISO-8601 UTC string format (`YYYY-MM-DDTHH:mm:ss.sssZ`)." },
                        { label: "getFullYear", insert: "getFullYear()", detail: "() => number", doc: "Get the 4-digit year using local time." },
                        { label: "getMonth", insert: "getMonth()", detail: "() => number", doc: "Get the month (0–11) using local time." },
                        { label: "getDate", insert: "getDate()", detail: "() => number", doc: "Get the day-of-the-month (1–31) using local time." },
                        { label: "getHours", insert: "getHours()", detail: "() => number", doc: "Get the hours (0–23) using local time." },
                        { label: "getMinutes", insert: "getMinutes()", detail: "() => number", doc: "Get the minutes (0–59) using local time." },
                        { label: "getSeconds", insert: "getSeconds()", detail: "() => number", doc: "Get the seconds (0–59) using local time." },
                        { label: "getTime", insert: "getTime()", detail: "() => number", doc: "Get the time value in milliseconds since midnight, January 1, 1970 UTC." },
                        { label: "toLocaleDateString", insert: "toLocaleDateString()", detail: "() => string", doc: "Return a date as a string value appropriate to the host environment's current locale." },
                        { label: "toDateString", insert: "toDateString()", detail: "() => string", doc: "Return a date as a human-readable string value." },
                        { label: "slice", insert: "slice(0, 10)", detail: "(start, end) => string", doc: "Extract date substring (e.g. `YYYY-MM-DD`) when stored as ISO string." },
                        { label: "startsWith", insert: 'startsWith("${1:2026}")', detail: "(prefix: string) => boolean", doc: "Check if the ISO date string starts with a year/month prefix." },
                        { label: "includes", insert: 'includes("${1:T}")', detail: "(searchString: string) => boolean", doc: "Check if the ISO date string contains a substring." },
                        { label: "length", insert: "length", kind: monaco.languages.CompletionItemKind.Property, detail: "number", doc: "Length of the ISO date/time string." },
                        { label: "toString", insert: "toString()", detail: "() => string", doc: "Return string representation of the date." }
                    ];
                    return dateMethods.map((m) => ({
                        label: m.label,
                        kind: m.kind || monaco.languages.CompletionItemKind.Method,
                        insertText: m.insert,
                        insertTextRules: m.insert.includes("$") ? monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet : undefined,
                        detail: m.detail,
                        documentation: m.doc,
                        range: targetRange
                    }));
                }

                if (primKind === "map") {
                    const mapMethods = [
                        { label: "get", insert: "get(${1:key})", detail: "(key: K) => V | undefined", doc: "Return the element associated with the specified key." },
                        { label: "set", insert: "set(${1:key}, ${2:value})", detail: "(key: K, value: V) => this", doc: "Add or update an element with a specified key and value." },
                        { label: "has", insert: "has(${1:key})", detail: "(key: K) => boolean", doc: "Return true if an element with the specified key exists." },
                        { label: "delete", insert: "delete(${1:key})", detail: "(key: K) => boolean", doc: "Remove the specified element from the Map." },
                        { label: "clear", insert: "clear()", detail: "() => void", doc: "Remove all elements from the Map." },
                        { label: "keys", insert: "keys()", detail: "() => IterableIterator<K>", doc: "Return an iterator of keys in the Map." },
                        { label: "values", insert: "values()", detail: "() => IterableIterator<V>", doc: "Return an iterator of values in the Map." },
                        { label: "entries", insert: "entries()", detail: "() => IterableIterator<[K, V]>", doc: "Return an iterator of `[key, value]` pairs." },
                        { label: "size", insert: "size", kind: monaco.languages.CompletionItemKind.Property, detail: "number", doc: "The number of elements in the Map." }
                    ];
                    return mapMethods.map((m) => ({
                        label: m.label,
                        kind: m.kind || monaco.languages.CompletionItemKind.Method,
                        insertText: m.insert,
                        insertTextRules: m.insert.includes("$") ? monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet : undefined,
                        detail: m.detail,
                        documentation: m.doc,
                        range: targetRange
                    }));
                }

                if (primKind === "set") {
                    const setMethods = [
                        { label: "add", insert: "add(${1:value})", detail: "(value: T) => this", doc: "Append a new element with a specified value to the Set." },
                        { label: "has", insert: "has(${1:value})", detail: "(value: T) => boolean", doc: "Return true if an element with the specified value exists in the Set." },
                        { label: "delete", insert: "delete(${1:value})", detail: "(value: T) => boolean", doc: "Remove a specified value from the Set." },
                        { label: "clear", insert: "clear()", detail: "() => void", doc: "Remove all elements from the Set." },
                        { label: "values", insert: "values()", detail: "() => IterableIterator<T>", doc: "Return an iterator of values in the Set." },
                        { label: "size", insert: "size", kind: monaco.languages.CompletionItemKind.Property, detail: "number", doc: "The number of unique elements in the Set." }
                    ];
                    return setMethods.map((m) => ({
                        label: m.label,
                        kind: m.kind || monaco.languages.CompletionItemKind.Method,
                        insertText: m.insert,
                        insertTextRules: m.insert.includes("$") ? monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet : undefined,
                        detail: m.detail,
                        documentation: m.doc,
                        range: targetRange
                    }));
                }

                if (primKind === "json") {
                    const jsonMethods = [
                        { label: "toString", insert: "toString()", detail: "() => string", doc: "Return string representation of the JSON value." }
                    ];
                    return jsonMethods.map((m) => ({
                        label: m.label,
                        kind: monaco.languages.CompletionItemKind.Method,
                        insertText: m.insert,
                        detail: m.detail,
                        documentation: m.doc,
                        range: targetRange
                    }));
                }

                // Default: `string` / `text` methods & properties (`String.prototype`)
                const strMembers = [
                    { label: "trim", insert: "trim()", detail: "() => string", doc: "Remove leading and trailing whitespace and line terminator characters from a string." },
                    { label: "trimStart", insert: "trimStart()", detail: "() => string", doc: "Remove leading whitespace characters from a string." },
                    { label: "trimEnd", insert: "trimEnd()", detail: "() => string", doc: "Remove trailing whitespace characters from a string." },
                    { label: "length", insert: "length", kind: monaco.languages.CompletionItemKind.Property, detail: "number", doc: "The length of the string in UTF-16 code units." },
                    { label: "toLowerCase", insert: "toLowerCase()", detail: "() => string", doc: "Convert all alphabetic characters in the string to lowercase." },
                    { label: "toUpperCase", insert: "toUpperCase()", detail: "() => string", doc: "Convert all alphabetic characters in the string to uppercase." },
                    { label: "includes", insert: 'includes("${1:searchString}")', detail: "(searchString: string, position?: number) => boolean", doc: "Return true if `searchString` appears as a substring of this string." },
                    { label: "startsWith", insert: 'startsWith("${1:prefix}")', detail: "(searchString: string, position?: number) => boolean", doc: "Return true if the string begins with `prefix`." },
                    { label: "endsWith", insert: 'endsWith("${1:suffix}")', detail: "(searchString: string, endPosition?: number) => boolean", doc: "Return true if the string ends with `suffix`." },
                    { label: "replace", insert: 'replace("${1:searchValue}", "${2:replaceValue}")', detail: "(searchValue: string | RegExp, replaceValue: string) => string", doc: "Replace the first match of `searchValue` with `replaceValue`." },
                    { label: "replaceAll", insert: 'replaceAll("${1:searchValue}", "${2:replaceValue}")', detail: "(searchValue: string | RegExp, replaceValue: string) => string", doc: "Replace all occurrences of `searchValue` with `replaceValue`." },
                    { label: "split", insert: 'split("${1:,}")', detail: "(separator: string | RegExp, limit?: number) => string[]", doc: "Split a string into substrings using the specified separator and return them as an array." },
                    { label: "slice", insert: "slice(${1:0}, ${2:10})", detail: "(start?: number, end?: number) => string", doc: "Return a section of a string." },
                    { label: "substring", insert: "substring(${1:0}, ${2:10})", detail: "(start: number, end?: number) => string", doc: "Return the substring at the specified location within a String object." },
                    { label: "indexOf", insert: 'indexOf("${1:searchString}")', detail: "(searchString: string, position?: number) => number", doc: "Return the position of the first occurrence of a substring (`-1` if not found)." },
                    { label: "lastIndexOf", insert: 'lastIndexOf("${1:searchString}")', detail: "(searchString: string, position?: number) => number", doc: "Return the last occurrence of a substring in the string." },
                    { label: "padStart", insert: 'padStart(${1:6}, "${2:0}")', detail: "(maxLength: number, fillString?: string) => string", doc: "Pad the current string from the start with a given string to reach `maxLength`." },
                    { label: "padEnd", insert: 'padEnd(${1:6}, "${2: }")', detail: "(maxLength: number, fillString?: string) => string", doc: "Pad the current string from the end with a given string to reach `maxLength`." },
                    { label: "charAt", insert: "charAt(${1:0})", detail: "(pos: number) => string", doc: "Return the character at the specified index." },
                    { label: "match", insert: "match(${1:/pattern/})", detail: "(matcher: string | RegExp) => RegExpMatchArray | null", doc: "Match a string with a regular expression." },
                    { label: "repeat", insert: "repeat(${1:2})", detail: "(count: number) => string", doc: "Return a String value that is made from `count` copies appended together." },
                    { label: "concat", insert: 'concat(${1:other})', detail: "(...strings: string[]) => string", doc: "Return a string that contains the concatenation of two or more strings." }
                ];
                return strMembers.map((m) => ({
                    label: m.label,
                    kind: m.kind || monaco.languages.CompletionItemKind.Method,
                    insertText: m.insert,
                    insertTextRules: m.insert.includes("$") ? monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet : undefined,
                    detail: m.detail,
                    documentation: m.doc,
                    range: targetRange
                }));
            };

            const getAllKnownTables = () => {
                const tableNames = new Set(liveWorkspaceCatalog.tables.keys());
                for (const sym of docCtx.symbols) {
                    if (sym.kind === "table" && sym.name) tableNames.add(sym.name);
                }
                if (activeTargetTable) tableNames.add(activeTargetTable);
                return Array.from(tableNames).sort();
            };

            const buildPropertyMemberSnippet = (propDef, canonicalAssign = "=") => {
                const name = propDef.name;
                let rhs = "${1}";
                if (propDef.valueType === "bool") {
                    rhs = "${1|true,false|}";
                } else if (propDef.valueType === "enum" && propDef.enumRef) {
                    const opts = (dslSchema.enums?.[propDef.enumRef] || []).map((o) => o.value).filter(Boolean);
                    const choice = opts.length > 0 ? `\${1|${opts.join(",")}|}` : "${1}";
                    rhs = propDef.quoted ? `"${choice}"` : choice;
                } else if (propDef.valueType === "enum" && Array.isArray(propDef.options) && propDef.options.length > 0) {
                    const choice = `\${1|${propDef.options.join(",")}|}`;
                    rhs = propDef.quoted ? `"${choice}"` : choice;
                } else if (propDef.quoted || ["string", "icon", "dimension", "spacing"].includes(propDef.valueType)) {
                    rhs = '"${1}"';
                }
                return `${name} ${canonicalAssign} ${rhs};`;
            };

            const buildPropertyValueSuggestions = (propDef, valDetail = {}, targetRange = range) => {
                if (!propDef) return [];
                const inQuotes = Boolean(valDetail.inQuotes);
                const quoteWrap = (val, shouldQuote) => (shouldQuote && !inQuotes ? `"${val}"` : val);
                const items = [];
                const kindEnum = monaco.languages.CompletionItemKind.EnumMember;
                const kindValue = monaco.languages.CompletionItemKind.Value;

                if (propDef.valueType === "bool") {
                    if (inQuotes) return [];
                    return ["true", "false"].map((b) => ({
                        label: b,
                        kind: kindValue,
                        insertText: b,
                        detail: `${propDef.name}: boolean`,
                        documentation: propDef.description,
                        range: targetRange
                    }));
                }

                if (propDef.valueType === "enum") {
                    const enumOpts = propDef.enumRef
                        ? (dslSchema.enums?.[propDef.enumRef] || [])
                        : (propDef.options || []).map((v) => ({ value: v, label: null, description: null }));
                    if (inQuotes && !propDef.quoted) return [];
                    for (const opt of enumOpts) {
                        const val = opt.value;
                        items.push({
                            label: opt.label ? `${val} — ${opt.label}` : val,
                            filterText: val,
                            kind: kindEnum,
                            insertText: quoteWrap(val, propDef.quoted),
                            detail: `${propDef.name} option`,
                            documentation: opt.description || propDef.description,
                            range: targetRange
                        });
                    }
                    return items;
                }

                if (propDef.valueType === "icon") {
                    const mergedIcons = new Set([...availableIconNames, ...FALLBACK_LUCIDE_ICONS]);
                    return Array.from(mergedIcons).sort().map((iconName) => ({
                        label: iconName,
                        kind: monaco.languages.CompletionItemKind.EnumMember,
                        insertText: quoteWrap(iconName, true),
                        detail: "Lucide Icon",
                        documentation: `Lucide icon \`${iconName}\``,
                        range: targetRange
                    }));
                }

                if (propDef.valueType === "table") {
                    if (inQuotes && !propDef.quoted) return [];
                    return getAllKnownTables().map((tName) => ({
                        label: tName,
                        kind: monaco.languages.CompletionItemKind.Class,
                        insertText: quoteWrap(tName, propDef.quoted),
                        detail: `Table (${getFieldsForTable(tName).length} fields)`,
                        range: targetRange
                    }));
                }

                if (propDef.valueType === "page") {
                    return collectCatalogNames(liveWorkspaceCatalog.pages, "page").map((pgName) => {
                        const pg = lookupCatalogEntry(liveWorkspaceCatalog.pages, pgName);
                        return {
                            label: pgName,
                            kind: monaco.languages.CompletionItemKind.Reference,
                            insertText: quoteWrap(pgName, propDef.quoted),
                            detail: pg?.page_type ? `Page (${pg.page_type})` : "BOS Page",
                            range: targetRange
                        };
                    });
                }

                if (propDef.valueType === "codeunit") {
                    return collectCatalogNames(liveWorkspaceCatalog.codeunits, "codeunit").map((cuName) => ({
                        label: cuName,
                        kind: monaco.languages.CompletionItemKind.Class,
                        insertText: quoteWrap(cuName, propDef.quoted),
                        detail: "BOS Codeunit",
                        range: targetRange
                    }));
                }

                if (propDef.valueType === "codeunit_method") {
                    const cuName = scope.frameProps?.codeunit || scope.frameProps?.runcodeunit || "";
                    const cu = lookupCatalogEntry(liveWorkspaceCatalog.codeunits, cuName);
                    const docCu = docCtx.objects?.find((o) => o.kind === "codeunit" && (!cuName || o.name.toLowerCase() === cuName.toLowerCase()));
                    const methods = cu?.methods?.length ? cu.methods : (docCu?.localMethods || []);
                    return methods.map((m) => ({
                        label: m.name,
                        kind: monaco.languages.CompletionItemKind.Method,
                        insertText: quoteWrap(m.name, propDef.quoted),
                        detail: `${cuName || "Codeunit"}.${m.name}(${m.params || ""})`,
                        range: targetRange
                    }));
                }

                if (propDef.valueType === "table_field" || propDef.valueType === "table_field_list") {
                    if (inQuotes) return [];
                    const fields = getFieldsForTable(activeTargetTable);
                    return fields.map((f) => ({
                        label: f.name,
                        kind: monaco.languages.CompletionItemKind.Field,
                        insertText: f.name,
                        detail: `${activeTargetTable || "Table"}.${f.name}: ${f.data_type}`,
                        range: targetRange
                    }));
                }

                if (propDef.valueType === "state" || propDef.valueType === "state_list") {
                    return (docCtx.localStates || []).map((st) => ({
                        label: st,
                        kind: kindEnum,
                        insertText: quoteWrap(st, propDef.quoted),
                        detail: "Workflow State",
                        range: targetRange
                    }));
                }

                if (propDef.valueType === "permission_flags") {
                    if (inQuotes) return [];
                    return (dslSchema.enums?.permissionFlags || []).map((p) => ({
                        label: p.value,
                        kind: kindEnum,
                        insertText: p.value,
                        detail: "RIMD Permission Flags",
                        range: targetRange
                    }));
                }

                if (propDef.valueType === "color") {
                    const colors = [...(dslSchema.enums?.colorTokens || []).map((c) => c.value), "inherit"];
                    return colors.map((c) => ({
                        label: c,
                        kind: monaco.languages.CompletionItemKind.Color,
                        insertText: quoteWrap(c, propDef.quoted),
                        detail: "BOS Design Token Color",
                        range: targetRange
                    }));
                }

                if (propDef.valueType === "dimension" || propDef.valueType === "spacing") {
                    const tokens = propDef.valueType === "spacing"
                        ? ["none", "xs", "sm", "md", "lg", "xl", "2xl", "0", "8px", "16px", "24px"]
                        : ["auto", "100%", "fit-content", "240px", "360px", "480px"];
                    return tokens.map((t) => ({
                        label: t,
                        kind: kindValue,
                        insertText: quoteWrap(t, true),
                        detail: `BOS ${propDef.valueType}`,
                        range: targetRange
                    }));
                }

                if (propDef.valueType === "expr") {
                    if (inQuotes) return [];
                    for (const f of getFieldsForTable(activeTargetTable)) {
                        items.push({
                            label: `rec.${f.name}`,
                            kind: monaco.languages.CompletionItemKind.Field,
                            insertText: `rec.${f.name}`,
                            detail: `${activeTargetTable || "Record"}.${f.name}: ${f.data_type}`,
                            range: targetRange
                        });
                    }
                    for (const v of docCtx.pageVariables || []) {
                        items.push({
                            label: v.name,
                            kind: monaco.languages.CompletionItemKind.Variable,
                            insertText: v.name,
                            detail: `Page variable (${v.data_type})`,
                            range: targetRange
                        });
                    }
                    for (const fn of dslSchema.clientExprFunctions || []) {
                        items.push({
                            label: fn.name,
                            kind: monaco.languages.CompletionItemKind.Function,
                            insertText: fn.signature || `${fn.name}($1)`,
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            detail: "Page Expression Function",
                            documentation: fn.description,
                            range: targetRange
                        });
                    }
                    items.push(
                        { label: "true", kind: kindValue, insertText: "true", detail: "Boolean true", range: targetRange },
                        { label: "false", kind: kindValue, insertText: "false", detail: "Boolean false", range: targetRange }
                    );
                    return items;
                }

                if (Array.isArray(propDef.options) && propDef.options.length > 0) {
                    return propDef.options.map((v) => ({
                        label: v,
                        kind: kindEnum,
                        insertText: quoteWrap(v, propDef.quoted),
                        detail: `${propDef.name} option`,
                        documentation: propDef.description,
                        range: targetRange
                    }));
                }

                return [];
            };

            const provideDeclarativeSuggestions = () => {
                const pk = scope.positionKind;
                const metaKind = scope.metaObject?.kind || "";

                if (pk === "top_level") {
                    return null; // Handled cleanly by top-level Case G meta-object snippets
                }

                if (pk === "header_clause") {
                    const hdrMeta = getMetaObjectSchema(scope.detail.metaKind);
                    const clauseText = scope.detail.clauseText || "";
                    const smDotMatch = clauseText.match(/\bfor\s+([A-Za-z_][A-Za-z0-9_]*)\.[A-Za-z0-9_]*$/);
                    if (scope.detail.metaKind === "statemachine" && smDotMatch) {
                        return {
                            suggestions: getFieldsForTable(smDotMatch[1]).map((f) => ({
                                label: f.name,
                                kind: monaco.languages.CompletionItemKind.Field,
                                insertText: f.name,
                                detail: `${smDotMatch[1]}.${f.name}: ${f.data_type}`,
                                range
                            }))
                        };
                    }
                    const clauseTargetMatch = clauseText.match(/\b(for|extends|implements)\s+[A-Za-z0-9_]*$/);
                    if (clauseTargetMatch) {
                        const kw = clauseTargetMatch[1];
                        const clauseSpec = (hdrMeta?.headerClauses || []).find((c) => c.keyword === kw);
                        const tKind = clauseSpec?.targetKind || (kw === "implements" ? "interface" : "table");
                        let names = [];
                        if (tKind === "table") names = getAllKnownTables();
                        else if (tKind === "page") names = collectCatalogNames(liveWorkspaceCatalog.pages, "page");
                        else if (tKind === "enum") names = collectCatalogNames(liveWorkspaceCatalog.enums, "enum");
                        else if (tKind === "interface") names = collectCatalogNames(liveWorkspaceCatalog.interfaces, "interface");
                        else if (tKind === "statemachine") names = collectCatalogNames(liveWorkspaceCatalog.statemachines, "statemachine");
                        else if (tKind === "report") names = collectCatalogNames(liveWorkspaceCatalog.reports, "report");
                        return {
                            suggestions: names.map((n) => ({
                                label: n,
                                kind: monaco.languages.CompletionItemKind.Class,
                                insertText: clauseSpec?.allowMemberDot ? `${n}.\${1:status}` : n,
                                insertTextRules: clauseSpec?.allowMemberDot ? monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet : undefined,
                                detail: `${tKind} \`${n}\``,
                                range
                            }))
                        };
                    }
                    return {
                        suggestions: (hdrMeta?.headerClauses || []).map((c) => ({
                            label: c.keyword,
                            kind: monaco.languages.CompletionItemKind.Keyword,
                            insertText: c.allowMemberDot ? `${c.keyword} \${1:TableName}.\${2:status}` : `${c.keyword} \${1:TargetName}`,
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            detail: `Header clause (${c.targetKind})`,
                            range
                        }))
                    };
                }

                if (pk === "property_value") {
                    const { propName, valuePrefix = "" } = scope.detail;
                    if (propName === "__link_rhs__") {
                        if (/\b(?:rec|parent|this)\.[A-Za-z0-9_]*$/.test(linePrefix)) {
                            return {
                                suggestions: getFieldsForTable(activeTargetTable).map((f) => ({
                                    label: f.name,
                                    kind: monaco.languages.CompletionItemKind.Field,
                                    insertText: f.name,
                                    detail: `${activeTargetTable || "Record"}.${f.name}: ${f.data_type}`,
                                    range
                                }))
                            };
                        }
                        if (scope.inString) return { suggestions: [] };
                        return {
                            suggestions: [
                                ...getFieldsForTable(activeTargetTable).map((f) => ({
                                    label: `rec.${f.name}`,
                                    kind: monaco.languages.CompletionItemKind.Field,
                                    insertText: `rec.${f.name}`,
                                    detail: `${activeTargetTable || "Record"}.${f.name}: ${f.data_type}`,
                                    range
                                })),
                                { label: "true", kind: monaco.languages.CompletionItemKind.Value, insertText: "true", range },
                                { label: "false", kind: monaco.languages.CompletionItemKind.Value, insertText: "false", range }
                            ]
                        };
                    }

                    const curFrame = scope.blockStack[scope.blockStack.length - 1];
                    if (curFrame?.kind === "permissions") {
                        return {
                            suggestions: (dslSchema.enums?.permissionFlags || []).map((p) => ({
                                label: p.value,
                                kind: monaco.languages.CompletionItemKind.EnumMember,
                                insertText: p.value,
                                detail: "RIMD Permission Flags",
                                range
                            }))
                        };
                    }

                    const propDef =
                        resolvePropertySchema(metaKind, scope.blockPath, propName) ||
                        resolvePropertySchema(metaKind, [], propName);

                    if (propDef?.valueType === "expr" && /\b(?:rec|xRec|Rec|this)\.[A-Za-z0-9_]*$/.test(linePrefix)) {
                        return {
                            suggestions: getFieldsForTable(activeTargetTable).map((f) => ({
                                label: f.name,
                                kind: monaco.languages.CompletionItemKind.Field,
                                insertText: f.name,
                                detail: `${activeTargetTable || "Record"}.${f.name}: ${f.data_type}`,
                                range
                            }))
                        };
                    }
                    if (!propDef && !scope.inString && /\b(?:rec|xRec|Rec|this)\.[A-Za-z0-9_]*$/.test(linePrefix)) {
                        return {
                            suggestions: getFieldsForTable(activeTargetTable).map((f) => ({
                                label: f.name,
                                kind: monaco.languages.CompletionItemKind.Field,
                                insertText: f.name,
                                detail: `${activeTargetTable || "Record"}.${f.name}: ${f.data_type}`,
                                range
                            }))
                        };
                    }
                    return { suggestions: buildPropertyValueSuggestions(propDef, scope.detail, range) };
                }

                if (pk === "block_arg") {
                    const { blockKind, argsText = "" } = scope.detail;
                    const blkLower = (blockKind || "").toLowerCase();

                    if (blkLower === "transition_clause") {
                        if (/\b(?:from|to)\s+(?:[A-Za-z_][A-Za-z0-9_]*\s*,\s*)*[A-Za-z0-9_]*$/.test(argsText)) {
                            return {
                                suggestions: (docCtx.localStates || []).map((st) => ({
                                    label: st,
                                    kind: monaco.languages.CompletionItemKind.EnumMember,
                                    insertText: st,
                                    detail: "Workflow State",
                                    range
                                }))
                            };
                        }
                        return {
                            suggestions: [
                                {
                                    label: "from ... to ... { ... }",
                                    kind: monaco.languages.CompletionItemKind.Snippet,
                                    insertText: "from ${1:Draft} to ${2:Released} {\n    $0\n}",
                                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                                    detail: "State transition definition",
                                    range
                                }
                            ]
                        };
                    }

                    if (blkLower === "field") {
                        const hasClosingParen = lineSuffix.trimStart().startsWith(")");
                        const pageFields = [
                            ...getFieldsForTable(activeTargetTable),
                            ...(docCtx.pageVariables || []).map((v) => ({ name: v.name, data_type: v.data_type, is_variable: true }))
                        ];
                        return {
                            suggestions: pageFields.map((f) => {
                                const prettyCaption = f.name.replace(/_/g, " ").replace(/\b\w/g, (c) => c.toUpperCase());
                                return {
                                    label: f.name,
                                    kind: f.is_variable ? monaco.languages.CompletionItemKind.Variable : monaco.languages.CompletionItemKind.Field,
                                    insertText: hasClosingParen ? f.name : `${f.name}) {\n    caption = "\${1:${prettyCaption}}";\n}`,
                                    insertTextRules: hasClosingParen ? undefined : monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                                    detail: f.is_variable ? `Page variable: ${f.data_type}` : `${activeTargetTable || "Table"}.${f.name}: ${f.data_type}`,
                                    range
                                };
                            })
                        };
                    }

                    if (blkLower === "area") {
                        const inActions = scope.blockPath.some((b) => b.toLowerCase() === "actions" || b.toLowerCase() === "commands");
                        const opts = inActions ? (dslSchema.enums?.actionAreas || []) : (dslSchema.enums?.layoutAreas || []);
                        return {
                            suggestions: opts.map((o) => ({
                                label: o.value,
                                kind: monaco.languages.CompletionItemKind.EnumMember,
                                insertText: o.value,
                                detail: inActions ? "Action Area" : "Layout Area",
                                documentation: o.description,
                                range
                            }))
                        };
                    }

                    if (blkLower === "part") {
                        if (/[,;]/.test(argsText)) {
                            return {
                                suggestions: collectCatalogNames(liveWorkspaceCatalog.pages, "page").map((pgName) => {
                                    const pg = lookupCatalogEntry(liveWorkspaceCatalog.pages, pgName);
                                    return {
                                        label: pgName,
                                        kind: monaco.languages.CompletionItemKind.Reference,
                                        insertText: pgName,
                                        detail: pg?.page_type ? `Page (${pg.page_type})` : "BOS Page",
                                        range
                                    };
                                })
                            };
                        }
                        return { suggestions: [] };
                    }

                    if (blkLower === "actionref") {
                        if (/[,;]/.test(argsText)) {
                            const actionNames = new Set(docCtx.localActions || []);
                            if (metaKind === "pageextension" && scope.metaObject?.related) {
                                const basePg = lookupCatalogEntry(liveWorkspaceCatalog.pages, scope.metaObject.related);
                                for (const a of basePg?.actions || []) actionNames.add(a);
                            }
                            return {
                                suggestions: Array.from(actionNames).sort().map((a) => ({
                                    label: a,
                                    kind: monaco.languages.CompletionItemKind.Method,
                                    insertText: a,
                                    detail: "Page Action",
                                    range
                                }))
                            };
                        }
                        return { suggestions: [] };
                    }

                    if (["addfirst", "addlast", "addbefore", "addafter", "modify", "movefirst", "movelast", "movebefore", "moveafter", "replace", "hide", "wrap"].includes(blkLower)) {
                        const inActions = scope.blockPath.some((b) => b.toLowerCase() === "actions" || b.toLowerCase() === "commands");
                        const targets = new Set();
                        if (inActions) {
                            for (const a of docCtx.localActions || []) targets.add(a);
                            for (const areaOpt of dslSchema.enums?.actionAreas || []) targets.add(areaOpt.value);
                            if (metaKind === "pageextension" && scope.metaObject?.related) {
                                const basePg = lookupCatalogEntry(liveWorkspaceCatalog.pages, scope.metaObject.related);
                                for (const a of basePg?.actions || []) targets.add(a);
                            }
                        } else {
                            for (const c of docCtx.localControls || []) targets.add(c);
                            for (const areaOpt of dslSchema.enums?.layoutAreas || []) targets.add(areaOpt.value);
                            for (const f of getFieldsForTable(activeTargetTable)) targets.add(f.name);
                            if (metaKind === "pageextension" && scope.metaObject?.related) {
                                const basePg = lookupCatalogEntry(liveWorkspaceCatalog.pages, scope.metaObject.related);
                                for (const c of basePg?.controls || []) targets.add(c);
                            }
                        }
                        return {
                            suggestions: Array.from(targets).sort().map((t) => ({
                                label: t,
                                kind: monaco.languages.CompletionItemKind.Reference,
                                insertText: t,
                                detail: "Page Extension Anchor",
                                range
                            }))
                        };
                    }

                    if (blkLower === "primarykey" || blkLower === "key" || blkLower === "fieldgroup") {
                        const sepCount = (argsText.match(/[,;]/g) || []).length;
                        if (blkLower === "fieldgroup" && sepCount === 0) {
                            return {
                                suggestions: ["DropDown", "Brick"].map((g) => ({
                                    label: g,
                                    kind: monaco.languages.CompletionItemKind.EnumMember,
                                    insertText: g,
                                    detail: "Standard Table FieldGroup",
                                    range
                                }))
                            };
                        }
                        if (blkLower !== "key" || sepCount >= 1) {
                            return {
                                suggestions: getFieldsForTable(activeTargetTable).map((f) => ({
                                    label: f.name,
                                    kind: monaco.languages.CompletionItemKind.Field,
                                    insertText: f.name,
                                    detail: `${activeTargetTable || "Table"}.${f.name}: ${f.data_type}`,
                                    range
                                }))
                            };
                        }
                        return { suggestions: [] };
                    }

                    if (blkLower === "dataitem") {
                        if (/[,;]/.test(argsText)) {
                            return {
                                suggestions: getAllKnownTables().map((tName) => ({
                                    label: tName,
                                    kind: monaco.languages.CompletionItemKind.Class,
                                    insertText: tName,
                                    detail: "DataItem Source Table",
                                    range
                                }))
                            };
                        }
                        return { suggestions: [] };
                    }

                    if (blkLower === "column") {
                        const sepCount = (argsText.match(/[,;]/g) || []).length;
                        if (sepCount >= 2 && metaKind === "query") {
                            return {
                                suggestions: (dslSchema.enums?.aggregations || []).map((a) => ({
                                    label: a.value,
                                    kind: monaco.languages.CompletionItemKind.EnumMember,
                                    insertText: a.value,
                                    detail: "Query Aggregation",
                                    range
                                }))
                            };
                        }
                        if (sepCount >= 1) {
                            let diTable = activeTargetTable;
                            for (let idx = scope.blockStack.length - 1; idx >= 0; idx--) {
                                const fr = scope.blockStack[idx];
                                if (fr.kind === "dataitem" && fr.argsText) {
                                    const parts = fr.argsText.split(/[;,]/).map((s) => s.trim()).filter(Boolean);
                                    if (parts[1]) {
                                        diTable = parts[1];
                                        break;
                                    }
                                }
                            }
                            return {
                                suggestions: getFieldsForTable(diTable).map((f) => ({
                                    label: f.name,
                                    kind: monaco.languages.CompletionItemKind.Field,
                                    insertText: f.name,
                                    detail: `${diTable || "Table"}.${f.name}: ${f.data_type}`,
                                    range
                                }))
                            };
                        }
                        return { suggestions: [] };
                    }

                    if (blkLower === "band") {
                        return {
                            suggestions: (dslSchema.enums?.reportBandTypes || []).map((b) => ({
                                label: b.value,
                                kind: monaco.languages.CompletionItemKind.EnumMember,
                                insertText: b.value,
                                detail: "Report Band Type",
                                range
                            }))
                        };
                    }

                    return { suggestions: [] };
                }

                if (pk === "field_type") {
                    const hasSemi = lineSuffix.trimStart().startsWith(";");
                    const hasParenClose = lineSuffix.trimStart().startsWith(")");
                    if (scope.detail.subKind === "enum_arg") {
                        return {
                            suggestions: collectCatalogNames(liveWorkspaceCatalog.enums, "enum").map((enumName) => {
                                const en = lookupCatalogEntry(liveWorkspaceCatalog.enums, enumName);
                                return {
                                    label: enumName,
                                    kind: monaco.languages.CompletionItemKind.Enum,
                                    insertText: hasParenClose ? enumName : `${enumName})${hasSemi ? "" : ";"}`,
                                    detail: `Enum (${(en?.values || []).join(" | ")})`,
                                    range
                                };
                            })
                        };
                    }
                    const typeSuggestions = (dslSchema.fieldTypes || []).map((ft) => ({
                        label: ft.name,
                        kind: monaco.languages.CompletionItemKind.TypeParameter,
                        insertText: hasSemi ? ft.snippet : `${ft.snippet};`,
                        insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                        detail: `${ft.sqlType} — ${ft.description}`,
                        documentation: ft.description,
                        range
                    }));
                    for (const enumName of collectCatalogNames(liveWorkspaceCatalog.enums, "enum")) {
                        const enumDef = lookupCatalogEntry(liveWorkspaceCatalog.enums, enumName);
                        typeSuggestions.push({
                            label: `Enum(${enumName})`,
                            kind: monaco.languages.CompletionItemKind.Enum,
                            insertText: hasSemi ? `Enum(${enumName})` : `Enum(${enumName});`,
                            detail: `Enum (${(enumDef?.values || []).join(" | ")})`,
                            range
                        });
                    }
                    return { suggestions: typeSuggestions };
                }

                if (pk === "field_modifier") {
                    const sub = scope.detail.subKind;
                    if (sub === "relation") {
                        const args = scope.detail.argsText || "";
                        const dotMatch = args.match(/([A-Za-z_][A-Za-z0-9_]*)\.[A-Za-z0-9_]*$/);
                        if (dotMatch) {
                            return {
                                suggestions: getFieldsForTable(dotMatch[1]).map((f) => ({
                                    label: f.name,
                                    kind: monaco.languages.CompletionItemKind.Field,
                                    insertText: f.name,
                                    detail: `${dotMatch[1]}.${f.name}: ${f.data_type}`,
                                    range
                                }))
                            };
                        }
                        return {
                            suggestions: getAllKnownTables().map((tName) => {
                                const fields = getFieldsForTable(tName);
                                const pkCol = fields.find((f) => f.is_primary_key)?.name || fields[0]?.name || "id";
                                return {
                                    label: `${tName}.${pkCol}`,
                                    kind: monaco.languages.CompletionItemKind.Class,
                                    insertText: `${tName}.${pkCol}`,
                                    detail: `Foreign Key target table \`${tName}\``,
                                    range
                                };
                            })
                        };
                    }
                    if (sub === "onDelete") {
                        return {
                            suggestions: (dslSchema.enums?.onDeleteActions || []).map((a) => ({
                                label: a.value,
                                kind: monaco.languages.CompletionItemKind.EnumMember,
                                insertText: a.value,
                                detail: "ON DELETE action",
                                documentation: a.description,
                                range
                            }))
                        };
                    }
                    if (sub === "flowField") {
                        return {
                            suggestions: (dslSchema.enums?.aggregations || []).map((agg) => ({
                                label: `${agg.value}(...)`,
                                kind: monaco.languages.CompletionItemKind.Function,
                                insertText: `${agg.value}(\${1:LedgerTable}.\${2:amount} where (\${3:parent_id} == this.id))`,
                                insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                                detail: `FlowField ${agg.value} formula`,
                                range
                            }))
                        };
                    }
                    const modItems = (dslSchema.fieldModifiers || []).map((m) => {
                        let insert = m.name;
                        if (m.name === "default") insert = "default(${1})";
                        else if (m.name === "check") insert = "check(${1:value > 0})";
                        else if (m.name === "relation") insert = "relation(${1:TargetTable}.${2:id})";
                        else if (m.name === "onDelete") insert = "onDelete(${1|restrict,cascade,setNull,noAction|})";
                        else if (m.name === "dataClassification") insert = "dataClassification(${1|CustomerContent,EUII,EUPI,OII,AccountData,SystemMetadata,ToBeClassified|})";
                        else if (m.name === "flowField") insert = "flowField(${1|sum,count,average,min,max,lookup,exist|}(${2:Table}.${3:field} where (${4:parent_id} == this.id)))";
                        else if (m.name === "caption" || m.name === "series" || m.name === "renamedFrom") insert = `${m.name}("\${1}")`;
                        else if (m.name === "editable" || m.name === "visible") insert = `${m.name}(\${1|true,false|})`;
                        else if (m.name === "formula" || m.name === "copyFrom") insert = `${m.name}(\${1})`;
                        return {
                            label: m.name,
                            kind: monaco.languages.CompletionItemKind.Property,
                            insertText: insert,
                            insertTextRules: insert.includes("$") ? monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet : undefined,
                            detail: `Field modifier (${m.valueType})`,
                            documentation: m.description,
                            range
                        };
                    });
                    return { suggestions: modItems };
                }

                if (pk === "member_declaration") {
                    const meta = getMetaObjectSchema(metaKind);
                    const memberSuggestions = [];
                    for (const p of meta?.properties || []) {
                        if (scope.definedProps.has(p.name.toLowerCase())) continue;
                        memberSuggestions.push({
                            label: p.name,
                            kind: monaco.languages.CompletionItemKind.Property,
                            insertText: buildPropertyMemberSnippet(p, meta?.canonicalAssign || "="),
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            sortText: `0_${p.name}`,
                            detail: `Property: ${p.name} (${p.valueType})`,
                            documentation: p.description,
                            range
                        });
                    }
                    if (metaKind === "interface") {
                        memberSuggestions.push({
                            label: "procedure (Interface Signature)",
                            kind: monaco.languages.CompletionItemKind.Snippet,
                            insertText: "procedure ${1:execute}(${2:param}: ${3:any}): ${4:void};",
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            sortText: "1_procedure",
                            detail: "Interface procedure contract",
                            range
                        });
                        return { suggestions: memberSuggestions };
                    }
                    for (const trig of meta?.triggers || []) {
                        if (trig.name === "validate") {
                            memberSuggestions.push({
                                label: "validate (Field Validation Trigger)",
                                kind: monaco.languages.CompletionItemKind.Snippet,
                                insertText: "validate ${1:field_name}(val) {\n    if (!val) {\n        error(\"${2:Field is required}\");\n    }\n}",
                                insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                                sortText: "1_validate",
                                detail: trig.signature,
                                documentation: trig.description,
                                range
                            });
                        } else {
                            memberSuggestions.push({
                                label: `${trig.name} (Trigger)`,
                                kind: monaco.languages.CompletionItemKind.Event,
                                insertText: `${trig.signature.replace(/\{\s*\.\.\.\s*\}/, "{\n    $0\n}")}`,
                                insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                                sortText: `1_${trig.name}`,
                                detail: trig.signature,
                                documentation: trig.description,
                                range
                            });
                        }
                    }
                    if (["codeunit", "tablelogic", "tablelogicextension"].includes(metaKind)) {
                        memberSuggestions.push({
                            label: "procedure (Method)",
                            kind: monaco.languages.CompletionItemKind.Snippet,
                            insertText: "procedure ${1:execute}(${2:rec}: ${3:any}): ${4:void} {\n    ${5}\n}",
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            sortText: "1_procedure",
                            detail: "Define a procedure",
                            range
                        });
                        for (const dec of (dslSchema.decorators || []).filter((d) => !d.targets?.length || d.targets.includes(metaKind))) {
                            memberSuggestions.push({
                                label: dec.name,
                                kind: monaco.languages.CompletionItemKind.Event,
                                insertText: dec.snippet,
                                insertTextRules: dec.snippet.includes("$") ? monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet : undefined,
                                sortText: `2_${dec.name}`,
                                detail: "BOS Decorator",
                                documentation: dec.description,
                                range
                            });
                        }
                    }
                    return { suggestions: memberSuggestions };
                }

                // `pk === "declarative_member"`
                const curFrame = scope.blockStack[scope.blockStack.length - 1];
                if (curFrame && ["link", "subPageLink", "runPageLink"].includes(curFrame.kind)) {
                    return {
                        suggestions: getFieldsForTable(activeTargetTable).map((f) => ({
                            label: f.name,
                            kind: monaco.languages.CompletionItemKind.Field,
                            insertText: `${f.name} = rec.\${1:${f.name}};`,
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            detail: `Bind field ${f.name} to parent rec`,
                            range
                        }))
                    };
                }
                if (curFrame?.kind === "permissions") {
                    return {
                        suggestions: getAllKnownTables().map((tName) => ({
                            label: tName,
                            kind: monaco.languages.CompletionItemKind.Class,
                            insertText: `${tName} = \${1|RIMD,R,RI,RIM,RM,RD|} {\n    $0\n}`,
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            detail: `Grant table permissions for ${tName}`,
                            range
                        }))
                    };
                }

                const suggestionsOut = [];
                if (curFrame && ["variables", "vars", "parameters", "params"].includes(curFrame.kind)) {
                    suggestionsOut.push({
                        label: "variable / parameter (Typed Declaration)",
                        kind: monaco.languages.CompletionItemKind.Snippet,
                        insertText: "${1:varName}: ${2|String(50),Boolean,Integer,Decimal(18, 2),Date,UUID|};",
                        insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                        sortText: "0_var",
                        detail: "Declare typed variable or parameter",
                        range
                    });
                }

                const meta = getMetaObjectSchema(metaKind);
                const container = scope.blockPath.length > 0 ? getBlockSchema(metaKind, scope.blockPath) : meta;

                if (container) {
                    const canonicalAssign = meta?.canonicalAssign || "=";
                    for (const p of container.properties || []) {
                        if (scope.definedProps.has(p.name.toLowerCase())) continue;
                        suggestionsOut.push({
                            label: p.name,
                            kind: monaco.languages.CompletionItemKind.Property,
                            insertText: buildPropertyMemberSnippet(p, canonicalAssign),
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            sortText: `0_${p.name}`,
                            detail: `Property: ${p.name} (${p.valueType})`,
                            documentation: p.description,
                            range
                        });
                    }

                    const childList = scope.blockPath.length > 0
                        ? (container.childBlocks || [])
                        : (container.blocks || []).map((b) => b.kind);

                    const inActionsPath = scope.blockPath.some((b) => ["actions", "commands", "requestpage", "views", "triggers", "variables"].includes(b.toLowerCase()));
                    const shouldFilterPageControls = (metaKind === "page" || metaKind === "pageextension") && scope.blockPath.length > 0 && !inActionsPath;
                    const allowedSet = shouldFilterPageControls ? new Set(getAllowedControlsForPageType(activePageType)) : null;
                    const alwaysAllowedInBlock = new Set([
                        "style", "responsive", "link", "subPageLink", "runPageLink",
                        "addFirst", "addLast", "addBefore", "addAfter", "modify",
                        "moveFirst", "moveLast", "moveBefore", "moveAfter", "replace", "hide", "wrap"
                    ]);

                    for (const childKind of childList) {
                        if (allowedSet && !allowedSet.has(childKind) && !alwaysAllowedInBlock.has(childKind)) {
                            continue;
                        }
                        const childSchema = getBlockSchema(metaKind, [...scope.blockPath, childKind]);
                        const snippetText = (childSchema?.syntax && childSchema.syntax.trim())
                            ? childSchema.syntax
                            : `${childKind} {\n    $0\n}`;
                        suggestionsOut.push({
                            label: childKind,
                            kind: monaco.languages.CompletionItemKind.Keyword,
                            insertText: snippetText,
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            sortText: `1_${childKind}`,
                            detail: `Block / Section: ${childKind}`,
                            documentation: childSchema?.description || `BOS \`${childKind}\` block.`,
                            range
                        });
                    }

                    for (const trig of container.triggers || []) {
                        suggestionsOut.push({
                            label: `${trig.name} (Trigger)`,
                            kind: monaco.languages.CompletionItemKind.Event,
                            insertText: trig.signature.replace(/\{\s*\.\.\.\s*\}/, "{\n    $0\n}"),
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            sortText: `2_${trig.name}`,
                            detail: trig.signature,
                            documentation: trig.description,
                            range
                        });
                    }
                }

                if ((metaKind === "table" || metaKind === "tableextension") && scope.blockPath.length === 0 || metaKind === "custommetadata") {
                    suggestionsOut.push(
                        {
                            label: "field (Column Declaration)",
                            kind: monaco.languages.CompletionItemKind.Snippet,
                            insertText: "${1:field_name}: ${2|String(100),UUID,Integer,Decimal(18, 2),Boolean,Date,DateTime,Text,Enum(Status)|};",
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            sortText: "1_col_decl",
                            detail: "Declare a table column",
                            range
                        },
                        {
                            label: "flowField (Calculated Subquery Field)",
                            kind: monaco.languages.CompletionItemKind.Snippet,
                            insertText: "${1:total_balance}: Decimal(18, 2) flowField(${2|sum,count,average,min,max,lookup,exist|}(${3:LedgerEntry}.${4:amount} where (${5:parent_id} == this.id)));",
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            sortText: "1_flowfield",
                            detail: "Declare a FlowField column",
                            range
                        }
                    );
                }

                if ((metaKind === "statemachine" || metaKind === "statemachineextension") && scope.blockPath.length === 0) {
                    suggestionsOut.push({
                        label: "initial state (Initial Workflow State)",
                        kind: monaco.languages.CompletionItemKind.Snippet,
                        insertText: "initial state ${1:Draft} {\n    allowModify = true;\n    allowDelete = true;\n}",
                        insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                        sortText: "1_initial_state",
                        detail: "Initial state declaration",
                        range
                    });
                }

                return { suggestions: suggestionsOut };
            };

            const allowProceduralHelpers = scope.isProcedural || scope.positionKind === "member_declaration";

            // In declarative mode (`page`, `table`, `statemachine`, `report`, `query`, `navmenu`, `permissionset`, `view`, `enum`, `job`, `wasmplugin`, `custommetadata`, `header_clause`),
            // route straight to the schema-driven declarative provider unless typing inside a procedural expression/dot access!
            if (!scope.isProcedural && scope.positionKind !== "member_declaration" && scope.positionKind !== "top_level") {
                const declResult = provideDeclarativeSuggestions();
                if (declResult) return declResult;
            }

            // Case A: Decorator completions after `@`
            if (/@[A-Za-z_]*$/.test(linePrefix)) {
                const attrRange = {
                    ...range,
                    startColumn: Math.max(1, word.startColumn - 1)
                };
                const decList = (dslSchema.decorators || []).map((d) => ({
                    label: d.name,
                    kind: monaco.languages.CompletionItemKind.Event,
                    insertText: d.snippet || d.name,
                    insertTextRules: (d.snippet || "").includes("$")
                        ? monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet
                        : undefined,
                    documentation: d.description,
                    range: attrRange
                }));
                return { suggestions: decList };
            }

            // Case B: Member completions after `ctx.<ns>.` or `ctx.`
            const ctxSubMatch = linePrefix.match(
                /\bctx\.(db|ui|events|crypto|audit|workflow|security|http|wasm|sidecar|lock|noseries|sequence|str|date|tax|email|rules|request|user)\.[A-Za-z_]*$/
            );
            if (ctxSubMatch && !scope.inString) {
                const ns = ctxSubMatch[1];
                const dynamicDbTables = getAllKnownTables().map((tName) => ({
                    label: tName,
                    kind: monaco.languages.CompletionItemKind.Class,
                    insert: tName,
                    doc: `Strongly-typed data repository for active database table \`${tName}\`.`
                }));

                const nsMembers = {
                    db: [
                        ...dynamicDbTables,
                        { label: "getModel", insert: 'getModel("${1:TableName}")', doc: "Return the TableModel repository for a table name." },
                        { label: "query", insert: 'query<${1:any}>("${2:SELECT * FROM table_name WHERE id = \\$1}", [${3:id}])', doc: "Execute parameterized read SQL query." },
                        { label: "execute", insert: 'execute("${1:UPDATE table_name SET status = \\$1 WHERE id = \\$2}", [${2:val}, ${3:id}])', doc: "Execute parameterized DML statement." }
                    ],
                    ui: [
                        { label: "notify", insert: 'notify("${1:Action completed}", "${2|success,info,warning,error|}")', doc: "Emit a client notification toast (`ctx.ui.notify(msg, severity)`)." },
                        { label: "toast", insert: 'toast("${1:Operation completed successfully}", "${2|info,success,warning,error|}")', doc: "Display a non-blocking toast notification in the UI." },
                        { label: "message", insert: 'message("${1:Notification message}", "${2|info,success,warning,error|}")', doc: "Emit a structured UI notification message." },
                        { label: "success", insert: 'success("${1:Completed successfully}", "${2:Success}")', doc: "Display a green success toast notification." },
                        { label: "warning", insert: 'warning("${1:Please review before proceeding}", "${2:Warning}")', doc: "Display an amber warning toast notification." },
                        { label: "error", insert: 'error("${1:Validation failed}", "${2:Error}")', doc: "Display a red error toast notification." },
                        { label: "info", insert: 'info("${1:Information message}", "${2:Info}")', doc: "Display a blue informational toast notification." },
                        { label: "infield", insert: 'infield("${1:fieldName}", "${2:Validation error message}")', doc: "Highlight a specific input field with an error message." },
                        { label: "banner", insert: 'banner("${1:System announcement}", "${2|info,warning,error|}")', doc: "Display a persistent top banner notification." },
                        { label: "popup", insert: 'popup("${1:Important Notice}", "${2:Message details}", "${3|info,warning,error|}")', doc: "Display an interactive dialog popup." },
                        { label: "confirm", insert: 'confirm("${1:Are you sure you want to post this document?}")', doc: "Prompt the user with a confirmation dialog." },
                        { label: "openModal", insert: 'openModal("${1:CustomerCard}", { id: ${2:rec.id} })', doc: "Open a target Page in a modal dialog." },
                        { label: "navigate", insert: 'navigate("/pages/${1:SalesOrderList}")', doc: "Navigate the active client view." },
                        { label: "setFieldVisible", insert: 'setFieldVisible("${1:field_name}", ${2:true})', doc: "Dynamically toggle field visibility on the current page." },
                        { label: "setFieldEditable", insert: 'setFieldEditable("${1:field_name}", ${2:false})', doc: "Dynamically toggle field editability on the current page." },
                        { label: "getMessages", insert: "getMessages()", doc: "Return all queued UI toast messages for the current execution." },
                        { label: "getDirectives", insert: "getDirectives()", doc: "Return all queued UI page directives (modals, navigation, field visibility)." },
                        { label: "clearMessages", insert: "clearMessages()", doc: "Clear all queued UI messages and directives." }
                    ],
                    events: [
                        { label: "publish", insert: 'publish("${1:SalesPost}", "${2:OnAfterPostOrder}", ${3:{ id: rec.id }})', doc: "Publish a domain event to registered subscribers and the transactional outbox." },
                        { label: "emit", insert: 'emit("${1:SalesPost}", "${2:OnAfterPostOrder}", ${3:{ id: rec.id }})', doc: "Emit a domain event to subscribers." },
                        { label: "enqueueOutbox", insert: 'enqueueOutbox("${1:AuthManager}", "${2:MfaOtpRequested}", ${3:{ username: rec.username }})', doc: "Enqueue a durable notification/event into the transactional outbox & dev mailbox." }
                    ],
                    crypto: [
                        { label: "sha256", insert: "sha256(${1:input})", doc: "Compute a hex-encoded SHA-256 digest." },
                        { label: "hmacSha256", insert: "hmacSha256(${1:key}, ${2:data})", doc: "Compute a hex-encoded HMAC-SHA256 signature." },
                        { label: "uuidv7", insert: "uuidv7()", doc: "Generate a time-ordered UUIDv7 identifier." },
                        { label: "randomUUID", insert: "randomUUID()", doc: "Generate a cryptographically secure UUID." },
                        { label: "randomBytes", insert: "randomBytes(${1:16})", doc: "Generate cryptographically secure random bytes (`{ toHex() }`)." },
                        { label: "passwordHash", insert: "passwordHash(${1:password})", doc: "Hash a password with Argon2id (m=19456, t=2, p=1)." },
                        { label: "passwordVerify", insert: "passwordVerify(${1:password}, ${2:hash})", doc: "Verify a password against an Argon2id or legacy bcrypt hash." },
                        { label: "passwordNeedsRehash", insert: "passwordNeedsRehash(${1:hash})", doc: "Return true when an older password hash should be transparently upgraded to Argon2id." },
                        { label: "bcryptHash", insert: "bcryptHash(${1:password})", doc: "Hash a password with bcrypt." },
                        { label: "bcryptVerify", insert: "bcryptVerify(${1:password}, ${2:hash})", doc: "Verify a password against a bcrypt hash." },
                        { label: "argon2Hash", insert: "argon2Hash(${1:password})", doc: "Hash a password with Argon2id." },
                        { label: "argon2Verify", insert: "argon2Verify(${1:password}, ${2:hash})", doc: "Verify a password against an Argon2id hash." },
                        { label: "totpGenerateSecret", insert: "totpGenerateSecret()", doc: "Generate a Base32 TOTP 2FA secret." },
                        { label: "totpVerify", insert: "totpVerify(${1:secret}, ${2:code})", doc: "Verify a 6-digit TOTP authenticator code." }
                    ],
                    audit: [
                        { label: "log", insert: 'log("${1:Audit trail message}")', doc: "Append an immutable entry to the system audit log." }
                    ],
                    workflow: [
                        { label: "transition", insert: 'transition("${1:SalesHeader}", ${2:rec.id}, "${3:release}")', doc: "Execute a validated State Machine transition." },
                        { label: "canTransition", insert: 'canTransition("${1:SalesHeader}", ${2:rec.id}, "${3:release}")', doc: "Check if a transition guard permits execution." }
                    ],
                    security: [
                        { label: "checkPermission", insert: 'checkPermission("${1:SalesHeader}", "${2|read,insert,modify,delete,execute|}")', doc: "Verify the current user holds the specified permission." },
                        { label: "hasRole", insert: 'hasRole("${1:FINANCE_MANAGER}")', doc: "Return true if the current user has the role." },
                        { label: "requireRole", insert: 'requireRole("${1:ADMIN}")', doc: "Throw a SecurityError if the current user lacks the role." }
                    ],
                    http: [
                        { label: "get", insert: 'get("${1:https://api.example.com/v1/rates}")', doc: "Perform an outbound HTTP GET request." },
                        { label: "post", insert: 'post("${1:https://api.example.com/v1/webhook}", ${2:payload})', doc: "Perform an outbound HTTP POST request." }
                    ],
                    wasm: [
                        { label: "invoke", insert: 'invoke("${1:pricing_module}", "${2:calculate_margin}", ${3:100}, ${4:0.15})', doc: "Invoke a compiled WebAssembly function inside the Wasmtime host." }
                    ],
                    sidecar: [
                        { label: "call", insert: 'call("${1:ml-forecast}", "${2:/v1/predict}", ${3:{ item_no: rec.no }})', doc: "Call an external microservice sidecar over HTTP/IPC." }
                    ],
                    rules: [
                        { label: "evaluate", insert: 'evaluate("${1:pricing_discount}", ${2:{ amount: rec.amount }})', doc: "Evaluate a compiled business rule table/decision matrix." }
                    ],
                    lock: [
                        { label: "advisory", insert: 'advisory("${1:posting-lock-key}")', doc: "Acquire a transaction-scoped PostgreSQL advisory lock (`pg_advisory_xact_lock`)." }
                    ],
                    noseries: [
                        { label: "next", insert: 'next("${1:SO}")', doc: "Allocate and return the next formatted number series code." },
                        { label: "peek", insert: 'peek("${1:SO}")', doc: "Preview the next number series value without incrementing." }
                    ],
                    sequence: [
                        { label: "next", insert: 'next("${1:entry_seq}")', doc: "Increment and return the next integer sequence number." }
                    ],
                    str: [
                        { label: "pad", insert: 'pad(${1:val}, ${2:6}, "${3:0}", ${4:true})', doc: "Pad string to targetLength." },
                        { label: "truncate", insert: 'truncate(${1:text}, ${2:80})', doc: "Truncate string to maxLength with ellipsis." },
                        { label: "slugify", insert: 'slugify(${1:title})', doc: "Convert text to URL-safe lowercase slug." },
                        { label: "titleCase", insert: 'titleCase(${1:text})', doc: "Convert string to Title Case." }
                    ],
                    date: [
                        { label: "startOf", insert: 'startOf(${1:ctx.today()}, "${2|day,week,month,quarter,year|}")', doc: "Return start ISO date of the given period unit." },
                        { label: "endOf", insert: 'endOf(${1:ctx.today()}, "${2|day,week,month,quarter,year|}")', doc: "Return end ISO date of the given period unit." },
                        { label: "addDays", insert: 'addDays(${1:ctx.today()}, ${2:30})', doc: "Add signed days to an ISO date string or Date." },
                        { label: "diffDays", insert: 'diffDays(${1:fromDate}, ${2:toDate})', doc: "Compute whole day difference between two dates." },
                        { label: "businessDays", insert: 'businessDays(${1:fromDate}, ${2:toDate})', doc: "Count business weekdays between two dates." }
                    ],
                    tax: [
                        { label: "gst", insert: 'gst(${1:amount}, ${2:18})', doc: "Compute Indian GST breakup (`taxableAmount`, `cgst`, `sgst`, `igst`, `totalTax`, `totalAmount`)." },
                        { label: "tds", insert: 'tds(${1:amount}, ${2:10})', doc: "Compute TDS withholding breakup (`grossAmount`, `tdsAmount`, `netAmount`)." }
                    ],
                    email: [
                        { label: "send", insert: 'send({ to: "${1:user@example.com}", subject: "${2:Subject}", body: "${3:Message}", scenario: "${4:Default}" })', doc: "Queue an outbound transactional email into EmailOutbox." },
                        { label: "sendTemplate", insert: 'sendTemplate("${1:AUTH_PASSWORD_RESET}", { to: "${2:user@example.com}", variables: { ${3:fullName}: ${4:rec.fullName} } })', doc: "Render a named EmailTemplate and queue it into EmailOutbox." },
                        { label: "validateAddress", insert: 'validateAddress(${1:email})', doc: "Validate an email address against RFC 5322 / CRLF injection rules." }
                    ],
                    request: [
                        { label: "ipAddress", kind: monaco.languages.CompletionItemKind.Property, insert: "ipAddress", doc: "Server-verified client IP address from the active HTTP request." },
                        { label: "clientIp", kind: monaco.languages.CompletionItemKind.Property, insert: "clientIp", doc: "Alias for `ctx.request.ipAddress`." },
                        { label: "userAgent", kind: monaco.languages.CompletionItemKind.Property, insert: "userAgent", doc: "Normalized HTTP `User-Agent` header for the active request." },
                        { label: "origin", kind: monaco.languages.CompletionItemKind.Property, insert: "origin", doc: "Validated HTTP `Origin` or host header." },
                        { label: "requestId", kind: monaco.languages.CompletionItemKind.Property, insert: "requestId", doc: "Correlation `x-request-id` for the current execution." },
                        { label: "securityProfile", kind: monaco.languages.CompletionItemKind.Property, insert: "securityProfile", doc: "Runtime security profile (`development` or `production`)." },
                        { label: "trustedDeviceToken", kind: monaco.languages.CompletionItemKind.Property, insert: "trustedDeviceToken", doc: "Raw `bos_trusted_device` cookie token if present on request." }
                    ],
                    user: [
                        { label: "id", kind: monaco.languages.CompletionItemKind.Property, insert: "id", doc: "Authenticated user UUID." },
                        { label: "userId", kind: monaco.languages.CompletionItemKind.Property, insert: "userId", doc: "Authenticated user ID." },
                        { label: "tenantId", kind: monaco.languages.CompletionItemKind.Property, insert: "tenantId", doc: "Active tenant UUID." },
                        { label: "companyId", kind: monaco.languages.CompletionItemKind.Property, insert: "companyId", doc: "Active company UUID." },
                        { label: "roles", kind: monaco.languages.CompletionItemKind.Property, insert: "roles", doc: "Assigned security role codes (`string[]`)." },
                        { label: "workDate", kind: monaco.languages.CompletionItemKind.Property, insert: "workDate", doc: "Session work date (`YYYY-MM-DD`)." }
                    ]
                };

                return {
                    suggestions: (nsMembers[ns] || []).map((m) => ({
                        label: m.label,
                        kind: m.kind || monaco.languages.CompletionItemKind.Method,
                        insertText: m.insert,
                        insertTextRules: (m.insert || "").includes("$")
                            ? monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet
                            : undefined,
                        documentation: m.doc,
                        range
                    }))
                };
            }

            if (/\bctx\.[A-Za-z_]*$/.test(linePrefix) && !scope.inString) {
                const ctxProps = [
                    { label: "db", kind: monaco.languages.CompletionItemKind.Module, doc: "Database query & transactional record engine (`ctx.db.*`)." },
                    { label: "ui", kind: monaco.languages.CompletionItemKind.Module, doc: "Client UI interaction bridge (`ctx.ui.toast`, `success`, `warning`, `error`, `confirm`, `openModal`)." },
                    { label: "events", kind: monaco.languages.CompletionItemKind.Module, doc: "Transactional domain event bus (`ctx.events.publish`, `emit`)." },
                    { label: "crypto", kind: monaco.languages.CompletionItemKind.Module, doc: "Cryptographic hashing, Argon2/Bcrypt, TOTP & CSPRNG utilities (`ctx.crypto.*`)." },
                    { label: "audit", kind: monaco.languages.CompletionItemKind.Module, doc: "System audit trail logging (`ctx.audit.log`)." },
                    { label: "workflow", kind: monaco.languages.CompletionItemKind.Module, doc: "State machine workflow engine (`ctx.workflow.transition`, `canTransition`)." },
                    { label: "security", kind: monaco.languages.CompletionItemKind.Module, doc: "RBAC & permission verification (`ctx.security.*`)." },
                    { label: "lock", kind: monaco.languages.CompletionItemKind.Module, doc: "PostgreSQL advisory locking (`ctx.lock.advisory`)." },
                    { label: "noseries", kind: monaco.languages.CompletionItemKind.Module, doc: "Document number series allocator (`ctx.noseries.next`, `peek`)." },
                    { label: "sequence", kind: monaco.languages.CompletionItemKind.Module, doc: "Atomic named numeric sequence (`ctx.sequence.next`)." },
                    { label: "str", kind: monaco.languages.CompletionItemKind.Module, doc: "String formatting utilities (`ctx.str.pad`, `truncate`, `slugify`, `titleCase`)." },
                    { label: "date", kind: monaco.languages.CompletionItemKind.Module, doc: "Calendar & business-day helpers (`ctx.date.*`)." },
                    { label: "tax", kind: monaco.languages.CompletionItemKind.Module, doc: "Tax computation helpers (`ctx.tax.gst`, `tds`)." },
                    { label: "email", kind: monaco.languages.CompletionItemKind.Module, doc: "Transactional email sender (`ctx.email.send`)." },
                    { label: "rules", kind: monaco.languages.CompletionItemKind.Module, doc: "Business rule evaluator (`ctx.rules.evaluate`)." },
                    { label: "http", kind: monaco.languages.CompletionItemKind.Module, doc: "Sandboxed outbound HTTP client (`ctx.http.get`, `post`)." },
                    { label: "wasm", kind: monaco.languages.CompletionItemKind.Module, doc: "Wasmtime native WebAssembly execution bridge (`ctx.wasm.invoke`)." },
                    { label: "sidecar", kind: monaco.languages.CompletionItemKind.Module, doc: "External polyglot sidecar RPC bridge (`ctx.sidecar.call`)." },
                    { label: "user", kind: monaco.languages.CompletionItemKind.Property, doc: "Authenticated user session descriptor (`id`, `roles`, `workDate`, ...)." },
                    { label: "request", kind: monaco.languages.CompletionItemKind.Property, doc: "HTTP request metadata propagated by Rust kernel (`ipAddress`, `userAgent`, `origin`, `trustedDeviceToken`)." },
                    { label: "decimal", kind: monaco.languages.CompletionItemKind.Method, insert: 'decimal(${1:"0.00"})', doc: "Create an exact 128-bit fixed-point BosDecimal (`add`, `sub`, `mul`, `div`, `round`)." },
                    { label: "call", kind: monaco.languages.CompletionItemKind.Method, insert: 'call("${1:SalesPost}", "${2:postOrder}", ${3:rec})', doc: "Invoke a procedure on another Codeunit." },
                    { label: "notify", kind: monaco.languages.CompletionItemKind.Method, insert: 'notify("${1:Operation completed}", "${2|success,info,warning,error|}")', doc: "Shorthand for `ctx.ui.notify(...)`." },
                    { label: "toast", kind: monaco.languages.CompletionItemKind.Method, insert: 'toast("${1:Operation completed}", "${2|info,success,warning,error|}")', doc: "Shorthand for `ctx.ui.toast(...)`." },
                    { label: "message", kind: monaco.languages.CompletionItemKind.Method, insert: 'message("${1:Notification}", "${2|info,success,warning,error|}")', doc: "Shorthand for `ctx.ui.message(...)`." },
                    { label: "assert", kind: monaco.languages.CompletionItemKind.Method, insert: 'assert(${1:condition}, "${2:Assertion failed}")', doc: "Assert condition or abort transaction with an error." },
                    { label: "ok", kind: monaco.languages.CompletionItemKind.Method, insert: "ok(${1:value})", doc: "Construct a typed success Result object." },
                    { label: "err", kind: monaco.languages.CompletionItemKind.Method, insert: 'err("${1:Error message}")', doc: "Construct a typed error Result object." },
                    { label: "tenantId", kind: monaco.languages.CompletionItemKind.Property, doc: "Active tenant UUID (`string`)." },
                    { label: "companyId", kind: monaco.languages.CompletionItemKind.Property, doc: "Active company UUID (`string`)." },
                    { label: "userId", kind: monaco.languages.CompletionItemKind.Property, doc: "Authenticated user UUID (`string`)." },
                    { label: "roles", kind: monaco.languages.CompletionItemKind.Property, doc: "Assigned security role codes (`string[]`)." },
                    { label: "isProduction", kind: monaco.languages.CompletionItemKind.Property, doc: "True when running in production environment (`boolean`)." },
                    { label: "environment", kind: monaco.languages.CompletionItemKind.Property, doc: "Active runtime environment name (`string`)." },
                    { label: "log", kind: monaco.languages.CompletionItemKind.Method, insert: 'log("${1:info}", "${2:Message}")', doc: "Write structured diagnostic entry to the runtime log." },
                    { label: "now", kind: monaco.languages.CompletionItemKind.Method, insert: "now()", doc: "Return current UTC ISO-8601 timestamp." },
                    { label: "today", kind: monaco.languages.CompletionItemKind.Method, insert: "today()", doc: "Return the active work date in ISO format (`YYYY-MM-DD`)." },
                    { label: "afterMinutes", kind: monaco.languages.CompletionItemKind.Method, insert: "afterMinutes(${1:15})", doc: "Return ISO timestamp after specified minutes." },
                    { label: "afterDays", kind: monaco.languages.CompletionItemKind.Method, insert: "afterDays(${1:7})", doc: "Return ISO timestamp after specified days." }
                ];
                return {
                    suggestions: ctxProps.map((p) => ({
                        label: p.label,
                        kind: p.kind,
                        insertText: p.insert || p.label,
                        insertTextRules: p.insert ? monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet : undefined,
                        documentation: p.doc,
                        range
                    }))
                };
            }

            // Case B2: String-literal argument completions inside procedural code!
            // 1. `rec.testField("|")`, `testNotEmpty("|")`, `testPositive("|")`, `testRange("|")`, `testEmail("|")`, `calcFields("|")`, `validate("|")`, `ctx.ui.setFieldVisible/setFieldEditable/infield("|")`
            const recStringArgMatch = linePrefix.match(
                /\b(?:([A-Za-z_][A-Za-z0-9_]*)\.(testField|testNotEmpty|testPositive|testRange|testEmail|calcFields|validate)|ctx\.ui\.(setFieldVisible|setFieldEditable|infield))\(\s*["']([A-Za-z0-9_]*)$/
            );
            if (recStringArgMatch) {
                const [, receiverVar, recHelper, uiHelper] = recStringArgMatch;
                let tblForHelper = activeTargetTable;
                if (receiverVar && !["rec", "xRec", "Rec", "this"].includes(receiverVar)) {
                    const inferred = docCtx.localVarTypes?.get(receiverVar);
                    tblForHelper = inferred?.table || resolveKnownTableName(receiverVar, docCtx.symbols, activeTargetTable) || activeTargetTable;
                }
                const fields = getFieldsForTable(tblForHelper);
                const sortedFields = recHelper === "calcFields"
                    ? [...fields.filter((f) => f.is_flow_field), ...fields.filter((f) => !f.is_flow_field)]
                    : fields;
                if (sortedFields.length > 0) {
                    return {
                        suggestions: sortedFields.map((f, idx) => ({
                            label: f.name,
                            kind: monaco.languages.CompletionItemKind.Field,
                            insertText: f.name,
                            sortText: String(idx).padStart(3, "0"),
                            detail: `${tblForHelper || "Record"}.${f.name}: ${f.data_type}${f.is_flow_field ? " (FlowField)" : ""}`,
                            documentation: `Field \`${f.name}\` (${f.data_type}) for \`${recHelper || uiHelper}\`.`,
                            range
                        }))
                    };
                }
            }

            // 2. Second argument of `testField("status", |)` or `validate("status", |)` -> suggest enum / state / boolean values!
            const recSecondArgMatch = linePrefix.match(
                /\b([A-Za-z_][A-Za-z0-9_]*)\.(testField|validate)\(\s*["']([A-Za-z_][A-Za-z0-9_]*)["']\s*,\s*([A-Za-z0-9_"']*)$/
            );
            if (recSecondArgMatch && !/\.[A-Za-z_0-9]*$/.test(linePrefix)) {
                const [, receiverVar, , fieldArg, typedVal] = recSecondArgMatch;
                const alreadyQuoted = typedVal.startsWith('"') || typedVal.startsWith("'");
                let tblForHelper = activeTargetTable;
                if (receiverVar && !["rec", "xRec", "Rec", "this"].includes(receiverVar)) {
                    const inferred = docCtx.localVarTypes?.get(receiverVar);
                    tblForHelper = inferred?.table || resolveKnownTableName(receiverVar, docCtx.symbols, activeTargetTable) || activeTargetTable;
                }
                const fields = getFieldsForTable(tblForHelper);
                const targetFieldObj = fields.find((f) => f.name.toLowerCase() === fieldArg.toLowerCase());
                const valSuggestions = [];
                if (targetFieldObj && /bool/i.test(targetFieldObj.data_type)) {
                    valSuggestions.push(
                        { label: "true", kind: monaco.languages.CompletionItemKind.Value, insertText: "true", detail: "Boolean true", range },
                        { label: "false", kind: monaco.languages.CompletionItemKind.Value, insertText: "false", detail: "Boolean false", range }
                    );
                }
                const enumLookupKey = targetFieldObj?.enum_name || targetFieldObj?.data_type?.match(/^Enum\(([^)]+)\)/i)?.[1] || targetFieldObj?.data_type;
                const enumEntry = lookupCatalogEntry(liveWorkspaceCatalog.enums, enumLookupKey);
                if (enumEntry) {
                    for (const ev of enumEntry.values || []) {
                        valSuggestions.push({
                            label: alreadyQuoted ? ev : `"${ev}"`,
                            kind: monaco.languages.CompletionItemKind.EnumMember,
                            insertText: alreadyQuoted ? ev : `"${ev}"`,
                            detail: `${enumEntry.name}.${ev}`,
                            range
                        });
                    }
                }
                for (const st of docCtx.localStates) {
                    valSuggestions.push({
                        label: alreadyQuoted ? st : `"${st}"`,
                        kind: monaco.languages.CompletionItemKind.EnumMember,
                        insertText: alreadyQuoted ? st : `"${st}"`,
                        detail: "Workflow State",
                        range
                    });
                }
                if (valSuggestions.length > 0) {
                    return { suggestions: valSuggestions };
                }
            }

            // 3. `ctx.call("|", "|")` -> arg 1: Codeunits, arg 2: public procedures on Codeunit!
            const ctxCallArg1Match = linePrefix.match(/\bctx\.call\(\s*["'][A-Za-z0-9_]*$/);
            if (ctxCallArg1Match) {
                return {
                    suggestions: collectCatalogNames(liveWorkspaceCatalog.codeunits, "codeunit").map((cuName) => ({
                        label: cuName,
                        kind: monaco.languages.CompletionItemKind.Class,
                        insertText: cuName,
                        detail: `BOS Codeunit \`${cuName}\``,
                        range
                    }))
                };
            }
            const ctxCallArg2Match = linePrefix.match(/\bctx\.call\(\s*["']([A-Za-z_][A-Za-z0-9_]*)["']\s*,\s*["'][A-Za-z0-9_]*$/);
            if (ctxCallArg2Match) {
                const cuName = ctxCallArg2Match[1];
                const cu = lookupCatalogEntry(liveWorkspaceCatalog.codeunits, cuName);
                const docCu = docCtx.objects?.find((o) => o.kind === "codeunit" && o.name.toLowerCase() === cuName.toLowerCase());
                const methods = cu?.methods?.length ? cu.methods : (docCu?.localMethods || []);
                return {
                    suggestions: methods.map((m) => ({
                        label: m.name,
                        kind: monaco.languages.CompletionItemKind.Method,
                        insertText: m.name,
                        detail: `${cuName}.${m.name}(${m.params || ""}): ${m.return_type || m.returnType || "any"}`,
                        range
                    }))
                };
            }

            // 4. `ctx.ui.openModal("|")` -> active Catalog Pages
            if (/\bctx\.ui\.openModal\(\s*["'][A-Za-z0-9_]*$/.test(linePrefix)) {
                return {
                    suggestions: collectCatalogNames(liveWorkspaceCatalog.pages, "page").map((pgName) => {
                        const pg = lookupCatalogEntry(liveWorkspaceCatalog.pages, pgName);
                        return {
                            label: pgName,
                            kind: monaco.languages.CompletionItemKind.Reference,
                            insertText: pgName,
                            detail: pg?.page_type ? `Page (${pg.page_type})` : "BOS Page",
                            range
                        };
                    })
                };
            }

            // 5. `ctx.security.checkPermission("Table", "|")` -> permission actions
            if (/\bctx\.security\.checkPermission\(\s*["'][^"']+["']\s*,\s*["'][A-Za-z_]*$/.test(linePrefix)) {
                return {
                    suggestions: ["read", "insert", "modify", "delete", "execute"].map((perm) => ({
                        label: perm,
                        kind: monaco.languages.CompletionItemKind.EnumMember,
                        insertText: perm,
                        detail: "BOS RBAC permission action",
                        range
                    }))
                };
            }

            // 6. `ctx.workflow.transition("Table", id, "|")` -> transition names
            const wfTransMatch = linePrefix.match(/\bctx\.workflow\.(?:transition|canTransition)\(\s*["']([A-Za-z_][A-Za-z0-9_]*)["']\s*,[^,]+,\s*["'][A-Za-z0-9_]*$/);
            if (wfTransMatch) {
                const tblName = wfTransMatch[1];
                const smList = Array.from(liveWorkspaceCatalog.statemachines.values()).filter(
                    (sm) => !sm.target_table || sm.target_table.toLowerCase() === tblName.toLowerCase()
                );
                const transNames = new Set();
                for (const sm of smList) {
                    for (const t of sm.transitions || []) transNames.add(t.name || t);
                }
                for (const sym of docCtx.symbols) {
                    if (sym.kind === "statemachine") {
                        for (const ch of sym.children || []) {
                            if (ch.kind === "transition" && ch.name) transNames.add(ch.name.split(/\s+/)[0]);
                        }
                    }
                }
                return {
                    suggestions: Array.from(transNames).sort().map((tr) => ({
                        label: tr,
                        kind: monaco.languages.CompletionItemKind.Event,
                        insertText: tr,
                        detail: `StateMachine transition on \`${tblName}\``,
                        range
                    }))
                };
            }

            // 7. `ctx.db.getModel("|")`, `ctx.workflow.transition("|")`, `ctx.workflow.canTransition("|")`, `ctx.security.checkPermission("|")`
            if (/\bctx\.(?:db\.getModel|workflow\.(?:transition|canTransition)|security\.checkPermission)\(\s*["'][A-Za-z0-9_]*$/.test(linePrefix)) {
                return {
                    suggestions: getAllKnownTables().map((tName) => ({
                        label: tName,
                        kind: monaco.languages.CompletionItemKind.Class,
                        insertText: tName,
                        detail: `Active Database Table \`${tName}\``,
                        range
                    }))
                };
            }

            // Case C: `models.<Table>.<method>` or `ctx.db.<Table>.<method>` or `models.<Table>`
            if (!scope.inString) {
                const modelsMethodMatch = linePrefix.match(/\b(?:models|ctx\.db)\.([A-Za-z_][A-Za-z0-9_]*)\.[A-Za-z_]*$/);
                if (modelsMethodMatch) {
                    const tblName = modelsMethodMatch[1];
                    return {
                        suggestions: getRepoMethodSuggestions(tblName, range)
                    };
                }

                if (/\bmodels\.[A-Za-z_]*$/.test(linePrefix)) {
                    const tableNames = new Set(getAllKnownTables());
                    return {
                        suggestions: Array.from(tableNames).sort().map((tName) => ({
                            label: tName,
                            kind: monaco.languages.CompletionItemKind.Class,
                            insertText: tName,
                            detail: `TableModel<${tName}Record>`,
                            documentation: `Strongly-typed data repository for active database table \`${tName}\`.`,
                            range
                        }))
                    };
                }
            }

            // Case C2: Brace-, bracket-, and property-key-aware completions inside ANY TableModel / ctx.db call!
            const callCtx = analyzeEnclosingModelCallContext(model, position, docCtx);
            if (callCtx && !/\.[A-Za-z_0-9]*$/.test(linePrefix)) {
                const { queryTable, calledMethod, stack, inStringQuote } = callCtx;
                const tblFields = getFieldsForTable(queryTable);
                const topFrame = stack[stack.length - 1];
                const parentFrame = stack.length >= 2 ? stack[stack.length - 2] : null;

                // 0. Inside `select: ["|"]` or `select: [|]` array
                if (topFrame && topFrame.type === "bracket" && topFrame.key === "select") {
                    return {
                        suggestions: tblFields.map((f) => ({
                            label: f.name,
                            kind: monaco.languages.CompletionItemKind.Field,
                            insertText: inStringQuote ? f.name : `"${f.name}"`,
                            detail: `Select ${queryTable}.${f.name} (${f.data_type})`,
                            documentation: `Project column \`${f.name}\` from \`${queryTable}\`.`,
                            range
                        }))
                    };
                }

                if (topFrame && topFrame.type === "brace") {
                    const alreadyDefined = topFrame.keysDefined || new Set();
                    const remainingFields = tblFields.filter((f) => !alreadyDefined.has(f.name));
                    const fieldsToSuggest = remainingFields.length > 0 ? remainingFields : tblFields;

                    // 1. Value-side completion after `fieldName: |` or `op: |` inside an object literal!
                    if (topFrame.afterColon && topFrame.lastPropKey) {
                        const activeKey = topFrame.lastPropKey;
                        // Determine which field is being assigned/filtered (either `activeKey` directly or `topFrame.key` if inside an operator object `{ status: { eq: | } }`)
                        const candidateFieldName = ["eq", "ne", "gt", "gte", "lt", "lte", "contains", "startsWith", "endsWith", "ilike", "in", "notIn", "isNull"].includes(activeKey)
                            ? topFrame.key
                            : activeKey;
                        const fieldMeta = tblFields.find((f) => f.name.toLowerCase() === (candidateFieldName || "").toLowerCase());

                        if (activeKey === "orderBy" || topFrame.key === "orderBy") {
                            return {
                                suggestions: ["asc", "desc"].map((dir) => ({
                                    label: inStringQuote ? dir : `"${dir}"`,
                                    kind: monaco.languages.CompletionItemKind.Value,
                                    insertText: inStringQuote ? dir : `"${dir}"`,
                                    detail: dir === "asc" ? "Ascending order" : "Descending order",
                                    range
                                }))
                            };
                        }

                        const valueItems = [];
                        if (activeKey === "isNull" || (fieldMeta && /bool/i.test(fieldMeta.data_type))) {
                            valueItems.push(
                                { label: "true", kind: monaco.languages.CompletionItemKind.Value, insertText: "true", detail: "Boolean true", range },
                                { label: "false", kind: monaco.languages.CompletionItemKind.Value, insertText: "false", detail: "Boolean false", range }
                            );
                        }
                        if (fieldMeta && liveWorkspaceCatalog.enums.has(fieldMeta.data_type)) {
                            const enumObj = liveWorkspaceCatalog.enums.get(fieldMeta.data_type);
                            for (const ev of enumObj.values || []) {
                                valueItems.push({
                                    label: inStringQuote ? ev : `"${ev}"`,
                                    kind: monaco.languages.CompletionItemKind.EnumMember,
                                    insertText: inStringQuote ? ev : `"${ev}"`,
                                    detail: `${fieldMeta.data_type}.${ev}`,
                                    range
                                });
                            }
                        }
                        if (fieldMeta && /status|state/i.test(fieldMeta.name)) {
                            for (const st of docCtx.localStates) {
                                valueItems.push({
                                    label: inStringQuote ? st : `"${st}"`,
                                    kind: monaco.languages.CompletionItemKind.EnumMember,
                                    insertText: inStringQuote ? st : `"${st}"`,
                                    detail: `Workflow State (${st})`,
                                    range
                                });
                            }
                        }
                        // Also offer operator object `{ contains: ... }` if in a `where` filter right after `fieldName: `
                        if (!inStringQuote && fieldMeta && (topFrame.key === "where" || topFrame.key === "OR[]" || topFrame.key === "AND[]" || ["exists", "count"].includes(calledMethod))) {
                            valueItems.push({
                                label: `{ filter operator }`,
                                kind: monaco.languages.CompletionItemKind.Snippet,
                                insertText: `{ \${1|contains,eq,ne,gt,gte,lt,lte,startsWith,endsWith,in,notIn,isNull|}: \${2:value} }`,
                                insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                                detail: `Comparison / Text operator filter for ${fieldMeta.name}`,
                                range
                            });
                        }
                        // Offer matching `rec.<field>` if inside a trigger/method with `rec`
                        if (!inStringQuote && docCtx.targetTable) {
                            const recFields = getFieldsForTable(docCtx.targetTable);
                            for (const rf of recFields) {
                                if (!fieldMeta || rf.name === fieldMeta.name || rf.data_type === fieldMeta.data_type) {
                                    valueItems.push({
                                        label: `rec.${rf.name}`,
                                        kind: monaco.languages.CompletionItemKind.Variable,
                                        insertText: `rec.${rf.name}`,
                                        detail: `${docCtx.targetTable}.${rf.name} (${rf.data_type})`,
                                        range
                                    });
                                }
                            }
                        }
                        if (valueItems.length > 0) {
                            return { suggestions: valueItems };
                        }
                    }

                    // 2. Inside field filter operator object: e.g. `where: { title: { | } }` or `OR: [{ title: { | } }]`
                    const isFieldOperatorFrame =
                        topFrame.key &&
                        !["where", "orderBy", "create", "update", "OR[]", "AND[]", "createMany[]"].includes(topFrame.key) &&
                        (!parentFrame || ["where", "OR[]", "AND[]", null].includes(parentFrame.key));

                    if (isFieldOperatorFrame) {
                        const filterOps = [
                            { label: "eq", insert: "eq: ${1:value}", detail: "Equals (=)", doc: "Match records where the field equals the specified value." },
                            { label: "ne", insert: "ne: ${1:value}", detail: "Not Equals (!=)", doc: "Match records where the field does not equal the specified value." },
                            { label: "gt", insert: "gt: ${1:0}", detail: "Greater Than (>)", doc: "Match records where the field is strictly greater than the value." },
                            { label: "gte", insert: "gte: ${1:0}", detail: "Greater Than or Equal (>=)", doc: "Match records where the field is greater than or equal to the value." },
                            { label: "lt", insert: "lt: ${1:100}", detail: "Less Than (<)", doc: "Match records where the field is strictly less than the value." },
                            { label: "lte", insert: "lte: ${1:100}", detail: "Less Than or Equal (<=)", doc: "Match records where the field is less than or equal to the value." },
                            { label: "contains", insert: 'contains: "${1:text}"', detail: "Case-insensitive substring (ILIKE %text%)", doc: "Match records where the text field contains the substring (case-insensitive)." },
                            { label: "startsWith", insert: 'startsWith: "${1:prefix}"', detail: "Prefix match (ILIKE prefix%)", doc: "Match records where the text field starts with the prefix." },
                            { label: "endsWith", insert: 'endsWith: "${1:suffix}"', detail: "Suffix match (ILIKE %suffix)", doc: "Match records where the text field ends with the suffix." },
                            { label: "ilike", insert: 'ilike: "${1:%pattern%}"', detail: "PostgreSQL ILIKE pattern", doc: "Match records using a custom PostgreSQL case-insensitive ILIKE pattern." },
                            { label: "like", insert: 'like: "${1:%pattern%}"', detail: "PostgreSQL LIKE pattern", doc: "Match records using a case-sensitive SQL LIKE pattern." },
                            { label: "in", insert: "in: [${1:val1}, ${2:val2}]", detail: "In Array (IN (...))", doc: "Match records where the field value is in the provided array." },
                            { label: "notIn", insert: "notIn: [${1:val1}]", detail: "Not In Array (NOT IN (...))", doc: "Match records where the field value is not in the provided array." },
                            { label: "isNull", insert: "isNull: ${1|true,false|}", detail: "IS NULL / IS NOT NULL", doc: "Check whether the column value is NULL (`true`) or NOT NULL (`false`)." }
                        ];
                        return {
                            suggestions: filterOps
                                .filter((op) => !alreadyDefined.has(op.label))
                                .map((op) => ({
                                    label: op.label,
                                    kind: monaco.languages.CompletionItemKind.Property,
                                    insertText: op.insert,
                                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                                    detail: op.detail,
                                    documentation: op.doc,
                                    range
                                }))
                        };
                    }

                    // 3. Inside `orderBy: { | }`
                    if (topFrame.key === "orderBy") {
                        return {
                            suggestions: fieldsToSuggest.map((f) => ({
                                label: f.name,
                                kind: monaco.languages.CompletionItemKind.Field,
                                insertText: `${f.name}: "\${1|asc,desc|}"`,
                                insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                                detail: `Order by ${queryTable}.${f.name} (${f.data_type})`,
                                range
                            }))
                        };
                    }

                    // 4. Top-level object of `upsert({ | })` -> suggest `where`, `create`, `update`
                    if (calledMethod === "upsert" && topFrame.key === null) {
                        const pkField = tblFields.find((f) => f.is_primary_key)?.name || tblFields[0]?.name || "id";
                        const sampleField = tblFields.find((f) => !f.is_primary_key)?.name || pkField;
                        const upsertTopProps = [
                            {
                                label: "where",
                                insert: `where: { \${1:${pkField}}: \${2:val} }`,
                                detail: `Conflict key filter for ${queryTable}`,
                                doc: `Specify the unique/primary key column on \`${queryTable}\` to check for conflict.`
                            },
                            {
                                label: "create",
                                insert: `create: { \${1:${sampleField}}: \${2:val} }`,
                                detail: `Insert payload for ${queryTable}`,
                                doc: `Column values to insert if no matching \`${queryTable}\` row exists.`
                            },
                            {
                                label: "update",
                                insert: `update: { \${1:${sampleField}}: \${2:val} }`,
                                detail: `Update patch for ${queryTable}`,
                                doc: `Column values to update when a conflicting \`${queryTable}\` row already exists.`
                            }
                        ];
                        return {
                            suggestions: upsertTopProps
                                .filter((p) => !alreadyDefined.has(p.label))
                                .map((p) => ({
                                    label: p.label,
                                    kind: monaco.languages.CompletionItemKind.Property,
                                    insertText: p.insert,
                                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                                    detail: p.detail,
                                    documentation: p.doc,
                                    range
                                }))
                        };
                    }

                    // Helper to generate default snippet placeholder by field type
                    const defaultSnippetValueForField = (f, idx = 1) => {
                        const dt = (f.data_type || "").toLowerCase();
                        if (dt.includes("bool")) return `\${${idx}|true,false|}`;
                        if (dt.includes("int") || dt.includes("decimal") || dt.includes("number")) return `\${${idx}:0}`;
                        if (liveWorkspaceCatalog.enums.has(f.data_type)) {
                            const vals = liveWorkspaceCatalog.enums.get(f.data_type).values || [];
                            if (vals.length > 0) return `"\${${idx}|${vals.join(",")}|}"`;
                        }
                        if (/status|state/i.test(f.name) && docCtx.localStates.length > 0) {
                            return `"\${${idx}|${docCtx.localStates.join(",")}|}"`;
                        }
                        if (dt.includes("string") || dt.includes("text") || dt.includes("code") || dt.includes("uuid") || dt.includes("date")) {
                            return `"\${${idx}:${f.name}}"`;
                        }
                        return `\${${idx}:value}`;
                    };

                    // 5. Inside mutation payload: `create`, `insert`, `createMany`, `update`, `modify`, or `upsert` `{ create: { | }, update: { | } }`
                    const isMutationObject =
                        ["create", "insert", "createMany", "update", "modify"].includes(calledMethod) ||
                        (calledMethod === "upsert" && (topFrame.key === "create" || topFrame.key === "update"));

                    if (isMutationObject) {
                        const writableFields = fieldsToSuggest.filter((f) => !f.is_flow_field);
                        const mutationSuggestions = writableFields.map((f, idx) => ({
                            label: f.name,
                            kind: monaco.languages.CompletionItemKind.Field,
                            insertText: `${f.name}: ${defaultSnippetValueForField(f, 1)}`,
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            sortText: `0_${String(idx).padStart(3, "0")}`,
                            detail: `${queryTable}.${f.name}: ${f.data_type}${f.is_primary_key ? " (PK)" : ""}`,
                            documentation: `Set \`${f.name}\` (${f.data_type}) on \`${queryTable}\`.`,
                            range
                        }));

                        // Multi-field 1-click "Fill all fields" snippet so user never has to type properties one by one!
                        if (writableFields.length > 1) {
                            const allFieldsSnippet = writableFields
                                .map((f, i) => `${f.name}: ${defaultSnippetValueForField(f, i + 1)}`)
                                .join(",\n    ");
                            mutationSuggestions.unshift({
                                label: `Fill all ${queryTable} fields (${writableFields.length} properties)`,
                                kind: monaco.languages.CompletionItemKind.Snippet,
                                insertText: allFieldsSnippet,
                                insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                                sortText: "0_000",
                                detail: `Populate all ${writableFields.length} columns of ${queryTable}`,
                                documentation: `Automatically insert all writable fields of \`${queryTable}\` with tab-stop placeholders.`,
                                range
                            });
                        }

                        return { suggestions: mutationSuggestions };
                    }

                    // 6. Build filter field suggestions for `where`, `OR: [{ | }]`, `AND: [{ | }]`, `exists({ | })`, `count({ | })`, or shorthand `findMany({ | })`
                    const fieldFilterSuggestions = [];
                    for (const [idx, f] of fieldsToSuggest.entries()) {
                        fieldFilterSuggestions.push({
                            label: f.name,
                            kind: monaco.languages.CompletionItemKind.Field,
                            insertText: `${f.name}: ${defaultSnippetValueForField(f, 1)}`,
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            sortText: `1_${String(idx).padStart(3, "0")}_a`,
                            detail: `${queryTable}.${f.name}: ${f.data_type}`,
                            documentation: `Filter \`${queryTable}\` by \`${f.name}\` (${f.data_type}).`,
                            range
                        });
                        fieldFilterSuggestions.push({
                            label: `${f.name} (operator filter)`,
                            kind: monaco.languages.CompletionItemKind.Snippet,
                            insertText: `${f.name}: { \${1|contains,eq,ne,gt,gte,lt,lte,startsWith,endsWith,in,notIn,isNull|}: \${2:value} }`,
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            sortText: `1_${String(idx).padStart(3, "0")}_b`,
                            detail: `Filter ${queryTable}.${f.name} with operator`,
                            documentation: `Apply a comparison or text operator (\`contains\`, \`gt\`, \`lte\`, \`in\`, etc.) on \`${queryTable}.${f.name}\`.`,
                            range
                        });
                    }

                    fieldFilterSuggestions.push(
                        {
                            label: "OR",
                            kind: monaco.languages.CompletionItemKind.Keyword,
                            insertText: "OR: [{ ${1} }, { ${2} }]",
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            sortText: "2_001",
                            detail: "Logical OR filter group",
                            documentation: "Combine multiple filter conditions with logical `OR`.",
                            range
                        },
                        {
                            label: "AND",
                            kind: monaco.languages.CompletionItemKind.Keyword,
                            insertText: "AND: [{ ${1} }, { ${2} }]",
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            sortText: "2_002",
                            detail: "Logical AND filter group",
                            documentation: "Combine multiple filter conditions with logical `AND`.",
                            range
                        }
                    );

                    const isInsideWhereOrLogicalGroup =
                        topFrame.key === "where" ||
                        topFrame.key === "OR[]" ||
                        topFrame.key === "AND[]" ||
                        ["exists", "count"].includes(calledMethod);

                    if (isInsideWhereOrLogicalGroup) {
                        return { suggestions: fieldFilterSuggestions };
                    }

                    // 7. Top-level `QueryOptions` object in `findMany({ | })`, `first({ | })`, `findFirst({ | })`, `last({ | })`, `get(pk, { | })`
                    const sampleField = tblFields[0]?.name || "id";
                    const queryOptionSuggestions = [
                        {
                            label: "where",
                            kind: monaco.languages.CompletionItemKind.Property,
                            insertText: `where: { \${1:${sampleField}}: \${2:val} }`,
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            sortText: "0_001",
                            detail: `WhereFilter<${queryTable}Record>`,
                            documentation: `Filter \`${queryTable}\` rows by column equality, comparison operators (\`gt\`, \`lte\`, \`contains\`, \`in\`), or \`OR\`/\`AND\` groups.`,
                            range
                        },
                        {
                            label: "orderBy",
                            kind: monaco.languages.CompletionItemKind.Property,
                            insertText: `orderBy: { \${1:${sampleField}}: "\${2|asc,desc|}" }`,
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            sortText: "0_002",
                            detail: `{ [field]: "asc" | "desc" }`,
                            documentation: `Sort \`${queryTable}\` results ascending (\`asc\`) or descending (\`desc\`).`,
                            range
                        },
                        {
                            label: "take",
                            kind: monaco.languages.CompletionItemKind.Property,
                            insertText: "take: ${1:50}",
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            sortText: "0_003",
                            detail: "number (LIMIT)",
                            documentation: "Maximum number of records to return (`LIMIT`).",
                            range
                        },
                        {
                            label: "skip",
                            kind: monaco.languages.CompletionItemKind.Property,
                            insertText: "skip: ${1:0}",
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            sortText: "0_004",
                            detail: "number (OFFSET)",
                            documentation: "Number of records to skip for pagination (`OFFSET`).",
                            range
                        },
                        {
                            label: "select",
                            kind: monaco.languages.CompletionItemKind.Property,
                            insertText: `select: ["\${1:${sampleField}}"]`,
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            sortText: "0_005",
                            detail: `(keyof ${queryTable}Record)[]`,
                            documentation: "Project specific columns from the table.",
                            range
                        },
                        ...fieldFilterSuggestions
                    ].filter((item) => !alreadyDefined.has(item.label));

                    return { suggestions: queryOptionSuggestions };
                }
            }

            if (scope.inString) {
                return { suggestions: [] };
            }

            // Case D0: Direct Chained Field Access (`rec.<field>.`, `<recordVar>.<field>.`) AND Multi-step Method/Property Chaining (`rec.content.trim().`, `text.split(",").`, `amt.add(10).`, `rec.calcFields("...").`)
            const chainedMethodDotMatch = linePrefix.match(/\.([A-Za-z_][A-Za-z0-9_]*)\s*\([^()]*\)\.[A-Za-z_]*$/);
            if (chainedMethodDotMatch) {
                const lastMethod = chainedMethodDotMatch[1];
                if (["calcFields", "validate", "transferFields", "setFlowFilter", "resetFlowFilters", "orError"].includes(lastMethod)) {
                    return { suggestions: getRecordMemberSuggestions(activeTargetTable, range) };
                }
                if (["add", "sub", "mul", "div", "round", "abs", "neg", "pct", "clamp", "min", "max", "decimal"].includes(lastMethod)) {
                    return { suggestions: getPrimitiveMemberSuggestions("decimal", range) };
                }
                if (["split"].includes(lastMethod)) {
                    return { suggestions: getPrimitiveMemberSuggestions("array", range) };
                }
                if (
                    [
                        "trim", "trimStart", "trimEnd", "toLowerCase", "toUpperCase",
                        "replace", "replaceAll", "slice", "substring", "padStart",
                        "padEnd", "charAt", "repeat", "concat", "toFixed", "toString",
                        "toISOString", "join"
                    ].includes(lastMethod)
                ) {
                    return { suggestions: getPrimitiveMemberSuggestions("string", range) };
                }
                if (["indexOf", "lastIndexOf", "toNumber", "count", "cmp", "valueOf"].includes(lastMethod)) {
                    return { suggestions: getPrimitiveMemberSuggestions("number", range) };
                }
            }

            const chainedFieldDotMatch = linePrefix.match(/\b([A-Za-z_][A-Za-z0-9_]*)\.([A-Za-z_][A-Za-z0-9_]*)\.[A-Za-z_]*$/);
            if (chainedFieldDotMatch) {
                const [, baseVar, propName] = chainedFieldDotMatch;
                if (propName === "length") {
                    return { suggestions: getPrimitiveMemberSuggestions("number", range) };
                }
                if (!["ctx", "models"].includes(baseVar)) {
                    let baseTable = null;
                    if (["rec", "xRec", "Rec", "this"].includes(baseVar)) {
                        baseTable = activeTargetTable;
                    } else if (docCtx.localVarTypes?.get(baseVar)?.kind === "record") {
                        baseTable = docCtx.localVarTypes.get(baseVar).table;
                    }
                    if (baseTable) {
                        const fieldPrim = resolveTableFieldPrimitiveKind(baseTable, propName, docCtx.localFields, activeTargetTable) || "string";
                        return {
                            suggestions: getPrimitiveMemberSuggestions(fieldPrim, range)
                        };
                    }
                }
            }

            // Case D: `rec.`, `xRec.`, `Rec.`, `this.` -> active table fields & record helpers
            if (/\b(?:rec|xRec|Rec|this)\.[A-Za-z_]*$/.test(linePrefix)) {
                return {
                    suggestions: getRecordMemberSuggestions(activeTargetTable, range)
                };
            }

            // Case E: `<EntityOrVar>.<member>` (Enum members, Codeunit/Interface methods, Table repository/fields, or inferred local variable properties!)
            const entityDotMatch = linePrefix.match(/\b([A-Za-z_][A-Za-z0-9_]*)\.[A-Za-z_]*$/);
            if (entityDotMatch) {
                const entityName = entityDotMatch[1];

                // 0. Standard JavaScript built-in globals (`Math.`, `JSON.`, `Object.`)
                if (entityName === "Math") {
                    return {
                        suggestions: ["abs", "ceil", "floor", "round", "max", "min", "pow", "sqrt", "trunc", "random"].map((fn) => ({
                            label: fn,
                            kind: monaco.languages.CompletionItemKind.Method,
                            insertText: `${fn}(\${1})`,
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            detail: `Math.${fn}(...)`,
                            range
                        }))
                    };
                }
                if (entityName === "JSON") {
                    return {
                        suggestions: [
                            { label: "stringify", kind: monaco.languages.CompletionItemKind.Method, insertText: "stringify(${1:value})", insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet, detail: "(value) => string", range },
                            { label: "parse", kind: monaco.languages.CompletionItemKind.Method, insertText: "parse(${1:text})", insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet, detail: "(text: string) => any", range }
                        ]
                    };
                }
                if (entityName === "Object") {
                    return {
                        suggestions: ["keys", "values", "entries", "assign", "freeze", "fromEntries"].map((fn) => ({
                            label: fn,
                            kind: monaco.languages.CompletionItemKind.Method,
                            insertText: `${fn}(\${1:obj})`,
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            detail: `Object.${fn}(...)`,
                            range
                        }))
                    };
                }

                // 1. Enum members
                const enumEntry = lookupCatalogEntry(liveWorkspaceCatalog.enums, entityName);
                if (enumEntry) {
                    return {
                        suggestions: (enumEntry.values || []).map((v) => ({
                            label: v,
                            kind: monaco.languages.CompletionItemKind.EnumMember,
                            insertText: v,
                            detail: `${enumEntry.name}.${v}`,
                            range
                        }))
                    };
                }

                // 1b. Codeunit procedures (live catalog or same-buffer codeunit)
                const cuEntry = lookupCatalogEntry(liveWorkspaceCatalog.codeunits, entityName);
                const docCu = docCtx.objects?.find((o) => o.kind === "codeunit" && o.name.toLowerCase() === entityName.toLowerCase());
                const cuMethods = cuEntry?.methods?.length ? cuEntry.methods : (docCu?.localMethods || []);
                if (cuEntry || docCu) {
                    return {
                        suggestions: cuMethods.map((m) => ({
                            label: m.name,
                            kind: monaco.languages.CompletionItemKind.Method,
                            insertText: `${m.name}(\${1})`,
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            detail: `${entityName}.${m.name}(${m.params || ""}): ${m.return_type || m.returnType || "any"}`,
                            documentation: `Procedure on Codeunit \`${entityName}\``,
                            range
                        }))
                    };
                }

                // 1c. Interface method contracts
                const ifaceEntry = lookupCatalogEntry(liveWorkspaceCatalog.interfaces, entityName);
                if (ifaceEntry) {
                    return {
                        suggestions: (ifaceEntry.methods || []).map((m) => {
                            const mName = typeof m === "string" ? m : m.name;
                            return {
                                label: mName,
                                kind: monaco.languages.CompletionItemKind.Method,
                                insertText: `${mName}(\${1})`,
                                insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                                detail: `${entityName}.${mName}(...)`,
                                range
                            };
                        })
                    };
                }

                // 2. Local variable inferred from buffer (`const text = rec.content || ""`, `const note = models.Note.first(...)`, `var note = models.Note`, `for (const n of notes)`, etc.)
                const inferredVar = docCtx.localVarTypes?.get(entityName);
                if (inferredVar) {
                    if (["string", "decimal", "number", "boolean", "date", "json", "array", "map", "set"].includes(inferredVar.kind)) {
                        return { suggestions: getPrimitiveMemberSuggestions(inferredVar.kind, range) };
                    }
                    if (inferredVar.table) {
                        if (inferredVar.kind === "record") {
                            return { suggestions: getRecordMemberSuggestions(inferredVar.table, range) };
                        }
                        if (inferredVar.kind === "model") {
                            return { suggestions: getRepoMethodSuggestions(inferredVar.table, range) };
                        }
                        if (inferredVar.kind === "record_array") {
                            return { suggestions: getArrayMemberSuggestions(inferredVar.table, range) };
                        }
                        if (inferredVar.kind === "model_or_record") {
                            return {
                                suggestions: [
                                    ...getRecordMemberSuggestions(inferredVar.table, range),
                                    ...getRepoMethodSuggestions(inferredVar.table, range)
                                ]
                            };
                        }
                    }
                }

                // 3. Direct Table name (or case-insensitive variable matching a table name like `note.` for `Note`)
                const matchedTable = resolveKnownTableName(entityName, docCtx.symbols, activeTargetTable);
                if (matchedTable) {
                    if (!scope.isProcedural) {
                        return {
                            suggestions: getFieldsForTable(matchedTable).map((f) => ({
                                label: f.name,
                                kind: monaco.languages.CompletionItemKind.Field,
                                insertText: f.name,
                                detail: `${matchedTable}.${f.name}: ${f.data_type}${f.is_primary_key ? " (PK)" : ""}${f.is_flow_field ? " (FlowField)" : ""}`,
                                documentation: `Field \`${f.name}\` (${f.data_type}) on table \`${matchedTable}\`.`,
                                range
                            }))
                        };
                    }
                    // Inside procedural code (`tablelogic`, `codeunit`), provide BOTH the table's fields/helpers AND its `TableModel` methods!
                    return {
                        suggestions: [
                            ...getRecordMemberSuggestions(matchedTable, range),
                            ...getRepoMethodSuggestions(matchedTable, range)
                        ]
                    };
                }

                // 4. Fallback for unknown local variables (e.g. untyped `text.`):
                return {
                    suggestions: getPrimitiveMemberSuggestions("string", range)
                };
            }

            // -----------------------------------------------------------------
            // Case F0: Constructor completions right after `new `
            // (e.g. `let test: Date = new ` or `let note: Note = new `)
            // -----------------------------------------------------------------
            const newExprMatch = linePrefix.match(/\bnew\s+([A-Za-z_][A-Za-z0-9_]*)?$/);
            if (newExprMatch) {
                const declaredTypeMatch = linePrefix.match(/(?:const|let|var)\s+[A-Za-z_][A-Za-z0-9_]*\s*:\s*([A-Za-z_][A-Za-z0-9_]*)/);
                const expectedType = declaredTypeMatch ? declaredTypeMatch[1] : null;
                const expectedLower = expectedType ? expectedType.toLowerCase() : "";

                const newSuggestions = [];

                // Built-in ES2020 / TypeScript constructors
                const builtinConstructors = [
                    {
                        name: "Date",
                        insertText: "Date($0)",
                        detail: "new Date(value?: string | number | Date) => Date",
                        doc: "Construct a new JavaScript `Date` instance (defaults to current date/time when called with no arguments).",
                        matchTypes: ["date", "datetime", "time"]
                    },
                    {
                        name: "Map",
                        insertText: "Map($0)",
                        detail: "new Map<K, V>() => Map<K, V>",
                        doc: "Construct a new key-value `Map` collection.",
                        matchTypes: ["map"]
                    },
                    {
                        name: "Set",
                        insertText: "Set($0)",
                        detail: "new Set<T>() => Set<T>",
                        doc: "Construct a new unique-value `Set` collection.",
                        matchTypes: ["set"]
                    },
                    {
                        name: "Array",
                        insertText: "Array($0)",
                        detail: "new Array<T>(...items) => T[]",
                        doc: "Construct a new typed array.",
                        matchTypes: ["array"]
                    },
                    {
                        name: "Error",
                        insertText: 'Error("${1:Validation failed}")',
                        detail: "new Error(message?: string) => Error",
                        doc: "Construct an Error object to throw.",
                        matchTypes: ["error"]
                    },
                    {
                        name: "RegExp",
                        insertText: 'RegExp("${1:pattern}", "${2:i}")',
                        detail: "new RegExp(pattern: string, flags?: string) => RegExp",
                        doc: "Construct a regular expression object.",
                        matchTypes: ["regexp"]
                    }
                ];

                for (const bc of builtinConstructors) {
                    const isExactMatch = expectedLower && (bc.name.toLowerCase() === expectedLower || bc.matchTypes.includes(expectedLower));
                    newSuggestions.push({
                        label: bc.name,
                        kind: monaco.languages.CompletionItemKind.Constructor,
                        insertText: bc.insertText,
                        insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                        detail: bc.detail,
                        documentation: bc.doc,
                        sortText: isExactMatch ? "0_000_" + bc.name : "1_100_" + bc.name,
                        preselect: Boolean(isExactMatch),
                        range
                    });
                }

                // Active Table Record constructors (`new Note({ code: "", content: "" })`)
                const knownTablesForNew = new Set([
                    ...liveWorkspaceCatalog.tables.keys(),
                    ...docCtx.symbols.filter((s) => s.kind === "table" && s.name).map((s) => s.name),
                    ...(docCtx.targetTable ? [docCtx.targetTable] : [])
                ]);
                for (const tName of knownTablesForNew) {
                    const tNameClean = tName.replace(/Record$/, "");
                    const isExactTable = expectedLower && (tName.toLowerCase() === expectedLower || tNameClean.toLowerCase() === expectedLower || `${tNameClean.toLowerCase()}record` === expectedLower);
                    const writableFields = getFieldsForTable(tName).filter(
                        (f) => !f.is_flow_field && !["id", "version", "created_at", "updated_at", "tenant_id"].includes(f.name)
                    );
                    const sampleAssignments = writableFields
                        .slice(0, 3)
                        .map((f, idx) => {
                            const dt = String(f.data_type || "").toLowerCase();
                            const sampleVal = dt.includes("int") || dt.includes("decimal") ? "0" : dt.includes("bool") ? "false" : '""';
                            return `${f.name}: \${${idx + 1}:${sampleVal}}`;
                        })
                        .join(", ");
                    newSuggestions.push({
                        label: tName,
                        kind: monaco.languages.CompletionItemKind.Constructor,
                        insertText: sampleAssignments ? `${tName}({ ${sampleAssignments} })` : `${tName}({ $0 })`,
                        insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                        detail: `new ${tName}(initData?: Partial<${tName}Record>) => ${tName}Record`,
                        documentation: `Instantiate an in-memory \`${tName}Record\` equipped with \`.testField()\`, \`.calcFields()\`, \`.validate()\`, \`.save()\`, \`.insert()\`, and \`.modify()\`.`,
                        sortText: isExactTable ? "0_000_" + tName : "0_500_" + tName,
                        preselect: Boolean(isExactTable),
                        range
                    });
                }

                return { suggestions: newSuggestions };
            }

            // -----------------------------------------------------------------
            // Case F0b: Smart Initializer Completions right after `= ` in a
            // typed variable declaration (`let test: Date = `, `let n: Note = `)
            // -----------------------------------------------------------------
            const typedInitMatch = linePrefix.match(/(?:const|let|var)\s+([A-Za-z_][A-Za-z0-9_]*)\s*:\s*([A-Za-z_][A-Za-z0-9_<>,\s\[\]]*)\s*=\s*([A-Za-z_]*)$/);
            if (typedInitMatch) {
                const rawDeclaredType = typedInitMatch[2].trim();
                const baseType = rawDeclaredType.replace(/Record$/, "").trim();
                const lowerType = baseType.toLowerCase();
                const initSuggestions = [];

                if (lowerType === "date" || lowerType === "datetime") {
                    initSuggestions.push(
                        {
                            label: "new Date()",
                            kind: monaco.languages.CompletionItemKind.Snippet,
                            insertText: "new Date($0)",
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            detail: "Date — Current timestamp",
                            documentation: "Initialize with a new `Date` instance.",
                            sortText: "0_000_a",
                            preselect: true,
                            range
                        },
                        {
                            label: "ctx.now()",
                            kind: monaco.languages.CompletionItemKind.Method,
                            insertText: "new Date(ctx.now())",
                            detail: "Date — Server UTC timestamp",
                            documentation: "Initialize from the server's current UTC ISO timestamp (`ctx.now()`).",
                            sortText: "0_000_b",
                            range
                        }
                    );
                } else if (lowerType === "decimal" || lowerType === "bosdecimal") {
                    initSuggestions.push(
                        {
                            label: 'ctx.decimal("0.00")',
                            kind: monaco.languages.CompletionItemKind.Snippet,
                            insertText: 'ctx.decimal("${1:0.00}")',
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            detail: "BosDecimal — Exact fixed-point Decimal",
                            documentation: "Initialize a high-precision fixed-point `Decimal` via `ctx.decimal(...)`.",
                            sortText: "0_000_a",
                            preselect: true,
                            range
                        },
                        {
                            label: 'Decimal("0.00")',
                            kind: monaco.languages.CompletionItemKind.Function,
                            insertText: 'Decimal("${1:0.00}")',
                            insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                            detail: "BosDecimal — Global Decimal constructor",
                            documentation: "Initialize an exact fixed-point `Decimal` value.",
                            sortText: "0_000_b",
                            range
                        }
                    );
                } else if (lowerType.startsWith("map")) {
                    initSuggestions.push({
                        label: "new Map()",
                        kind: monaco.languages.CompletionItemKind.Constructor,
                        insertText: "new Map($0)",
                        insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                        detail: `Initialize ${rawDeclaredType}`,
                        sortText: "0_000_a",
                        preselect: true,
                        range
                    });
                } else if (lowerType.startsWith("set")) {
                    initSuggestions.push({
                        label: "new Set()",
                        kind: monaco.languages.CompletionItemKind.Constructor,
                        insertText: "new Set($0)",
                        insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                        detail: `Initialize ${rawDeclaredType}`,
                        sortText: "0_000_a",
                        preselect: true,
                        range
                    });
                } else {
                    const matchedTable = resolveKnownTableName(baseType, docCtx.symbols, docCtx.targetTable);
                    if (matchedTable) {
                        const writableFields = getFieldsForTable(matchedTable).filter(
                            (f) => !f.is_flow_field && !["id", "version", "created_at", "updated_at", "tenant_id"].includes(f.name)
                        );
                        const sampleAssignments = writableFields
                            .slice(0, 3)
                            .map((f, idx) => {
                                const dt = String(f.data_type || "").toLowerCase();
                                const sampleVal = dt.includes("int") || dt.includes("decimal") ? "0" : dt.includes("bool") ? "false" : '""';
                                return `${f.name}: \${${idx + 1}:${sampleVal}}`;
                            })
                            .join(", ");
                        initSuggestions.push(
                            {
                                label: `new ${matchedTable}({ ... })`,
                                kind: monaco.languages.CompletionItemKind.Constructor,
                                insertText: sampleAssignments ? `new ${matchedTable}({ ${sampleAssignments} })` : `new ${matchedTable}({ $0 })`,
                                insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                                detail: `Instantiate ${matchedTable}Record in memory`,
                                documentation: `Create a new \`${matchedTable}Record\` instance with helper methods (\`.save()\`, \`.insert()\`, \`.validate()\`).`,
                                sortText: "0_000_a",
                                preselect: true,
                                range
                            },
                            {
                                label: `models.${matchedTable}.first({ ... })`,
                                kind: monaco.languages.CompletionItemKind.Method,
                                insertText: `models.${matchedTable}.first({ where: { $1 } })`,
                                insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                                detail: `Query first ${matchedTable}Record from DB`,
                                sortText: "0_000_b",
                                range
                            },
                            {
                                label: `models.${matchedTable}.create({ ... })`,
                                kind: monaco.languages.CompletionItemKind.Method,
                                insertText: sampleAssignments ? `models.${matchedTable}.create({ ${sampleAssignments} })` : `models.${matchedTable}.create({ $0 })`,
                                insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                                detail: `Insert and return new ${matchedTable}Record in DB`,
                                sortText: "0_000_c",
                                range
                            }
                        );
                    }
                }

                if (initSuggestions.length > 0 && typedInitMatch[3] === "") {
                    return { suggestions: initSuggestions };
                }
            }

            // Case F1: TypeScript Type Annotations inside procedural code:
            //   - Variable declaration: `let dt: `, `const count: `, `var items: `
            //   - Parameter type: `procedure foo(x: `, `function bar(a: number, b: `
            //   - Return type: `procedure foo(rec: Note): `
            const tsVarOrParamTypeMatch = linePrefix.match(
                /(?:\b(?:const|let|var)\s+[A-Za-z_][A-Za-z0-9_]*|\b(?:procedure|function)\s+[A-Za-z_][A-Za-z0-9_]*\s*\([^)]*[A-Za-z_][A-Za-z0-9_]*|\)\s*)\s*:\s*[A-Za-z_]*$/
            );
            if (tsVarOrParamTypeMatch) {
                const tsTypes = [
                    { label: "string", insert: "string", detail: "TypeScript primitive string", doc: "Native TypeScript UTF-16 string primitive (`\"...\"`)." },
                    { label: "number", insert: "number", detail: "TypeScript primitive number", doc: "Native TypeScript numeric primitive (`0`, `42`, `3.14`)." },
                    { label: "boolean", insert: "boolean", detail: "TypeScript primitive boolean", doc: "Native TypeScript boolean primitive (`true` | `false`)." },
                    { label: "Decimal", insert: "Decimal", detail: "BOS Exact Fixed-Point Decimal", doc: "Exact fixed-point currency/quantity type (`ctx.decimal(...)`)." },
                    { label: "any", insert: "any", detail: "TypeScript dynamic any type", doc: "Opt-out of static type checking for this binding." },
                    { label: "string[]", insert: "string[]", detail: "Array of strings", doc: "Typed array of `string` elements." },
                    { label: "number[]", insert: "number[]", detail: "Array of numbers", doc: "Typed array of `number` elements." },
                    { label: "Record<string, any>", insert: "Record<string, any>", detail: "Key-value dictionary object", doc: "TypeScript dictionary object with `string` keys." },
                    { label: "void", insert: "void", detail: "No return value", doc: "Procedure return type indicating no value is returned." },
                    { label: "Promise<void>", insert: "Promise<${1:void}>", detail: "Async return type", doc: "Async procedure `Promise<T>` return type." },
                    { label: "Date", insert: "Date", detail: "ISO Date / DateTime", doc: "Date / timestamp value." },
                    { label: "UUID", insert: "UUID", detail: "UUID string alias", doc: "128-bit UUID identifier string." }
                ].map((t, idx) => ({
                    label: t.label,
                    kind: monaco.languages.CompletionItemKind.TypeParameter,
                    insertText: t.insert,
                    insertTextRules: t.insert.includes("$") ? monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet : undefined,
                    sortText: `0_${String(idx).padStart(2, "0")}`,
                    detail: t.detail,
                    documentation: t.doc,
                    range
                }));

                // Also include active Table Record types (`NoteRecord`, `Note`, `Note[]`, `TableModel<NoteRecord>`)
                const knownTables = new Set([
                    ...liveWorkspaceCatalog.tables.keys(),
                    ...docCtx.symbols.filter((s) => s.kind === "table" && s.name).map((s) => s.name),
                    ...(docCtx.targetTable ? [docCtx.targetTable] : [])
                ]);
                for (const tblName of knownTables) {
                    tsTypes.push(
                        {
                            label: `${tblName}Record`,
                            kind: monaco.languages.CompletionItemKind.Interface,
                            insertText: `${tblName}Record`,
                            sortText: `1_${tblName}_a`,
                            detail: `Row record interface for ${tblName}`,
                            documentation: `Typed record row for table \`${tblName}\`.`,
                            range
                        },
                        {
                            label: tblName,
                            kind: monaco.languages.CompletionItemKind.Class,
                            insertText: tblName,
                            sortText: `1_${tblName}_b`,
                            detail: `Table record type (${tblName})`,
                            documentation: `Typed record for table \`${tblName}\`.`,
                            range
                        },
                        {
                            label: `${tblName}Record[]`,
                            kind: monaco.languages.CompletionItemKind.Interface,
                            insertText: `${tblName}Record[]`,
                            sortText: `1_${tblName}_c`,
                            detail: `Array of ${tblName} records`,
                            range
                        }
                    );
                }

                for (const [enumName, enumDef] of liveWorkspaceCatalog.enums.entries()) {
                    tsTypes.push({
                        label: enumName,
                        kind: monaco.languages.CompletionItemKind.Enum,
                        insertText: enumName,
                        sortText: `2_${enumName}`,
                        detail: `Enum (${(enumDef.values || []).join(" | ")})`,
                        range
                    });
                }

                return { suggestions: tsTypes };
            }

            // If inside `codeunit`, `tablelogic`, `tablelogicextension`, or `interface` member level (depth 1)
            if (scope.positionKind === "member_declaration") {
                const memberResult = provideDeclarativeSuggestions();
                return memberResult || { suggestions: [] };
            }

            // If inside any procedural body (`procedure`, `onInsert`, `onModify`, `validate`, `onAction`, `onOpenPage`, `guard`, `onTransition`, etc.),
            // suggest globals (`vm.rs`), local variables, TypeScript constructs, and active Tables — NEVER top-level Meta-Object templates!
            if (scope.positionKind === "procedural") {
                const procSuggestions = [
                    { label: "rec", kind: monaco.languages.CompletionItemKind.Variable, insertText: "rec", sortText: "0_01", detail: `${activeTargetTable || "Current"}Record (active row)`, documentation: "Current record being inserted, modified, or validated.", range },
                    { label: "xRec", kind: monaco.languages.CompletionItemKind.Variable, insertText: "xRec", sortText: "0_02", detail: `${activeTargetTable || "Current"}Record (prior snapshot)`, documentation: "Original database snapshot of the record before modification.", range },
                    { label: "ctx", kind: monaco.languages.CompletionItemKind.Module, insertText: "ctx", sortText: "0_03", detail: "BosSessionContext", documentation: "BOS execution context (`ctx.db`, `ctx.ui`, `ctx.decimal`, `ctx.events`, `ctx.crypto`, `ctx.workflow`, `ctx.security`, `ctx.tax`).", range },
                    { label: "models", kind: monaco.languages.CompletionItemKind.Module, insertText: "models", sortText: "0_04", detail: "BosModelsRegistry", documentation: "Strongly-typed repository registry for all database tables (`models.Customer.findMany(...)`).", range },
                    { label: "ui", kind: monaco.languages.CompletionItemKind.Module, insertText: "ui", sortText: "0_05", detail: "BosUiContext", documentation: "Global alias for `ctx.ui`.", range },
                    { label: "Decimal", kind: monaco.languages.CompletionItemKind.Function, insertText: 'Decimal(${1:"0.00"})', insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet, sortText: "0_06", detail: "(val) => BosDecimal", documentation: "Construct an exact 128-bit fixed-point BosDecimal.", range },
                    { label: "error", kind: monaco.languages.CompletionItemKind.Function, insertText: 'error("${1:Validation failed}")', insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet, sortText: "0_07", detail: "(message: string) => never", documentation: "Abort the current transaction and display a validation error.", range },
                    { label: "require", kind: monaco.languages.CompletionItemKind.Function, insertText: 'require(${1:condition}, "${2:Requirement failed}")', insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet, sortText: "0_08", detail: "(cond, message?) => asserts cond", documentation: "Assert condition or abort transaction with an error.", range },
                    { label: "assert", kind: monaco.languages.CompletionItemKind.Function, insertText: 'assert(${1:condition}, "${2:Assertion failed}")', insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet, sortText: "0_09", detail: "(cond, message?, code?) => asserts cond", documentation: "Assert condition or throw a structured runtime error.", range },
                    { label: "toast", kind: monaco.languages.CompletionItemKind.Function, insertText: 'toast("${1:Completed}", "${2|info,success,warning,error|}")', insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet, sortText: "0_10", detail: "(message, type?) => BosUiMessage", documentation: "Global shorthand for `ctx.ui.toast(...)`.", range },
                    { label: "message", kind: monaco.languages.CompletionItemKind.Function, insertText: 'message("${1:Notification}", "${2|info,success,warning,error|}")', insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet, sortText: "0_11", detail: "(message, type?) => BosUiMessage", documentation: "Global shorthand for `ctx.ui.message(...)`.", range },
                    { label: "notify", kind: monaco.languages.CompletionItemKind.Function, insertText: 'notify("${1:Completed}", "${2|success,info,warning,error|}")', insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet, sortText: "0_12", detail: "(message, severity?) => BosUiMessage", documentation: "Global shorthand for `ctx.ui.notify(...)`.", range },
                    { label: "today", kind: monaco.languages.CompletionItemKind.Function, insertText: "today()", sortText: "0_13", detail: "() => string", documentation: "Active work date (`YYYY-MM-DD`).", range },
                    { label: "now", kind: monaco.languages.CompletionItemKind.Function, insertText: "now()", sortText: "0_14", detail: "() => string", documentation: "Current UTC ISO-8601 timestamp.", range },
                    { label: "afterMinutes", kind: monaco.languages.CompletionItemKind.Function, insertText: "afterMinutes(${1:15})", insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet, sortText: "0_15", detail: "(mins: number) => string", documentation: "Return ISO timestamp offset by minutes.", range },
                    { label: "afterDays", kind: monaco.languages.CompletionItemKind.Function, insertText: "afterDays(${1:7})", insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet, sortText: "0_16", detail: "(days: number) => string", documentation: "Return ISO timestamp offset by days.", range }
                ];

                for (const pv of docCtx.pageVariables || []) {
                    procSuggestions.push({
                        label: pv.name,
                        kind: monaco.languages.CompletionItemKind.Variable,
                        insertText: pv.name,
                        sortText: `0_20_${pv.name}`,
                        detail: `Page variable: ${pv.data_type}`,
                        documentation: `Declared in \`variables { ... }\` on this page.`,
                        range
                    });
                }

                if (docCtx.localVarTypes) {
                    for (const [varName, varMeta] of docCtx.localVarTypes.entries()) {
                        if (["rec", "xRec", "Rec", "ctx", "models", "ui"].includes(varName)) continue;
                        procSuggestions.push({
                            label: varName,
                            kind: monaco.languages.CompletionItemKind.Variable,
                            insertText: varName,
                            sortText: `0_25_${varName}`,
                            detail: varMeta.table ? `${varMeta.kind} (${varMeta.table})` : `${varMeta.dataType || varMeta.kind}`,
                            documentation: `Local variable \`${varName}\`.`,
                            range
                        });
                    }
                }

                const tsConstructs = [
                    { label: "const", kind: monaco.languages.CompletionItemKind.Keyword, insert: "const ${1:name}: ${2:string} = ${3:\"\"};", detail: "Declare typed constant" },
                    { label: "let", kind: monaco.languages.CompletionItemKind.Keyword, insert: "let ${1:name}: ${2:string} = ${3:\"\"};", detail: "Declare typed mutable variable" },
                    { label: "if", kind: monaco.languages.CompletionItemKind.Snippet, insert: "if (${1:condition}) {\n    ${2}\n}", detail: "if statement" },
                    { label: "for...of", kind: monaco.languages.CompletionItemKind.Snippet, insert: "for (const ${1:item} of ${2:items}) {\n    ${3}\n}", detail: "Iterate over array/records" },
                    { label: "try...catch", kind: monaco.languages.CompletionItemKind.Snippet, insert: "try {\n    ${1}\n} catch (err) {\n    ${2}\n}", detail: "Exception handling block" },
                    { label: "string", kind: monaco.languages.CompletionItemKind.TypeParameter, insert: "string", detail: "TypeScript string type" },
                    { label: "number", kind: monaco.languages.CompletionItemKind.TypeParameter, insert: "number", detail: "TypeScript number type" },
                    { label: "boolean", kind: monaco.languages.CompletionItemKind.TypeParameter, insert: "boolean", detail: "TypeScript boolean type" }
                ];
                for (const item of tsConstructs) {
                    procSuggestions.push({
                        label: item.label,
                        kind: item.kind,
                        insertText: item.insert,
                        insertTextRules: item.insert.includes("$") ? monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet : undefined,
                        sortText: `1_${item.label}`,
                        detail: item.detail,
                        range
                    });
                }

                for (const tblName of getAllKnownTables()) {
                    procSuggestions.push({
                        label: tblName,
                        kind: monaco.languages.CompletionItemKind.Class,
                        insertText: tblName,
                        sortText: `2_${tblName}`,
                        detail: `TableModel<${tblName}Record>`,
                        documentation: `Direct table repository \`${tblName}\`.`,
                        range
                    });
                }

                return { suggestions: procSuggestions };
            }

            // Never leak top-level Meta-Object snippets inside any open `{ ... }` block
            if (scope.braceDepth > 0 || scope.positionKind !== "top_level") {
                return { suggestions: [] };
            }

            // Case G: Top-Level General Meta-Object Templates (`table`, `codeunit`, `page`, etc.) — top-level depth 0 ONLY
            const suggestions = [
                {
                    label: "table (Meta-Object Snippet)",
                    kind: monaco.languages.CompletionItemKind.Snippet,
                    insertText: [
                        "table ${1:EntityName} {",
                        "    tableType = ${2|Normal,Document,Ledger,Temporal,Temporary,Virtual,Setup|};",
                        "    extensible = true;",
                        "",
                        "    id: UUID notNull;",
                        "    code: String(30) notNull;",
                        "    name: String(100) notNull;",
                        "    created_at: DateTime;",
                        "",
                        "    primaryKey(id);",
                        "    key(idx_code, code);",
                        "}"
                    ].join("\n"),
                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                    documentation: "Declare a physical BOS table. Field checks and lifecycle scripts belong in tablelogic.",
                    range
                },
                {
                    label: "tableextension (Meta-Object Snippet)",
                    kind: monaco.languages.CompletionItemKind.Snippet,
                    insertText: [
                        "tableextension ${1:CustomerExt} extends ${2:Customer} {",
                        "    ${3:custom_field}: String(${4:50}) default(\"${5:Standard}\");",
                        "}"
                    ].join("\n"),
                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                    documentation: "Non-invasively add fields or keys to an existing base Table.",
                    range
                },
                {
                    label: "tablelogic (Meta-Object Snippet)",
                    kind: monaco.languages.CompletionItemKind.Snippet,
                    insertText: [
                        "tablelogic ${1:CustomerLogic} for ${2:Customer} {",
                        "    onInsert(rec, ctx) {",
                        "        ${3:// Validation before insert}",
                        "    }",
                        "    onModify(rec, xRec, ctx) {",
                        "        ${4:// Compare rec vs xRec}",
                        "    }",
                        "}"
                    ].join("\n"),
                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                    documentation: "Define field validations and row-level triggers (`onInsert`, `onModify`, `onDelete`) for a Table.",
                    range
                },
                {
                    label: "tablelogicextension (Meta-Object Snippet)",
                    kind: monaco.languages.CompletionItemKind.Snippet,
                    insertText: [
                        "tablelogicextension ${1:CustomerLogicExt} for ${2:Customer} {",
                        "    onModify(rec, xRec, ctx) {",
                        "        ${3:// Extension hook}",
                        "    }",
                        "}"
                    ].join("\n"),
                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                    documentation: "Extend lifecycle triggers and field validations on an existing Table.",
                    range
                },
                {
                    label: "codeunit (Meta-Object Snippet)",
                    kind: monaco.languages.CompletionItemKind.Snippet,
                    insertText: [
                        "codeunit ${1:SalesPostService} {",
                        "    @businessEvent",
                        "    procedure ${2:postOrder}(rec: ${3:SalesHeader}): boolean {",
                        "        ctx.ui.toast(\"Posting order \" + rec.id, \"info\");",
                        "        return true;",
                        "    }",
                        "}"
                    ].join("\n"),
                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                    documentation: "Declare a transactional Codeunit with typed procedures and events.",
                    range
                },
                {
                    label: "statemachine (Meta-Object Snippet)",
                    kind: monaco.languages.CompletionItemKind.Snippet,
                    insertText: [
                        "statemachine ${1:OrderWorkflow} for ${2:SalesHeader}.status {",
                        "    initial state Draft {",
                        "        allowModify = true;",
                        "        allowDelete = true;",
                        "    }",
                        "    state Released {",
                        "        allowModify = false;",
                        "        allowDelete = false;",
                        "    }",
                        "    transition release from Draft to Released {",
                        "        guard(rec) {",
                        "            return rec.total_amount > 0;",
                        "        }",
                        "    }",
                        "}"
                    ].join("\n"),
                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                    documentation: "Declare a deterministic State Machine governing document status transitions.",
                    range
                },
                {
                    label: "statemachineextension (Meta-Object Snippet)",
                    kind: monaco.languages.CompletionItemKind.Snippet,
                    insertText: [
                        "statemachineextension ${1:OrderWorkflowExt} extends ${2:OrderWorkflow} {",
                        "    state ${3:Archived} {",
                        "        allowModify = false;",
                        "    }",
                        "    transition archive from Released to Archived {}",
                        "}"
                    ].join("\n"),
                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                    documentation: "Extend an existing State Machine with additional states and transitions.",
                    range
                },
                {
                    label: "page (Meta-Object Snippet)",
                    kind: monaco.languages.CompletionItemKind.Snippet,
                    insertText: [
                        "page ${1:CustomerCard} for ${2:Customer} {",
                        "    pageType = ${3|Card,List,Document,ListPart,CardPart,Worksheet,StandardDialog,ConfirmationDialog,NavigatePage,RoleCenter,Api,Board,Timeline,Custom|};",
                        "    caption = \"${4:Customer Card}\";",
                        "",
                        "    layout {",
                        "        area(Content) {",
                        "            group(General) {",
                        "                field(name) { caption = \"Name\"; }",
                        "                field(email) { caption = \"Email\"; }",
                        "            }",
                        "        }",
                        "    }",
                        "    actions {",
                        "        area(Processing) {",
                        "            action(Approve) {",
                        "                caption = \"Approve\";",
                        "                onAction(rec, ctx) {",
                        "                    ctx.ui.toast(\"Approved\", \"success\");",
                        "                }",
                        "            }",
                        "        }",
                        "    }",
                        "}"
                    ].join("\n"),
                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                    documentation: "Declare a metadata-driven UI Page bound to a source Table.",
                    range
                },
                {
                    label: "pageextension (Meta-Object Snippet)",
                    kind: monaco.languages.CompletionItemKind.Snippet,
                    insertText: [
                        "pageextension ${1:CustomerCardExt} extends ${2:CustomerCard} {",
                        "    layout {",
                        "        addLast(General) {",
                        "            field(${3:loyalty_tier}) { caption = \"${4:Loyalty Tier}\"; }",
                        "        }",
                        "    }",
                        "}"
                    ].join("\n"),
                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                    documentation: "Extend an existing Page with additional fields, groups, or actions.",
                    range
                },
                {
                    label: "query (Meta-Object Snippet)",
                    kind: monaco.languages.CompletionItemKind.Snippet,
                    insertText: [
                        "query ${1:TopCustomersQuery} {",
                        "    sourceTable = ${2:Customer};",
                        "    elements {",
                        "        dataitem(${3:Cust}; ${2:Customer}) {",
                        "            column(id; id) {}",
                        "            column(name; name) {}",
                        "        }",
                        "    }",
                        "}"
                    ].join("\n"),
                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                    documentation: "Declare a multi-table analytical Query meta-object.",
                    range
                },
                {
                    label: "view (Meta-Object Snippet)",
                    kind: monaco.languages.CompletionItemKind.Snippet,
                    insertText: [
                        "view ${1:ActiveCustomersView} {",
                        "    from = ${2:Customer};",
                        "    select = [id, name, email];",
                        "    where = is_blocked == false;",
                        "}"
                    ].join("\n"),
                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                    documentation: "Declare a PostgreSQL SQL View meta-object.",
                    range
                },
                {
                    label: "enum (Meta-Object Snippet)",
                    kind: monaco.languages.CompletionItemKind.Snippet,
                    insertText: [
                        "enum ${1:OrderStatus} {",
                        "    extensible = true;",
                        "    value(0, Draft);",
                        "    value(1, Released);",
                        "    value(2, Posted);",
                        "}"
                    ].join("\n"),
                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                    documentation: "Declare an extensible Enum meta-object.",
                    range
                },
                {
                    label: "enumextension (Meta-Object Snippet)",
                    kind: monaco.languages.CompletionItemKind.Snippet,
                    insertText: [
                        "enumextension ${1:OrderStatusExt} extends ${2:OrderStatus} {",
                        "    value(${3:10}, ${4:Archived});",
                        "}"
                    ].join("\n"),
                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                    documentation: "Append custom member values to an extensible Enum.",
                    range
                },
                {
                    label: "interface (Meta-Object Snippet)",
                    kind: monaco.languages.CompletionItemKind.Snippet,
                    insertText: [
                        "interface ${1:ITaxProvider} {",
                        "    procedure ${2:calculateTax}(amount: Decimal): Decimal;",
                        "}"
                    ].join("\n"),
                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                    documentation: "Declare a polymorphic Interface contract for Codeunits.",
                    range
                },
                {
                    label: "permissionset (Meta-Object Snippet)",
                    kind: monaco.languages.CompletionItemKind.Snippet,
                    insertText: [
                        "permissionset ${1:SalesManagerRole} {",
                        "    caption = \"${2:Sales Manager}\";",
                        "    tabledata ${3:Customer} = RIMD;",
                        "}"
                    ].join("\n"),
                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                    documentation: "Declare a Role-Based Access Control (RBAC) Permission Set.",
                    range
                },
                {
                    label: "report (Meta-Object Snippet)",
                    kind: monaco.languages.CompletionItemKind.Snippet,
                    insertText: [
                        "report ${1:CustomerBalanceReport} for ${2:Customer} {",
                        "    caption = \"${3:Customer Balance Report}\";",
                        "    dataset {",
                        "        dataitem(${4:Cust}; ${2:Customer}) {",
                        "            column(name; name);",
                        "        }",
                        "    }",
                        "}"
                    ].join("\n"),
                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                    documentation: "Declare an enterprise analytical/document Report meta-object.",
                    range
                },
                {
                    label: "reportextension (Meta-Object Snippet)",
                    kind: monaco.languages.CompletionItemKind.Snippet,
                    insertText: [
                        "reportextension ${1:CustomerReportExt} extends ${2:CustomerBalanceReport} {",
                        "    dataset {",
                        "        dataitem(${3:Extra}; ${4:LedgerEntry}) {",
                        "            column(amount; amount);",
                        "        }",
                        "    }",
                        "}"
                    ].join("\n"),
                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                    documentation: "Extend an existing Report with additional parameters, dataset columns, or layouts.",
                    range
                },
                {
                    label: "custommetadata (Meta-Object Snippet)",
                    kind: monaco.languages.CompletionItemKind.Snippet,
                    insertText: [
                        "custommetadata ${1:TaxEngineSetting} {",
                        "    provider_code: String(30) notNull;",
                        "    endpoint_url: String(250);",
                        "}"
                    ].join("\n"),
                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                    documentation: "Declare a deployable Custom Metadata configuration type.",
                    range
                },
                {
                    label: "navmenu (Meta-Object Snippet)",
                    kind: monaco.languages.CompletionItemKind.Snippet,
                    insertText: [
                        "navmenu ${1:AppNavigation} {",
                        "    caption = \"${2:Main Workspace}\";",
                        "    role = \"${3:SUPER}\";",
                        "",
                        "    group(${4:PlatformOperations}) {",
                        "        caption = \"${5:Platform}\";",
                        "",
                        "        item(${6:UsersItem}) {",
                        "            caption = \"${7:Users}\";",
                        "            page = \"${8:UserList}\";",
                        "            icon = \"${9:Users}\";",
                        "        }",
                        "    }",
                        "}"
                    ].join("\n"),
                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                    documentation: "Declare a role-tailored navigation menu tree (NavMenu).",
                    range
                },
                {
                    label: "job (Meta-Object Snippet)",
                    kind: monaco.languages.CompletionItemKind.Snippet,
                    insertText: [
                        "job ${1:DailyReconcileJob} {",
                        "    description = \"${2:Nightly ledger reconciliation}\";",
                        "    cron = \"${3:0 2 * * *}\";",
                        "    codeunit = ${4:LedgerReconcile};",
                        "    procedure = ${5:run};",
                        "    enabled = true;",
                        "}"
                    ].join("\n"),
                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                    documentation: "Declare a scheduled background cron Job invoking a Codeunit procedure.",
                    range
                },
                {
                    label: "wasmplugin (Meta-Object Snippet)",
                    kind: monaco.languages.CompletionItemKind.Snippet,
                    insertText: [
                        "wasmplugin ${1:PricingKernel} {",
                        "    description = \"${2:Native pricing WASM plugin}\";",
                        "    path = \"${3:wasm/pricing.wasm}\";",
                        "    memoryLimitMb = ${4:16};",
                        "}"
                    ].join("\n"),
                    insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
                    documentation: "Declare a sandboxed WebAssembly compute plugin loaded by Wasmtime.",
                    range
                }
            ];

            return { suggestions };
    };

    track(monaco.languages.registerCompletionItemProvider("bos-script", {
        triggerCharacters: [".", "@", ":", "=", "(", "{", ",", ";", " ", '"', "'"],
        provideCompletionItems: (model, position) => dedupeCompletionResult(rawProvideCompletionItems(model, position))
    }));

    // 4. Hover Provider (Rich Markdown Documentation for Schema, Keywords, Types, & Live Catalog)
    track(monaco.languages.registerHoverProvider("bos-script", {
        provideHover: (model, position) => {
            const wordInfo = model.getWordAtPosition(position);
            if (!wordInfo) return null;
            const word = wordInfo.word;
            const range = {
                startLineNumber: position.lineNumber,
                endLineNumber: position.lineNumber,
                startColumn: wordInfo.startColumn,
                endColumn: wordInfo.endColumn
            };

            const docCtx = parseDocumentSymbolsAndContext(model.getValue(), position.lineNumber);
            const scope = analyzeCursorScope(model, position, docCtx);
            const activeTable = scope.metaObject?.targetTable || docCtx.targetTable;
            const lineContent = model.getLineContent(position.lineNumber);
            const prefixBeforeWord = lineContent.slice(0, wordInfo.startColumn - 1);

            // 1. Check member hover: `<receiver>.<word>` (e.g. `rec.title`, `note.status`, `models.Note.findMany`)
            const receiverDotMatch = prefixBeforeWord.match(/\b(?:(models|ctx\.db)\.([A-Za-z_][A-Za-z0-9_]*)|([A-Za-z_][A-Za-z0-9_]*))\.\s*$/);
            if (receiverDotMatch) {
                const [, modelsNs, explicitModelTbl, singleReceiver] = receiverDotMatch;
                let hoveredTable = explicitModelTbl || null;
                if (!hoveredTable && singleReceiver) {
                    if (["rec", "xRec", "Rec", "this"].includes(singleReceiver)) {
                        hoveredTable = activeTable;
                    } else if (docCtx.localVarTypes?.has(singleReceiver)) {
                        hoveredTable = docCtx.localVarTypes.get(singleReceiver).table;
                    } else {
                        hoveredTable = resolveKnownTableName(singleReceiver, docCtx.symbols, activeTable);
                    }
                }
                if (hoveredTable) {
                    const catTbl = liveWorkspaceCatalog.tables.get(hoveredTable);
                    const allFields = [
                        ...((catTbl && Array.isArray(catTbl.fields)) ? catTbl.fields : []),
                        ...(hoveredTable === activeTable ? docCtx.localFields : [])
                    ];
                    const matchedField = allFields.find((f) => (f.name || f.column_name) === word);
                    if (matchedField) {
                        const fType = matchedField.data_type || matchedField.type || "any";
                        const badges = [
                            matchedField.is_primary_key ? "`Primary Key`" : "",
                            matchedField.is_flow_field ? "`FlowField`" : ""
                        ].filter(Boolean).join(" · ");
                        return {
                            range,
                            contents: [
                                { value: `### Field \`${hoveredTable}.${word}: ${fType}\`` },
                                { value: `${badges ? badges + "\n\n" : ""}Column \`${word}\` on table \`${hoveredTable}\`.` }
                            ]
                        };
                    }
                }
                if (modelsNs && !explicitModelTbl && liveWorkspaceCatalog.tables.has(word)) {
                    const tbl = liveWorkspaceCatalog.tables.get(word);
                    const fields = Array.isArray(tbl.fields) ? tbl.fields : [];
                    return {
                        range,
                        contents: [
                            { value: `### Repository \`models.${word}: TableModel<${word}Record>\`` },
                            { value: `Active database repository with **${fields.length}** columns.` }
                        ]
                    };
                }
            }

            // 2. Check if hovering over an inferred local variable (`note`, `notes`, `rec`, `xRec`)
            if (["rec", "xRec", "Rec"].includes(word) && activeTable) {
                const catTbl = liveWorkspaceCatalog.tables.get(activeTable);
                const fields = [
                    ...((catTbl && Array.isArray(catTbl.fields)) ? catTbl.fields : []),
                    ...docCtx.localFields
                ];
                const fieldPreview = fields.slice(0, 12).map((f) => `- \`${f.name || f.column_name}\`: **${f.data_type || f.type || "any"}**`).join("\n");
                return {
                    range,
                    contents: [
                        { value: `### Record \`${word}: ${activeTable}Record\`` },
                        { value: fieldPreview || `Current record instance of \`${activeTable}\`.` }
                    ]
                };
            }
            if (docCtx.localVarTypes?.has(word)) {
                const info = docCtx.localVarTypes.get(word);
                const typeLabel = info.kind === "model"
                    ? `TableModel<${info.table}Record>`
                    : info.kind === "record_array"
                        ? `${info.table}Record[]`
                        : info.table ? `${info.table}Record` : (info.dataType || info.kind);
                return {
                    range,
                    contents: [
                        { value: `### Variable \`${word}: ${typeLabel}\`` },
                        { value: info.table ? `Bound to active database table \`${info.table}\`.` : `Local variable (\`${typeLabel}\`).` }
                    ]
                };
            }

            // 3. Schema-driven contextual Hover docs (properties, blocks, meta-objects, fieldTypes, options)
            const schemaDoc = getSchemaHoverDoc(word, { metaKind: scope.metaObject?.kind, blockPath: scope.blockPath });
            if (schemaDoc) {
                return {
                    range,
                    contents: [
                        { value: `### ${schemaDoc.title}` },
                        { value: schemaDoc.body }
                    ]
                };
            }

            if (HOVER_DOCS[word]) {
                return {
                    range,
                    contents: [
                        { value: `### ${HOVER_DOCS[word].title}` },
                        { value: HOVER_DOCS[word].body }
                    ]
                };
            }

            if (liveWorkspaceCatalog.tables.has(word)) {
                const tbl = liveWorkspaceCatalog.tables.get(word);
                const fields = Array.isArray(tbl.fields) ? tbl.fields : [];
                const fieldLines = fields
                    .slice(0, 15)
                    .map((f) => `- \`${f.name || f.column_name}\`: **${f.data_type || f.type || "any"}**${f.is_primary_key ? " *(PK)*" : ""}`)
                    .join("\n");
                return {
                    range,
                    contents: [
                        { value: `### Table \`${word}\`` },
                        {
                            value: fields.length > 0
                                ? `**Registered Schema Fields (${fields.length}):**\n${fieldLines}${fields.length > 15 ? "\n- *...more*" : ""}`
                                : "Registered BOS Table meta-object. Access via `models." + word + "`."
                        }
                    ]
                };
            }

            if (liveWorkspaceCatalog.enums.has(word)) {
                const en = liveWorkspaceCatalog.enums.get(word);
                return {
                    range,
                    contents: [
                        { value: `### Enum \`${word}\`` },
                        { value: `Values: ${(en.values || []).map((v) => `\`${v}\``).join(" | ") || "*(extensible)*"}` }
                    ]
                };
            }

            if (liveWorkspaceCatalog.pages.has(word)) {
                const pg = liveWorkspaceCatalog.pages.get(word);
                return {
                    range,
                    contents: [
                        { value: `### Page \`${word}\`` },
                        { value: `Type: \`${pg.page_type || "Card"}\` · Source Table: \`${pg.source_table || "unbound"}\`` }
                    ]
                };
            }

            if (liveWorkspaceCatalog.codeunits.has(word)) {
                const cu = liveWorkspaceCatalog.codeunits.get(word);
                const methodList = (cu.methods || []).slice(0, 10).map((m) => `- \`${m.name}(${m.params || ""})\``).join("\n");
                return {
                    range,
                    contents: [
                        { value: `### Codeunit \`${word}\`` },
                        { value: methodList || "Registered BOS Codeunit." }
                    ]
                };
            }

            // Check if hovering over a field of the current document's table
            const localField = docCtx.localFields.find((f) => f.name === word);
            if (localField) {
                return {
                    range,
                    contents: [
                        { value: `### Field \`${localField.name}: ${localField.data_type}\`` },
                        { value: `Defined on \`${activeTable || "current object"}\` (line ${localField.line}).` }
                    ]
                };
            }

            return null;
        }
    }));

    // 5. Signature Help Provider
    track(monaco.languages.registerSignatureHelpProvider("bos-script", {
        signatureHelpTriggerCharacters: ["(", ","],
        provideSignatureHelp: (model, position) => {
            const lineUntilCursor = model.getLineContent(position.lineNumber).slice(0, position.column - 1);
            const callMatch = lineUntilCursor.match(/([A-Za-z_][A-Za-z0-9_.]*)\s*\(([^()]*)$/);
            if (!callMatch) return null;

            const fnName = callMatch[1];
            const argsText = callMatch[2];
            const activeParam = (argsText.match(/,/g) || []).length;

            const signatures = {
                Decimal: {
                    label: "Decimal(precision: number, scale: number)",
                    doc: "Fixed-point exact decimal type (e.g., Decimal(18, 2) for currency).",
                    params: [
                        { label: "precision: number", documentation: "Total number of significant digits (e.g., 18)." },
                        { label: "scale: number", documentation: "Number of digits to the right of the decimal point (e.g., 2)." }
                    ]
                },
                String: {
                    label: "String(maxLength: number)",
                    doc: "Bounded UTF-8 text column.",
                    params: [
                        { label: "maxLength: number", documentation: "Maximum character length (1..10485760)." }
                    ]
                },
                primaryKey: {
                    label: "primaryKey(column1: Field, ...columns: Field[])",
                    doc: "Declares the single or composite primary key for this table.",
                    params: [
                        { label: "column1: Field", documentation: "First primary key field name." },
                        { label: "...columns: Field[]", documentation: "Additional composite key fields." }
                    ]
                },
                key: {
                    label: "key(indexName: Ident, column1: Field, ...columns: Field[])",
                    doc: "Declares a secondary B-Tree database index.",
                    params: [
                        { label: "indexName: Ident", documentation: "Name of the secondary index (e.g., idx_customer_email)." },
                        { label: "column1: Field", documentation: "First indexed column." },
                        { label: "...columns: Field[]", documentation: "Additional indexed columns." }
                    ]
                },
                "ctx.ui.notify": {
                    label: "ctx.ui.notify(message: string, severity?: 'info' | 'success' | 'warning' | 'error', title?: string)",
                    doc: "Displays a notification toast in the active user session.",
                    params: [
                        { label: "message: string", documentation: "Notification message text." },
                        { label: "severity?: string", documentation: "Visual style: 'success', 'info', 'warning', or 'error'." },
                        { label: "title?: string", documentation: "Optional notification title." }
                    ]
                },
                "ctx.notify": {
                    label: "ctx.notify(message: string, severity?: 'info' | 'success' | 'warning' | 'error', title?: string)",
                    doc: "Displays a notification toast in the active user session.",
                    params: [
                        { label: "message: string", documentation: "Notification message text." },
                        { label: "severity?: string", documentation: "Visual style: 'success', 'info', 'warning', or 'error'." },
                        { label: "title?: string", documentation: "Optional notification title." }
                    ]
                },
                "ctx.ui.toast": {
                    label: "ctx.ui.toast(message: string, severity?: 'info' | 'success' | 'warning' | 'error')",
                    doc: "Displays a toast notification in the active user session.",
                    params: [
                        { label: "message: string", documentation: "Notification message text." },
                        { label: "severity?: string", documentation: "Visual style: 'info', 'success', 'warning', or 'error'." }
                    ]
                },
                "ctx.events.publish": {
                    label: "ctx.events.publish(topic: string, payload: Record<string, any>)",
                    doc: "Publishes an event to the transactional outbox.",
                    params: [
                        { label: "topic: string", documentation: "Event routing topic (e.g., 'sales.order.posted')." },
                        { label: "payload: Record<string, any>", documentation: "Serializable event payload." }
                    ]
                },
                "ctx.audit.log": {
                    label: "ctx.audit.log(message: string): void",
                    doc: "Appends an immutable entry to the system audit log.",
                    params: [
                        { label: "message: string", documentation: "Audit trail message describing the action." }
                    ]
                },
                "ctx.decimal": {
                    label: "ctx.decimal(value: string | number): BosDecimal",
                    doc: "Creates an exact 128-bit fixed-point decimal with `.add()`, `.sub()`, `.mul()`, `.div()`, and `.round()`.",
                    params: [
                        { label: "value: string | number", documentation: "Initial numeric or string decimal representation." }
                    ]
                },
                "ctx.db.getModel": {
                    label: "ctx.db.getModel<T>(tableName: string): TableModel<T>",
                    doc: "Returns the typed TableModel repository for an active database table.",
                    params: [
                        { label: "tableName: string", documentation: "Active table name (e.g., 'Note')." }
                    ]
                },
                "ctx.db.query": {
                    label: "ctx.db.query<T>(sql: string, params?: any[]): T[]",
                    doc: "Executes a parameterized SQL SELECT query.",
                    params: [
                        { label: "sql: string", documentation: "Parameterized SQL query ($1, $2...)." },
                        { label: "params?: any[]", documentation: "Bound parameter array." }
                    ]
                },
                "ctx.db.execute": {
                    label: "ctx.db.execute(sql: string, params?: any[]): number",
                    doc: "Executes a parameterized DML statement.",
                    params: [
                        { label: "sql: string", documentation: "Parameterized SQL DML statement." },
                        { label: "params?: any[]", documentation: "Bound parameter array." }
                    ]
                },
                "ctx.workflow.transition": {
                    label: "ctx.workflow.transition(tableName: string, recordId: string, transitionName: string): any",
                    doc: "Executes a state machine transition on a record.",
                    params: [
                        { label: "tableName: string", documentation: "Target table name." },
                        { label: "recordId: string", documentation: "Primary key of the record." },
                        { label: "transitionName: string", documentation: "Name of the transition to execute." }
                    ]
                },
                "ctx.security.checkPermission": {
                    label: "ctx.security.checkPermission(objectName: string, permission: 'read' | 'insert' | 'modify' | 'delete' | 'execute'): boolean",
                    doc: "Verifies whether the current user holds the specified permission.",
                    params: [
                        { label: "objectName: string", documentation: "Meta-object or table name." },
                        { label: "permission: string", documentation: "'read' | 'insert' | 'modify' | 'delete' | 'execute'." }
                    ]
                },
                error: {
                    label: "error(message: string): never",
                    doc: "Aborts the current trigger or codeunit execution and rolls back the active transaction.",
                    params: [
                        { label: "message: string", documentation: "User-facing validation error message." }
                    ]
                }
            };

            const methodSuffix = fnName.includes(".") ? fnName.split(".").pop() : null;
            const modelMethodSignatures = {
                get: {
                    label: "get(pk: string | number, options?: { select?: string[] }): TRecord | null",
                    doc: "Fetch a single record by primary key or return null.",
                    params: [
                        { label: "pk: string | number", documentation: "Primary key value of the record." },
                        { label: "options?: { select?: string[] }", documentation: "Optional column projection." }
                    ]
                },
                getOrThrow: {
                    label: "getOrThrow(pk: string | number, options?: { select?: string[] }): TRecord",
                    doc: "Fetch a single record by primary key or throw an error if not found.",
                    params: [
                        { label: "pk: string | number", documentation: "Primary key value of the record." },
                        { label: "options?: { select?: string[] }", documentation: "Optional column projection." }
                    ]
                },
                findById: {
                    label: "findById(pk: string | number, options?: { select?: string[] }): TRecord | null",
                    doc: "Fetch a single record by primary key.",
                    params: [
                        { label: "pk: string | number", documentation: "Primary key value." },
                        { label: "options?: { select?: string[] }", documentation: "Optional column projection." }
                    ]
                },
                first: {
                    label: "first(query?: { where?: WhereFilter<T>, orderBy?: OrderBy<T>, select?: (keyof T)[] }): TRecord | null",
                    doc: "Find the first record matching the filter criteria.",
                    params: [
                        { label: "query?: QueryOptions<T>", documentation: "Filter (`where`), sort (`orderBy`), and projection (`select`) options." }
                    ]
                },
                findFirst: {
                    label: "findFirst(query?: { where?: WhereFilter<T>, orderBy?: OrderBy<T>, select?: (keyof T)[] }): TRecord | null",
                    doc: "Find the first record matching the filter criteria.",
                    params: [
                        { label: "query?: QueryOptions<T>", documentation: "Filter (`where`), sort (`orderBy`), and projection (`select`) options." }
                    ]
                },
                last: {
                    label: "last(query?: { where?: WhereFilter<T>, orderBy?: OrderBy<T>, select?: (keyof T)[] }): TRecord | null",
                    doc: "Find the last record matching the filter criteria.",
                    params: [
                        { label: "query?: QueryOptions<T>", documentation: "Filter (`where`), sort (`orderBy`), and projection (`select`) options." }
                    ]
                },
                findMany: {
                    label: "findMany(query?: { where?: WhereFilter<T>, orderBy?: OrderBy<T>, take?: number, skip?: number, select?: (keyof T)[] }): TRecord[]",
                    doc: "Query an array of records matching filter, sort, and pagination criteria.",
                    params: [
                        { label: "query?: QueryOptions<T>", documentation: "Filter (`where` with `eq`, `contains`, `gt`, `in`, `OR`, `AND`), `orderBy`, `take`, `skip`, `select`." }
                    ]
                },
                create: {
                    label: "create(data: Partial<TRecord>): TRecord",
                    doc: "Insert a new record into the table (runs field validations & onInsert).",
                    params: [
                        { label: "data: Partial<TRecord>", documentation: "Column key-value pairs for the new record." }
                    ]
                },
                insert: {
                    label: "insert(data: Partial<TRecord>): TRecord",
                    doc: "Insert a new record into the table (runs field validations & onInsert).",
                    params: [
                        { label: "data: Partial<TRecord>", documentation: "Column key-value pairs for the new record." }
                    ]
                },
                createMany: {
                    label: "createMany(records: Partial<TRecord>[]): TRecord[]",
                    doc: "Insert multiple records in batch.",
                    params: [
                        { label: "records: Partial<TRecord>[]", documentation: "Array of record objects to insert." }
                    ]
                },
                update: {
                    label: "update(pk: string | number, patch: Partial<TRecord>): TRecord | null",
                    doc: "Update an existing record by primary key.",
                    params: [
                        { label: "pk: string | number", documentation: "Primary key of the record to update." },
                        { label: "patch: Partial<TRecord>", documentation: "Fields to modify on the record." }
                    ]
                },
                modify: {
                    label: "modify(recordOrPk: Partial<TRecord> | string, patch?: Partial<TRecord>): TRecord | null",
                    doc: "Modify an existing record (supports `modify(rec)` or `modify(pk, patch)`).",
                    params: [
                        { label: "recordOrPk: Partial<TRecord> | string", documentation: "Record object containing primary key or primary key value." },
                        { label: "patch?: Partial<TRecord>", documentation: "Optional field patch when first argument is primary key." }
                    ]
                },
                upsert: {
                    label: "upsert(options: { where: Partial<TRecord>, create: Partial<TRecord>, update?: Partial<TRecord> }): TRecord",
                    doc: "Insert a new record or atomically update on conflict.",
                    params: [
                        { label: "options: UpsertOptions<TRecord>", documentation: "`{ where, create, update }` specification." }
                    ]
                },
                delete: {
                    label: "delete(pk: string | number): boolean",
                    doc: "Delete a record by primary key.",
                    params: [
                        { label: "pk: string | number", documentation: "Primary key of the record to delete." }
                    ]
                },
                exists: {
                    label: "exists(where?: WhereFilter<TRecord>): boolean",
                    doc: "Return true if at least one record matches the filter.",
                    params: [
                        { label: "where?: WhereFilter<TRecord>", documentation: "Field filter conditions." }
                    ]
                },
                count: {
                    label: "count(where?: WhereFilter<TRecord>): number",
                    doc: "Count records matching the optional filter.",
                    params: [
                        { label: "where?: WhereFilter<TRecord>", documentation: "Field filter conditions." }
                    ]
                },
                lock: {
                    label: "lock(pk: string | number): TRecord | null",
                    doc: "Acquire a row-level `FOR UPDATE` lock on a record.",
                    params: [
                        { label: "pk: string | number", documentation: "Primary key of the record to lock." }
                    ]
                },
                testField: {
                    label: "testField(fieldName: keyof TRecord, expectedValue?: any): boolean",
                    doc: "Assert that a field on this record is non-blank (or equals `expectedValue`).",
                    params: [
                        { label: "fieldName: keyof TRecord", documentation: "Name of the field on the record." },
                        { label: "expectedValue?: any", documentation: "Optional exact value the field must equal." }
                    ]
                },
                calcFields: {
                    label: "calcFields(...fieldNames: (keyof TRecord)[]): this",
                    doc: "Evaluate declarative FlowFields on this record via SQL subqueries.",
                    params: [
                        { label: "...fieldNames: (keyof TRecord)[]", documentation: "One or more FlowField names to calculate." }
                    ]
                },
                validate: {
                    label: "validate(fieldName: keyof TRecord, newValue?: any): this",
                    doc: "Assign a field value and trigger its field-level `validate` handler.",
                    params: [
                        { label: "fieldName: keyof TRecord", documentation: "Name of the field to validate." },
                        { label: "newValue?: any", documentation: "New value to assign before validation." }
                    ]
                }
            };

            const sig = signatures[fnName] || (methodSuffix ? modelMethodSignatures[methodSuffix] : null);
            if (!sig) return null;

            return {
                value: {
                    signatures: [
                        {
                            label: sig.label,
                            documentation: sig.doc,
                            parameters: sig.params
                        }
                    ],
                    activeSignature: 0,
                    activeParameter: Math.min(activeParam, sig.params.length - 1)
                },
                dispose: () => {}
            };
        }
    }));

    // 6. Document Symbol Provider (Outline / Breadcrumbs / Go-to-Symbol)
    track(monaco.languages.registerDocumentSymbolProvider("bos-script", {
        provideDocumentSymbols: (model) => {
            const docCtx = parseDocumentSymbolsAndContext(model.getValue());
            const lineCount = model.getLineCount();

            const mapKind = (k) => {
                switch (k) {
                    case "table":
                    case "tableextension":
                        return monaco.languages.SymbolKind.Struct;
                    case "codeunit":
                    case "tablelogic":
                        return monaco.languages.SymbolKind.Class;
                    case "interface":
                        return monaco.languages.SymbolKind.Interface;
                    case "enum":
                    case "enumextension":
                        return monaco.languages.SymbolKind.Enum;
                    case "statemachine":
                        return monaco.languages.SymbolKind.Namespace;
                    case "field":
                        return monaco.languages.SymbolKind.Field;
                    case "method":
                        return monaco.languages.SymbolKind.Method;
                    case "event":
                    case "transition":
                        return monaco.languages.SymbolKind.Event;
                    case "key":
                        return monaco.languages.SymbolKind.Key;
                    default:
                        return monaco.languages.SymbolKind.Module;
                }
            };

            return docCtx.symbols.map((sym, idx) => {
                const nextSymLine = idx + 1 < docCtx.symbols.length ? docCtx.symbols[idx + 1].line - 1 : lineCount;
                const range = {
                    startLineNumber: sym.line,
                    startColumn: 1,
                    endLineNumber: Math.max(sym.line, nextSymLine),
                    endColumn: model.getLineMaxColumn(Math.max(sym.line, nextSymLine))
                };
                return {
                    name: sym.name,
                    detail: sym.related ? `${sym.kind} -> ${sym.related}` : sym.kind,
                    kind: mapKind(sym.kind),
                    range,
                    selectionRange: {
                        startLineNumber: sym.line,
                        startColumn: 1,
                        endLineNumber: sym.line,
                        endColumn: model.getLineMaxColumn(sym.line)
                    },
                    children: (sym.children || []).map((ch) => ({
                        name: ch.name,
                        detail: ch.detail || "",
                        kind: mapKind(ch.kind),
                        range: {
                            startLineNumber: ch.line,
                            startColumn: 1,
                            endLineNumber: ch.line,
                            endColumn: model.getLineMaxColumn(ch.line)
                        },
                        selectionRange: {
                            startLineNumber: ch.line,
                            startColumn: 1,
                            endLineNumber: ch.line,
                            endColumn: model.getLineMaxColumn(ch.line)
                        }
                    }))
                };
            });
        }
    }));

    // 7. Prettier formatting (Shift+Alt+F, format on paste, format selection)
    const fullFormatEdit = async (model, formatted) => [
        {
            range: model.getFullModelRange(),
            text: formatted
        }
    ];
    track(monaco.languages.registerDocumentFormattingEditProvider("bos-script", {
        provideDocumentFormattingEdits: async (model) => fullFormatEdit(model, await formatBosScriptSource(model.getValue()))
    }));
    if (typeof monaco.languages.registerDocumentRangeFormattingEditProvider === "function") {
        track(monaco.languages.registerDocumentRangeFormattingEditProvider("bos-script", {
            provideDocumentRangeFormattingEdits: async (model, range) => [
                {
                    range,
                    text: await formatRangeText(model.getValueInRange(range))
                }
            ]
        }));
    }
    for (const language of ["typescript", "javascript"]) {
        const parser = language === "javascript" ? "babel" : "typescript";
        track(monaco.languages.registerDocumentFormattingEditProvider(language, {
            provideDocumentFormattingEdits: async (model) => fullFormatEdit(model, await formatTypeScriptSource(model.getValue(), parser))
        }));
        if (typeof monaco.languages.registerDocumentRangeFormattingEditProvider === "function") {
            track(monaco.languages.registerDocumentRangeFormattingEditProvider(language, {
                provideDocumentRangeFormattingEdits: async (model, range) => [
                    {
                        range,
                        text: await formatRangeText(model.getValueInRange(range), parser)
                    }
                ]
            }));
        }
    }

    // 8. Code Action Provider (Quick Fixes for Compiler Diagnostics)
    track(monaco.languages.registerCodeActionProvider("bos-script", {
        provideCodeActions: (model, _range, context) => {
            const actions = [];
            for (const marker of context.markers || []) {
                const msg = marker.message || "";
                const code = marker.code || "";

                // Quick Fix 1: Missing primaryKey (BOS2002)
                if (code === "BOS2002" || msg.includes("primaryKey")) {
                    const insertLine = Math.min(model.getLineCount(), marker.startLineNumber + 1);
                    actions.push({
                        title: "Add 'id: UUID notNull' and 'primaryKey(id)'",
                        diagnostics: [marker],
                        kind: "quickfix",
                        isPreferred: true,
                        edit: {
                            edits: [
                                {
                                    resource: model.uri,
                                    textEdit: {
                                        range: {
                                            startLineNumber: insertLine,
                                            startColumn: 1,
                                            endLineNumber: insertLine,
                                            endColumn: 1
                                        },
                                        text: "    id: UUID notNull;\n    primaryKey(id);\n"
                                    },
                                    versionId: model.getVersionId()
                                }
                            ]
                        }
                    });
                }

                // Quick Fix 2: Document table missing status field (BOS2005)
                if (code === "BOS2005" || (msg.includes("Document") && msg.includes("status"))) {
                    const insertLine = Math.min(model.getLineCount(), marker.startLineNumber + 1);
                    actions.push({
                        title: "Add 'status: String(30) default(\"Draft\");' field",
                        diagnostics: [marker],
                        kind: "quickfix",
                        isPreferred: true,
                        edit: {
                            edits: [
                                {
                                    resource: model.uri,
                                    textEdit: {
                                        range: {
                                            startLineNumber: insertLine,
                                            startColumn: 1,
                                            endLineNumber: insertLine,
                                            endColumn: 1
                                        },
                                        text: "    status: String(30) default(\"Draft\");\n"
                                    },
                                    versionId: model.getVersionId()
                                }
                            ]
                        }
                    });
                }

                // Quick Fix 3: Unknown field typo (BOS2014) -> replace with suggested column from hint
                if (code === "BOS2014" || msg.includes("does not exist on table")) {
                    const didYouMeanMatch = msg.match(/Did you mean `([A-Za-z_][A-Za-z0-9_]*)`\?/);
                    if (didYouMeanMatch) {
                        const suggestedCol = didYouMeanMatch[1];
                        actions.push({
                            title: `Replace with '${suggestedCol}'`,
                            diagnostics: [marker],
                            kind: "quickfix",
                            isPreferred: true,
                            edit: {
                                edits: [
                                    {
                                        resource: model.uri,
                                        textEdit: {
                                            range: {
                                                startLineNumber: marker.startLineNumber,
                                                startColumn: marker.startColumn,
                                                endLineNumber: marker.endLineNumber,
                                                endColumn: marker.endColumn
                                            },
                                            text: suggestedCol
                                        },
                                        versionId: model.getVersionId()
                                    }
                                ]
                            }
                        });
                    }
                }

                // Quick Fix 4: Missing semicolon
                if (msg.toLowerCase().includes("semicolon")) {
                    const targetLine = marker.startLineNumber;
                    const lineContent = model.getLineContent(targetLine);
                    const endCol = lineContent.length + 1;
                    actions.push({
                        title: "Insert missing semicolon ';'",
                        diagnostics: [marker],
                        kind: "quickfix",
                        isPreferred: true,
                        edit: {
                            edits: [
                                {
                                    resource: model.uri,
                                    textEdit: {
                                        range: {
                                            startLineNumber: targetLine,
                                            startColumn: endCol,
                                            endLineNumber: targetLine,
                                            endColumn: endCol
                                        },
                                        text: ";"
                                    },
                                    versionId: model.getVersionId()
                                }
                            ]
                        }
                    });
                }
            }
            return {
                actions,
                dispose: () => {}
            };
        }
    }));

    // 9. Folding Range Provider
    track(monaco.languages.registerFoldingRangeProvider("bos-script", {
        provideFoldingRanges: (model) => {
            const ranges = [];
            const stack = [];
            const lineCount = model.getLineCount();

            for (let i = 1; i <= lineCount; i++) {
                const text = model.getLineContent(i).trim();
                if (text.startsWith("//")) continue;
                for (let c = 0; c < text.length; c++) {
                    if (text[c] === "{") {
                        stack.push(i);
                    } else if (text[c] === "}" && stack.length > 0) {
                        const start = stack.pop();
                        if (i > start) {
                            ranges.push({
                                start,
                                end: i,
                                kind: monaco.languages.FoldingRangeKind.Region
                            });
                        }
                    }
                }
            }
            return ranges;
        }
    }));

    // 10. Definition Provider (F12 / Ctrl+Click Go-To-Definition for Local Symbols & Active DB Catalog Objects)
    if (typeof monaco.languages.registerDefinitionProvider === "function") {
        track(monaco.languages.registerDefinitionProvider("bos-script", {
            provideDefinition: (model, position) => {
                const word = model.getWordAtPosition(position);
                if (!word || !word.word) return null;
                const token = word.word;
                const docCtx = parseDocumentSymbolsAndContext(model.getValue());

                // 1. Check local meta-object or child symbol in the current buffer
                for (const sym of docCtx.symbols) {
                    if (sym.name === token) {
                        return {
                            uri: model.uri,
                            range: {
                                startLineNumber: sym.line,
                                startColumn: 1,
                                endLineNumber: sym.line,
                                endColumn: model.getLineMaxColumn(sym.line)
                            }
                        };
                    }
                    for (const ch of sym.children || []) {
                        if (ch.name === token) {
                            return {
                                uri: model.uri,
                                range: {
                                    startLineNumber: ch.line,
                                    startColumn: 1,
                                    endLineNumber: ch.line,
                                    endColumn: model.getLineMaxColumn(ch.line)
                                }
                            };
                        }
                    }
                }

                // 2. Check active database catalog objects across all 11 collections
                const catalogTargets = [
                    ["table", liveWorkspaceCatalog.tables],
                    ["enum", liveWorkspaceCatalog.enums],
                    ["codeunit", liveWorkspaceCatalog.codeunits],
                    ["interface", liveWorkspaceCatalog.interfaces],
                    ["page", liveWorkspaceCatalog.pages],
                    ["view", liveWorkspaceCatalog.views],
                    ["query", liveWorkspaceCatalog.queries],
                    ["report", liveWorkspaceCatalog.reports],
                    ["statemachine", liveWorkspaceCatalog.statemachines],
                    ["permissionset", liveWorkspaceCatalog.permissionsets],
                    ["navmenu", liveWorkspaceCatalog.navmenus]
                ];
                for (const [objType, collectionMap] of catalogTargets) {
                    if (collectionMap instanceof Map && collectionMap.has(token)) {
                        if (openObjectCallback) openObjectCallback(token, "code", objType);
                        return {
                            uri: model.uri,
                            range: {
                                startLineNumber: position.lineNumber,
                                startColumn: word.startColumn,
                                endLineNumber: position.lineNumber,
                                endColumn: word.endColumn
                            }
                        };
                    }
                }

                return null;
            }
        }));
    }

    if (typeof monaco.languages.registerReferenceProvider === "function") {
        track(monaco.languages.registerReferenceProvider("bos-script", {
            provideReferences: async (model, position) => {
                const word = model.getWordAtPosition(position);
                if (!word?.word) return [];
                const res = await fetch("/api/v1/objects/lsp", {
                    method: "POST",
                    headers: { "Content-Type": "application/json" },
                    body: JSON.stringify({ source: model.getValue(), action: "references", line: position.lineNumber, column: position.column })
                });
                const data = await res.json().catch(() => ({}));
                return (data.locations || []).map((loc) => ({
                    uri: model.uri,
                    range: {
                        startLineNumber: loc.line,
                        startColumn: loc.column,
                        endLineNumber: loc.line,
                        endColumn: loc.column + word.word.length
                    }
                }));
            }
        }));
    }

    if (typeof monaco.languages.registerRenameProvider === "function") {
        track(monaco.languages.registerRenameProvider("bos-script", {
            provideRenameEdits: async (model, position, newName) => {
                const res = await fetch("/api/v1/objects/lsp", {
                    method: "POST",
                    headers: { "Content-Type": "application/json" },
                    body: JSON.stringify({ source: model.getValue(), action: "rename", line: position.lineNumber, column: position.column, new_name: newName })
                });
                const data = await res.json().catch(() => ({}));
                if (!res.ok || !data.source) {
                    return { edits: [], rejectReason: data.message || "Rename failed" };
                }
                return {
                    edits: [{
                        resource: model.uri,
                        text: data.source,
                        range: model.getFullModelRange()
                    }]
                };
            }
        }));
    }
}

export { formatBosScriptSource, formatRangeText, formatTypeScriptSource } from "./bosPrettier.js";
