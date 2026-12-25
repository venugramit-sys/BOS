import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { diffSummary, lineDiff } from "./studioLineDiff.js";

describe("studio line diff", () => {
  it("reports matching sources", () => {
    const rows = lineDiff("table A {\n}\n", "table A {\n}\n");
    assert.equal(diffSummary(rows), "Open source matches the installed catalog object.");
  });

  it("marks an added line", () => {
    const rows = lineDiff("a\nb\n", "a\nc\nb\n");
    assert.equal(rows.some((row) => row.kind === "added" && row.text === "c"), true);
  });
});
