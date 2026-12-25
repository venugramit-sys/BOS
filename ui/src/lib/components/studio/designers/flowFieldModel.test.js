import test, { describe } from "node:test";
import assert from "node:assert/strict";
import {
  FLOWFIELD_METHODS,
  OPERATORS,
  VALUE_MODES,
  createCondition,
  parseSingleCondition,
  parseConditions,
  formatSingleCondition,
  buildFilterString,
  parseFlowFieldFormula,
  buildFlowFieldFormula,
  isNumericType,
  suggestLinkConditions,
} from "./flowFieldModel.js";
import {
  parseTableDocument,
  emitDocument,
  syncPrimaryKey,
  documentFromDetails,
} from "./tableModel.js";

describe("flowFieldModel - Microsoft Dynamics NAV / BC FlowField Engine", () => {
  test("defines 7 enterprise FlowField methods with metadata", () => {
    assert.equal(FLOWFIELD_METHODS.length, 7);
    const ids = FLOWFIELD_METHODS.map((m) => m.id);
    assert.deepEqual(ids, ["sum", "count", "avg", "min", "max", "exist", "lookup"]);

    const sumMethod = FLOWFIELD_METHODS.find((m) => m.id === "sum");
    assert.equal(sumMethod.requiresField, true);
    assert.equal(sumMethod.numericOnly, true);
    assert.equal(sumMethod.defaultType, "Decimal(18, 2)");

    const countMethod = FLOWFIELD_METHODS.find((m) => m.id === "count");
    assert.equal(countMethod.requiresField, false);
    assert.equal(countMethod.defaultType, "Integer");

    const existMethod = FLOWFIELD_METHODS.find((m) => m.id === "exist");
    assert.equal(existMethod.requiresField, false);
    assert.equal(existMethod.defaultType, "Boolean");
  });

  test("parses single conditions across FIELD, CONST, and FILTER modes", () => {
    // FIELD mode with explicit this.id
    const c1 = parseSingleCondition("customerId == this.id");
    assert.equal(c1.targetField, "customerId");
    assert.equal(c1.operator, "==");
    assert.equal(c1.valueMode, "FIELD");
    assert.equal(c1.value, "id");

    // FIELD mode with rec.id
    const c2 = parseSingleCondition("tenantId == rec.tenantId");
    assert.equal(c2.targetField, "tenantId");
    assert.equal(c2.valueMode, "FIELD");
    assert.equal(c2.value, "tenantId");

    // CONST mode with string literal
    const c3 = parseSingleCondition('status == "Posted"');
    assert.equal(c3.targetField, "status");
    assert.equal(c3.operator, "==");
    assert.equal(c3.valueMode, "CONST");
    assert.equal(c3.value, "Posted");

    // CONST mode with boolean
    const c4 = parseSingleCondition("open == true");
    assert.equal(c4.targetField, "open");
    assert.equal(c4.valueMode, "CONST");
    assert.equal(c4.value, "true");

    // CONST mode with numeric literal
    const c5 = parseSingleCondition("amount > 100.50");
    assert.equal(c5.targetField, "amount");
    assert.equal(c5.operator, ">");
    assert.equal(c5.valueMode, "CONST");
    assert.equal(c5.value, "100.50");

    // FILTER mode with freeform expression
    const c6 = parseSingleCondition("postingDate in ('2026-01-01', '2026-12-31')");
    assert.equal(c6.targetField, "postingDate");
    assert.equal(c6.operator, "IN");
    assert.equal(c6.valueMode, "FILTER");
  });

  test("parses multiple mix-and-match conditions with connectors", () => {
    const raw = 'customerId == this.id && status == "Posted" && amount > 0';
    const conditions = parseConditions(raw);
    assert.equal(conditions.length, 3);

    assert.equal(conditions[0].targetField, "customerId");
    assert.equal(conditions[0].valueMode, "FIELD");
    assert.equal(conditions[0].value, "id");

    assert.equal(conditions[1].targetField, "status");
    assert.equal(conditions[1].valueMode, "CONST");
    assert.equal(conditions[1].value, "Posted");

    assert.equal(conditions[2].targetField, "amount");
    assert.equal(conditions[2].operator, ">");
    assert.equal(conditions[2].valueMode, "CONST");
    assert.equal(conditions[2].value, "0");
  });

  test("formats conditions and builds filter string", () => {
    const conditions = [
      createCondition({ targetField: "documentId", operator: "==", valueMode: "FIELD", value: "id" }),
      createCondition({ targetField: "status", operator: "==", valueMode: "CONST", value: "Approved", connector: "&&" }),
      createCondition({ targetField: "isDeleted", operator: "==", valueMode: "CONST", value: "false", connector: "&&" }),
    ];

    const filterStr = buildFilterString(conditions);
    assert.equal(filterStr, 'documentId == this.id && status == "Approved" && isDeleted == false');
  });

  test("parses full FlowField formulas and round-trips them", () => {
    const formula1 = 'sum(SalesLine.amount where { documentId == this.id && status == "Posted" })';
    const parsed1 = parseFlowFieldFormula(formula1);
    assert.ok(parsed1);
    assert.equal(parsed1.method, "sum");
    assert.equal(parsed1.targetTable, "SalesLine");
    assert.equal(parsed1.targetField, "amount");
    assert.equal(parsed1.conditions.length, 2);

    const rebuilt1 = buildFlowFieldFormula(parsed1);
    assert.equal(rebuilt1, formula1);

    // Count without field
    const formula2 = "count(OrderHeader where { customerId == this.id })";
    const parsed2 = parseFlowFieldFormula(formula2);
    assert.ok(parsed2);
    assert.equal(parsed2.method, "count");
    assert.equal(parsed2.targetTable, "OrderHeader");
    assert.equal(parsed2.targetField, "");
    assert.equal(parsed2.conditions.length, 1);

    const rebuilt2 = buildFlowFieldFormula(parsed2);
    assert.equal(rebuilt2, formula2);

    // Exist check
    const formula3 = 'exist(Contract where { customerId == this.id && active == true })';
    const parsed3 = parseFlowFieldFormula(formula3);
    assert.ok(parsed3);
    assert.equal(parsed3.method, "exist");
    const rebuilt3 = buildFlowFieldFormula(parsed3);
    assert.equal(rebuilt3, formula3);
  });

  test("suggestLinkConditions detects primary and foreign keys", () => {
    const currentTable = "Customer";
    const currentFields = [
      { name: "id", isPrimaryKey: true, dataType: "UUID" },
      { name: "name", dataType: "String(100)" },
    ];
    const targetFields = [
      { name: "id", isPrimaryKey: true, dataType: "UUID" },
      { name: "customerId", dataType: "UUID" },
      { name: "amount", dataType: "Decimal(18, 2)" },
    ];

    const suggested = suggestLinkConditions(currentTable, currentFields, targetFields);
    assert.equal(suggested.length, 1);
    assert.equal(suggested[0].targetField, "customerId");
    assert.equal(suggested[0].valueMode, "FIELD");
    assert.equal(suggested[0].value, "id");
  });

  test("isNumericType correctly identifies aggregatable numeric types", () => {
    assert.equal(isNumericType("Decimal(18, 2)"), true);
    assert.equal(isNumericType("Integer"), true);
    assert.equal(isNumericType("BigInt"), true);
    assert.equal(isNumericType("Money"), true);
    assert.equal(isNumericType("Currency"), true);
    assert.equal(isNumericType("String(50)"), false);
    assert.equal(isNumericType("Boolean"), false);
    assert.equal(isNumericType("UUID"), false);
  });

  test("tableModel preserves closing parenthesis on filtered computed FlowFields across parse/emit round-trip", () => {
    const source = `table SalesHeader {
    id: UUID {
        notNull = true;
    };
    totalAmount: Decimal(18, 2) {
        computed = sum(SalesLine.amount where { documentId == this.id });
    };
    companyCount: Integer {
        computed = count(Company where { code == this.code });
    };

    primaryKey(id);
}
`;
    const parsed = parseTableDocument(source, "SalesHeader");
    const totalField = parsed.fields.find((f) => f.name === "totalAmount");
    const countField = parsed.fields.find((f) => f.name === "companyCount");
    assert.equal(totalField?.computed, "sum(SalesLine.amount where { documentId == this.id })");
    assert.equal(countField?.computed, "count(Company where { code == this.code })");

    const reemitted = emitDocument(parsed).tableScript;
    assert.ok(reemitted.includes("computed = sum(SalesLine.amount where { documentId == this.id });"));
    assert.ok(reemitted.includes("computed = count(Company where { code == this.code });"));
  });

  test("tableModel syncPrimaryKey and documentFromDetails preserve custom composite PK order", () => {
    const model = {
      name: "OrderLine",
      fields: [
        { name: "orderId", isPrimaryKey: true, notNull: true },
        { name: "lineNo", isPrimaryKey: true, notNull: true },
        { name: "itemCode", isPrimaryKey: true, notNull: false },
        { name: "qty", isPrimaryKey: false, notNull: false },
      ],
      primaryKey: ["lineNo", "itemCode", "orderId"],
    };
    syncPrimaryKey(model);
    assert.deepEqual(model.primaryKey, ["lineNo", "itemCode", "orderId"]);
    assert.equal(model.fields.find((f) => f.name === "itemCode")?.notNull, true);

    const details = {
      summary: { object_name: "OrderLine", package_name: "bos.core" },
      definition: {
        primary_key: ["lineNo", "orderId"],
        columns: [
          { name: "orderId", data_type: "UUID", is_primary_key: true, is_nullable: false },
          { name: "lineNo", data_type: "Integer", is_primary_key: true, is_nullable: false },
          { name: "qty", data_type: "Integer", is_primary_key: false, is_nullable: true },
        ],
      },
    };
    const hydrated = documentFromDetails("OrderLine", details);
    assert.deepEqual(hydrated.primaryKey, ["lineNo", "orderId"]);
  });
});
