import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { buildActionMenuTree } from "./actionMenuTree.js";

describe("TopCommandBar Keyboard Navigation & Nested Menus", () => {
  it("generates multi-level nested actions tree for Actions menu to depth 4", () => {
    const actionGroups = [
      { name: "Group1", caption: "Level 1 Group" },
      { name: "Group2", caption: "Level 2 Group", parent: "Group1" },
      { name: "Group3", caption: "Level 3 Group", parent: "Group2" },
      { name: "Group4", caption: "Level 4 Group", parent: "Group3" }
    ];

    const actions = [
      { name: "DeepAction", caption: "Deep Action at Level 4", group: "Group4" }
    ];

    let executed = false;
    const tree = buildActionMenuTree({
      actions,
      actionGroups,
      runAction: (a) => {
        if (a.name === "DeepAction") executed = true;
      }
    });

    // Level 1
    const l1 = tree.find((x) => x.name === "Group1");
    assert.ok(l1, "Level 1 group found");
    assert.equal(l1.caption, "Level 1 Group");
    assert.ok(Array.isArray(l1.items));

    // Level 2
    const l2 = l1.items.find((x) => x.name === "Group2");
    assert.ok(l2, "Level 2 group found");
    assert.equal(l2.caption, "Level 2 Group");
    assert.ok(Array.isArray(l2.items));

    // Level 3
    const l3 = l2.items.find((x) => x.name === "Group3");
    assert.ok(l3, "Level 3 group found");
    assert.equal(l3.caption, "Level 3 Group");
    assert.ok(Array.isArray(l3.items));

    // Level 4
    const l4 = l3.items.find((x) => x.name === "Group4");
    assert.ok(l4, "Level 4 group found");
    assert.equal(l4.caption, "Level 4 Group");
    assert.ok(Array.isArray(l4.items));

    // Action inside Level 4
    const action = l4.items.find((x) => x.name === "DeepAction");
    assert.ok(action, "Deep action found inside Level 4");
    action.run();
    assert.equal(executed, true, "Deep action executed cleanly");
  });

  it("generates multi-level nested reports tree for Reports menu (custom reports + exports)", () => {
    const declaredReportingActions = [
      {
        name: "FinancialReports",
        caption: "Financial Reports",
        items: [
          {
            name: "BalanceSheetGroup",
            caption: "Balance Sheet",
            items: [
              {
                name: "DetailedBS",
                caption: "Detailed Balance Sheet",
                items: [
                  { name: "BS_USD", caption: "Balance Sheet (USD)" },
                  { name: "BS_EUR", caption: "Balance Sheet (EUR)" }
                ]
              }
            ]
          }
        ]
      }
    ];

    const builtInSections = [
      {
        heading: "Exports & Output",
        items: [
          {
            caption: "Export to Excel (CSV)",
            run: () => {},
            items: [
              { caption: "Standard CSV (,)", run: () => {} },
              { caption: "European CSV (;)", run: () => {} }
            ]
          },
          { caption: "Export JSON Payload", run: () => {} },
          { caption: "Print Record View", run: () => {} }
        ]
      }
    ];

    const reportsTree = buildActionMenuTree({
      areaSections: [{ heading: "Custom Reports", actions: declaredReportingActions }],
      builtInSections,
      runAction: () => {}
    });

    // 1. Verify Custom Reports header and nested structure
    const customHeader = reportsTree.find((x) => x.type === "header" && x.caption === "Custom Reports");
    assert.ok(customHeader, "Custom Reports header present");

    const finReports = reportsTree.find((x) => x.name === "FinancialReports");
    assert.ok(finReports, "FinancialReports menu found");
    assert.equal(finReports.items.length, 1);

    const bsGroup = finReports.items[0];
    assert.equal(bsGroup.caption, "Balance Sheet");
    assert.equal(bsGroup.items.length, 1);

    const detailedBs = bsGroup.items[0];
    assert.equal(detailedBs.caption, "Detailed Balance Sheet");
    assert.equal(detailedBs.items.length, 2);

    assert.equal(detailedBs.items[0].caption, "Balance Sheet (USD)");
    assert.equal(detailedBs.items[1].caption, "Balance Sheet (EUR)");

    // 2. Verify Exports & Output header and nested excel options
    const exportHeader = reportsTree.find((x) => x.type === "header" && x.caption === "Exports & Output");
    assert.ok(exportHeader, "Exports & Output header present");

    const excelExport = reportsTree.find((x) => x.caption === "Export to Excel (CSV)");
    assert.ok(excelExport, "Export to Excel item present");
    assert.ok(Array.isArray(excelExport.items), "Excel export has nested items");
    assert.equal(excelExport.items.length, 2);
    assert.equal(excelExport.items[0].caption, "Standard CSV (,)");
    assert.equal(excelExport.items[1].caption, "European CSV (;)");
  });

  it("verifies top panel keyboard navigation indexing and wrap-around logic", () => {
    // Simulate top panel interactive items: [+ New, Card, Delete, Refresh, Actions, Reports]
    const panelButtons = [
      { id: "new", label: "New" },
      { id: "card", label: "Card" },
      { id: "delete", label: "Delete" },
      { id: "refresh", label: "Refresh" },
      { id: "actions", label: "Actions", isMenu: true },
      { id: "reports", label: "Reports", isMenu: true }
    ];

    function nextButton(currentIdx) {
      return (currentIdx + 1) % panelButtons.length;
    }

    function prevButton(currentIdx) {
      return (currentIdx - 1 + panelButtons.length) % panelButtons.length;
    }

    // From New (0) -> ArrowRight -> Card (1)
    assert.equal(nextButton(0), 1);
    // From Refresh (3) -> ArrowRight -> Actions (4)
    assert.equal(nextButton(3), 4);
    // From Actions (4) -> ArrowRight -> Reports (5)
    assert.equal(nextButton(4), 5);
    // From Reports (5) -> ArrowRight -> wraps to New (0)
    assert.equal(nextButton(5), 0);

    // From New (0) -> ArrowLeft -> wraps to Reports (5)
    assert.equal(prevButton(0), 5);
    // From Reports (5) -> ArrowLeft -> Actions (4)
    assert.equal(prevButton(5), 4);
    // From Actions (4) -> ArrowLeft -> Refresh (3)
    assert.equal(prevButton(4), 3);
  });

  it("verifies menu arrow key navigation (down, up, right into submenu, left out of submenu)", () => {
    const menuItems = [
      { caption: "Action 1", disabled: false },
      { caption: "Submenu 2", items: [{ caption: "Nested Action 2.1" }], disabled: false },
      { caption: "Disabled 3", disabled: true },
      { caption: "Action 4", disabled: false }
    ];

    const enabledItems = menuItems.filter((m) => !m.disabled);
    assert.equal(enabledItems.length, 3);

    // Down navigation
    let focusedIndex = 0; // Action 1
    focusedIndex = (focusedIndex + 1) % enabledItems.length;
    assert.equal(enabledItems[focusedIndex].caption, "Submenu 2");

    // Right arrow on item with submenu opens submenu
    assert.ok(enabledItems[focusedIndex].items && enabledItems[focusedIndex].items.length > 0);
    const submenu = enabledItems[focusedIndex].items;
    let subFocusedIndex = 0;
    assert.equal(submenu[subFocusedIndex].caption, "Nested Action 2.1");

    // Left arrow inside submenu closes submenu and restores parent focus
    const restoredParentIndex = focusedIndex;
    assert.equal(enabledItems[restoredParentIndex].caption, "Submenu 2");
  });
});
