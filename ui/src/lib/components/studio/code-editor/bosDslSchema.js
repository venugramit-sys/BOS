/**
 * Canonical BOS DSL Schema Store & Offline Fallback Mirror of `bosc_ir::dsl_schema()`.
 * Synced dynamically from `GET /api/meta/dsl-schema` by `monacoLspProvider.js`.
 */

const opt = (value, label = null, description = null) => ({ value, label, description });
const opts = (arr) => arr.map((v) => opt(v));
const prop = (name, valueType, description, extra = {}) => ({
    name,
    aliases: extra.aliases || [],
    valueType,
    enumRef: extra.enumRef || null,
    options: extra.options || [],
    description,
    appliesToKinds: extra.appliesToKinds || [],
    quoted: extra.quoted ?? ["string", "icon", "dimension", "spacing"].includes(valueType),
    customize: Boolean(extra.customize)
});
const enumProp = (name, enumRef, description, quoted = false, extra = {}) =>
    prop(name, "enum", description, { ...extra, enumRef, quoted });

const FALLBACK_ENUMS = {
    pageTypes: opts([
        "Card", "List", "Document", "ListPart", "CardPart", "Worksheet",
        "StandardDialog", "ConfirmationDialog", "NavigatePage", "RoleCenter",
        "Api", "Board", "Timeline", "Custom"
    ]),
    tableTypes: [
        opt("Normal", "Master / Standard Table"),
        opt("Document", "Document Header / Lines"),
        opt("Ledger", "Immutable Ledger Entry"),
        opt("Temporal", "Temporal"),
        opt("Temporary", "Temporary"),
        opt("Virtual", "Virtual"),
        opt("Setup", "Setup / Single-Record Configuration")
    ],
    dataClassifications: [
        opt("CustomerContent", "Customer Content"),
        opt("EUII", "EUII (End-User Identifiable / PII)"),
        opt("EUPI", "EUPI (Pseudonymous Identifiers)"),
        opt("OII", "OII (Organization Identifiable)"),
        opt("AccountData", "Account Data"),
        opt("SystemMetadata", "System Metadata"),
        opt("ToBeClassified", "To Be Classified")
    ],
    onDeleteActions: [
        opt("restrict", null, "Prevent delete when child references exist (RESTRICT)"),
        opt("cascade", null, "Cascade delete to child rows (CASCADE)"),
        opt("setNull", null, "Set nullable FK column to NULL on parent delete (SET NULL)"),
        opt("noAction", null, "Defer referential check until end of statement (NO ACTION)")
    ],
    fieldControls: opts([
        "text", "textArea", "number", "checkbox", "switch", "date", "dateTime",
        "time", "select", "lookup", "masked", "email", "phone", "url",
        "color", "json", "image", "readOnly"
    ]),
    colorTokens: opts([
        "surface", "surfaceMuted", "primary", "secondary", "accent", "neutral",
        "info", "favorable", "unfavorable", "attention", "ambiguous", "subordinate", "strong"
    ]),
    radius: opts(["none", "sm", "md", "lg", "full"]),
    shadow: opts(["none", "sm", "md", "lg"]),
    density: opts(["compact", "comfortable", "spacious"]),
    emphasis: opts([
        "Standard", "StandardAccent", "Strong", "StrongAccent", "Attention",
        "AttentionAccent", "Favorable", "Unfavorable", "Ambiguous", "Subordinate"
    ]),
    breakpoints: opts(["xs", "sm", "md", "lg", "xl"]),
    importance: opts(["Promoted", "Standard", "Additional"]),
    actionAreas: opts(["Processing", "Navigation", "Reporting", "Creation", "Promoted"]),
    extendedDatatypes: opts(["Email", "Phone", "Url", "Masked", "Ratio", "Barcode", "Person", "Color"]),
    openModes: opts(["View", "Edit", "Create"]),
    actionSelections: opts(["none", "single", "multiple"]),
    layoutAreas: [
        opt("Content", null, "Primary page body region"),
        opt("FactBoxes", null, "Right sidebar contextual insights / FactBoxes"),
        opt("RoleCenter", null, "Workspace / dashboard area")
    ],
    usageCategories: opts(["Lists", "Tasks", "Documents", "ReportsAndAnalysis", "Administration", "History", "None"]),
    sourceKinds: opts(["table", "view", "query"]),
    labelPositions: opts(["top", "left", "right", "none"]),
    flexGaps: opts(["sm", "md", "lg", "none"]),
    sizes: opts(["sm", "md", "lg", "xl"]),
    iconSizes: opts(["xs", "sm", "md", "lg", "xl", "2xl"]),
    fontSizes: opts(["xs", "sm", "base", "md", "lg", "xl", "2xl", "3xl"]),
    fontWeights: opts(["normal", "medium", "semibold", "bold", "100", "200", "300", "400", "500", "600", "700", "800", "900"]),
    textAligns: opts(["left", "center", "right", "justify"]),
    textTransforms: opts(["none", "uppercase", "lowercase", "capitalize"]),
    textDecorations: opts(["none", "underline", "line-through"]),
    borderStyles: opts(["solid", "dashed", "dotted", "double", "none", "hidden"]),
    overflows: opts(["visible", "hidden", "auto", "scroll", "clip"]),
    displays: opts(["block", "flex", "grid", "inline", "inline-block", "inline-flex", "none"]),
    justifyContents: opts(["start", "center", "end", "between", "around", "evenly"]),
    alignItems: opts(["start", "center", "end", "stretch", "baseline"]),
    flexDirections: opts(["row", "column", "row-reverse", "column-reverse"]),
    flexWraps: opts(["wrap", "nowrap"]),
    stateBadges: opts(["neutral", "info", "success", "warning", "danger"]),
    permissionFlags: opts(["R", "RI", "RIM", "RIMD", "RM", "RD", "I", "M", "D"]),
    aggregations: opts(["sum", "average", "count", "min", "max", "lookup", "exist"]),
    sortDirections: opts(["asc", "desc"]),
    booleans: opts(["true", "false"]),
    reportDataSourceTypes: opts(["table", "query", "view", "codeunit", "virtual"]),
    reportLayoutTypes: opts(["BosLayout", "WordTemplate", "ExcelTemplate", "AutoLayout"]),
    reportBandTypes: opts([
        "ReportHeader", "PageHeader", "TransHeader", "GroupHeader", "Detail",
        "ChildBand", "GroupFooter", "TransFooter", "ReportSummary", "PageFooter", "Watermark"
    ]),
    reportControlKinds: opts([
        "textbox", "tablix", "image", "barcode", "chart", "line", "box", "pagebreak", "subreport", "checkbox"
    ]),
    reportAggregates: opts(["Sum", "Count", "CountDistinct", "Avg", "Min", "Max", "RunningSum"]),
    reportPreviewModes: opts(["Normal", "PrintLayout"]),
    reportUsageCategories: opts(["ReportsAndAnalysis", "Documents", "Administration", "Tasks", "None"]),
    navTargetTypes: opts(["page", "codeunit", "script", "action"]),
    navBadgeTypes: opts(["static", "field", "codeunit", "script"])
};

const BASE_LAYOUT_CONTROLS = [
    "area", "group", "grid", "fixed", "field", "label", "image", "spacer", "divider",
    "tabs", "tab", "flex", "split", "card", "container", "section", "header", "footer",
    "nav", "aside", "article", "usercontrol", "action"
];

const FALLBACK_PAGE_ALLOWED = {
    Card: [...BASE_LAYOUT_CONTROLS, "part", "systempart"],
    List: [...BASE_LAYOUT_CONTROLS, "repeater", "part", "systempart"],
    Document: [...BASE_LAYOUT_CONTROLS, "repeater", "part", "systempart"],
    ListPart: [...BASE_LAYOUT_CONTROLS, "repeater"],
    CardPart: [...BASE_LAYOUT_CONTROLS, "part", "systempart", "cuegroup", "cue"],
    Worksheet: [...BASE_LAYOUT_CONTROLS, "repeater", "part", "systempart"],
    StandardDialog: [...BASE_LAYOUT_CONTROLS, "part", "systempart"],
    ConfirmationDialog: [...BASE_LAYOUT_CONTROLS, "part", "systempart"],
    NavigatePage: [...BASE_LAYOUT_CONTROLS, "repeater", "wizardstep", "part", "systempart"],
    RoleCenter: [...BASE_LAYOUT_CONTROLS, "part", "systempart", "cuegroup", "cue", "headline"],
    Api: [...BASE_LAYOUT_CONTROLS, "repeater", "part", "systempart"],
    Board: [...BASE_LAYOUT_CONTROLS, "repeater", "part", "systempart"],
    Timeline: [...BASE_LAYOUT_CONTROLS, "repeater", "part", "systempart"],
    Custom: [...BASE_LAYOUT_CONTROLS, "repeater", "part", "systempart", "cuegroup", "cue", "headline", "wizardstep"]
};

