import test from "node:test";
import assert from "node:assert/strict";
import { formatISODate } from "../date-picker/evaluator.js";
import {
  applyColumnLayout,
  autosizeColumnWidth,
  checkCell,
  columnAggregate,
  columnLocked,
  coerceCell,
  columnsFromFields,
  columnsFromIr,
  compareCells,
  displayCell,
  distinctColumnValues,
  draftPayload,
  duplicateKeyProblems,
  exportToCsv,
  extendFill,
  fieldProblem,
  fieldProblems,
  getStatusTone,
  isBadgeColumn,
  matchOption,
  moveCell,
  nextTypeQuery,
  parseTsv,
  pastePlan,
  revealColumnScroll,
  rowMatches,
  selectionStats,
  toTsv
} from "./model.js";

test("table fields become locked calculated columns and editable entry columns", () => {
  const columns = columnsFromFields([
    { name: "id", dataType: "UUID", isPrimaryKey: true },
    { name: "quantity", caption: "Quantity", dataType: "Decimal(18, 2)" },
    { name: "amount", dataType: "Decimal(18, 2)", flowField: { method: "sum" } },
    { name: "posted", dataType: "Boolean" },
    { name: "unitPrice", caption: "Unit Price", dataType: "Decimal(18, 2)" }
  ]);
  assert.equal(columns[0].editable, false);
  assert.equal(columns[1].label, "Quantity");
  assert.equal(columns[1].editor, "number");
  assert.equal(columns[1].decimals, 2);
  assert.equal(columns[2].editable, false);
  assert.equal(columns[2].hint, "Calculated");
  assert.equal(columns[3].editor, "checkbox");
  assert.equal(columns[4].key, "unit_price");
  assert.equal(columns[4].fieldName, "unitPrice");
});

test("columnsFromIr converts BOS Page IR columns into worksheet column descriptors", () => {
  const irCols = [
    {
      caption: "Posting Date",
      name: "postingDate",
      field: {
        binding: "column",
        control: "date",
        data_type: "Date",
        editable: true,
        key: "posting_date",
        required: true,
        source: "postingDate"
      }
    },
    {
      caption: "Item No",
      name: "itemNo",
      field: {
        binding: "column",
        control: "text",
        data_type: "String(20)",
        editable: true,
        key: "item_no",
        source: "itemNo"
      }
    },
    {
      caption: "Quantity",
      name: "quantity",
      field: {
        binding: "column",
        control: "number",
        data_type: "Decimal(18, 5)",
        decimals: [5, 5],
        editable: true,
        key: "quantity",
        source: "quantity"
      }
    },
    {
      caption: "Line Amount",
      name: "amount",
      field: {
        binding: "column",
        control: "number",
        data_type: "Decimal(18, 2)",
        editable: false,
        key: "amount",
        source: "amount",
        flow_field: true
      }
    }
  ];

  const cols = columnsFromIr(irCols);
  assert.equal(cols.length, 4);

  assert.equal(cols[0].key, "posting_date");
  assert.equal(cols[0].label, "Posting Date");
  assert.equal(cols[0].editor, "date");
  assert.equal(cols[0].required, true);
  assert.equal(cols[0].editable, true);
  assert.equal(cols[0].quickEntry, true);

  assert.equal(cols[1].key, "item_no");
  assert.equal(cols[1].label, "Item No");
  assert.equal(cols[1].editor, "text");

  assert.equal(cols[2].key, "quantity");
  assert.equal(cols[2].editor, "number");
  assert.equal(cols[2].decimals, 5);
  assert.equal(cols[2].total, "sum");

  assert.equal(cols[3].key, "amount");
  assert.equal(cols[3].editable, false);
  assert.equal(cols[3].quickEntry, false);
  assert.equal(cols[3].hint, "Calculated");
});

