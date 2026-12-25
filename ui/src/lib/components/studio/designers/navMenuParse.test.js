import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { extractItems } from "./navMenuParse.js";

describe("nav menu nested items", () => {
  it("keeps a child item inside its parent", () => {
    const body = `
      item UserAccess {
        caption = "User & Access Management";
        item UserList {
          caption = "Users";
          page = "UserList";
        }
      }
    `;
    const items = extractItems(body);
    assert.equal(items.length, 1);
    assert.equal(items[0].name, "UserAccess");
    const children = extractItems(items[0].inner);
    assert.equal(children.length, 1);
    assert.equal(children[0].name, "UserList");
    assert.match(children[0].inner, /page = "UserList"/);
  });

  it("does not read a child caption as the parent caption", async () => {
    const { ownText } = await import("./navMenuParse.js");
    const body = `
      caption = "Parent";
      item Child {
        caption = "Child caption";
        page = "ChildPage";
      }
    `;
    const own = ownText(body);
    assert.match(own, /caption = "Parent"/);
    assert.doesNotMatch(own, /Child caption/);
  });
});