const STYLE_PROPERTIES = [
    prop("theme", "string", "Named theme preset identifier", { customize: true }),
    enumProp("background", "colorTokens", "Background color token or #rrggbb hex", false, { aliases: ["backgroundColor", "bg"], customize: true }),
    enumProp("textColor", "colorTokens", "Foreground text color token or #rrggbb hex", false, { aliases: ["color", "foreground"], customize: true }),
    enumProp("borderColor", "colorTokens", "Border color token or #rrggbb hex", false, { aliases: ["border"], customize: true }),
    prop("borderWidth", "int", "Border width in pixels (0..8)", { options: ["0", "1", "2", "4"], customize: true }),
    enumProp("borderStyle", "borderStyles", "CSS border line style", false, { customize: true }),
    enumProp("radius", "radius", "Corner radius token", false, { aliases: ["borderRadius", "rounded"], customize: true }),
    enumProp("shadow", "shadow", "Elevation shadow token", false, { aliases: ["elevation"], customize: true }),
    enumProp("density", "density", "Internal spacing density token", false, { customize: true }),
    prop("padding", "spacing", "Padding spacing (density token or CSS spacing e.g. 12px 16px)", { customize: true }),
    prop("margin", "spacing", "Outer margin spacing (e.g. 0, 16px, 8px 16px)", { customize: true }),
    prop("gap", "dimension", "Flex or grid gap dimension (e.g. 8px, 1rem)", { customize: true }),
    enumProp("emphasis", "emphasis", "NAV/BC emphasis style (color + weight)", false, { aliases: ["style"], customize: true }),
    prop("icon", "icon", "Lucide icon name in kebab-case", { aliases: ["image"], customize: true }),
    enumProp("iconSize", "iconSizes", "Icon size token or dimension", false, { customize: true }),
    enumProp("iconColor", "colorTokens", "Icon foreground color token or #rrggbb hex", false, { customize: true }),
    enumProp("iconBackground", "colorTokens", "Icon badge background color token or #rrggbb hex", false, { aliases: ["iconBg"], customize: true }),
    enumProp("iconRadius", "radius", "Icon container corner radius", false, { customize: true }),
    enumProp("fontSize", "fontSizes", "Typography size token or dimension", false, { aliases: ["textSize", "size"], customize: true }),
    enumProp("fontWeight", "fontWeights", "Typography font weight", false, { aliases: ["weight"], customize: true }),
    enumProp("textAlign", "textAligns", "Text alignment", false, { aliases: ["align"], customize: true }),
    prop("letterSpacing", "dimension", "Letter spacing (e.g. -0.5px, 0px, normal)", { aliases: ["charSpace"], customize: true }),
    prop("lineHeight", "dimension", "Line height (e.g. 1.2, 1.5, 24px, normal)", { customize: true }),
    enumProp("textTransform", "textTransforms", "Text case transformation", false, { aliases: ["transform"], customize: true }),
    enumProp("textDecoration", "textDecorations", "Text decoration line", false, { aliases: ["decoration"], customize: true }),
    prop("width", "dimension", "Explicit CSS width (e.g. 100%, 320px, auto)", { aliases: ["w"], customize: true }),
    prop("maxWidth", "dimension", "Maximum width (e.g. 40rem, 640px, 100%)", { aliases: ["maxW"], customize: true }),
    prop("minWidth", "dimension", "Minimum width (e.g. 0, 280px)", { aliases: ["minW"], customize: true }),
    prop("height", "dimension", "Explicit CSS height (e.g. auto, 100%, 300px)", { aliases: ["h"], customize: true }),
    prop("minHeight", "dimension", "Minimum height (e.g. 6rem, 200px)", { aliases: ["minH"], customize: true }),
    prop("maxHeight", "dimension", "Maximum height (e.g. 500px, 80vh)", { aliases: ["maxH"], customize: true }),
    prop("opacity", "string", "Opacity between 0.0 and 1.0", { options: ["1", "0.9", "0.75", "0.5", "0"], customize: true }),
    enumProp("overflow", "overflows", "CSS overflow behavior", false, { customize: true }),
    enumProp("display", "displays", "CSS display layout mode", false, { customize: true }),
    enumProp("justifyContent", "justifyContents", "Flex/grid main-axis justification", false, { aliases: ["justify"], customize: true }),
    enumProp("alignItems", "alignItems", "Flex/grid cross-axis alignment", false, { customize: true }),
    enumProp("flexDirection", "flexDirections", "Flex container direction", false, { aliases: ["direction"], customize: true }),
    enumProp("flexWrap", "flexWraps", "Flex line wrapping", false, { aliases: ["wrap"], customize: true })
];

const RESPONSIVE_PROPERTIES = [
    prop("xs", "span", "12-column span at extra-small viewport (1..12)", { options: ["12", "6", "4", "3"], customize: true }),
    prop("sm", "span", "12-column span at small viewport (1..12)", { options: ["12", "6", "4", "3"], customize: true }),
    prop("md", "span", "12-column span at medium viewport (1..12)", { options: ["12", "6", "4", "3"], customize: true }),
    prop("lg", "span", "12-column span at large viewport (1..12)", { options: ["12", "6", "4", "3"], customize: true }),
    prop("xl", "span", "12-column span at extra-large viewport (1..12)", { options: ["12", "6", "4", "3"], customize: true }),
    enumProp("hideBelow", "breakpoints", "Hide control below this breakpoint", false, { customize: true }),
    enumProp("importance", "importance", "NAV field importance (Promoted/Standard/Additional)", false, { customize: true }),
    prop("colSpan", "span", "Default medium-breakpoint column span (1..12)", { aliases: ["columnSpan", "span"], options: ["12", "6", "4", "3"], customize: true })
];

const CONTROL_PROPERTIES = [
    prop("caption", "string", "Display label for this control", { aliases: ["label"], customize: true }),
    prop("icon", "icon", "Lucide icon for this field, group, part, cue, or action", { appliesToKinds: ["field", "group", "part", "action", "actionref", "cue"], customize: true }),
    prop("tooltip", "string", "Hover tooltip text", { aliases: ["toolTip"], customize: true }),
    prop("visible", "bool", "Static boolean or dynamic expression controlling visibility", { customize: true }),
    enumProp("importance", "importance", "NAV FastTab visibility priority", false, { appliesToKinds: ["field"], customize: true }),
    prop("editable", "bool", "Static boolean or expression controlling editability", { appliesToKinds: ["field"] }),
    prop("enabled", "bool", "Static boolean or expression enabling interaction"),
    prop("readonly", "bool", "Shorthand for editable = false", { aliases: ["readOnly"], appliesToKinds: ["field"] }),
    prop("hidden", "bool", "Shorthand for visible = false"),
    prop("required", "bool", "Mark field input as mandatory", { aliases: ["showMandatory", "notBlank"], appliesToKinds: ["field"] }),
    enumProp("control", "fieldControls", "Explicit UI widget override for a field", false, { appliesToKinds: ["field"] }),
    enumProp("extendedDatatype", "extendedDatatypes", "Semantic input formatting (Email, Phone, Url, Masked, ...)", false, { appliesToKinds: ["field"] }),
    prop("decimalPlaces", "string", "Decimal precision range e.g. \"2:5\"", { appliesToKinds: ["field"] }),
    prop("numberFormat", "string", "Custom number display format string", { appliesToKinds: ["field"] }),
    prop("blankZero", "bool", "Render zero numeric values as blank", { appliesToKinds: ["field"] }),
    prop("multiline", "bool", "Render text input as multi-line textarea", { aliases: ["multiLine"], appliesToKinds: ["field"] }),
    prop("placeholder", "string", "Input placeholder hint", { appliesToKinds: ["field"] }),
    prop("lookup", "bool", "Enable/disable foreign-key lookup dropdown", { appliesToKinds: ["field"] }),
    prop("lookupPageId", "page", "Page opened for record lookup", { aliases: ["lookupPage"], appliesToKinds: ["field"], quoted: false }),
    prop("drillDown", "bool", "Enable/disable FlowField drill-down link", { appliesToKinds: ["field"] }),
    prop("drillDownPageId", "page", "Page opened on FlowField/Cue drill-down", { aliases: ["drillDownPage"], appliesToKinds: ["field", "cue"], quoted: false }),
    prop("assistEdit", "bool", "Show assist-edit trigger button on input", { appliesToKinds: ["field"] }),
    prop("quickEntry", "bool", "Include field in Enter-key quick-entry tab order", { appliesToKinds: ["field"] }),
    prop("instructionalText", "string", "Helper text displayed on empty containers or fields"),
    prop("showWhen", "expr", "Client visibility expression", { aliases: ["visibleWhen"], quoted: false }),
    prop("enableWhen", "expr", "Client enabled expression", { aliases: ["enabledWhen"], quoted: false }),
    prop("editableWhen", "expr", "Client editable expression", { appliesToKinds: ["field"], quoted: false }),
    prop("styleExpr", "expr", "Runtime Emphasis expression", { aliases: ["styleWhen"], quoted: false }),
    prop("cols", "int", "Number of grid columns", { appliesToKinds: ["grid", "fixed", "group"], options: ["1", "2", "3", "4"] }),
    prop("ratio", "string", "Split pane ratio e.g. \"1:2\"", { appliesToKinds: ["split"] }),
    enumProp("gap", "flexGaps", "Flex spacing gap token", false, { appliesToKinds: ["flex", "grid"] }),
    prop("src", "string", "Image source URL or field binding", { appliesToKinds: ["image"] }),
    enumProp("size", "sizes", "Image or spacer size token", false, { appliesToKinds: ["image", "spacer"] }),
    prop("updatePropagation", "bool", "Propagate part changes to refresh parent page", { appliesToKinds: ["part"] }),
    prop("subPage", "page", "Target sub-page or FactBox page name", { aliases: ["pagePart", "page"], appliesToKinds: ["part"], quoted: false }),
    prop("showCaption", "bool", "Display or hide group/field caption"),
    enumProp("labelPosition", "labelPositions", "Field label placement", false, { appliesToKinds: ["field", "label"], customize: true }),
    enumProp("hideBelow", "breakpoints", "Hide below responsive breakpoint", false, { customize: true }),
    prop("colSpan", "span", "Grid column span (1..12)", { aliases: ["columnSpan", "span"], options: ["12", "6", "4", "3"], customize: true })
];

const ACTION_PROPERTIES = [
    prop("caption", "string", "Button or menu item caption", { aliases: ["label"] }),
    prop("icon", "icon", "Lucide icon name", { aliases: ["image"] }),
    prop("tooltip", "string", "Action hover tooltip", { aliases: ["toolTip"] }),
    prop("primary", "bool", "Highlight as primary / QuickEntry default action", { aliases: ["promoted", "promotedIsBig", "promotes"] }),
    prop("promotedOnly", "bool", "Show only in the Promoted ribbon bar"),
    prop("promotedCategory", "string", "Promoted action group category"),
    prop("isDefault", "bool", "Default Enter-key dialog action"),
    prop("inFooterBar", "bool", "Place action in dialog footer bar (true/false)"),
    prop("ellipsis", "bool", "Append '...' to indicate modal/confirmation"),
    prop("shortcut", "string", "Keyboard shortcut e.g. \"Ctrl+Enter\"", { aliases: ["shortcutKey"] }),
    prop("confirm", "string", "Confirmation prompt shown before running action", { aliases: ["confirmationMessage"] }),
    prop("visible", "bool", "Static boolean or visibility expression"),
    prop("enabled", "bool", "Static boolean or enabled expression"),
    prop("showWhen", "expr", "Client visibility expression", { aliases: ["visibleWhen"], quoted: false }),
    prop("enableWhen", "expr", "Client enabled expression", { aliases: ["enabledWhen"], quoted: false }),
    enumProp("selection", "actionSelections", "Required row selection cardinality (none, single, multiple)", false),
    enumProp("area", "actionAreas", "Ribbon action area", false),
    prop("group", "string", "Action group name", { quoted: false }),
    prop("openPage", "page", "Page opened when this action is triggered", { aliases: ["runPage", "runPageId"], quoted: false }),
    enumProp("runPageMode", "openModes", "Mode used when opening target page (View, Edit, Create)", false, { aliases: ["openMode"] }),
    prop("runCodeunit", "codeunit", "Codeunit invoked by this action", { aliases: ["run", "runObject"], quoted: false })
];

