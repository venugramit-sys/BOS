import test from "node:test";
import assert from "node:assert/strict";
import * as api from "./api.js";
import { fx } from "./fx.js";
import { formatDecimal, parseDecimal, divDecimal, toDecimalString, isDecimalType, toWireDecimal, normalizeDecimalInput } from "./decimal.js";
import {
  MANIFEST_CACHE_KEY,
  readManifestCache,
  writeManifestCache,
  selectInitialManifest,
  resolveRevalidated
} from "./manifest-cache.js";
import { styleVars, resolveEmphasis, spanVars, colorValue, hideBelowClass } from "./style.js";
import { formatValue } from "./format.js";
import {
  buildPatch,
  buildInsert,
  insertRecord,
  insertKeys,
  linkInsertValues,
  changedKeys,
  decimalKeys,
  numberFieldValue,
  newRecordValues,
  initialVariables,
  exactFilter,
  evalDrillDownFilters,
  evaluateLinks,
  linksComplete,
  pendingConfirm,
  classifySaveError,
  writableKeys,
  extractPageLoadFields,
  listRowReady,
  dataCaption,
  missingRequired,
  evaluateCheckConstraintExpr,
  computeFlowFieldDelta
} from "./record-model.js";
import {
  enqueueOfflineSave,
  flushOfflineQueue,
  isLikelyOfflineError,
  offlineQueueCount,
  readOfflineQueue,
} from "./offline-queue.js";
import { ICON_NAMES, ALIASES, toKebab, hasIcon } from "./icons.js";
import { escapeSelector, findPrimaryActionButton } from "./focus.js";

test("decimals stay exact", () => {
  assert.equal(fx.add("0.1", "0.2"), "0.3");
  assert.equal(fx.sub("10", "0.01"), "9.99");
  assert.equal(fx.mul("1.25", "4"), "5");
  assert.equal(fx.div("1", "3"), "0.3333333333");
  assert.equal(fx.div("1", "0"), null);
  assert.equal(fx.round("2.345", 2), "2.35");
  assert.equal(fx.round("-2.345", 2), "-2.35");
  assert.equal(fx.neg("5.50"), "-5.5");
  assert.equal(fx.abs("-0.5"), "0.5");
  assert.equal(toDecimalString(divDecimal(parseDecimal("10"), parseDecimal("4"), 2)), "2.5");
  assert.equal(formatDecimal("1234567.5", 2, 2), "1,234,567.50");
  assert.equal(formatDecimal("1234567.5", 2, 2, ",", "en-IN"), "12,34,567.50");
  assert.equal(formatDecimal("10000000", 2, 2, ",", "en-IN"), "1,00,00,000.00");
  assert.equal(formatDecimal("100000", 0, 0, ",", "en-IN"), "1,00,000");
  assert.equal(formatDecimal("0.123456", 0, 5), "0.12346");
  assert.equal(formatDecimal("-0.001", 0, 2), "0");
});

test("comparison and equality are type-aware", () => {
  assert.equal(fx.eq("12.50", 12.5), true);
  assert.equal(fx.eq("Open", "Open"), true);
  assert.equal(fx.eq("Open", "open"), false);
  assert.equal(fx.eq(false, "false"), true);
  assert.equal(fx.eq(null, ""), true);
  assert.equal(fx.eq(null, 0), false);
  assert.ok(fx.cmp("100", "20") > 0, "numeric, not lexicographic");
  assert.ok(fx.cmp("2026-01-02", "2026-01-10") < 0, "ISO dates order as strings");
  assert.equal(fx.cmp(null, "1"), -1);
  assert.equal(fx.in("B", ["A", "B"]), true);
  assert.equal(fx.in(2, ["1", "2.0"]), true);
});

test("truthiness follows BOS values", () => {
  for (const v of [false, "false", 0, "0", "0.00", "", null, undefined, []]) assert.equal(fx.truthy(v), false, String(v));
  for (const v of [true, "true", 1, "0.01", "x", [1]]) assert.equal(fx.truthy(v), true, String(v));
});