test("posting date shorthand t becomes today", () => {
  const column = { editor: "date" };
  const today = formatISODate(new Date());
  assert.deepEqual(coerceCell(column, "t"), { value: today, error: "" });
  assert.deepEqual(coerceCell(column, "T"), { value: today, error: "" });
  assert.equal(
    coerceCell(column, "cm").value.endsWith("-31") ||
      coerceCell(column, "cm").value.endsWith("-30") ||
      coerceCell(column, "cm").value.endsWith("-28") ||
      coerceCell(column, "cm").value.endsWith("-29"),
    true
  );
  assert.equal(coerceCell(column, "not-a-date").error, "Enter a date");
});

test("quantity typed as pocket math or formula becomes a number", () => {
  const column = { editor: "number" };
  assert.deepEqual(coerceCell(column, "50*12"), { value: 600, error: "" });
  assert.deepEqual(coerceCell(column, "=1200*1.18"), { value: 1416, error: "" });
  assert.deepEqual(coerceCell(column, "1,500 + 250"), { value: 1750, error: "" });
  assert.equal(coerceCell(column, "abc").error, "Enter a number");
  assert.equal(checkCell({ required: true, editor: "number" }, "", null), "");
  assert.equal(fieldProblem({ required: true, label: "Quantity", editor: "number" }, "", null), "Quantity is required");
});

test("Enter skips locked columns and wraps to the next row", () => {
  const columns = [
    { editable: false, quickEntry: false },
    { editable: true, quickEntry: true },
    { editable: false, quickEntry: false },
    { editable: true, quickEntry: true }
  ];
  assert.deepEqual(moveCell(columns, 0, 1, 3, 1, "entry"), { row: 0, col: 3 });
  assert.deepEqual(moveCell(columns, 0, 3, 3, 1, "entry"), { row: 1, col: 1 });
  assert.deepEqual(moveCell(columns, 2, 3, 3, 1, "entry"), { row: 2, col: 3 });
});

test("copy and paste keep a block and skip locked cells", () => {
  const matrix = [
    ["DRILL", 50],
    ["SAW", 12]
  ];
  assert.deepEqual(parseTsv(toTsv(matrix)), [
    ["DRILL", "50"],
    ["SAW", "12"]
  ]);
  const plan = pastePlan(
    2,
    [{ key: "item", editable: false }, { key: "quantity", editable: true }],
    { row: 0, col: 0 },
    matrix
  );
  assert.deepEqual(plan, [
    { rowIndex: 0, colIndex: 1, key: "quantity", raw: 50 },
    { rowIndex: 1, colIndex: 1, key: "quantity", raw: 12 }
  ]);
});

test("fill continues a numeric step and copies text", () => {
  assert.deepEqual(extendFill([10, 20], 2), [30, 40]);
  assert.deepEqual(extendFill([100, 200, 300], 2), [400, 500]);
  assert.deepEqual(extendFill(["MAIN"], 2), ["MAIN", "MAIN"]);
});

test("search, column filter, and sort read the record values", () => {
  const columns = [
    { key: "item", editor: "text" },
    { key: "quantity", editor: "number" }
  ];
  const rows = [
    { item: "Drill", quantity: 5 },
    { item: "Saw", quantity: 40 }
  ];
  assert.equal(rowMatches(rows[0], columns, {}, "drill"), true);
  assert.equal(rowMatches(rows[0], columns, { quantity: "40" }, ""), false);
  assert.ok(compareCells(rows[0], rows[1], columns[1], "asc") < 0);
  assert.deepEqual(draftPayload({ item: "Saw", quantity: "", location: null }), { item: "Saw" });
});

test("selection status sums only numeric cells", () => {
  const stats = selectionStats([
    ["Drill", 10],
    ["Saw", 2.5]
  ]);
  assert.equal(stats.count, 4);
  assert.equal(stats.numeric, 2);
  assert.equal(stats.sum, 12.5);
  assert.equal(stats.average, 6.25);
});