const PAGE_PROPERTIES_BASE = [
    enumProp("pageType", "pageTypes", "Page archetype (Card, List, Document, Worksheet, ...)", false, { aliases: ["page_type", "layout"] }),
    prop("sourceTable", "table", "Primary source table bound to this page", { aliases: ["source_table", "source"], quoted: false }),
    enumProp("sourceKind", "sourceKinds", "Backing source kind (table, view, query)", true),
    prop("caption", "string", "Display title of the page", { aliases: ["label"], customize: true }),
    prop("icon", "icon", "Lucide icon displayed in navigation and page tabs", { aliases: ["image"], customize: true }),
    prop("aboutTitle", "string", "Teaching/callout title shown on the page header", { customize: true }),
    prop("cardPageId", "page", "Card page opened when activating a row on a Worksheet or List page", { aliases: ["cardPage", "cardPageID"], quoted: false }),
    prop("dataCaptionFields", "table_field_list", "Comma-separated or array fields shown as the record title", { quoted: false }),
    prop("editable", "bool", "Whether fields on the page are editable by default"),
    prop("insertAllowed", "bool", "Allow creating new records from this page"),
    prop("modifyAllowed", "bool", "Allow modifying existing records from this page"),
    prop("deleteAllowed", "bool", "Allow deleting records from this page"),
    prop("showFilter", "bool", "Show the filter bar on list-like pages"),
    prop("delayedInsert", "bool", "Defer SQL insert until the user leaves the row"),
    prop("refreshOnActivate", "bool", "Re-fetch page data when focus returns to the tab"),
    prop("publicAccess", "bool", "Allow unauthenticated access to this page (login or public portal pages)", { aliases: ["public_access"] }),
    prop("showHeader", "bool", "Show or hide the default page header", { aliases: ["show_header"] }),
    prop("multipleNewLines", "bool", "Allow inserting multiple blank rows in worksheet/subform grids"),
    prop("autoSplitKey", "bool", "Auto-increment line_no keys between existing rows"),
    prop("showFooter", "bool", "Show or hide default Cancel/OK footer buttons on dialog pages"),
    enumProp("usageCategory", "usageCategories", "Navigation / search category for this page", true),
    prop("instructionalText", "string", "Helper instructions displayed to the user")
];

const PAGE_PROPERTIES_EXT = [
    prop("caption", "string", "Override base page caption", { aliases: ["label"], customize: true }),
    prop("icon", "icon", "Override page icon", { aliases: ["image"], customize: true }),
    prop("isCustomization", "bool", "Marks extension as a tenant customization layer", { aliases: ["customization"] }),
    prop("scope", "string", "Customization visibility scope")
];

const ALL_LAYOUT_CHILDREN = [
    "area", "group", "grid", "fixed", "repeater", "part", "systempart", "field",
    "label", "image", "spacer", "divider", "cuegroup", "cue", "headline", "usercontrol",
    "tabs", "tab", "flex", "split", "card", "wizardstep", "container", "section",
    "header", "footer", "nav", "aside", "article", "action",
    "addFirst", "addLast", "addBefore", "addAfter", "modify", "moveFirst", "moveLast",
    "moveBefore", "moveAfter", "replace", "hide", "wrap"
];

const PAGE_TRIGGERS = [
    { name: "onOpenPage", signature: "onOpenPage(ctx) { ... }", description: "Runs when the page initializes" },
    { name: "onAfterGetRecord", signature: "onAfterGetRecord(rec, ctx) { ... }", description: "Runs after loading a record into the page" },
    { name: "onNewRecord", signature: "onNewRecord(rec, ctx) { ... }", description: "Runs when initializing a new blank record" },
    { name: "onInsertRecord", signature: "onInsertRecord(rec, ctx) { ... }", description: "Runs before saving a newly created record" },
    { name: "onModifyRecord", signature: "onModifyRecord(rec, xRec, ctx) { ... }", description: "Runs before saving edits from the page" },
    { name: "onDeleteRecord", signature: "onDeleteRecord(rec, ctx) { ... }", description: "Runs before deleting a record from the page" },
    { name: "onClosePage", signature: "onClosePage(ctx) { ... }", description: "Runs when closing the page" }
];

function makePageBlocks(isExt) {
    const blocks = [
        { kind: "layout", aliases: [], description: "Visual hierarchy of areas, groups, repeaters, parts, and fields", syntax: "layout {\n    area(Content) {\n        $0\n    }\n}", argSpecs: [], properties: [], childBlocks: ALL_LAYOUT_CONTROLS(), triggers: [], isProcedural: false },
        { kind: "area", aliases: ["region", "regions"], description: "Top-level layout or action bar area", syntax: "area(${1|Content,FactBoxes,RoleCenter|}) {\n    $0\n}", argSpecs: [{ name: "name", valueType: "enum", enumRef: "layoutAreas", required: true }], properties: [], childBlocks: ALL_LAYOUT_CHILDREN, triggers: [], isProcedural: false },
        { kind: "group", aliases: ["fasttab", "accordion", "panel", "section"], description: "Collapsible FastTab or grouped card section", syntax: "group(${1:General}) {\n    caption = \"${2:General}\";\n    $0\n}", argSpecs: [{ name: "name", valueType: "ident", required: true }], properties: CONTROL_PROPERTIES, childBlocks: ALL_LAYOUT_CHILDREN, triggers: [], isProcedural: false },
        { kind: "repeater", aliases: ["lines", "kanban"], description: "Multi-record data grid", syntax: "repeater(${1:Lines}) {\n    $0\n}", argSpecs: [{ name: "name", valueType: "ident", required: true }], properties: CONTROL_PROPERTIES, childBlocks: ["field", "action", "style", "responsive"], triggers: [], isProcedural: false },
        {
            kind: "field",
            aliases: [],
            description: "Data-bound input or column referencing a sourceTable field or page variable",
            syntax: "field(${1:fieldName}) {\n    caption = \"${2:Label}\";\n}",
            argSpecs: [{ name: "source", valueType: "source_field", required: true }],
            properties: CONTROL_PROPERTIES,
            childBlocks: ["style", "responsive"],
            triggers: [
                { name: "onValidate", signature: "onValidate(rec, ctx) { ... }", description: "Server-side field validation trigger" },
                { name: "onLookup", signature: "onLookup(rec, ctx) { ... }", description: "Custom lookup handler" },
                { name: "onDrillDown", signature: "onDrillDown(rec, ctx) { ... }", description: "Custom drill-down handler" },
                { name: "onAssistEdit", signature: "onAssistEdit(rec, ctx) { ... }", description: "Assist-edit button trigger" }
            ],
            isProcedural: false
        },
        { kind: "part", aliases: ["factbox", "subform"], description: "Embeds a ListPart or CardPart page with subPageLink filtering", syntax: "part(${1:Lines}, ${2:TargetPart}) {\n    subPageLink {\n        ${3:parent_id} = rec.${4:id};\n    }\n}", argSpecs: [{ name: "name", valueType: "ident", required: true }, { name: "targetPage", valueType: "page", required: true }], properties: CONTROL_PROPERTIES, childBlocks: ["link", "subPageLink", "style", "responsive"], triggers: [], isProcedural: false },
        { kind: "actions", aliases: ["commands"], description: "Page toolbar, promoted actions, and dialog footer commands", syntax: "actions {\n    area(Processing) {\n        $0\n    }\n}", argSpecs: [], properties: [], childBlocks: ["area", "group", "action", "actionref", "separator", "addFirst", "addLast", "addBefore", "addAfter", "modify", "hide", "moveBefore", "moveAfter"], triggers: [], isProcedural: false },
        { kind: "action", aliases: ["command"], description: "Executable toolbar or dialog button", syntax: "action(${1:ActionName}) {\n    caption = \"${2:Run}\";\n    onAction(rec, ctx) {\n        $0\n    }\n}", argSpecs: [{ name: "name", valueType: "ident", required: true }], properties: ACTION_PROPERTIES, childBlocks: ["style", "runPageLink", "link"], triggers: [{ name: "onAction", signature: "onAction(rec, ctx) { ... }", description: "Executed when the user invokes the action" }], isProcedural: false },
        { kind: "actionref", aliases: [], description: "Promoted reference pointing to an action declared in Processing/Navigation", syntax: "actionref(${1:ActionName_Promoted}; ${2:ActionName}) {}", argSpecs: [{ name: "name", valueType: "ident", required: true }, { name: "targetAction", valueType: "action_name", required: true }], properties: ACTION_PROPERTIES, childBlocks: ["style"], triggers: [], isProcedural: false },
        { kind: "views", aliases: [], description: "Saved filter and sort presets for list pages", syntax: "views {\n    view(${1:Active}) {\n        caption = \"${2:Active}\";\n    }\n}", argSpecs: [], properties: [], childBlocks: ["view"], triggers: [], isProcedural: false },
        { kind: "view", aliases: [], description: "Named list view preset", syntax: "view(${1:ViewName}) {\n    caption = \"${2:View}\";\n}", argSpecs: [{ name: "name", valueType: "ident", required: true }], properties: [prop("caption", "string", "Tab label for this view", { aliases: ["label"] }), prop("where", "expr", "Filter expression for this view", { aliases: ["filter"], quoted: false }), prop("sort", "string", "Sort order expression", { aliases: ["orderBy"] }), prop("default", "bool", "Set as initial active view")], childBlocks: [], triggers: [], isProcedural: false },
        { kind: "variables", aliases: ["vars", "var"], description: "Page-level variables bindable via field(varName) and ctx.page.variables", syntax: "variables {\n    ${1:filterCode}: String(50);\n}", argSpecs: [], properties: [], childBlocks: [], triggers: [], isProcedural: false },
        { kind: "triggers", aliases: [], description: "Container for page lifecycle triggers", syntax: "triggers {\n    onOpenPage(ctx) {\n        $0\n    }\n}", argSpecs: [], properties: [], childBlocks: [], triggers: PAGE_TRIGGERS, isProcedural: false },
        { kind: "style", aliases: [], description: "Validated design-token style overrides", syntax: "style {\n    $0\n}", argSpecs: [], properties: STYLE_PROPERTIES, childBlocks: [], triggers: [], isProcedural: false },
        { kind: "responsive", aliases: [], description: "Responsive 12-column spans and breakpoint visibility", syntax: "responsive {\n    $0\n}", argSpecs: [], properties: RESPONSIVE_PROPERTIES, childBlocks: [], triggers: [], isProcedural: false },
        { kind: "link", aliases: ["subPageLink", "runPageLink"], description: "Bind child page fields to parent record expressions", syntax: "subPageLink {\n    ${1:parent_id} = rec.${2:id};\n}", argSpecs: [], properties: [], childBlocks: [], triggers: [], isProcedural: false }
    ];
    for (const kind of [
        "grid", "fixed", "flex", "split", "tabs", "tab", "card", "wizardstep", "container",
        "header", "footer", "nav", "aside", "article", "cuegroup", "cue", "headline",
        "systempart", "label", "image", "spacer", "divider", "separator"
    ]) {
        blocks.push({ kind, aliases: [], description: `Page control block \`${kind}\``, syntax: `${kind}(\${1:Name}) {\n    $0\n}`, argSpecs: [{ name: "name", valueType: "ident", required: false }], properties: CONTROL_PROPERTIES, childBlocks: ALL_LAYOUT_CHILDREN, triggers: [], isProcedural: false });
    }
    blocks.push({
        kind: "usercontrol",
        aliases: [],
        description: "Embeds a built-in interactive control (`PasskeyTrigger`, `OtpCodeInput`, `OidcProviderList`, `NumericPinPad`, `BrandHeroIllustration`)",
        syntax: "usercontrol(${1|PasskeyTrigger,OtpCodeInput,OidcProviderList,NumericPinPad,BrandHeroIllustration|}) {\n    caption = \"${2:Interactive Control}\";\n}",
        argSpecs: [{ name: "control", valueType: "ident", required: true }],
        properties: CONTROL_PROPERTIES,
        childBlocks: ALL_LAYOUT_CHILDREN,
        triggers: [],
        isProcedural: false
    });
    const dirs = isExt
        ? ["addFirst", "addLast", "addBefore", "addAfter", "modify", "moveFirst", "moveLast", "moveBefore", "moveAfter", "replace", "hide", "wrap"]
        : ["modify", "hide"];
    for (const dir of dirs) {
        blocks.push({ kind: dir, aliases: [], description: `Extension directive \`${dir}(Target)\``, syntax: `${dir}(\${1:Target}) {\n    $0\n}`, argSpecs: [{ name: "anchor", valueType: "page_anchor", required: true }], properties: CONTROL_PROPERTIES, childBlocks: ALL_LAYOUT_CHILDREN, triggers: [], isProcedural: false });
    }
    return blocks;
}