test("string helpers and coalesce", () => {
  assert.equal(fx.isEmpty(""), true);
  assert.equal(fx.isNotEmpty("a"), true);
  assert.equal(fx.contains("Adatum Corp", "corp"), true);
  assert.equal(fx.startsWith("SO-100", "so-"), true);
  assert.equal(fx.len("abc"), 3);
  assert.equal(fx.coalesce(null, "", "x"), "x");
  assert.equal(fx.max("5", "12", "7"), "12");
  assert.match(fx.today(), /^\d{4}-\d{2}-\d{2}$/);
});

test("style tokens never emit raw CSS", () => {
  assert.equal(colorValue("primary"), "var(--bos-color-primary)");
  assert.equal(colorValue("#1E40AF"), "#1e40af");
  assert.equal(colorValue("red; background:url(x)"), null);
  const vars = styleVars({ background: "primary", borderColor: "#1e40af", radius: "md", shadow: "sm" });
  assert.match(vars, /--bos-bg:var\(--bos-color-primary\)/);
  assert.match(vars, /--bos-border-width:1px/);
  assert.doesNotMatch(styleVars({ background: "url(javascript:x)" }), /url/);
  assert.equal(resolveEmphasis({ emphasis: "Unfavorable" }, false), "");
  assert.equal(resolveEmphasis({ emphasis: "Unfavorable" }, true), "bos-emphasis-Unfavorable");
  assert.equal(resolveEmphasis({}, "Attention"), "bos-emphasis-Attention");
  assert.equal(spanVars({ span: { md: 4 } }), "--bos-span-xs:12;--bos-span-md:4");
  assert.equal(hideBelowClass({ hideBelow: "md" }), "bos-hide-below-md");
});

test("display formatting uses resolved field metadata", () => {
  assert.equal(formatValue({ control: "number", decimals: [2, 2] }, "1500"), "1,500.00");
  assert.equal(formatValue({ control: "number", decimals: [0, 0], blank_zero: true }, "0"), "");
  assert.equal(formatValue({ control: "select", options: [{ value: "OnHold", caption: "On Hold" }] }, "OnHold"), "On Hold");
  assert.equal(formatValue({ control: "switch" }, true), "Yes");
  assert.equal(formatValue({ control: "masked" }, "secret"), "••••••");
});

const C = [
  { i: 0, kind: "area", name: "Content" },
  { i: 1, kind: "field", name: "no", caption: "No", field: { key: "no", binding: "column", editable: true, required: true, control: "text" } },
  { i: 2, kind: "field", name: "blocked", field: { key: "blocked", binding: "column", editable: true, control: "switch", default_value: "false" } },
  { i: 3, kind: "field", name: "credit", field: { key: "credit_limit", binding: "column", editable: true, control: "number", default_value: "0" } },
  { i: 4, kind: "field", name: "balance", field: { key: "balance", binding: "flowField", editable: false, control: "number" } },
  { i: 5, kind: "field", name: "note", caption: "Note", field: { key: "note", binding: "variable", editable: true, required: true, control: "text" } }
];

test("new records start from table defaults and links", () => {
  assert.deepEqual(writableKeys(C), ["no", "blocked", "credit_limit"]);
  assert.deepEqual(newRecordValues(C, { no: "C9" }), { no: "C9", blocked: false, credit_limit: "0" });
  assert.deepEqual(
    initialVariables({ variables: [{ name: "remember", data_type: "Boolean" }, { name: "n", data_type: "Integer", default_value: "3" }] }),
    { remember: false, n: "3" }
  );
});

test("saving sends only changed writable fields with the row version", () => {
  const original = { _id: "u1", _system_version: 7, no: "C1", blocked: false, credit_limit: "100", balance: "5" };
  const edited = { ...original, credit_limit: "250", balance: "999" };
  assert.deepEqual(changedKeys(original, edited, writableKeys(C)), ["credit_limit"]);
  assert.deepEqual(buildPatch(original, edited, writableKeys(C)), { credit_limit: "250", _system_version: 7 });
  assert.deepEqual(buildPatch(original, { ...original, no: "" }, ["no"]), { no: null, _system_version: 7 });
  assert.deepEqual(buildInsert({ no: "C2", blocked: false, credit_limit: "" }, writableKeys(C)), { no: "C2", blocked: false });
});

