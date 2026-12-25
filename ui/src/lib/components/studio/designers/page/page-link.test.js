import test from "node:test";
import assert from "node:assert/strict";
import { classifyLinkExpr, formatLinkExpr } from "./design-values.js";

test("classifies BOS link block expressions", () => {
  assert.deepEqual(classifyLinkExpr("rec.username"), { mode: "FIELD", value: "username" });
  assert.deepEqual(classifyLinkExpr('"Active"'), { mode: "CONST", value: "Active" });
  assert.deepEqual(classifyLinkExpr("42"), { mode: "CONST", value: "42" });
  assert.deepEqual(classifyLinkExpr("true"), { mode: "CONST", value: "true" });
  assert.deepEqual(classifyLinkExpr("username"), { mode: "EXPR", value: "username" });
  assert.deepEqual(classifyLinkExpr("rec.total + 1"), { mode: "EXPR", value: "rec.total + 1" });
});

test("formats BOS link block expressions safely", () => {
  assert.equal(formatLinkExpr("FIELD", "customerNo"), "rec.customerNo");
  assert.equal(formatLinkExpr("CONST", "Open"), '"Open"');
  assert.equal(formatLinkExpr("CONST", "10"), "10");
  assert.equal(formatLinkExpr("CONST", "false"), "false");
  assert.equal(formatLinkExpr("EXPR", "username"), "username");
  assert.throws(() => formatLinkExpr("FIELD", "bad field"));
  assert.throws(() => formatLinkExpr("EXPR", "x; table"));
});