function ALL_LAYOUT_CONTROLS() {
    return ALL_LAYOUT_CHILDREN;
}

const TABLE_PROPS = [
    enumProp("tableType", "tableTypes", "Physical table classification (Normal, Document, Ledger, Setup, ...)", false, { aliases: ["table_type"] }),
    prop("caption", "string", "Human-readable table title"),
    prop("extensible", "bool", "Allow tableextension objects from dependent packages"),
    prop("dataPerCompany", "bool", "Isolate rows per company_id (true) or share globally across tenant (false)", { aliases: ["data_per_company"] }),
    enumProp("dataClassification", "dataClassifications", "Default privacy/GDPR/DPDP data classification", false, { aliases: ["data_classification"] }),
    prop("auditTrail", "bool", "Enable automatic immutable audit log tracking", { aliases: ["audit_trail"] }),
    prop("ledger", "bool", "Enforce append-only ledger protection"),
    prop("renamedFrom", "string", "Previous table name for non-destructive rename migration"),
    enumProp("onDelete", "onDeleteActions", "Default referential delete behavior", false)
];

const TABLE_BLOCKS = [
    { kind: "primaryKey", aliases: [], description: "Declares single or composite primary key columns", syntax: "primaryKey(${1:id});", argSpecs: [{ name: "columns", valueType: "table_field", required: true }], properties: [], childBlocks: [], triggers: [], isProcedural: false },
    { kind: "key", aliases: [], description: "Declares a secondary B-Tree index", syntax: "key(${1:idx_name}, ${2:col1});", argSpecs: [{ name: "name", valueType: "ident", required: true }, { name: "columns", valueType: "table_field", required: true }], properties: [], childBlocks: [], triggers: [], isProcedural: false },
    { kind: "fieldgroup", aliases: ["fieldgroups"], description: "Defines DropDown or Brick field subsets for lookups and cards", syntax: "fieldgroup(${1|DropDown,Brick|}, ${2:code}, ${3:name});", argSpecs: [{ name: "groupName", valueType: "ident", required: true }, { name: "columns", valueType: "table_field", required: true }], properties: [], childBlocks: [], triggers: [], isProcedural: false }
];

const TABLE_TRIGGERS = [
    { name: "onInsert", signature: "onInsert(rec, ctx) { ... }", description: "Pre-insert lifecycle hook" },
    { name: "onModify", signature: "onModify(rec, xRec, ctx) { ... }", description: "Pre-update lifecycle hook" },
    { name: "onDelete", signature: "onDelete(rec, ctx) { ... }", description: "Pre-delete lifecycle hook" },
    { name: "onRename", signature: "onRename(rec, xRec, ctx) { ... }", description: "Pre-rename primary-key hook" },
    { name: "beforeInsert", signature: "beforeInsert(rec, ctx) { ... }", description: "Hook executed before insert" },
    { name: "afterInsert", signature: "afterInsert(rec, ctx) { ... }", description: "Hook executed after insert" },
    { name: "beforeModify", signature: "beforeModify(rec, xRec, ctx) { ... }", description: "Hook executed before modify" },
    { name: "afterModify", signature: "afterModify(rec, xRec, ctx) { ... }", description: "Hook executed after modify" },
    { name: "beforeDelete", signature: "beforeDelete(rec, ctx) { ... }", description: "Hook executed before delete" },
    { name: "afterDelete", signature: "afterDelete(rec, ctx) { ... }", description: "Hook executed after delete" }
];

const SM_BLOCKS = [
    {
        kind: "state",
        aliases: ["initial state"],
        description: "Declares a workflow state and record edit/delete locks",
        syntax: "state ${1:Released} {\n    caption = \"${2:Released}\";\n    allowModify = false;\n}",
        argSpecs: [{ name: "name", valueType: "ident", required: true }],
        properties: [
            prop("caption", "string", "Display label for this state"),
            enumProp("badge", "stateBadges", "Status badge color tone", true),
            prop("initial", "bool", "Mark this state as the initial workflow state"),
            prop("allowModify", "bool", "Allow record edits while in this state", { aliases: ["allow_modify"] }),
            prop("allowDelete", "bool", "Allow record deletion while in this state", { aliases: ["allow_delete"] })
        ],
        childBlocks: ["timeout"],
        triggers: [],
        isProcedural: false
    },
    {
        kind: "timeout",
        aliases: [],
        description: "Escalation SLA timeout while a record remains in this state",
        syntax: "timeout(\"${1:48h}\") {\n    escalateTo = \"${2:Escalated}\";\n}",
        argSpecs: [{ name: "duration", valueType: "string", required: true }],
        properties: [
            prop("escalateTo", "state", "Target state when timeout elapses", { quoted: true }),
            prop("action", "ident", "Action executed on timeout", { quoted: false })
        ],
        childBlocks: [],
        triggers: [],
        isProcedural: false
    },
    {
        kind: "transition",
        aliases: [],
        description: "Declares a guarded transition between workflow states",
        syntax: "transition ${1:release} from ${2:Draft} to ${3:Released} {\n    caption = \"${4:Release}\";\n}",
        argSpecs: [],
        properties: [
            prop("from", "state_list", "Source state or array of states [Draft, Open]", { quoted: false }),
            prop("to", "state", "Destination state", { quoted: false }),
            prop("caption", "string", "Action label for transition button"),
            prop("icon", "icon", "Lucide icon for transition button"),
            prop("roles", "string_list", "Allowed role codes e.g. [\"ADMIN\", \"MANAGER\"]", { quoted: false })
        ],
        childBlocks: ["guard", "onTransition", "effect", "params", "approvalMatrix"],
        triggers: [
            { name: "guard", signature: "guard(rec) { return true; }", description: "Boolean predicate allowing or blocking transition" },
            { name: "onTransition", signature: "onTransition(rec, ctx) { ... }", description: "Side effect executed inside transition transaction" },
            { name: "effect", signature: "effect(rec, ctx) { ... }", description: "Alias for onTransition side effect" }
        ],
        isProcedural: false
    },
    { kind: "guard", aliases: [], description: "Transition guard script", syntax: "guard(rec) {\n    return $0;\n}", argSpecs: [], properties: [], childBlocks: [], triggers: [], isProcedural: true },
    { kind: "onTransition", aliases: ["effect"], description: "Transition side-effect script", syntax: "onTransition(rec, ctx) {\n    $0\n}", argSpecs: [], properties: [], childBlocks: [], triggers: [], isProcedural: true },
    { kind: "params", aliases: [], description: "Typed input parameters collected when running the transition", syntax: "params {\n    ${1:reason}: String(200);\n}", argSpecs: [], properties: [], childBlocks: [], triggers: [], isProcedural: false },
    { kind: "approvalMatrix", aliases: [], description: "Tiered role-based approval routing", syntax: "approvalMatrix {\n    tier ${1:Tier1} {\n        condition = rec.amount > 0;\n        roles = [\"${2:MANAGER}\"];\n    }\n}", argSpecs: [], properties: [], childBlocks: ["tier"], triggers: [], isProcedural: false },
    { kind: "tier", aliases: [], description: "Single approval tier condition and required roles", syntax: "tier ${1:Level1} {\n    condition = true;\n    roles = [\"${2:MANAGER}\"];\n}", argSpecs: [{ name: "name", valueType: "ident", required: true }], properties: [prop("condition", "expr", "Condition activating this approval tier", { quoted: false }), prop("roles", "string_list", "Required approver role codes", { quoted: false })], childBlocks: [], triggers: [], isProcedural: false }
];

const REPORT_BAND_PROPS = [
    prop("name", "string", "Explicit band name"),
    prop("height", "dimension", "Band height in mm, cm, pt, or in"),
    prop("dataItem", "ident", "Bound DataItem name", { aliases: ["data_item"], quoted: false }),
    prop("groupOn", "expr", "Grouping expression", { aliases: ["group_on"], quoted: false }),
    prop("resetPageNumber", "bool", "Reset page counter at band boundary", { aliases: ["reset_page_number"] }),
    prop("printAtBottom", "bool", "Pin band to physical bottom of page", { aliases: ["print_at_bottom"] }),
    prop("keepTogether", "bool", "Prevent page breaks inside this band", { aliases: ["keep_together"] }),
    prop("repeatOnNewPage", "bool", "Repeat header band on continuation pages", { aliases: ["repeat_on_new_page"] }),
    prop("pageBreakBefore", "bool", "Insert page break before band", { aliases: ["page_break_before"] }),
    prop("pageBreakAfter", "bool", "Insert page break after band", { aliases: ["page_break_after"] }),
    prop("fillEmptySpaceWithLines", "bool", "Pad remaining space with blank grid lines", { aliases: ["fill_empty_space_with_lines"] }),
    prop("condition", "expr", "Conditional visibility expression", { quoted: false })
];

const REPORT_CTRL_PROPS = [
    prop("x", "dimension", "Horizontal position", { aliases: ["left"] }),
    prop("y", "dimension", "Vertical position", { aliases: ["top"] }),
    prop("width", "dimension", "Control width", { aliases: ["w"] }),
    prop("height", "dimension", "Control height", { aliases: ["h"] }),
    prop("sourceExpr", "expr", "Bound expression or field", { aliases: ["source_expr"], quoted: false }),
    prop("formatString", "string", "Display format pattern", { aliases: ["format_string", "format"] }),
    prop("canGrow", "bool", "Expand height to fit wrapped text", { aliases: ["can_grow"] }),
    prop("canShrink", "bool", "Collapse height when content is empty", { aliases: ["can_shrink"] }),
    prop("hideDuplicates", "bool", "Suppress repeated consecutive values", { aliases: ["hide_duplicates"] }),
    prop("barcodeFormat", "string", "Barcode symbology (QR, Code128, EAN13, DataMatrix)", { aliases: ["barcode_format"] }),
    prop("fontSize", "dimension", "Font size"),
    enumProp("fontWeight", "fontWeights", "Font weight", true),
    prop("fontStyle", "string", "Font style (normal, italic)"),
    prop("fontFamily", "string", "Font family name"),
    prop("color", "string", "Text color"),
    prop("backgroundColor", "string", "Background fill color"),
    prop("borderColor", "string", "Border color"),
    enumProp("textAlign", "textAligns", "Horizontal text alignment", true, { aliases: ["align"] })
];