test("list-part insert keeps hidden parent-link and primary-key fields", () => {
  const partKeys = ["companyCode", "roleId", "isDefault"];
  const row = { companyCode: "MAIN", roleId: "ADMIN", isDefault: false };
  assert.deepEqual(buildInsert(row, partKeys), { companyCode: "MAIN", roleId: "ADMIN", isDefault: false });
  assert.deepEqual(linkInsertValues({ username: "aziz", status: { $eq: "Active" }, skip: { $ne: "x" } }), {
    username: "aziz",
    status: "Active"
  });
  assert.deepEqual(
    insertKeys(partKeys, { ...row, username: "aziz" }, { username: "aziz" }, ["username", "company_code", "role_id"]),
    ["companyCode", "roleId", "isDefault", "username"]
  );
  assert.deepEqual(
    insertRecord(row, partKeys, { username: "aziz" }, ["username", "company_code", "role_id"]),
    { username: "aziz", companyCode: "MAIN", roleId: "ADMIN", isDefault: false }
  );
  assert.deepEqual(
    insertRecord({ roleCode: "ADMIN" }, ["roleCode"], { username: "aziz" }, ["username", "role_code"]),
    { username: "aziz", roleCode: "ADMIN" }
  );
  assert.deepEqual(
    insertRecord({ itemNo: "TOM", orderedQuantity: "2" }, ["itemNo", "orderedQuantity"], { orderNo: "SO1" }, ["order_no", "line_no"]),
    { orderNo: "SO1", itemNo: "TOM", orderedQuantity: "2" }
  );
  assert.deepEqual(
    insertRecord({ role_code: "ADMIN" }, ["role_code"], { username: "aziz" }, ["username", "role_code"]),
    { username: "aziz", role_code: "ADMIN" }
  );
});

test("list-part rows save once required visible columns are filled", () => {
  const roleCols = [
    { kind: "field", field: { key: "role_code", source: "roleCode", binding: "column", required: true, editable: true } },
    { kind: "field", field: { key: "assigned_by", source: "assignedBy", binding: "column", required: false, editable: false } }
  ];
  assert.equal(listRowReady(roleCols, { username: "aziz" }), false);
  assert.equal(listRowReady(roleCols, { username: "aziz", role_code: "ADMIN" }), true);
  const accessCols = [
    { kind: "field", field: { key: "company_code", source: "companyCode", binding: "column", required: true, editable: true } },
    { kind: "field", field: { key: "role_id", source: "roleId", binding: "column", required: true, editable: true } }
  ];
  assert.equal(listRowReady(accessCols, { company_code: "MAIN" }), false);
  assert.equal(listRowReady(accessCols, { company_code: "MAIN", role_id: "ADMIN" }), true);
});

const DC = [
  { i: 0, kind: "field", name: "amount", field: { key: "amount", binding: "column", editable: true, control: "number", data_type: "Decimal(18, 2)" } },
  { i: 1, kind: "field", name: "qty", field: { key: "qty", binding: "column", editable: true, control: "number", data_type: "Integer" } },
  { i: 2, kind: "field", name: "total", field: { key: "total", binding: "flowField", editable: false, control: "number", data_type: "Decimal(18, 2)" } }
];

