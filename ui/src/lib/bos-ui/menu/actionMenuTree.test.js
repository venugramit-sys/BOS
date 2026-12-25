import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { buildActionMenuTree, transformActionChildren } from "./actionMenuTree.js";

describe("buildActionMenuTree & arbitrary nested menus", () => {
  it("builds a flat list of actions cleanly", () => {
    const actions = [
      { name: "Post", caption: "Post Document" },
      { name: "Preview", caption: "Preview Posting" }
    ];
    let executed = null;
    const tree = buildActionMenuTree({
      actions,
      runAction: (a) => {
        executed = a.name;
      }
    });

    assert.equal(tree.length, 2);
    assert.equal(tree[0].caption, "Post Document");
    assert.equal(tree[1].caption, "Preview Posting");

    tree[0].run();
    assert.equal(executed, "Post");
  });

  it("handles actions with arbitrary levels of nested items (depth 3+)", () => {
    const actions = [
      {
        name: "ExportParent",
        caption: "Export Data",
        items: [
          {
            name: "Spreadsheet",
            caption: "Spreadsheet",
            items: [
              {
                name: "ExcelAdvanced",
                caption: "Excel with Formats",
                items: [
                  { name: "ExcelXlsx", caption: "Modern .xlsx" },
                  { name: "ExcelXls", caption: "Legacy .xls" }
                ]
              },
              { name: "Csv", caption: "Raw CSV" }
            ]
          },
          { name: "Json", caption: "JSON Payload" }
        ]
      }
    ];

    let executed = null;
    const tree = buildActionMenuTree({
      actions,
      runAction: (a) => {
        executed = a.name;
      }
    });

    assert.equal(tree.length, 1);
    const root = tree[0];
    assert.equal(root.caption, "Export Data");
    assert.ok(Array.isArray(root.items));
    assert.equal(root.items.length, 2);

    // Level 1: Spreadsheet
    const level1 = root.items[0];
    assert.equal(level1.caption, "Spreadsheet");
    assert.ok(Array.isArray(level1.items));
    assert.equal(level1.items.length, 2);

    // Level 2: ExcelAdvanced
    const level2 = level1.items[0];
    assert.equal(level2.caption, "Excel with Formats");
    assert.ok(Array.isArray(level2.items));
    assert.equal(level2.items.length, 2);

    // Level 3: ExcelXlsx
    const level3 = level2.items[0];
    assert.equal(level3.caption, "Modern .xlsx");
    level3.run();
    assert.equal(executed, "ExcelXlsx");
  });

  it("handles hierarchical action groups with parent links to arbitrary depth", () => {
    const actionGroups = [
      { name: "PostingGroup", caption: "Posting" },
      { name: "AdvancedPostingGroup", caption: "Advanced Posting", parent: "PostingGroup" },
      { name: "BatchPostingGroup", caption: "Batch Posting", parent: "AdvancedPostingGroup" }
    ];

    const actions = [
      { name: "StandardPost", caption: "Post Immediately", group: "PostingGroup" },
      { name: "PostPreview", caption: "Preview Posting", group: "AdvancedPostingGroup" },
      { name: "BatchPostAll", caption: "Post All Batches", group: "BatchPostingGroup" }
    ];

    let executed = null;
    const tree = buildActionMenuTree({
      actions,
      actionGroups,
      runAction: (a) => {
        executed = a.name;
      }
    });

    // Root group PostingGroup has child groups, so it is rendered as a submenu
    const postingMenu = tree.find((x) => x.name === "PostingGroup");
    assert.ok(postingMenu, "PostingGroup found in root tree");
    assert.equal(postingMenu.caption, "Posting");
    assert.ok(Array.isArray(postingMenu.items));

    // PostingGroup contains StandardPost action and AdvancedPostingGroup submenu
    const standardPost = postingMenu.items.find((x) => x.name === "StandardPost");
    assert.ok(standardPost);

    const advancedMenu = postingMenu.items.find((x) => x.name === "AdvancedPostingGroup");
    assert.ok(advancedMenu, "AdvancedPostingGroup submenu found");
    assert.equal(advancedMenu.caption, "Advanced Posting");
    assert.ok(Array.isArray(advancedMenu.items));

    // Inside AdvancedPostingGroup: PostPreview and BatchPostingGroup submenu
    const previewPost = advancedMenu.items.find((x) => x.name === "PostPreview");
    assert.ok(previewPost);

    const batchMenu = advancedMenu.items.find((x) => x.name === "BatchPostingGroup");
    assert.ok(batchMenu, "BatchPostingGroup found at depth 3");
    assert.equal(batchMenu.caption, "Batch Posting");

    const batchPostAction = batchMenu.items.find((x) => x.name === "BatchPostAll");
    assert.ok(batchPostAction);
    batchPostAction.run();
    assert.equal(executed, "BatchPostAll");
  });

  it("integrates built-in sections like Operations and Exports with nested items", () => {
    let csvExported = false;
    let customDelim = false;

    const builtInSections = [
      {
        heading: "Exports & Output",
        items: [
          {
            caption: "Export to Excel",
            run: () => {
              csvExported = true;
            },
            items: [
              {
                caption: "CSV with Semicolon (;)",
                run: () => {
                  customDelim = true;
                }
              }
            ]
          }
        ]
      }
    ];

    const tree = buildActionMenuTree({
      actions: [],
      builtInSections,
      runAction: () => {}
    });

    const header = tree.find((x) => x.type === "header" && x.caption === "Exports & Output");
    assert.ok(header);

    const exportItem = tree.find((x) => x.caption === "Export to Excel");
    assert.ok(exportItem);
    assert.ok(Array.isArray(exportItem.items));
    assert.equal(exportItem.items.length, 1);
    assert.equal(exportItem.items[0].caption, "CSV with Semicolon (;)");

    exportItem.items[0].run();
    assert.equal(customDelim, true);
  });
});