const REPORT_BLOCKS = [
    { kind: "parameters", aliases: ["params"], description: "Report parameter declarations shown on the Request Page", syntax: "parameters {\n    ${1:startDate}: Date { caption = \"Start Date\"; };\n}", argSpecs: [], properties: [prop("caption", "string", "Parameter prompt label"), prop("default", "expr", "Default parameter value", { quoted: false }), prop("required", "bool", "Require parameter before running report"), prop("lookup", "table", "Lookup table for parameter selection", { aliases: ["lookupTable"], quoted: false })], childBlocks: [], triggers: [], isProcedural: false },
    { kind: "dataset", aliases: [], description: "Hierarchical report dataitems and data sources", syntax: "dataset {\n    dataitem(${1:Header}; ${2:Table}) {\n        $0\n    }\n}", argSpecs: [], properties: [], childBlocks: ["dataitem", "datasource"], triggers: [], isProcedural: false },
    {
        kind: "dataitem",
        aliases: [],
        description: "Table/query cursor iterating rows in the report dataset",
        syntax: "dataitem(${1:Lines}; ${2:Table}) {\n    column(${3:id}; ${4:id});\n}",
        argSpecs: [{ name: "name", valueType: "ident", required: true }, { name: "source", valueType: "table", required: true }],
        properties: [
            prop("requestFilterFields", "table_field_list", "Fields exposed on the Request Page", { aliases: ["request_filter_fields"], quoted: false }),
            prop("link", "expr", "Link filter to parent DataItem", { aliases: ["dataItemLink"], quoted: false }),
            prop("where", "expr", "Static filter expression", { quoted: false }),
            prop("dataItemTableView", "string", "Permanent sort order and filters"),
            prop("printOnlyIfDetail", "bool", "Omit parent record if child dataitem has no rows"),
            prop("maxIteration", "int", "Safety iteration cap")
        ],
        childBlocks: ["column", "dataitem"],
        triggers: [
            { name: "onPreDataItem", signature: "onPreDataItem(ctx) { ... }", description: "Runs before iterating the DataItem" },
            { name: "onAfterGetRecord", signature: "onAfterGetRecord(rec, ctx) { ... }", description: "Runs for each fetched DataItem row" },
            { name: "onPostDataItem", signature: "onPostDataItem(ctx) { ... }", description: "Runs after completing DataItem iteration" }
        ],
        isProcedural: false
    },
    { kind: "datasource", aliases: [], description: "Named auxiliary data source (table, query, view, codeunit, virtual)", syntax: "datasource ${1:Info} from table ${2:CompanyInformation} {\n    column(name; name);\n}", argSpecs: [], properties: [prop("requestFilterFields", "table_field_list", "Filterable fields", { aliases: ["request_filter_fields"], quoted: false })], childBlocks: ["column"], triggers: [], isProcedural: false },
    { kind: "column", aliases: [], description: "Projected report dataset column", syntax: "column(${1:colName}; ${2:fieldName});", argSpecs: [{ name: "name", valueType: "ident", required: true }, { name: "sourceField", valueType: "table_field", required: true }], properties: [prop("caption", "string", "Column caption"), prop("includeCaption", "bool", "Emit column caption into dataset metadata"), enumProp("aggregate", "reportAggregates", "Column aggregate function", false)], childBlocks: [], triggers: [], isProcedural: false },
    { kind: "columns", aliases: [], description: "Flat list of columns for single-table reports", syntax: "columns {\n    column(${1:name}; ${2:name});\n}", argSpecs: [], properties: [], childBlocks: ["column"], triggers: [], isProcedural: false },
    { kind: "requestpage", aliases: ["requestPage"], description: "Interactive filter and parameter dialog shown before running the report", syntax: "requestpage {\n    saveValues = true;\n    layout {\n        $0\n    }\n}", argSpecs: [], properties: [prop("saveValues", "bool", "Persist user-entered parameter values", { aliases: ["save_values"] }), prop("caption", "string", "Request page title")], childBlocks: ["layout", "actions"], triggers: [], isProcedural: false },
    { kind: "rendering", aliases: ["layouts"], description: "Report output layouts", syntax: "rendering {\n    layout(${1:DefaultLayout}) {\n        type = BosLayout;\n        $0\n    }\n}", argSpecs: [], properties: [], childBlocks: ["layout"], triggers: [], isProcedural: false },
    { kind: "layout", aliases: [], description: "Single report rendering layout definition", syntax: "layout(${1:Default}) {\n    type = ${2|BosLayout,WordTemplate,ExcelTemplate,AutoLayout|};\n    bands {\n        $0\n    }\n}", argSpecs: [{ name: "name", valueType: "ident", required: true }], properties: [enumProp("type", "reportLayoutTypes", "Layout engine type", false), prop("caption", "string", "Display name in layout selector"), prop("templatePath", "string", "Relative path to Word/Excel template"), prop("isDefault", "bool", "Mark as default layout")], childBlocks: ["bands", "band"], triggers: [], isProcedural: false },
    { kind: "bands", aliases: ["sections"], description: "Container of banded print sections", syntax: "bands {\n    band(Detail) {\n        $0\n    }\n}", argSpecs: [], properties: [], childBlocks: ["band", "ReportHeader", "PageHeader", "TransHeader", "GroupHeader", "Detail", "ChildBand", "GroupFooter", "TransFooter", "ReportSummary", "PageFooter", "Watermark"], triggers: [], isProcedural: false },
    { kind: "band", aliases: ["ReportHeader", "PageHeader", "TransHeader", "GroupHeader", "Detail", "ChildBand", "GroupFooter", "TransFooter", "ReportSummary", "PageFooter", "Watermark"], description: "Banded print section", syntax: "band(${1|ReportHeader,PageHeader,GroupHeader,Detail,GroupFooter,ReportSummary,PageFooter,Watermark|}) {\n    $0\n}", argSpecs: [{ name: "bandType", valueType: "enum", enumRef: "reportBandTypes", required: true }], properties: REPORT_BAND_PROPS, childBlocks: ["textbox", "tablix", "image", "barcode", "chart", "line", "box", "pagebreak", "subreport", "checkbox"], triggers: [], isProcedural: false },
    { kind: "textbox", aliases: ["tablix", "image", "barcode", "chart", "line", "box", "pagebreak", "subreport", "checkbox"], description: "Report band visual control", syntax: "textbox(${1:FieldCtrl}) {\n    sourceExpr = ${2:fieldName};\n}", argSpecs: [{ name: "name", valueType: "ident", required: true }], properties: REPORT_CTRL_PROPS, childBlocks: [], triggers: [], isProcedural: false }
];

const NAVMENU_ITEM_PROPS = [
    prop("caption", "string", "Menu item display label", { aliases: ["label"] }),
    prop("icon", "icon", "Lucide icon name"),
    prop("page", "page", "Target BOS Page opened when clicked"),
    prop("action", "string", "Named studio/system action"),
    prop("codeunit", "codeunit", "Codeunit invoked when clicked"),
    prop("method", "codeunit_method", "Codeunit procedure executed when clicked"),
    enumProp("targetType", "navTargetTypes", "Navigation click target kind", true, { aliases: ["target_type"] }),
    prop("actionScript", "string", "Inline BOS-Script executed on click", { aliases: ["action_script"] }),
    prop("shortcut", "string", "Keyboard shortcut hint"),
    prop("badge", "string", "Badge text or field binding", { aliases: ["badgeField"] }),
    enumProp("badgeType", "navBadgeTypes", "Badge evaluation mode", true, { aliases: ["badge_type"] }),
    prop("badgeCodeunit", "codeunit", "Codeunit returning live badge count", { aliases: ["badge_codeunit"] }),
    prop("badgeMethod", "codeunit_method", "Method returning live badge count", { aliases: ["badge_method"] }),
    prop("badgeScript", "string", "Inline badge calculation script", { aliases: ["badge_script"] }),
    prop("style", "string", "Custom Tailwind/token style expression"),
    prop("styleHover", "string", "Hover style override", { aliases: ["style_hover"] }),
    prop("styleActive", "string", "Active-state style override", { aliases: ["style_active"] }),
    prop("badgeStyle", "string", "Badge pill style", { aliases: ["badge_style"] }),
    prop("iconColor", "string", "Icon color override", { aliases: ["icon_color"] }),
    enumProp("iconSize", "iconSizes", "Icon size", true, { aliases: ["icon_size"] }),
    prop("iconEffect", "string", "Icon hover/active animation", { aliases: ["icon_effect"] })
];