test("typed letters build one search and a pause starts another", () => {
  assert.equal(nextTypeQuery("", "5", 0), "5");
  assert.equal(nextTypeQuery("5", "0", 40), "50");
  assert.equal(nextTypeQuery("50", "9", 900), "9");
});

test("work date w and a day number use the company work date", () => {
  const column = { editor: "date" };
  assert.deepEqual(coerceCell(column, "w", "2026-09-30"), { value: "2026-09-30", error: "" });
  assert.deepEqual(coerceCell(column, "15", "2026-09-30"), { value: "2026-09-15", error: "" });
  assert.equal(coerceCell(column, "t", "2026-09-30").value, formatISODate(new Date()));
});

test("filters accept an exact value, a range, and either-or", () => {
  const columns = [{ key: "quantity", editor: "number" }, { key: "location", editor: "text" }];
  const row = { quantity: 12, location: "EAST" };
  assert.equal(rowMatches(row, columns, { quantity: "10..20" }, ""), true);
  assert.equal(rowMatches(row, columns, { quantity: "=12" }, ""), true);
  assert.equal(rowMatches(row, columns, { quantity: "<>12" }, ""), false);
  assert.equal(rowMatches(row, columns, { location: "EAST|WEST" }, ""), true);
  assert.equal(rowMatches(row, columns, { location: "E*" }, ""), true);
});

test("column layout hides, reorders, and keeps a posting date visible", () => {
  const columns = [
    { key: "item", label: "Item", quickEntry: true },
    { key: "postingDate", label: "Posting date", keepVisible: true, quickEntry: true }
  ];
  const laid = applyColumnLayout(columns, {
    order: ["postingDate", "item"],
    hidden: ["postingDate", "item"],
    quickEntry: { item: false }
  });
  assert.deepEqual(laid.map((column) => column.key), ["postingDate"]);
  assert.equal(laid[0].quickEntry, true);
});

test("Enter skips a cell locked for this row", () => {
  const columns = [
    { key: "name", editable: true },
    { key: "length", editable: (row) => row?.typeName === "String" },
    { key: "caption", editable: true }
  ];
  const open = (column) => !columnLocked(column, { typeName: "Integer" }) && column.quickEntry !== false;
  assert.deepEqual(moveCell(columns, 0, 0, 2, 1, "entry", open), { row: 0, col: 2 });
});

test("a column can be locked for one row and open for another", () => {
  const column = { editable: (row) => row?.typeName === "String" };
  assert.equal(columnLocked(column, { typeName: "String" }), false);
  assert.equal(columnLocked(column, { typeName: "Integer" }), true);
  assert.equal(columnLocked({ editable: false }, null), true);
});

test("moving to the last column scrolls that column fully into view", () => {
  const gutter = 36;
  const widths = [64, 180, 140, 88, 96, 80, 92, 84, 160, 220];
  let left = gutter;
  for (let index = 0; index < widths.length - 1; index += 1) left += widths[index];
  const frozen = gutter + widths[0] + widths[1];
  const next = revealColumnScroll(0, 887, left, widths[9], frozen, 8);
  assert.ok(next > 0);
  assert.ok(left >= next + frozen);
  assert.ok(left + widths[9] + 8 <= next + 887);
});

test("a column already on screen does not scroll", () => {
  assert.equal(revealColumnScroll(0, 900, 400, 140, 280, 8), 0);
});

test("scrolling back uncovers a column hidden under the frozen columns", () => {
  const next = revealColumnScroll(500, 900, 300, 140, 280, 8);
  assert.equal(next, 20);
  assert.ok(300 >= next + 280);
});