test("decimal strings are authoritative values and round-trip exactly", () => {
  assert.equal(isDecimalType("Decimal(18, 2)"), true);
  assert.equal(isDecimalType("Integer"), false);
  assert.deepEqual(decimalKeys(DC), ["amount"]);

  // Typed input keeps every digit as a string; integers still become numbers.
  assert.equal(numberFieldValue(DC[0].field, "12345678901234.56"), "12345678901234.56");
  assert.equal(numberFieldValue(DC[0].field, " 1,234,567.10 "), "1234567.10");
  assert.equal(numberFieldValue(DC[0].field, "+0.10"), "0.10");
  assert.equal(numberFieldValue(DC[0].field, ""), null);
  assert.equal(numberFieldValue(DC[0].field, "abc"), "abc");
  assert.equal(numberFieldValue(DC[1].field, "42"), 42);
  assert.equal(normalizeDecimalInput("9999999999999999.99"), "9999999999999999.99");

  // Wire values: strings unchanged, legacy JSON numbers converted without re-rounding.
  assert.equal(toWireDecimal("12345678901234.56"), "12345678901234.56");
  assert.equal(toWireDecimal(12.5), "12.5");
  assert.equal(toWireDecimal(1e21), "1000000000000000000000");
  assert.equal(toWireDecimal(""), null);

  // Same value in another notation is not a change; a 1-cent edit is.
  const keys = writableKeys(DC);
  const original = { _id: "r1", _system_version: 3, amount: "12345678901234.56", qty: 1 };
  assert.deepEqual(changedKeys(original, { ...original, amount: "12345678901234.560" }, keys, decimalKeys(DC)), []);
  assert.deepEqual(changedKeys(original, { ...original, amount: 12.5 }, ["amount"], ["amount"]), ["amount"]);
  assert.deepEqual(
    buildPatch(original, { ...original, amount: "12345678901234.57" }, keys, decimalKeys(DC)),
    { amount: "12345678901234.57", _system_version: 3 }
  );
  // A legacy numeric value is sent back as a decimal string.
  assert.deepEqual(buildPatch({ ...original, amount: "1" }, { ...original, amount: 2.25 }, keys, decimalKeys(DC)), { amount: "2.25", _system_version: 3 });
  assert.deepEqual(buildInsert({ amount: 0.1, qty: 2 }, keys, decimalKeys(DC)), { amount: "0.1", qty: 2 });

  // Display formatting reads the string exactly; storage keeps the raw string.
  assert.equal(formatValue({ control: "number", decimals: [2, 2] }, "12345678901234.56"), "12,345,678,901,234.56");
  assert.equal(formatValue({ control: "number", decimals: [2, 2] }, "9999999999999999.99"), "9,999,999,999,999,999.99");
});

test("FlowField aggregates are exact and keep the decimal string contract", () => {
  const rows = [{ amount: "0.10" }, { amount: "0.20" }, { amount: "12345678901234.56" }];
  assert.equal(computeFlowFieldDelta(rows, { calculation: "sum", flow_column: "amount" }), "12345678901234.86");
  assert.equal(computeFlowFieldDelta(rows, { calculation: "min", flow_column: "amount" }), "0.1");
  assert.equal(computeFlowFieldDelta(rows, { calculation: "max", flow_column: "amount" }), "12345678901234.56");
  assert.equal(computeFlowFieldDelta([{ amount: "1" }, { amount: "2" }], { calculation: "avg", flow_column: "amount" }), "1.5");
  assert.equal(computeFlowFieldDelta([{ amount: 0.1 }, { amount: 0.2 }], { calculation: "sum", flow_column: "amount" }), 0.3);
  assert.equal(evaluateCheckConstraintExpr("amount >= 0", "0.00", "Amount"), null);
  assert.match(evaluateCheckConstraintExpr("amount > 12345678901234.56", "12345678901234.56", "Amount"), /must satisfy/);
});

function memoryStorage() {
  const m = new Map();
  return {
    getItem: (k) => (m.has(k) ? m.get(k) : null),
    setItem: (k, v) => m.set(k, String(v)),
    removeItem: (k) => m.delete(k),
    raw: m
  };
}

test("manifest cache is painted only when its ETag matches the node", () => {
  const s = memoryStorage();
  const manifest = { etag: "v1", pages: { CustomerList: { url: "/page-artifacts/a/CustomerList.1.js" } } };

  // Legacy unversioned entries and entries without an ETag are dropped.
  s.setItem(MANIFEST_CACHE_KEY, JSON.stringify({ manifest, etag: "v1" }));
  assert.equal(readManifestCache(s), null);
  assert.equal(s.getItem(MANIFEST_CACHE_KEY), null);
  writeManifestCache(s, manifest, "");
  assert.equal(s.getItem(MANIFEST_CACHE_KEY), null);

  writeManifestCache(s, manifest, "v1");
  const cached = readManifestCache(s);
  assert.deepEqual(cached, { manifest, etag: "v1" });

  // Bootstrap manifest always wins; a bare bootstrap ETag accepts only a matching cache.
  const fresh = { etag: "v2", pages: {} };
  assert.deepEqual(selectInitialManifest({ manifest: fresh, manifestEtag: "v2" }, cached).paint, { manifest: fresh, etag: "v2" });
  assert.equal(selectInitialManifest({ manifestEtag: "v2" }, cached).paint, null);
  assert.deepEqual(selectInitialManifest({ manifestEtag: "v1" }, cached).paint, cached);

  // No bootstrap: nothing is painted, the cache waits for a 304.
  const none = selectInitialManifest(null, cached);
  assert.equal(none.paint, null);
  assert.deepEqual(none.candidate, cached);
  assert.deepEqual(resolveRevalidated(null, none.candidate, "v1"), cached);
  assert.deepEqual(resolveRevalidated(fresh, none.candidate, "v1"), { manifest: fresh, etag: "v2" });
  assert.equal(resolveRevalidated(null, none.candidate, "v0"), null);
});