const FALLBACK_META_OBJECTS = [
    { kind: "table", aliases: [], label: "Table", description: "Declares a physical PostgreSQL entity table with FlowFields, keys, and relations", extension: false, headerClauses: [], canonicalAssign: "=", properties: TABLE_PROPS, blocks: TABLE_BLOCKS, triggers: TABLE_TRIGGERS, isProceduralBody: false },
    { kind: "tableextension", aliases: [], label: "Table Extension", description: "Non-invasively appends columns, keys, and triggers to an existing base table", extension: true, headerClauses: [{ keyword: "extends", targetKind: "table", allowMemberDot: false }], canonicalAssign: "=", properties: [], blocks: TABLE_BLOCKS, triggers: TABLE_TRIGGERS, isProceduralBody: false },
    { kind: "tablelogic", aliases: [], label: "TableLogic", description: "Holds field validations, lifecycle triggers, and record methods for a table", extension: false, headerClauses: [{ keyword: "for", targetKind: "table", allowMemberDot: false }], canonicalAssign: "=", properties: [], blocks: [], triggers: [{ name: "validate", signature: "validate fieldName(val) { ... }", description: "Field-level validation trigger" }, ...TABLE_TRIGGERS], isProceduralBody: true },
    { kind: "tablelogicextension", aliases: [], label: "TableLogic Extension", description: "Extends validations, triggers, and methods on an existing table", extension: true, headerClauses: [{ keyword: "extends", targetKind: "table", allowMemberDot: false }, { keyword: "for", targetKind: "table", allowMemberDot: false }], canonicalAssign: "=", properties: [], blocks: [], triggers: [{ name: "validate", signature: "validate fieldName(val) { ... }", description: "Field validation extension" }, ...TABLE_TRIGGERS], isProceduralBody: true },
    { kind: "statemachine", aliases: [], label: "State Machine", description: "Deterministic finite-state workflow governing a table status field", extension: false, headerClauses: [{ keyword: "for", targetKind: "table", allowMemberDot: true }], canonicalAssign: "=", properties: [prop("initialState", "state", "Name of the initial state", { aliases: ["initial"], quoted: false }), prop("states", "state_list", "Inline list of state identifiers [Draft, Released]", { quoted: false })], blocks: SM_BLOCKS, triggers: [], isProceduralBody: false },
    { kind: "statemachineextension", aliases: [], label: "State Machine Extension", description: "Appends new states and transitions to an existing state machine", extension: true, headerClauses: [{ keyword: "extends", targetKind: "statemachine", allowMemberDot: false }], canonicalAssign: "=", properties: [prop("states", "state_list", "Inline list of added states", { quoted: false })], blocks: SM_BLOCKS, triggers: [], isProceduralBody: false },
    { kind: "codeunit", aliases: [], label: "Codeunit", description: "Transactional domain service procedures, events, and @pushdown/@wasm routines", extension: false, headerClauses: [{ keyword: "for", targetKind: "table", allowMemberDot: false }, { keyword: "implements", targetKind: "interface", allowMemberDot: false }], canonicalAssign: "=", properties: [prop("tableNo", "table", "Binds this codeunit to a source table", { quoted: false })], blocks: [], triggers: [], isProceduralBody: true },
    { kind: "interface", aliases: [], label: "Interface", description: "Polymorphic procedure contract implemented by Codeunits", extension: false, headerClauses: [], canonicalAssign: "=", properties: [], blocks: [], triggers: [], isProceduralBody: false },
    { kind: "enum", aliases: [], label: "Enum", description: "Strongly-typed domain enumeration optionally bound to an interface", extension: false, headerClauses: [{ keyword: "implements", targetKind: "interface", allowMemberDot: false }], canonicalAssign: "=", properties: [prop("extensible", "bool", "Allow enumextension packages to append values"), prop("caption", "string", "Display label for the enum"), prop("description", "string", "Documentation description")], blocks: [{ kind: "value", aliases: [], description: "Declares an enumeration member value(ordinal, Name)", syntax: "value(${1:0}, ${2:MemberName});", argSpecs: [{ name: "ordinal", valueType: "int", required: false }, { name: "name", valueType: "ident", required: true }], properties: [], childBlocks: [], triggers: [], isProcedural: false }], triggers: [], isProceduralBody: false },
    { kind: "enumextension", aliases: [], label: "Enum Extension", description: "Appends new values to an extensible enum", extension: true, headerClauses: [{ keyword: "extends", targetKind: "enum", allowMemberDot: false }], canonicalAssign: "=", properties: [], blocks: [{ kind: "value", aliases: [], description: "Appends an enumeration member", syntax: "value(${1:10}, ${2:CustomValue});", argSpecs: [{ name: "ordinal", valueType: "int", required: false }, { name: "name", valueType: "ident", required: true }], properties: [], childBlocks: [], triggers: [], isProcedural: false }], triggers: [], isProceduralBody: false },
    { kind: "permissionset", aliases: [], label: "Permission Set", description: "Role-Based Access Control (RIMD), row-level filters, and execute grants", extension: false, headerClauses: [], canonicalAssign: "=", properties: [prop("caption", "string", "Display name for this permission set"), prop("tabledata", "permission_flags", "Grant RIMD permissions: tabledata Table = RIMD;", { quoted: false }), prop("execute", "codeunit_list", "Array of executable codeunits", { quoted: false })], blocks: [{ kind: "permissions", aliases: [], description: "Detailed per-table RIMD grants with RLS where filter and exclude fields", syntax: "permissions = {\n    ${1:TableName} = ${2|RIMD,R,RI,RIM,RM,RD|} {\n        exclude = [${3:secret_field}];\n    }\n};", argSpecs: [], properties: [prop("exclude", "table_field_list", "Fields hidden from users with this role", { aliases: ["excludeFields"], quoted: false }), prop("where", "expr", "Row-level security predicate", { quoted: false })], childBlocks: [], triggers: [], isProcedural: false }], triggers: [], isProceduralBody: false },
    { kind: "view", aliases: [], label: "View", description: "Declarative PostgreSQL SQL view (regular or materialized)", extension: false, headerClauses: [], canonicalAssign: "=", properties: [prop("materialized", "bool", "Create a PostgreSQL MATERIALIZED VIEW"), prop("refreshInterval", "string", "Refresh schedule interval for materialized views"), prop("select", "table_field_list", "Columns projected by the view", { quoted: false }), prop("from", "table", "Primary source table", { quoted: false }), prop("where", "expr", "SQL WHERE predicate", { quoted: false })], blocks: [{ kind: "leftJoin", aliases: ["innerJoin"], description: "Join another table into the view", syntax: "leftJoin ${1:TargetTable} (${2:source.id == target.id});", argSpecs: [], properties: [], childBlocks: [], triggers: [], isProcedural: false }], triggers: [], isProceduralBody: false },
    { kind: "query", aliases: [], label: "Query", description: "Multi-table analytical join, grouping, and aggregation projection", extension: false, headerClauses: [], canonicalAssign: "=", properties: [prop("caption", "string", "Display title of the query"), prop("sourceTable", "table", "Root table for shorthand query columns", { aliases: ["source_table"], quoted: false })], blocks: [{ kind: "elements", aliases: [], description: "Root container of joined dataitem blocks", syntax: "elements {\n    dataitem(${1:Root}; ${2:Table}) {\n        $0\n    }\n}", argSpecs: [], properties: [], childBlocks: ["dataitem"], triggers: [], isProcedural: false }, { kind: "dataitem", aliases: [], description: "Joined table node inside a query", syntax: "dataitem(${1:Lines}; ${2:Table}) {\n    column(${3:id}; ${4:id});\n}", argSpecs: [{ name: "name", valueType: "ident", required: true }, { name: "table", valueType: "table", required: true }], properties: [prop("where", "expr", "Filter predicate on this dataitem", { quoted: false })], childBlocks: ["column", "dataitem"], triggers: [], isProcedural: false }, { kind: "columns", aliases: [], description: "Flat column projection list", syntax: "columns {\n    column(${1:name}, ${2:name});\n}", argSpecs: [], properties: [], childBlocks: ["column"], triggers: [], isProcedural: false }, { kind: "column", aliases: [], description: "Query column projection with optional aggregation", syntax: "column(${1:colName}; ${2:fieldName}) {}", argSpecs: [{ name: "name", valueType: "ident", required: true }, { name: "sourceField", valueType: "table_field", required: true }, { name: "aggregation", valueType: "enum", enumRef: "aggregations", required: false }], properties: [], childBlocks: [], triggers: [], isProcedural: false }], triggers: [], isProceduralBody: false },
    { kind: "page", aliases: [], label: "Page", description: "Declarative UI layout compiled into Page IR v2 and Svelte 5 runes", extension: false, headerClauses: [{ keyword: "for", targetKind: "table", allowMemberDot: false }], canonicalAssign: "=", properties: PAGE_PROPERTIES_BASE, blocks: makePageBlocks(false), triggers: PAGE_TRIGGERS, isProceduralBody: false },
    { kind: "pageextension", aliases: [], label: "Page Extension", description: "Non-invasively extends an existing Page with fields, groups, and actions", extension: true, headerClauses: [{ keyword: "extends", targetKind: "page", allowMemberDot: false }, { keyword: "for", targetKind: "page", allowMemberDot: false }], canonicalAssign: "=", properties: PAGE_PROPERTIES_EXT, blocks: makePageBlocks(true), triggers: PAGE_TRIGGERS, isProceduralBody: false },
    { kind: "navmenu", aliases: ["menu"], label: "NavMenu", description: "Role-tailored workspace navigation tree", extension: false, headerClauses: [], canonicalAssign: "=", properties: [prop("caption", "string", "Workspace navigation title", { aliases: ["label"] }), prop("role", "string", "Target security role code e.g. \"SUPER\"")], blocks: [{ kind: "group", aliases: ["section"], description: "Collapsible navigation menu group", syntax: "group(${1:Operations}) {\n    caption = \"${2:Operations}\";\n    $0\n}", argSpecs: [{ name: "name", valueType: "ident", required: true }], properties: NAVMENU_ITEM_PROPS, childBlocks: ["item", "group"], triggers: [], isProcedural: false }, { kind: "item", aliases: [], description: "Clickable navigation menu entry", syntax: "item(${1:Entry}) {\n    caption = \"${2:Label}\";\n    page = \"${3:PageName}\";\n    icon = \"${4:FileText}\";\n}", argSpecs: [{ name: "name", valueType: "ident", required: true }], properties: NAVMENU_ITEM_PROPS, childBlocks: ["item"], triggers: [], isProcedural: false }], triggers: [], isProceduralBody: false },
    { kind: "report", aliases: [], label: "Report", description: "Structured document/analytical report with DataItems, Request Page, and Layouts", extension: false, headerClauses: [{ keyword: "for", targetKind: "table", allowMemberDot: false }], canonicalAssign: "=", properties: [prop("caption", "string", "Report display title"), prop("sourceTable", "table", "Primary dataset table for flat reports", { aliases: ["source_table", "dataset"], quoted: false }), enumProp("usageCategory", "reportUsageCategories", "Report navigation category", false), prop("defaultLayout", "string", "Name of the default layout to render"), prop("processingOnly", "bool", "Execute batch processing without rendering a visual layout"), prop("wordMergeDataItem", "ident", "DataItem boundary for Word .docx mail-merge", { quoted: false }), prop("excelMergeDataItem", "ident", "DataItem sheet boundary for Excel .xlsx export", { quoted: false }), enumProp("previewMode", "reportPreviewModes", "Initial report viewer display mode", false)], blocks: REPORT_BLOCKS, triggers: [{ name: "onInitReport", signature: "onInitReport(ctx) { ... }", description: "Runs when initializing the report" }, { name: "onPreReport", signature: "onPreReport(ctx) { ... }", description: "Runs before executing report dataitems" }, { name: "onPostReport", signature: "onPostReport(ctx) { ... }", description: "Runs after all dataitems complete" }], isProceduralBody: false },
    { kind: "reportextension", aliases: [], label: "Report Extension", description: "Adds parameters, dataset columns/items, and rendering layouts to an existing Report", extension: true, headerClauses: [{ keyword: "extends", targetKind: "report", allowMemberDot: false }, { keyword: "for", targetKind: "report", allowMemberDot: false }], canonicalAssign: "=", properties: [], blocks: REPORT_BLOCKS, triggers: [{ name: "onPreReport", signature: "onPreReport(ctx) { ... }", description: "Pre-report extension hook" }, { name: "onPostReport", signature: "onPostReport(ctx) { ... }", description: "Post-report extension hook" }], isProceduralBody: false },
    { kind: "custommetadata", aliases: [], label: "Custom Metadata", description: "Deployable typed configuration schema and seeded records", extension: false, headerClauses: [], canonicalAssign: "=", properties: [prop("caption", "string", "Display label for this custom metadata type")], blocks: [{ kind: "record", aliases: [], description: "Seeded configuration record instance", syntax: "record(${1:Default}) {\n    $0\n}", argSpecs: [{ name: "name", valueType: "ident", required: true }], properties: [], childBlocks: [], triggers: [], isProcedural: false }], triggers: [], isProceduralBody: false },
    { kind: "job", aliases: [], label: "Job", description: "Scheduled background cron job invoking a Codeunit procedure", extension: false, headerClauses: [], canonicalAssign: "=", properties: [prop("description", "string", "Human-readable description of the scheduled job", { aliases: ["caption"] }), prop("cron", "string", "5-field cron expression (e.g. \"0 * * * *\")", { aliases: ["schedule"] }), prop("codeunit", "codeunit", "Target Codeunit name"), prop("procedure", "codeunit_method", "Procedure on the Codeunit to invoke", { aliases: ["action"] }), prop("timeoutSeconds", "int", "Maximum execution timeout in seconds", { aliases: ["timeout"] }), prop("enabled", "bool", "Enable or pause recurring execution", { aliases: ["active"] })], blocks: [], triggers: [], isProceduralBody: false },
    { kind: "wasmplugin", aliases: [], label: "Wasm Plugin", description: "Sandboxed WebAssembly compute module loaded by Wasmtime", extension: false, headerClauses: [], canonicalAssign: "=", properties: [prop("description", "string", "Plugin description", { aliases: ["caption"] }), prop("path", "string", "Relative path to the compiled .wasm artifact", { aliases: ["file"] }), prop("memoryLimitMb", "int", "Linear memory cap in MB", { aliases: ["memoryLimit"] }), prop("allowedHosts", "string", "Comma-separated allowed outbound hosts"), prop("exports", "string", "Comma-separated exported WASM function names")], blocks: [], triggers: [], isProceduralBody: false }
];