test("typed text highlights the option that starts with it", () => {
  const locations = [
    { value: "MAIN", label: "MAIN" },
    { value: "EAST", label: "EAST" },
    { value: "WEST", label: "WEST" }
  ];
  const items = [
    { value: "DRILL-10", label: "Cordless drill" },
    { value: "SAW-02", label: "Circular saw" },
    { value: "BIT-04", label: "Driver bit" }
  ];
  assert.equal(matchOption(locations, "e"), "EAST");
  assert.equal(matchOption(locations, "ea"), "EAST");
  assert.equal(matchOption(items, "c"), "DRILL-10");
  assert.equal(matchOption(items, "dr"), "BIT-04");
  assert.equal(matchOption(items, "drill"), "DRILL-10");
  assert.equal(matchOption(locations, "z"), "");
});

test("getStatusTone and isBadgeColumn correctly classify statuses and types", () => {
  assert.equal(getStatusTone("Active"), "success");
  assert.equal(getStatusTone("pending"), "warning");
  assert.equal(getStatusTone("Locked"), "danger");
  assert.equal(getStatusTone("Internal"), "info");
  assert.equal(getStatusTone("unknown_value"), null);
  assert.equal(getStatusTone("admin"), null);

  assert.equal(isBadgeColumn({ key: "status" }), true);
  assert.equal(isBadgeColumn({ key: "user_type", editor: "select" }), true);
  assert.equal(isBadgeColumn({ key: "username" }), false);
  assert.equal(isBadgeColumn({ key: "email" }), false);
  assert.equal(isBadgeColumn({ key: "amount" }), false);
  assert.equal(isBadgeColumn({ key: "custom", badge: true }), true);
  assert.equal(isBadgeColumn({ key: "state" }), true);
});

test("displayCell formats ISO timestamps and dates into readable strings", () => {
  const dtCol = { editor: "dateTime" };
  const dCol = { editor: "date" };
  const numCol = { editor: "number", decimals: 2 };

  const formattedDt = displayCell(dtCol, "2026-11-20T12:13:00.000Z");
  assert.ok(formattedDt.includes("2026") || formattedDt.includes("Nov"));

  const formattedD = displayCell(dCol, "2026-11-20");
  assert.ok(formattedD.includes("2026") || formattedD.includes("Nov"));

  assert.equal(displayCell(numCol, 1250.5), "1,250.50");
});

test("distinctColumnValues returns unique labels with counts and blanks handled", () => {
  const rows = [
    { status: "Active" },
    { status: "Pending" },
    { status: "Active" },
    { status: null }
  ];
  const col = { key: "status" };
  const distinct = distinctColumnValues(rows, col);

  assert.equal(distinct.length, 3);
  assert.equal(distinct.find((d) => d.label === "Active")?.count, 2);
  assert.equal(distinct.find((d) => d.label === "Pending")?.count, 1);
  assert.equal(distinct.find((d) => d.label === "(Blanks)")?.count, 1);
});

test("autosizeColumnWidth calculates proportional widths bounded by limits", () => {
  const col = { key: "name", label: "Full Name" };
  const rows = [{ name: "Short" }, { name: "A very long descriptive enterprise name that spans" }];
  const width = autosizeColumnWidth(rows, col, 400, 80);
  assert.ok(width > 120);
  assert.ok(width <= 400);
});

test("columnAggregate calculates sum, avg, min, max, count", () => {
  const rows = [
    { qty: 10 },
    { qty: 20 },
    { qty: 30 }
  ];
  const col = { key: "qty" };

  assert.equal(columnAggregate(rows, col, "sum"), 60);
  assert.equal(columnAggregate(rows, col, "avg"), 20);
  assert.equal(columnAggregate(rows, col, "min"), 10);
  assert.equal(columnAggregate(rows, col, "max"), 30);
  assert.equal(columnAggregate(rows, col, "count"), 3);
});

test("exportToCsv generates valid RFC 4180 CSV with escaped quotes", () => {
  const columns = [
    { key: "username", label: "User Name" },
    { key: "notes", label: "Notes" }
  ];
  const rows = [
    { username: "admin", notes: 'Requires "sudo" role' },
    { username: "alice", notes: "Standard user" }
  ];
  const csv = exportToCsv(rows, columns);
  assert.ok(csv.includes('"User Name","Notes"'));
  assert.ok(csv.includes('"Requires ""sudo"" role"'));
});

