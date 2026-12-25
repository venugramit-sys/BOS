import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  DATA_CLASSIFICATIONS,
  FIELD_TYPES,
  FIELD_PRESETS,
  addDocumentStatus,
  adoptModel,
  applyBaseType,
  applyLength,
  applyPrecision,
  bosTypeFromSql,
  createField,
  createEmptyTable,
  documentFromDetails,
  emitDocument,
  ensureEvent,
  ensureValidate,
  eventLine,
  generateCompanionPages,
  normalizeDataClassification,
  normalizeTableModel,
  parseSpreadsheetFields,
  parseTableDocument,
  syncPrimaryKey,
  typeParts,
  toCamelCaseIdentifier,
  toPascalCaseIdentifier,
} from "./tableModel.js";

// Fixtures live next to the test, so it does not depend on which packages a checkout contains.
const root = new URL("./fixtures/", import.meta.url);

function readPackage(path) {
  return readFileSync(new URL(path, root), "utf8");
}

test("type list is unique and length stays out of the type name", () => {
  const names = FIELD_TYPES.map((type) => type.id);
  assert.equal(new Set(names).size, names.length);
  assert.equal(names.includes("String(20)"), false);
  const field = createField({ name: "code", dataType: "String(20)" });
  assert.equal(typeParts(field.dataType).base, "String");
  assert.equal(typeParts(field.dataType).length, "20");
  applyBaseType(field, "Decimal");
  assert.equal(field.dataType, "Decimal(18, 2)");
  applyPrecision(field, "10", "4");
  assert.equal(field.dataType, "Decimal(10, 4)");
  applyBaseType(field, "String");
  applyLength(field, "30");
  assert.equal(field.dataType, "String(30)");
  assert.equal(typeParts(field.dataType).base, "String");
});

test("an event builder lands on that event and does not duplicate it", () => {
  const model = parseTableDocument("table Note {\n    code: String(20);\n    onInsert(rec, ctx) {\n        rec.content = 1;\n    }\n}\n");
  ensureEvent(model, "onInsert");
  ensureEvent(model, "beforeModify");
  assert.equal(model.triggers.filter((trigger) => trigger.name === "onInsert").length, 1);
  const script = emitDocument(model).combined;
  assert.match(script, /beforeModify\(rec, ctx\)/);
  assert.ok(eventLine(script, "beforeModify") > eventLine(script, "onInsert"));
});

test("before and after events are written to the logic companion", () => {
  const model = parseTableDocument("table Note {\n    code: String(20);\n    onInsert(rec, ctx) { rec.code = rec.code; }\n}\n");
  model.triggers.push({
    id: "t-before",
    name: "beforeInsert",
    params: ["rec", "ctx"],
    body: "rec.code = rec.code.trim();",
    home: "table",
  });
  const doc = emitDocument(model);
  assert.doesNotMatch(doc.tableScript, /onInsert|beforeInsert/);
  assert.match(doc.logicScript, /tablelogic NoteLogic for Note/);
  assert.match(doc.logicScript, /onInsert\(rec, ctx\)/);
  assert.match(doc.logicScript, /beforeInsert\(rec, ctx\)/);
  assert.equal(model.triggers.find((trigger) => trigger.name === "beforeInsert").home, "logic");
});

test("bos types round-trip from PostgreSQL type names", () => {
  assert.equal(bosTypeFromSql("VARCHAR(20)"), "String(20)");
  assert.equal(bosTypeFromSql("NUMERIC(18, 2)"), "Decimal(18, 2)");
  assert.equal(bosTypeFromSql("TIMESTAMPTZ"), "DateTime");
  assert.equal(bosTypeFromSql("BOOLEAN"), "Boolean");
});