const FALLBACK_FIELD_TYPES = [
    { name: "Id", snippet: "Id", sqlType: "UUID", description: "Auto-generated UUIDv7 primary identifier" },
    { name: "UUID", snippet: "UUID", sqlType: "UUID", description: "128-bit universally unique identifier" },
    { name: "String", snippet: "String(${1:100})", sqlType: "VARCHAR(n) | TEXT", description: "Bounded UTF-8 string (or unbounded without length)" },
    { name: "Code", snippet: "Code(${1:20})", sqlType: "VARCHAR(n)", description: "Uppercase trimmed business code" },
    { name: "Name", snippet: "Name(${1:100})", sqlType: "VARCHAR(n)", description: "Trimmed human-readable entity name" },
    { name: "Description", snippet: "Description(${1:250})", sqlType: "VARCHAR(n)", description: "Descriptive text column" },
    { name: "Text", snippet: "Text", sqlType: "TEXT", description: "Unbounded UTF-8 text" },
    { name: "Integer", snippet: "Integer", sqlType: "INTEGER", description: "32-bit signed integer (supports Integer(min..max))" },
    { name: "BigInt", snippet: "BigInt", sqlType: "BIGINT", description: "64-bit signed integer (alias: BigInteger)" },
    { name: "Decimal", snippet: "Decimal(${1:18}, ${2:2})", sqlType: "NUMERIC(p, s)", description: "Exact fixed-point numeric column" },
    { name: "Money", snippet: "Money", sqlType: "NUMERIC(38, 2)", description: "Exact currency amount rounded to currency scale" },
    { name: "Amount", snippet: "Amount", sqlType: "NUMERIC(38, 4)", description: "Monetary amount linked to currency field" },
    { name: "UnitPrice", snippet: "UnitPrice", sqlType: "NUMERIC(38, 6)", description: "Unit price with 6 decimal scale and >= 0 guard" },
    { name: "Quantity", snippet: "Quantity", sqlType: "NUMERIC(38, 4)", description: "Non-negative inventory/line quantity" },
    { name: "Percent", snippet: "Percent", sqlType: "NUMERIC(7, 4)", description: "Percentage constrained to 0..100" },
    { name: "Boolean", snippet: "Boolean", sqlType: "BOOLEAN", description: "Boolean true/false flag" },
    { name: "Date", snippet: "Date", sqlType: "DATE", description: "Calendar date (YYYY-MM-DD)" },
    { name: "DateTime", snippet: "DateTime", sqlType: "TIMESTAMPTZ", description: "UTC timestamp with timezone" },
    { name: "PostingDate", snippet: "PostingDate", sqlType: "DATE", description: "Accounting date validated against open posting periods" },
    { name: "CreatedAt", snippet: "CreatedAt", sqlType: "TIMESTAMPTZ", description: "Auto-populated insert timestamp" },
    { name: "UpdatedAt", snippet: "UpdatedAt", sqlType: "TIMESTAMPTZ", description: "Auto-updated modification timestamp" },
    { name: "DurationMinutes", snippet: "DurationMinutes", sqlType: "INTEGER", description: "Non-negative duration in minutes" },
    { name: "Rating", snippet: "Rating(${1:5})", sqlType: "INTEGER", description: "Integer rating constrained to 0..max" },
    { name: "Email", snippet: "Email", sqlType: "VARCHAR(254)", description: "RFC-5322 validated lowercase email address" },
    { name: "Phone", snippet: "Phone", sqlType: "VARCHAR(30)", description: "E.164 normalized phone number" },
    { name: "Url", snippet: "Url", sqlType: "VARCHAR(500)", description: "Validated HTTP/HTTPS URL" },
    { name: "Secret", snippet: "Secret", sqlType: "VARCHAR(255)", description: "Masked sensitive secret" },
    { name: "PasswordHash", snippet: "PasswordHash", sqlType: "VARCHAR(255)", description: "Salted password hash storage" },
    { name: "IpAddress", snippet: "IpAddress", sqlType: "VARCHAR(45)", description: "IPv4/IPv6 network address" },
    { name: "Hash256", snippet: "Hash256", sqlType: "VARCHAR(64)", description: "64-character SHA-256 hex digest" },
    { name: "Enum", snippet: "Enum(${1:EnumName})", sqlType: "VARCHAR(50)", description: "Reference to a BOS enum meta-object" },
    { name: "Json", snippet: "Json", sqlType: "JSONB", description: "Binary indexed JSON document" },
    { name: "Blob", snippet: "Blob", sqlType: "BYTEA", description: "Binary large object" },
    { name: "FlowFilter", snippet: "FlowFilter<${1:Date}>", sqlType: "VARCHAR(100)", description: "Virtual FlowField filter dimension" }
];

const FALLBACK_FIELD_MODIFIERS = [
    prop("notNull", "bool", "Disallow NULL values (! modifier)"),
    prop("unique", "bool", "Create UNIQUE constraint (* modifier)"),
    prop("default", "expr", "SQL default value expression", { quoted: false }),
    prop("caption", "string", "Human-readable column label"),
    prop("editable", "bool", "Default editability on generated UI pages"),
    prop("visible", "bool", "Default visibility on generated UI pages"),
    prop("check", "expr", "PostgreSQL CHECK constraint expression", { aliases: ["validate"], quoted: false }),
    prop("formula", "expr", "Generated/computed SQL expression", { quoted: false }),
    prop("relation", "table_relation", "Foreign key reference Table.field or conditional [when (...) => Table.field]", { quoted: false }),
    enumProp("onDelete", "onDeleteActions", "Foreign key ON DELETE referential action", false),
    enumProp("dataClassification", "dataClassifications", "Privacy/GDPR/DPDP classification", false, { aliases: ["data_classification"] }),
    prop("series", "string", "Number series code auto-assigned on insert", { aliases: ["numberSeries"] }),
    prop("copyFrom", "expr", "Auto-copy fields from related parent record on validate", { aliases: ["copy_from"], quoted: false }),
    prop("renamedFrom", "string", "Previous SQL column name for zero-loss schema migration"),
    prop("flowField", "flowfield_formula", "Declarative SIFT subquery (sum, average, count, min, max, lookup, exist)", { aliases: ["computed", "flow_field"], quoted: false })
];

const FALLBACK_DECORATORS = [
    { name: "@businessEvent", snippet: "@businessEvent", description: "Publishes procedure execution as a domain Business Event", targets: ["codeunit"] },
    { name: "@integrationEvent", snippet: "@integrationEvent(${1:false}, ${2:false})", description: "Marks procedure as an external Integration Event hook", targets: ["codeunit"] },
    { name: "@subscribeEvent", snippet: '@subscribeEvent(${1:Publisher}, "${2:eventName}")', description: "Subscribes procedure to an event emitted by another object", targets: ["codeunit"] },
    { name: "@pushdown", snippet: "@pushdown", description: "Compiles procedure directly into a PostgreSQL PL/pgSQL routine (BOS-AMDP)", targets: ["codeunit"] },
    { name: "@amdp", snippet: "@amdp", description: "Alias for @pushdown (in-database PL/pgSQL execution)", targets: ["codeunit"] },
    { name: "@wasm", snippet: "@wasm", description: "Compiles numeric kernel procedure to native WebAssembly", targets: ["codeunit"] },
    { name: "@exposed", snippet: "@exposed", description: "Exposes Codeunit methods for external/API invocation", targets: ["codeunit"] },
    { name: "@transactional", snippet: "@transactional", description: "Enforces ACID savepoint wrapping around the procedure", targets: ["codeunit"] }
];

const FALLBACK_EXPR_FUNCTIONS = [
    { name: "isEmpty", minArgs: 1, maxArgs: 1, signature: "isEmpty(${1:val})", description: "True when null, empty string, or empty list" },
    { name: "isNotEmpty", minArgs: 1, maxArgs: 1, signature: "isNotEmpty(${1:val})", description: "True when value is non-empty" },
    { name: "today", minArgs: 0, maxArgs: 0, signature: "today()", description: "Current date string (YYYY-MM-DD)" },
    { name: "now", minArgs: 0, maxArgs: 0, signature: "now()", description: "Current UTC ISO-8601 timestamp" },
    { name: "workDate", minArgs: 0, maxArgs: 0, signature: "workDate()", description: "Active session work date" },
    { name: "len", minArgs: 1, maxArgs: 1, signature: "len(${1:val})", description: "Length of a string or array" },
    { name: "lower", minArgs: 1, maxArgs: 1, signature: "lower(${1:text})", description: "Convert text to lowercase" },
    { name: "upper", minArgs: 1, maxArgs: 1, signature: "upper(${1:text})", description: "Convert text to uppercase" },
    { name: "trim", minArgs: 1, maxArgs: 1, signature: "trim(${1:text})", description: "Strip leading and trailing whitespace" },
    { name: "contains", minArgs: 2, maxArgs: 2, signature: "contains(${1:haystack}, ${2:needle})", description: "True when haystack contains needle" },
    { name: "startsWith", minArgs: 2, maxArgs: 2, signature: "startsWith(${1:text}, ${2:prefix})", description: "True when text starts with prefix" },
    { name: "endsWith", minArgs: 2, maxArgs: 2, signature: "endsWith(${1:text}, ${2:suffix})", description: "True when text ends with suffix" },
    { name: "round", minArgs: 1, maxArgs: 2, signature: "round(${1:num}, ${2:2})", description: "Round decimal value to optional scale" },
    { name: "abs", minArgs: 1, maxArgs: 1, signature: "abs(${1:num})", description: "Absolute numeric value" },
    { name: "min", minArgs: 2, maxArgs: 8, signature: "min(${1:a}, ${2:b})", description: "Minimum of 2..8 values" },
    { name: "max", minArgs: 2, maxArgs: 8, signature: "max(${1:a}, ${2:b})", description: "Maximum of 2..8 values" },
    { name: "coalesce", minArgs: 1, maxArgs: 8, signature: "coalesce(${1:a}, ${2:b})", description: "First non-null argument" }
];