test("rowMatches handles checklistFilters (Excel parity)", () => {
  const columns = [{ key: "status", label: "Status" }];
  const rowActive = { status: "Active" };
  const rowPending = { status: "Pending" };

  assert.equal(rowMatches(rowActive, columns, {}, "", { status: ["Active"] }), true);
  assert.equal(rowMatches(rowPending, columns, {}, "", { status: ["Active"] }), false);
});

test("rowMatches applies filters across multiple columns simultaneously (NAV parity)", () => {
  const columns = [
    { key: "username", label: "Username" },
    { key: "type", label: "Type" },
    { key: "status", label: "Status" },
    { key: "failed_attempts", label: "Failed Attempts", editor: "number" }
  ];
  const rows = [
    { username: "admin", type: "Internal", status: "Active", failed_attempts: 0 },
    { username: "alice_admin", type: "Internal", status: "Active", failed_attempts: 3 },
    { username: "bob_business", type: "Internal", status: "Disabled", failed_attempts: 0 },
    { username: "member", type: "External", status: "Active", failed_attempts: 0 }
  ];

  // 1. Single filter on type
  const f1 = { type: "=Internal" };
  assert.equal(rows.filter((r) => rowMatches(r, columns, f1, "")).length, 3);

  // 2. Multi-column filter: type=Internal AND status=Active
  const f2 = { type: "=Internal", status: "=Active" };
  const res2 = rows.filter((r) => rowMatches(r, columns, f2, ""));
  assert.equal(res2.length, 2);
  assert.deepEqual(res2.map((r) => r.username), ["admin", "alice_admin"]);

  // 3. Three-column filter: type=Internal AND status=Active AND failed_attempts=0
  const f3 = { type: "=Internal", status: "=Active", failed_attempts: "=0" };
  const res3 = rows.filter((r) => rowMatches(r, columns, f3, ""));
  assert.equal(res3.length, 1);
  assert.equal(res3[0].username, "admin");

  // 4. Wildcard and inequality: username starts with 'a' AND failed_attempts > 0
  const f4 = { username: "a*", failed_attempts: ">0" };
  const res4 = rows.filter((r) => rowMatches(r, columns, f4, ""));
  assert.equal(res4.length, 1);
  assert.equal(res4[0].username, "alice_admin");

  // 5. Inverted autosizeColumnWidth arguments test
  const w1 = autosizeColumnWidth(rows, columns[0]);
  const w2 = autosizeColumnWidth(columns[0], rows);
  assert.equal(w1, w2);
  assert.ok(w1 >= 80);
});

test("duplicateKeyProblems flags composite primary key and unique column duplicates immediately", () => {
  const columns = columnsFromIr([
    { name: "user_id", caption: "User ID", field: { key: "user_id", is_primary_key: true } },
    { name: "company_code", caption: "Company Code", field: { key: "company_code", is_primary_key: true } },
    { name: "assigned_role", caption: "Assigned Role", field: { key: "assigned_role" } }
  ]);
  assert.equal(columns[0].isPrimaryKey, true);
  assert.equal(columns[1].isPrimaryKey, true);

  const rows = [
    { _id: "r1", user_id: "admin", company_code: "CRONUS", assigned_role: "ADMIN" },
    { _id: "r2", user_id: "admin", company_code: "CRONUS", assigned_role: "ADMIN" },
    { _id: "r3", user_id: "alice_admin", company_code: "CRONUS", assigned_role: "ADMIN" }
  ];

  const probs = duplicateKeyProblems(rows, columns, ["user_id", "company_code"], "_id");
  assert.equal(probs.has("r1"), true);
  assert.equal(probs.has("r2"), true);
  assert.equal(probs.has("r3"), false);
  assert.match(probs.get("r1")[0].message, /Duplicate User ID \+ Company Code: \(admin, CRONUS\)/);
});