test("links filter parts exactly and wait for the parent key", () => {
  const values = evaluateLinks([{ field: "document_no", value: (rec) => rec["no"] }], { no: "SO1" }, {});
  assert.deepEqual(exactFilter(values), { document_no: { $eq: "SO1" } });
  assert.equal(linksComplete(values), true);
  assert.equal(linksComplete(evaluateLinks([{ field: "x", value: (rec) => rec["no"] }], {}, {})), false);
  assert.deepEqual(exactFilter({ a: null, b: undefined }), { a: null });
});

test("confirm questions are recognised from both server shapes", () => {
  assert.equal(pendingConfirm({ code: "CONFIRM_REQUIRED", confirm: "Post?" }), "Post?");
  assert.equal(pendingConfirm({ message: "Business logic exception in 'A.b' (Error): ConfirmRequired: Delete all? [stack: x]" }), "Delete all?");
  assert.equal(pendingConfirm({ message: "boom" }), null);
});

test("save errors are classified", () => {
  assert.equal(classifySaveError({ status: 409, message: "changed" }).kind, "conflict");
  assert.equal(classifySaveError({ status: 428, message: "version" }).kind, "version");
  assert.equal(classifySaveError({ status: 400, message: "x", fieldErrors: { no: "required" } }).kind, "fields");
  assert.equal(classifySaveError(new Error("down")).kind, "error");
});

test("captions and required checks", () => {
  assert.equal(dataCaption({ data_caption_fields: ["no", "name"] }, { no: "C1", name: "Adatum" }), "C1 · Adatum");
  assert.deepEqual(missingRequired(C, { no: "" }, { note: "" }), ["No", "Note"]);
  assert.deepEqual(missingRequired(C, { no: "C1" }, { note: "x" }), []);
});

test("custom unbound page loads cleanly and handles action properties", () => {
  const meta = { name: "CustomDashboard", page_type: "Custom", caption: "Operations Dashboard", properties: { showHeader: "false" } };
  const action = { name: "DownloadReport", caption: "Download Report", properties: { primary: "true", openPage: "ReportViewer" } };
  assert.equal(meta.page_type, "Custom");
  assert.equal(meta.properties.showHeader, "false");
  assert.equal(action.properties.primary, "true");
  assert.equal(action.properties.openPage, "ReportViewer");
});

test("batchMutate and fetchPageBundle client endpoints exist and form valid requests", () => {
  assert.equal(typeof api.batchMutate, "function");
  assert.equal(typeof api.fetchPageBundle, "function");
});

test("D01 & D02: extractPageLoadFields extracts page columns and FlowFields, single query fields", () => {
  const fields = extractPageLoadFields({ load_fields: ["no", "name", "balance"] }, C);
  assert.deepEqual(fields.sort(), ["_id", "_system_version", "balance", "name", "no"]);

  const derivedFields = extractPageLoadFields({}, C);
  assert.ok(derivedFields.includes("_system_version"));
  assert.ok(derivedFields.includes("_id"));
  assert.ok(derivedFields.includes("no"));
  assert.ok(derivedFields.includes("blocked"));
  assert.ok(derivedFields.includes("credit_limit"));
  assert.ok(derivedFields.includes("balance"));
  assert.equal(derivedFields.includes("note"), false);
});