const FALLBACK_DSL_SCHEMA = {
    schemaVersion: 1,
    enums: FALLBACK_ENUMS,
    pageTypeAllowedControls: FALLBACK_PAGE_ALLOWED,
    metaObjects: FALLBACK_META_OBJECTS,
    fieldTypes: FALLBACK_FIELD_TYPES,
    fieldModifiers: FALLBACK_FIELD_MODIFIERS,
    decorators: FALLBACK_DECORATORS,
    clientExprFunctions: FALLBACK_EXPR_FUNCTIONS
};

let liveDslSchema =
    globalThis.__bosLiveDslSchema ||
    (globalThis.__bosLiveDslSchema = FALLBACK_DSL_SCHEMA);

export function updateDslSchema(serverSchema) {
    if (!serverSchema || !Array.isArray(serverSchema.metaObjects) || serverSchema.metaObjects.length === 0) {
        return liveDslSchema;
    }
    liveDslSchema = {
        ...FALLBACK_DSL_SCHEMA,
        ...serverSchema,
        enums: { ...FALLBACK_ENUMS, ...(serverSchema.enums || {}) },
        pageTypeAllowedControls: {
            ...FALLBACK_PAGE_ALLOWED,
            ...(serverSchema.pageTypeAllowedControls || {})
        }
    };
    globalThis.__bosLiveDslSchema = liveDslSchema;
    return liveDslSchema;
}

export function getDslSchema() {
    return liveDslSchema;
}

export function getMetaObjectSchema(kind) {
    if (!kind) return null;
    const lower = String(kind).toLowerCase();
    return (
        liveDslSchema.metaObjects.find(
            (m) => m.kind.toLowerCase() === lower || (m.aliases || []).some((a) => a.toLowerCase() === lower)
        ) || null
    );
}

function findBlockByName(meta, blockKind) {
    if (!meta || !blockKind) return null;
    const lower = String(blockKind).toLowerCase();
    return (
        (meta.blocks || []).find(
            (b) => b.kind.toLowerCase() === lower || (b.aliases || []).some((a) => a.toLowerCase() === lower)
        ) || null
    );
}

/**
 * Resolve the deepest nested block schema for `(metaKind, blockPath)`.
 * Disambiguates shared block names (e.g. `actions > area`, `requestpage > layout`, `table > field`).
 */
export function getBlockSchema(metaKind, blockPath = []) {
    const meta = getMetaObjectSchema(metaKind);
    if (!meta || !Array.isArray(blockPath) || blockPath.length === 0) return null;

    const normalized = blockPath.map((b) => String(b || "").toLowerCase());
    const last = normalized[normalized.length - 1];

    // Table/tableextension field `{ ... }` block carries field modifiers
    if (
        (meta.kind === "table" || meta.kind === "tableextension") &&
        blockPath.length === 1 &&
        last === "field"
    ) {
        return {
            kind: "field",
            aliases: [],
            description: "Table column properties, validation, relation, and FlowField formula",
            syntax: "",
            argSpecs: [],
            properties: liveDslSchema.fieldModifiers || FALLBACK_FIELD_MODIFIERS,
            childBlocks: [],
            triggers: [
                { name: "validate", signature: "validate(val) { ... }", description: "Inline field validation script" }
            ],
            isProcedural: false
        };
    }

    // Report `requestpage { ... }` delegates layout/actions/controls to the `page` schema
    if ((meta.kind === "report" || meta.kind === "reportextension") && normalized[0] === "requestpage") {
        if (normalized.length === 1) {
            return findBlockByName(meta, "requestpage");
        }
        return getBlockSchema("page", blockPath.slice(1));
    }

    // Disambiguate `actions > area` and `actions > group` inside `page` / `pageextension`
    if (meta.kind === "page" || meta.kind === "pageextension") {
        const inActions = normalized.includes("actions") || normalized.includes("commands");
        if (inActions && last === "area") {
            return {
                kind: "area",
                aliases: [],
                description: "Ribbon action bar area (Processing, Navigation, Reporting, Creation, Promoted)",
                syntax: "area(${1|Processing,Navigation,Reporting,Creation,Promoted|}) {\n    $0\n}",
                argSpecs: [{ name: "name", valueType: "enum", enumRef: "actionAreas", required: true }],
                properties: [],
                childBlocks: ["group", "action", "actionref", "separator", "addFirst", "addLast", "addBefore", "addAfter", "modify", "hide", "moveBefore", "moveAfter"],
                triggers: [],
                isProcedural: false
            };
        }
        if (inActions && last === "group") {
            return {
                kind: "group",
                aliases: [],
                description: "Action ribbon group container",
                syntax: "group(${1:GroupName}) {\n    caption = \"${2:Group}\";\n    $0\n}",
                argSpecs: [{ name: "name", valueType: "ident", required: true }],
                properties: [
                    prop("caption", "string", "Action group caption", { aliases: ["label"] }),
                    prop("icon", "icon", "Action group icon", { aliases: ["image"] }),
                    prop("visible", "bool", "Action group visibility")
                ],
                childBlocks: ["action", "actionref", "separator", "group"],
                triggers: [],
                isProcedural: false
            };
        }
        if (inActions && ["addfirst", "addlast", "addbefore", "addafter", "modify"].includes(last)) {
            const baseDir = findBlockByName(meta, last);
            return {
                ...(baseDir || { kind: last, aliases: [], description: `Action extension directive \`${last}\``, syntax: "", argSpecs: [{ name: "anchor", valueType: "action_anchor", required: true }], triggers: [], isProcedural: false }),
                properties: ACTION_PROPERTIES,
                childBlocks: ["group", "action", "actionref", "separator"]
            };
        }
    }

    // `permissionset` > `permissions` block
    if (meta.kind === "permissionset" && last === "permissions_table") {
        return findBlockByName(meta, "permissions");
    }

    return findBlockByName(meta, last);
}

export function resolvePropertySchema(metaKind, blockPath = [], propName = "") {
    if (!propName) return null;
    const lower = String(propName).toLowerCase();
    const matchProp = (list = []) =>
        list.find((p) => p.name.toLowerCase() === lower || (p.aliases || []).some((a) => a.toLowerCase() === lower)) || null;

    const blk = getBlockSchema(metaKind, blockPath);
    if (blk) {
        const hit = matchProp(blk.properties);
        if (hit) return hit;
    }
    const meta = getMetaObjectSchema(metaKind);
    if (meta && (!blockPath || blockPath.length === 0)) {
        return matchProp(meta.properties);
    }
    return null;
}

const PAGE_TYPE_ALIASES = {
    card: "Card",
    record: "Card",
    form: "Card",
    list: "List",
    document: "Document",
    listpart: "ListPart",
    subform: "ListPart",
    lines: "ListPart",
    cardpart: "CardPart",
    factbox: "CardPart",
    worksheet: "Worksheet",
    journal: "Worksheet",
    grid: "Worksheet",
    standarddialog: "StandardDialog",
    dialog: "StandardDialog",
    confirmationdialog: "ConfirmationDialog",
    confirm: "ConfirmationDialog",
    navigatepage: "NavigatePage",
    wizard: "NavigatePage",
    assisted: "NavigatePage",
    rolecenter: "RoleCenter",
    workspace: "RoleCenter",
    home: "RoleCenter",
    dashboard: "RoleCenter",
    api: "Api",
    board: "Board",
    kanban: "Board",
    timeline: "Timeline",
    custom: "Custom",
    portal: "Custom",
    canvas: "Custom",
    blank: "Custom",
    page: "Custom"
};

export function normalizePageType(raw) {
    if (!raw) return "Card";
    const key = String(raw).replace(/[^A-Za-z0-9]/g, "").toLowerCase();
    return PAGE_TYPE_ALIASES[key] || "Card";
}

export function getAllowedControlsForPageType(rawPageType) {
    const pt = normalizePageType(rawPageType);
    return liveDslSchema.pageTypeAllowedControls?.[pt] || FALLBACK_PAGE_ALLOWED.Card;
}

export function getSchemaHoverDoc(word, scope = null) {
    if (!word) return null;
    const lower = word.toLowerCase();

    if (scope?.metaKind) {
        const meta = getMetaObjectSchema(scope.metaKind);
        if (meta) {
            const propDef = resolvePropertySchema(scope.metaKind, scope.blockPath || [], word);
            if (propDef) {
                const enumVals = propDef.enumRef ? liveDslSchema.enums?.[propDef.enumRef] : null;
                const validList = enumVals
                    ? enumVals.map((o) => `\`${o.value}\``).join(", ")
                    : propDef.valueType === "bool"
                        ? "`true`, `false`"
                        : (propDef.options || []).length > 0
                            ? propDef.options.map((o) => `\`${o}\``).join(", ")
                            : null;
                return {
                    title: `Property: \`${propDef.name}\` (\`${propDef.valueType}\`)`,
                    body: `${propDef.description}${validList ? `\n\n**Valid options:** ${validList}` : ""}`
                };
            }
            const blk = findBlockByName(meta, word);
            if (blk) {
                return {
                    title: `Block: \`${blk.kind}\``,
                    body: blk.description
                };
            }
        }
    }

    const metaMatch = getMetaObjectSchema(word);
    if (metaMatch) {
        return {
            title: `Meta-Object: \`${metaMatch.kind}\``,
            body: metaMatch.description
        };
    }

    const ft = (liveDslSchema.fieldTypes || []).find((f) => f.name.toLowerCase() === lower);
    if (ft) {
        return {
            title: `Type: \`${ft.name}\` (\`${ft.sqlType}\`)`,
            body: ft.description
        };
    }

    const dec = (liveDslSchema.decorators || []).find((d) => d.name.toLowerCase() === `@${lower}` || d.name.toLowerCase() === lower);
    if (dec) {
        return {
            title: `Decorator: \`${dec.name}\``,
            body: dec.description
        };
    }

    const fx = (liveDslSchema.clientExprFunctions || []).find((f) => f.name.toLowerCase() === lower);
    if (fx) {
        return {
            title: `Page Expression: \`${fx.name}()\``,
            body: fx.description
        };
    }

    for (const [enumKey, optsList] of Object.entries(liveDslSchema.enums || {})) {
        const hit = optsList.find((o) => o.value.toLowerCase() === lower);
        if (hit) {
            return {
                title: `Option: \`${hit.value}\` (${enumKey})`,
                body: hit.description || hit.label || `Valid \`${enumKey}\` option value.`
            };
        }
    }

    return null;
}