test("Note.bos keeps its key, fields, and inline trigger", () => {
  const model = parseTableDocument(readPackage("Note.bos"));
  assert.equal(model.name, "Note");
  assert.deepEqual(model.fields.map((field) => field.name), ["code", "content"]);
  assert.equal(model.fields[0].dataType, "String(20)");
  assert.equal(model.fields[0].notNull, true);
  assert.equal(model.fields[0].unique, true);
  assert.equal(model.fields[0].isPrimaryKey, true);
  assert.equal(model.triggers[0].name, "onInsert");
  assert.equal(model.triggers[0].home, "table");
  assert.match(model.triggers[0].body, /rec\.content = text\.trim\(\)/);

  const emitted = emitDocument(model);
  assert.doesNotMatch(emitted.tableScript, /onInsert/);
  assert.match(emitted.logicScript, /tablelogic NoteLogic for Note/);
  assert.match(emitted.logicScript, /text\.trim\(\)/);
  const again = parseTableDocument(emitted.combined);
  assert.equal(again.fields[0].dataType, "String(20)");
  assert.equal(again.triggers[0].home, "logic");
  assert.match(again.triggers[0].body, /text\.trim\(\)/);
});

test("User.bos keeps table properties and template-literal triggers", () => {
  const model = parseTableDocument(readPackage("User.bos"));
  assert.equal(model.caption, "Security User Master");
  assert.equal(model.tableType, "Normal");
  assert.equal(model.dataPerCompany, false);
  assert.equal(model.fields.find((field) => field.name === "isActive").defaultVal, "true");
  assert.equal(model.triggers.map((trigger) => trigger.name).join(","), "onInsert,onModify,onDelete");
  assert.match(model.triggers[0].body, /ctx\.crypto\.sha256/);
  const emitted = emitDocument(model);
  assert.match(emitted.tableScript, /dataPerCompany = false;/);
  assert.doesNotMatch(emitted.tableScript, /onInsert|tablelogic/);
  assert.match(emitted.logicScript, /onInsert\(rec, ctx\)/);
  assert.match(emitted.logicScript, /ctx\.crypto\.sha256/);
});