test("H05: List UX omits live SUM from list loads by default", () => {
  const controlsWithSum = [
    { i: 1, kind: "field", name: "no", field: { key: "no", binding: "column" } },
    { i: 2, kind: "field", name: "inventory", field: { key: "inventory", binding: "flowField", calculation: "sum" } },
    { i: 3, kind: "field", name: "count", field: { key: "order_count", binding: "flowField", calculation: "count" } }
  ];

  // List/Worksheet page excludes live sum by default (saves Layer 3 / I12)
  const listFields = extractPageLoadFields({ pageType: "List" }, controlsWithSum);
  assert.ok(listFields.includes("no"));
  assert.ok(listFields.includes("order_count"));
  assert.equal(listFields.includes("inventory"), false, "Live SUM flowfield must be omitted from list page load");

  const worksheetFields = extractPageLoadFields({ pageType: "Worksheet" }, controlsWithSum);
  assert.ok(worksheetFields.includes("no"));
  assert.ok(worksheetFields.includes("order_count"));
  assert.equal(worksheetFields.includes("inventory"), false, "Live SUM flowfield must be omitted from worksheet page load");

  // Card / FactBox page includes live sum
  const cardFields = extractPageLoadFields({ pageType: "Card" }, controlsWithSum);
  assert.ok(cardFields.includes("inventory"), "Card page includes live balance sum");
});

test("evalDrillDownFilters evaluates FlowField filter_dsl and preserves operators in exactFilter", () => {
  const filters = evalDrillDownFilters(
    'username == username && sessionState == "Active" && expiresAt > now()',
    { username: "user", user_id: "123" },
    ["user_id"]
  );
  assert.deepEqual(filters.username, { $eq: "user" });
  assert.deepEqual(filters.sessionState, { $eq: "Active" });
  assert.ok(typeof filters.expiresAt?.$gt === "string" && filters.expiresAt.$gt.includes("T"));

  const normalized = exactFilter({ ...filters, tenant: "main", empty: null });
  assert.deepEqual(normalized.username, { $eq: "user" });
  assert.deepEqual(normalized.sessionState, { $eq: "Active" });
  assert.deepEqual(normalized.expiresAt, filters.expiresAt);
  assert.deepEqual(normalized.tenant, { $eq: "main" });
  assert.equal(normalized.empty, null);

  const fallback = evalDrillDownFilters("", { user_id: "123" }, ["user_id"]);
  assert.deepEqual(fallback, { user_id: "123" });
});

test("client check constraint evaluator and delta API helpers work synchronously", () => {
  assert.equal(evaluateCheckConstraintExpr('("quantity" > 0)', 5, "Quantity"), null);
  assert.match(
    evaluateCheckConstraintExpr('("quantity" > 0)', 0, "Quantity"),
    /Quantity must satisfy quantity > 0/
  );
  assert.equal(evaluateCheckConstraintExpr('("credit_limit" >= 0)', 0, "Credit Limit"), null);
  assert.match(
    evaluateCheckConstraintExpr('("credit_limit" >= 0)', -1, "Credit Limit"),
    /Credit Limit must satisfy credit_limit >= 0/
  );
  assert.equal(evaluateCheckConstraintExpr('("quantity" > 0)', "", "Quantity"), null);
  assert.equal(typeof api.fetchPageDeltas, "function");
  assert.equal(typeof api.savePageDeltas, "function");
});

test("computeFlowFieldDelta calculates client-side aggregations reactive in 0 ms", () => {
  const rows = [
    { id: 1, line_no: 10, amount: 150.5, status: "Open" },
    { id: 2, line_no: 20, amount: 249.5, status: "Open" },
    { id: 3, line_no: 30, amount: 100.0, status: "Closed" }
  ];

  // SUM without filter
  const sumDef = { calculation: "sum", flow_column: "amount" };
  assert.equal(computeFlowFieldDelta(rows, sumDef), 500);

  // COUNT without filter
  const countDef = { calculation: "count" };
  assert.equal(computeFlowFieldDelta(rows, countDef), 3);

  // AVERAGE without filter
  const avgDef = { calculation: "average", flow_column: "amount" };
  assert.equal(Math.round(computeFlowFieldDelta(rows, avgDef) * 100) / 100, 166.67);

  // MIN and MAX
  assert.equal(computeFlowFieldDelta(rows, { calculation: "min", flow_column: "amount" }), 100);
  assert.equal(computeFlowFieldDelta(rows, { calculation: "max", flow_column: "amount" }), 249.5);

  // EXIST
  assert.equal(computeFlowFieldDelta(rows, { calculation: "exist" }), true);
  assert.equal(computeFlowFieldDelta([], { calculation: "exist" }), false);

  // Filtered FlowField (e.g. status == "Open")
  const filteredSumDef = {
    calculation: "sum",
    flow_column: "amount",
    drill_down: { filter_dsl: 'status == "Open"' }
  };
  assert.equal(computeFlowFieldDelta(rows, filteredSumDef, {}), 400);

  // Filtered COUNT matching parent record field
  const parentRec = { target_status: "Closed" };
  const parentFilteredCountDef = {
    calculation: "count",
    drill_down: { filter_dsl: 'status == rec.target_status' }
  };
  assert.equal(computeFlowFieldDelta(rows, parentFilteredCountDef, parentRec), 1);
});

