import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  CORE_ENUMS,
  ENUM_PRESETS,
  resolveAvailableEnums,
  generateEnumScript,
} from "./enumCatalog.js";

describe("enumCatalog", () => {
  it("provides standard core enums with members", () => {
    assert.ok(CORE_ENUMS.length >= 10);
    const docStatus = CORE_ENUMS.find((e) => e.name === "DocumentStatus");
    assert.ok(docStatus);
    assert.deepEqual(docStatus.members, ["Draft", "Open", "Released", "Closed"]);
  });

  it("resolves catalog enums and merges with core built-ins", () => {
    const customCatalog = [
      {
        object_type: "enum",
        name: "ShippingCarrier",
        package_name: "bos.logistics",
        definition: {
          caption: "Shipping Carrier",
          members: ["FedEx", "UPS", "DHL", "PostalService"],
        },
      },
    ];

    const resolved = resolveAvailableEnums(customCatalog);
    const shipping = resolved.find((e) => e.name === "ShippingCarrier");
    assert.ok(shipping);
    assert.equal(shipping.source, "bos.logistics");
    assert.deepEqual(shipping.members, ["FedEx", "UPS", "DHL", "PostalService"]);

    // Core enums also present
    const tenantStatus = resolved.find((e) => e.name === "TenantStatus");
    assert.ok(tenantStatus);
    assert.equal(tenantStatus.source, "Core");
  });

  it("generates clean valid BOS-Script enum declaration", () => {
    const script = generateEnumScript({
      name: "PaymentMethod",
      caption: "Payment Method",
      extensible: true,
      members: ["Cash", "CreditCard", "BankTransfer"],
    });

    assert.ok(script.includes("enum PaymentMethod {"));
    assert.ok(script.includes('caption = "Payment Method";'));
    assert.ok(script.includes("extensible = true;"));
    assert.ok(script.includes("    Cash;"));
    assert.ok(script.includes("    CreditCard;"));
    assert.ok(script.includes("    BankTransfer;"));
    assert.ok(script.endsWith("}"));
  });

  it("rejects invalid or empty enum generation", () => {
    assert.throws(() => generateEnumScript({ name: "", members: ["Draft"] }));
    assert.throws(() => generateEnumScript({ name: "BadEnum", members: [] }));
  });
});