test("Item.bos field validate is emitted on the logic companion", () => {
  const model = parseTableDocument(readPackage("Item.bos"));
  const price = model.fields.find((field) => field.name === "unitPrice");
  assert.equal(price.defaultVal, "0.00");
  assert.equal(price.validate.home, "table");
  assert.match(price.validate.body, /Unit price cannot be negative/);

  const scripts = emitDocument(model);
  assert.doesNotMatch(scripts.tableScript, /validate\(|onInsert/);
  assert.doesNotMatch(scripts.tableScript, /validate\(/);
  assert.match(scripts.logicScript, /tablelogic ItemLogic for Item/);
  assert.match(scripts.logicScript, /validate unitPrice\(val\)/);
  assert.match(scripts.logicScript, /onInsert\(rec, ctx\)/);
  const parsed = parseTableDocument(scripts.combined);
  assert.equal(parsed.fields.find((field) => field.name === "unitPrice").validate.home, "logic");
  assert.equal(parsed.triggers[0].home, "logic");
});

test("tablelogic companion binds validates, lifecycle hooks, and methods", () => {
  const source = `
    table Customer {
        code: String(20) { notNull = true; };
        creditLimit: Decimal(18, 2);
        primaryKey(code);
    }
    tablelogic CustomerLogic for Customer {
        validate creditLimit(val, oldVal) {
            if (val < 0) throw new Error("negative");
        }
        beforeInsert(rec, ctx) {
            rec.code = rec.code.trim();
        }
        public calculateRiskScore(rec) {
            return "STANDARD";
        }
    }
  `;
  const model = parseTableDocument(source);
  assert.equal(model.logicName, "CustomerLogic");
  assert.equal(model.fields[1].validate.home, "logic");
  assert.equal(model.fields[1].validate.oldParam, "oldVal");
  assert.equal(model.triggers[0].name, "beforeInsert");
  assert.equal(model.methods[0].name, "calculateRiskScore");
  const again = parseTableDocument(emitDocument(model).combined);
  assert.equal(again.methods[0].name, "calculateRiskScore");
  assert.match(again.triggers[0].body, /rec\.code\.trim\(\)/);
});

test("flowFromIr prefers filter_dsl over placeholder", () => {
  const model = documentFromDetails("User", {
    definition: {
      columns: [{ name: "username", data_type: "String(50)", is_nullable: false }],
      primary_key: ["username"],
      flow_fields: [
        {
          name: "activeSessionCount",
          func: "Count",
          target_table: "UserSession",
          target_column: null,
          filter_dsl: "username = username && sessionState == \"Active\"",
          index_columns: ["username"],
        },
      ],
    },
    summary: { object_name: "User" },
  });
  const flow = model.fields.find((f) => f.name === "activeSessionCount");
  assert.ok(flow?.computed?.includes("sessionState"));
  assert.doesNotMatch(flow?.computed || "", /1 == 1/);
});

test("definition JSON becomes a table document and a logic companion", () => {
  const model = documentFromDetails("Note", {
    summary: { object_name: "Note", package_name: "bos.simple_test", caption: "Note" },
    definition: {
      caption: "Note",
      table_type: "Normal",
      data_per_company: true,
      primary_key: ["code"],
      columns: [
        { name: "code", sql_type: "VARCHAR(20)", is_nullable: false, is_unique: true, caption: "code" },
        { name: "content", sql_type: "VARCHAR(100)", is_nullable: true, caption: "Content" },
      ],
      indexes: [{ name: "note_code", columns: ["code"] }],
      triggers: [{ name: "onInsert", params: ["rec", "ctx"], script: "rec.content = (rec.content || \"\").trim();" }],
    },
    relations: [],
  }, [{
    kind: "tablelogic",
    details: {
      definition: {
        name: "NoteLogic",
        target_table: "Note",
        field_validations: [{ field_name: "content", param_name: "val", script: "if (!val) throw new Error(\"empty\");" }],
        triggers: [],
        methods: [],
      },
    },
  }]);
  assert.equal(model.packageName, "bos.simple_test");
  assert.equal(model.fields[0].dataType, "String(20)");
  assert.equal(model.fields[0].isPrimaryKey, true);
  assert.equal(model.fields[1].caption, "Content");
  assert.equal(model.fields[1].validate.home, "logic");
  assert.equal(model.keys.length, 0);
  assert.match(emitDocument(model).logicScript, /tablelogic NoteLogic for Note/);
});

test("primary key forces notNull and document status is explicit", () => {
  const model = parseTableDocument("table Order {\n    no: String(20);\n}\n");
  model.tableType = "Document";
  model.fields[0].isPrimaryKey = true;
  syncPrimaryKey(model);
  assert.deepEqual(model.primaryKey, ["no"]);
  assert.equal(model.fields[0].notNull, true);
  addDocumentStatus(model);
  assert.equal(model.fields[1].name, "status");
  assert.equal(model.fields[1].defaultVal, '"Draft"');
  ensureValidate(model.fields[1]);
  assert.equal(model.fields[1].validate.home, "logic");
  assert.match(emitDocument(model).logicScript, /validate status\(val\)/);
});

test("semantic sub-data types are correctly parsed, applied, and emitted", () => {
  const field = createField({ name: "code", dataType: "Code(20)" });
  assert.equal(typeParts(field.dataType).base, "Code");
  assert.equal(typeParts(field.dataType).length, "20");
  applyBaseType(field, "Name");
  assert.equal(field.dataType, "Name(20)");
  applyLength(field, "100");
  assert.equal(field.dataType, "Name(100)");

  applyBaseType(field, "Money");
  assert.equal(field.dataType, "Money");

  applyBaseType(field, "PostingDate");
  assert.equal(field.dataType, "PostingDate");

  applyBaseType(field, "Enum");
  assert.equal(field.dataType, "Enum(Status)");

  const doc = parseTableDocument(`table Customer {
    code: Code(20);
    name: Name(100);
    creditLimit: Money;
    balance: Amount;
    rating: Rating;
    postingDate: PostingDate;
    email: Email;
    primaryKey(code);
    key(name, email);
}`);
  assert.equal(doc.fields[0].dataType, "Code(20)");
  assert.equal(doc.fields[1].dataType, "Name(100)");
  assert.equal(doc.fields[2].dataType, "Money");
  assert.equal(doc.fields[3].dataType, "Amount");
  assert.equal(doc.fields[4].dataType, "Rating");
  assert.equal(doc.fields[5].dataType, "PostingDate");
  assert.equal(doc.fields[6].dataType, "Email");
  assert.deepEqual(doc.primaryKey, ["code"]);
  assert.deepEqual(doc.keys[0].fields, ["name", "email"]);

  const emitted = emitDocument(doc).combined;
  assert.match(emitted, /code:\s*Code\(20\)/);
  assert.match(emitted, /name:\s*Name\(100\)/);
  assert.match(emitted, /creditLimit:\s*Money/);
  assert.match(emitted, /balance:\s*Amount/);
  assert.match(emitted, /key\(name,\s*email\)/);
});

test("toCamelCaseIdentifier and toPascalCaseIdentifier cleanly convert business captions", () => {
  assert.equal(toCamelCaseIdentifier("Tax Registration No."), "taxRegistrationNo");
  assert.equal(toCamelCaseIdentifier("Customer Code"), "customerCode");
  assert.equal(toCamelCaseIdentifier("Unit Price (LCY)"), "unitPriceLcy");
  assert.equal(toCamelCaseIdentifier("Is Active?"), "isActive");
  assert.equal(toCamelCaseIdentifier(""), "");

  assert.equal(toPascalCaseIdentifier("purchase invoice header"), "PurchaseInvoiceHeader");
  assert.equal(toPascalCaseIdentifier("Customer"), "Customer");

  // New field with default name allows auto-sync
  const newField = createField({ name: "field_1" });
  assert.equal(newField._nameManuallyEdited, false);

  // Existing field with established name is protected from unintended overwrite
  const existingField = createField({ name: "taxRegistrationNo" });
  assert.equal(existingField._nameManuallyEdited, true);
});

test("FIELD_PRESETS contains essential enterprise building blocks", () => {
  const ids = FIELD_PRESETS.map((p) => p.id);
  assert.ok(ids.includes("audit_stamp"));
  assert.ok(ids.includes("address_block"));
  assert.ok(ids.includes("contact_details"));
  assert.ok(ids.includes("financial_line"));
  assert.ok(ids.includes("status_workflow"));

  const auditPreset = FIELD_PRESETS.find((p) => p.id === "audit_stamp");
  assert.equal(auditPreset.fields.length, 4);
  assert.deepEqual(auditPreset.fields.map((f) => f.name), ["createdAt", "createdBy", "modifiedAt", "modifiedBy"]);
});

test("parseSpreadsheetFields cleanly parses tab-separated and CSV schemas", () => {
  const tsvInput = `First Name\tString\t50\tRequired
Last Name\tString\t50\tRequired
Email Address\tEmail\t100\tUnique
Credit Limit\tDecimal\t18, 2
Active\tBoolean`;

  const parsed = parseSpreadsheetFields(tsvInput);
  assert.equal(parsed.length, 5);
  assert.equal(parsed[0].name, "firstName");
  assert.equal(parsed[0].caption, "First Name");
  assert.equal(parsed[0].dataType, "String(50)");
  assert.equal(parsed[0].notNull, true);

  assert.equal(parsed[2].name, "emailAddress");
  assert.equal(parsed[2].dataType, "Email(100)");
  assert.equal(parsed[2].unique, true);

  assert.equal(parsed[3].name, "creditLimit");
  assert.equal(parsed[3].dataType, "Decimal(18, 2)");

  assert.equal(parsed[4].name, "active");
  assert.equal(parsed[4].dataType, "Boolean");
});

test("generateCompanionPages generates valid BOS syntax for List and Card pages", () => {
  const table = createEmptyTable("Vendor");
  table.caption = "Vendor Master";
  table.fields = [
    createField({ name: "code", caption: "Vendor Code", dataType: "Code(20)", isPrimaryKey: true, notNull: true }),
    createField({ name: "name", caption: "Vendor Name", dataType: "Name(100)", notNull: true }),
    createField({ name: "taxRegistrationNo", caption: "Tax Registration No.", dataType: "String(30)" }),
    createField({ name: "balance", caption: "Current Balance", dataType: "Amount" }),
    createField({ name: "secretApiKey", caption: "API Secret Key", dataType: "Secret" }),
    createField({ name: "createdAt", caption: "Created At", dataType: "DateTime", notNull: true }),
    createField({ name: "createdBy", caption: "Created By", dataType: "String(50)", notNull: true }),
  ];

  const result = generateCompanionPages(table);
  assert.equal(result.listPageName, "VendorList");
  assert.equal(result.cardPageName, "VendorCard");

  // List page checks
  assert.match(result.listPageCode, /page VendorList for Vendor/);
  assert.match(result.listPageCode, /pageType = Worksheet;/);
  assert.match(result.listPageCode, /cardPage = VendorCard;/);
  assert.match(result.listPageCode, /field\(code\)/);
  assert.match(result.listPageCode, /field\(name\)/);
  // Sensitive field excluded from list repeater
  assert.doesNotMatch(result.listPageCode, /field\(secretApiKey\)/);

  // Card page checks
  assert.match(result.cardPageCode, /page VendorCard for Vendor/);
  assert.match(result.cardPageCode, /pageType = Card;/);
  assert.match(result.cardPageCode, /group\(General\)/);
  assert.match(result.cardPageCode, /group\(Audit\)/);
  assert.match(result.cardPageCode, /field\(createdAt\)/);
});

test("normalizeTableModel produces a stable emitDocument baseline until model is edited", () => {
  const details = {
    summary: { object_name: "Currency", package_name: "bos.core", caption: "Currency" },
    definition: {
      caption: "Currency",
      table_type: "Normal",
      data_per_company: true,
      primary_key: ["code"],
      field_groups: [{ name: "DropDown", fields: ["code", "description"] }],
      columns: [
        { name: "code", sql_type: "VARCHAR(10)", is_nullable: false, is_primary_key: true, caption: "Code" },
        { name: "description", sql_type: "VARCHAR(50)", is_nullable: true, caption: "Description" },
      ],
    },
    relations: [],
  };

  const hydrated = documentFromDetails("Currency", details);
  const model = createEmptyTable("Currency");
  adoptModel(model, hydrated);
  assert.deepEqual(model.fieldGroups, [{ id: hydrated.fieldGroups[0].id, name: "DropDown", fields: ["code", "description"] }]);

  normalizeTableModel(model);
  const baseline = emitDocument(model).combined;

  // Repeated normalizations/emissions on an untouched model must match baseline identically
  normalizeTableModel(model);
  assert.equal(emitDocument(model).combined, baseline);

  // Modifying a property changes emitted script away from baseline; reverting restores baseline
  model.fields[1].caption = "Currency Name";
  normalizeTableModel(model);
  assert.notEqual(emitDocument(model).combined, baseline);

  model.fields[1].caption = "Description";
  normalizeTableModel(model);
  assert.equal(emitDocument(model).combined, baseline);
});

test("DATA_CLASSIFICATIONS options are unique and dataClassification round-trips across AST and IR", () => {
  const values = DATA_CLASSIFICATIONS.map((c) => c.value);
  const labels = DATA_CLASSIFICATIONS.map((c) => c.label);
  assert.equal(new Set(values).size, values.length);
  assert.equal(new Set(labels).size, labels.length);
  assert.equal(normalizeDataClassification("EndUserIdentifiableInformation"), "EUII");
  assert.equal(normalizeDataClassification('"CustomerContent"'), "CustomerContent");

  const parsed = parseTableDocument(`
    table Patient {
        dataClassification = CustomerContent;
        id: UUID;
        email: String(100) {
            dataClassification = EndUserIdentifiableInformation;
        };
        primaryKey(id);
    }
  `);
  assert.equal(parsed.dataClassification, "CustomerContent");
  assert.equal(parsed.fields[1].dataClassification, "EUII");

  const emitted = emitDocument(parsed).tableScript;
  assert.match(emitted, /dataClassification = CustomerContent;/);
  assert.match(emitted, /dataClassification = EUII;/);

  const fromIr = documentFromDetails("Patient", {
    summary: { object_name: "Patient" },
    definition: {
      data_classification: "CustomerContent",
      primary_key: ["id"],
      columns: [
        { name: "id", sql_type: "UUID", is_nullable: false },
        { name: "email", sql_type: "VARCHAR(100)", is_nullable: true, data_classification: "EUII" },
      ],
    },
  });
  assert.equal(fromIr.dataClassification, "CustomerContent");
  assert.equal(fromIr.fields[1].dataClassification, "EUII");
});

test("conditional table relation parses, round-trips, and emits cleanly", () => {
  const bosSource = `
table SalesLine {
    lineType: String(20);
    no: Code(20) {
        relation = [
            when (lineType == "G/L Account") => GLAccount.no where (directPosting == true),
            when (lineType == "Item") => Item.no where (blocked == false),
            default => StandardText.code
        ];
    };
}
`;
  const parsed = parseTableDocument(bosSource);
  assert.equal(parsed.fields[1].name, "no");
  assert.equal(parsed.fields[1].relationMode, "conditional");
  assert.equal(parsed.fields[1].relationBranches.length, 3);
  assert.equal(parsed.fields[1].relationBranches[0].condition, 'lineType == "G/L Account"');
  assert.equal(parsed.fields[1].relationBranches[0].table, "GLAccount");
  assert.equal(parsed.fields[1].relationBranches[0].field, "no");
  assert.equal(parsed.fields[1].relationBranches[0].filter, "directPosting == true");

  assert.equal(parsed.fields[1].relationBranches[1].condition, 'lineType == "Item"');
  assert.equal(parsed.fields[1].relationBranches[1].table, "Item");
  assert.equal(parsed.fields[1].relationBranches[1].field, "no");
  assert.equal(parsed.fields[1].relationBranches[1].filter, "blocked == false");

  assert.equal(parsed.fields[1].relationBranches[2].condition, "");
  assert.equal(parsed.fields[1].relationBranches[2].table, "StandardText");
  assert.equal(parsed.fields[1].relationBranches[2].field, "code");
  assert.equal(parsed.fields[1].relationBranches[2].filter, "");

  const emitted = emitDocument(parsed).tableScript;
  assert.match(emitted, /relation = \[/);
  assert.match(emitted, /when \(lineType == "G\/L Account"\) => GLAccount\.no where \(directPosting == true\),/);
  assert.match(emitted, /when \(lineType == "Item"\) => Item\.no where \(blocked == false\),/);
  assert.match(emitted, /default => StandardText\.code/);

  // Test documentFromDetails with conditional_relation from backend IR
  const fromIr = documentFromDetails("SalesLine", {
    summary: { object_name: "SalesLine" },
    definition: {
      columns: [
        { name: "lineType", sql_type: "VARCHAR(20)" },
        {
          name: "no",
          sql_type: "VARCHAR(20)",
          conditional_relation: [
            { condition: 'lineType == "Item"', target_table: "Item", target_column: "no", table_filter: "blocked == false" },
            { condition: null, target_table: "StandardText", target_column: "code", table_filter: null },
          ],
        },
      ],
    },
  });
  assert.equal(fromIr.fields[1].relationMode, "conditional");
  assert.equal(fromIr.fields[1].relationBranches.length, 2);
  assert.equal(fromIr.fields[1].relationBranches[0].table, "Item");
  assert.equal(fromIr.fields[1].relationBranches[1].table, "StandardText");
});



