/**
 * enumCatalog.js
 * Comprehensive Enum metadata, Core built-in definitions, and script generation.
 * Empowers 1-click Enum reference and instant compilation in BOS Table Designer.
 */

export const CORE_ENUMS = [
  {
    name: "DocumentStatus",
    caption: "Document Status",
    members: ["Draft", "Open", "Released", "Closed"],
    description: "Standard lifecycle for business documents (orders, invoices, journals)",
  },
  {
    name: "CompanyStatus",
    caption: "Company Status",
    members: ["Active", "Inactive", "Archived"],
    description: "Multi-company operational state",
  },
  {
    name: "TenantStatus",
    caption: "Tenant Status",
    members: ["Active", "Suspended", "Provisioning", "Archived"],
    description: "Multi-tenant isolation status",
  },
  {
    name: "TenantTier",
    caption: "Tenant Tier",
    members: ["Free", "Professional", "Enterprise", "Unlimited"],
    description: "SaaS licensing & tenant plan tier",
  },
  {
    name: "UserStatus",
    caption: "User Status",
    members: ["Active", "Inactive", "Suspended", "LockedOut", "PendingVerification"],
    description: "Identity and authentication account lifecycle",
  },
  {
    name: "UserType",
    caption: "User Type",
    members: ["Internal", "External", "ServiceAccount", "System"],
    description: "Actor classification for access control and billing",
  },
  {
    name: "SessionState",
    caption: "Session State",
    members: ["Active", "Expired", "Revoked", "Terminated"],
    description: "Live web and API session state",
  },
  {
    name: "PurchaseOrderStatus",
    caption: "Purchase Order Status",
    members: ["Draft", "PendingApproval", "Approved", "Ordered", "Received", "Closed"],
    description: "Purchasing workflow and fulfillment lifecycle",
  },
  {
    name: "ApiKeyStatus",
    caption: "API Key Status",
    members: ["Active", "Revoked", "Expired"],
    description: "Integration API key security state",
  },
  {
    name: "AuditAction",
    caption: "Audit Action",
    members: [
      "LoginSuccess",
      "LoginFailed",
      "PasswordChanged",
      "PasswordResetRequested",
      "RoleAssigned",
      "RoleRevoked",
      "AccountLocked",
      "AccountUnlocked",
      "SessionRevoked",
      "MfaEnrolled",
      "MfaVerified",
    ],
    description: "Security and compliance audit actions",
  },
  {
    name: "ColorTheme",
    caption: "Color Theme",
    members: ["Default", "Slate", "Emerald", "Violet", "CorporateBlue", "Amber", "Rose", "Zinc"],
    description: "Visual branding and theme palette",
  },
  {
    name: "ThemeMode",
    caption: "Theme Mode",
    members: ["Light", "Dark", "SystemAuto"],
    description: "Application light/dark mode preference",
  },
  {
    name: "DateFormatEnum",
    caption: "Date Format",
    members: ["YYYY_MM_DD", "DD_MM_YYYY", "MM_DD_YYYY", "DD_DOT_MM_DOT_YYYY"],
    description: "User localized date display formatting",
  },
  {
    name: "TimeFormatEnum",
    caption: "Time Format",
    members: ["H24", "H12"],
    description: "User localized 12h or 24h time formatting",
  },
  {
    name: "NumberFormatEnum",
    caption: "Number Format",
    members: ["CommaDecimal", "PeriodDecimal", "SpaceGrouped"],
    description: "User localized numerical separator formatting",
  },
  {
    name: "CurrencyPosition",
    caption: "Currency Position",
    members: ["BeforeAmount", "AfterAmount"],
    description: "Monetary symbol position",
  },
  {
    name: "NoSeriesType",
    caption: "Number Series Type",
    members: ["Standard", "Financial", "Document", "Customer", "Vendor", "Item", "AuditTrail"],
    description: "Automated sequential number series category",
  },
  {
    name: "DimensionValueType",
    caption: "Dimension Value Type",
    members: ["Standard", "Heading", "Total", "BeginTotal", "EndTotal"],
    description: "Financial dimension chart structure",
  },
];

/**
 * Standard enterprise presets for 1-click enum creation
 */