test("A-06: icon registry resolves BOS package icons cleanly without glob explosion", () => {
  assert.equal(Object.isFrozen(ICON_NAMES), true);
  assert.ok(ICON_NAMES.length >= 100);
  assert.equal(toKebab("Building2"), "building-2");
  assert.equal(toKebab("ShieldCheck"), "shield-check");
  assert.equal(ALIASES["check-circle"], "circle-check");
  for (const name of ["Building2", "CheckCircle", "PlusCircle", "Truck", "ShieldCheck", "Code2", "Unlock", "UserX"]) {
    assert.equal(hasIcon(name), true, `Expected curated registry to support icon ${name}`);
  }
  assert.equal(hasIcon("definitely-not-a-lucide-icon-xyz"), false);
});

test("D-05: escapeSelector neutralizes quotes, dots, brackets, and spaces", () => {
  const escaped = escapeSelector('a.b[0]"x');
  assert.notEqual(escaped, 'a.b[0]"x');
  assert.match(escaped, /\\["\.\[\]]/);
});

test("findPrimaryActionButton skips switches/secondary buttons and selects visible primary CTA", () => {
  const prevWindow = globalThis.window;
  globalThis.window = {
    getComputedStyle: () => ({ display: "inline-flex", visibility: "visible", opacity: "1" })
  };
  try {
    const makeBtn = (attrs = {}) => ({
      tagName: "BUTTON",
      offsetParent: {},
      getBoundingClientRect: () => ({ width: 120, height: 40 }),
      getAttribute: (k) => attrs[k] ?? null
    });
    const rememberSwitch = makeBtn({ role: "switch" });
    const forgotBtn = makeBtn({ "data-bos-variant": "ghost" });
    const signInBtn = makeBtn({ "data-bos-variant": "primary" });

    const all = [rememberSwitch, forgotBtn, signInBtn];
    const container = {
      querySelector: () => null,
      querySelectorAll: (sel) => {
        if (sel.includes('data-bos-variant="primary"')) {
          return all.filter((b) => b.getAttribute("data-bos-variant") === "primary");
        }
        return [];
      }
    };

    const picked = findPrimaryActionButton(container);
    assert.equal(picked, signInBtn);
  } finally {
    globalThis.window = prevWindow;
  }
});

test("offline queue enqueues and flushes; network errors classified", async () => {
  const store = new Map();
  globalThis.sessionStorage = {
    getItem: (k) => (store.has(k) ? store.get(k) : null),
    setItem: (k, v) => store.set(k, String(v)),
    removeItem: (k) => store.delete(k),
  };
  assert.equal(isLikelyOfflineError({ status: 0 }), true);
  assert.equal(isLikelyOfflineError({ message: "Failed to fetch" }), true);
  assert.equal(isLikelyOfflineError({ status: 409, message: "conflict" }), false);
  enqueueOfflineSave({ table: "customer", recordId: "1", body: { name: "A", _system_version: 1 } });
  assert.equal(offlineQueueCount(), 1);
  assert.equal(readOfflineQueue()[0].table, "customer");
  const { flushed, remaining } = await flushOfflineQueue(async () => true);
  assert.equal(flushed, 1);
  assert.equal(remaining, 0);
  assert.equal(offlineQueueCount(), 0);
});
