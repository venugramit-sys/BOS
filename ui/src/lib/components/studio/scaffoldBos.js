/**
 * Valid .bos scaffolds for a new object. Grammar matches packages that already compile.
 * `target` is an existing catalog object when the kind extends or binds one.
 */
export function scaffoldBos(type, name, { target = "", subtype = "", table = "Record", page = "CustomerCard", report = "CustomerAgingReport", stateMachine = "PurchaseOrderWorkflow", enumName = "OrderStatus" } = {}) {
  const safe = String(name || "NewObject").replace(/[^A-Za-z0-9_]/g, "") || "NewObject";
  const tbl = target || table || "Record";
  const pageType = subtype && type.startsWith("page") ? subtype : "Card";
  const tableType = subtype && (type === "table" || type === "tableextension") ? subtype : "Normal";

  switch (type) {
    case "table":
      return `table ${safe} {\n    caption = "${safe}";\n    tableType = ${tableType};\n\n    code: String(20) {\n        notNull = true;\n    };\n    name: String(100);\n\n    primaryKey(code);\n}\n`;
    case "tablelogic":
      return `tablelogic ${safe} for ${tbl} {\n    onInsert(rec, ctx) {\n        ctx.ui.notify("success", "${tbl} inserted");\n    }\n}\n`;
    case "tableextension":
      return `tableextension ${safe} extends ${tbl} {\n    customNote: String(50);\n}\n`;
    case "tablelogicextension":
      return `tablelogicextension ${safe} for ${tbl} {\n    onModify(rec, xRec, ctx) {\n        ctx.ui.notify("success", "${tbl} modified");\n    }\n}\n`;
    case "codeunit":
      return `codeunit ${safe} {\n    procedure execute(rec: any): boolean {\n        return true;\n    }\n}\n`;
    case "statemachine":
      return `statemachine ${safe} for ${tbl}.status {\n    initial state Open {\n        allowModify: true;\n        allowDelete: true;\n    }\n    state Released {\n        allowModify: false;\n        allowDelete: false;\n    }\n    transition release from Open to Released;\n}\n`;
    case "statemachineextension":
      return `statemachineextension ${safe} extends ${target || stateMachine} {\n    state Closed {}\n    transition close from Released to Closed;\n}\n`;
    case "page":
      if (pageType === "Worksheet" || pageType === "List" || pageType === "ListPart") {
        return `page ${safe} for ${tbl} {\n    pageType = ${pageType};\n    caption = "${safe}";\n\n    layout {\n        area(Content) {\n            repeater(Lines) {\n                field(code) { caption = "Code"; }\n                field(name) { caption = "Name"; }\n            }\n        }\n    }\n}\n`;
      }
      return `page ${safe} for ${tbl} {\n    pageType = ${pageType};\n    caption = "${safe}";\n\n    layout {\n        area(Content) {\n            group(General) {\n                caption = "General";\n                field(code) { caption = "Code"; }\n                field(name) { caption = "Name"; }\n            }\n        }\n    }\n}\n`;
    case "pageextension":
      return `pageextension ${safe} extends ${target || page} {\n    layout {\n        addLast(Content) {\n            group(Extra) {\n                caption = "Extra";\n            }\n        }\n    }\n}\n`;
    case "report":
      return `report ${safe} {\n    caption = "${safe}";\n    dataset: ${tbl};\n}\n`;
    case "reportextension":
      return `reportextension ${safe} extends ${target || report} {\n    dataset {\n        dataitem(${tbl}; ${tbl}) {\n        }\n    }\n}\n`;
    case "query":
      return `query ${safe} {\n    caption = "${safe}";\n    elements {\n        dataitem(r; ${tbl}) {\n            column(code; code) {}\n        }\n    }\n}\n`;
    case "enum":
      return `enum ${safe} {\n    extensible = true;\n    Draft;\n    Active;\n}\n`;
    case "enumextension":
      return `enumextension ${safe} extends ${target || enumName} {\n    value(10, Custom);\n}\n`;
    case "navmenu":
    case "menu":
      return `navmenu ${safe} {\n    label = "${safe}";\n    role = "SUPER";\n    items {\n        item Open {\n            label = "Open";\n            page = ${page};\n        }\n    }\n}\n`;
    case "interface":
      return `interface ${safe} {\n    calculate(amount: Decimal): Decimal;\n}\n`;
    case "permissionset":
      return `permissionset ${safe} {\n    caption = "${safe}";\n    permissions = {\n        ${tbl} = RIMD;\n    };\n}\n`;
    case "view":
      return `view ${safe} {\n    caption = "${safe}";\n    select {\n        code\n    }\n    from ${tbl}\n}\n`;
    case "custommetadata":
      return `custommetadata ${safe} {\n    settingKey: String(50);\n    settingValue: String(250);\n}\n`;
    case "job":
      return `job ${safe} {\n    description = "${safe}";\n    cron = "0 2 * * *";\n    codeunit = "${target || "CoreManager"}";\n    procedure = "Initialize";\n    timeout = 60;\n    enabled = true;\n}\n`;
    case "wasmplugin":
      return `wasmplugin ${safe} {\n    description = "${safe}";\n    path = "plugins/${safe}.wasm";\n    memoryLimit = 32;\n    exports = "run";\n}\n`;
    default:
      return `table ${safe} {\n    caption = "${safe}";\n    tableType = Normal;\n    code: String(20) { notNull = true; };\n    primaryKey(code);\n}\n`;
  }
}