export const ENUM_PRESETS = [
  {
    id: "status",
    label: "Status (Draft / Active / Archived)",
    caption: "Status",
    defaultName: "Status",
    members: ["Draft", "Active", "Archived"],
  },
  {
    id: "document",
    label: "Document (Draft / Open / Released / Closed)",
    caption: "Document Status",
    defaultName: "DocumentStatus",
    members: ["Draft", "Open", "Released", "Closed"],
  },
  {
    id: "approval",
    label: "Approval (Draft / Pending / Approved / Rejected)",
    caption: "Approval Status",
    defaultName: "ApprovalStatus",
    members: ["Draft", "PendingApproval", "Approved", "Rejected"],
  },
  {
    id: "priority",
    label: "Priority (Low / Normal / High / Urgent)",
    caption: "Priority",
    defaultName: "Priority",
    members: ["Low", "Normal", "High", "Urgent"],
  },
  {
    id: "payment",
    label: "Payment Method (Cash / Card / Bank / Cheque)",
    caption: "Payment Method",
    defaultName: "PaymentMethod",
    members: ["Cash", "CreditCard", "BankTransfer", "Cheque"],
  },
  {
    id: "yesno",
    label: "Yes / No (No / Yes)",
    caption: "Yes No Option",
    defaultName: "YesNoOption",
    members: ["No", "Yes"],
  },
];

/**
 * Resolves all available enums by combining built-ins and live studioStore catalog.
 * @param {Array<object>} catalog
 * @returns {Array<object>}
 */
export function resolveAvailableEnums(catalog = []) {
  const map = new Map();

  // 1. Seed Core Built-in Enums
  for (const c of CORE_ENUMS) {
    map.set(c.name.toLowerCase(), {
      id: c.name,
      name: c.name,
      caption: c.caption || c.name,
      members: [...c.members],
      source: "Core",
      description: `${c.members.length} values: ${c.members.slice(0, 3).join(", ")}${c.members.length > 3 ? "..." : ""}`,
    });
  }

  // 2. Overlay / Add from Studio catalog (PostgreSQL / Meta-objects)
  if (Array.isArray(catalog)) {
    for (const obj of catalog) {
      const type = String(obj.object_type || obj.type || "").toLowerCase();
      if (type === "enum" || type === "enumextension") {
        const name = obj.object_name || obj.name || "";
        if (!name) continue;
        const key = name.toLowerCase();

        // Extract members if available in definition
        let members = [];
        if (Array.isArray(obj.definition?.members)) {
          members = obj.definition.members.map((m) => (typeof m === "string" ? m : m.name)).filter(Boolean);
        } else if (Array.isArray(obj.members)) {
          members = obj.members.map((m) => (typeof m === "string" ? m : m.name)).filter(Boolean);
        }

        const existing = map.get(key);
        if (existing) {
          if (members.length > 0) existing.members = members;
          existing.source = obj.package_name || existing.source;
          existing.description = `${existing.members.length} values: ${existing.members.slice(0, 3).join(", ")}${existing.members.length > 3 ? "..." : ""}`;
        } else {
          const caption = obj.definition?.caption || obj.caption || name;
          map.set(key, {
            id: name,
            name,
            caption,
            members: members.length > 0 ? members : ["Default"],
            source: obj.package_name || "Project",
            description: members.length > 0
              ? `${members.length} values: ${members.slice(0, 3).join(", ")}${members.length > 3 ? "..." : ""}`
              : "Enum definition",
          });
        }
      }
    }
  }

  return Array.from(map.values()).sort((a, b) => a.name.localeCompare(b.name));
}

/**
 * Builds valid BOS-Script enum definition.
 * @param {object} options
 * @param {string} options.name
 * @param {string} [options.caption]
 * @param {boolean} [options.extensible=true]
 * @param {Array<string>} [options.members=[]]
 * @returns {string}
 */
export function generateEnumScript({ name, caption = "", extensible = true, members = [] }) {
  const cleanName = String(name || "").trim().replace(/[^A-Za-z0-9_]/g, "");
  if (!cleanName) throw new Error("Enum requires a valid identifier name");

  const cleanMembers = members
    .map((m) => String(m || "").trim().replace(/[^A-Za-z0-9_]/g, ""))
    .filter(Boolean);

  if (!cleanMembers.length) {
    throw new Error("Enum must declare at least one member");
  }

  const lines = [`enum ${cleanName} {`];
  if (caption && caption !== cleanName) {
    const escapedCaption = caption.replace(/"/g, '\\"');
    lines.push(`    caption = "${escapedCaption}";`);
  }
  lines.push(`    extensible = ${extensible ? "true" : "false"};`);

  for (const member of cleanMembers) {
    lines.push(`    ${member};`);
  }

  lines.push("}");
  return lines.join("\n");
}
