/**
 * BOS Enterprise Route & Page Access Guard
 * Centralized Role-Based Access Control (RBAC) enforcement for all frontend routes & pages.
 * Zero-Mock Production Guard.
 */

// Pages requiring Super Administrator privileges (SUPER)
export const SUPER_ONLY_PAGES = new Set([
  "TenantList",
  "TenantCard",
  "CoreSetupCard",
  "AuthSetupCard",
  "EffectiveRightsInspector",
  "ExternalAuthProviderList",
  "ExternalAuthProviderCard",
  "ServiceAccountList",
  "ServiceAccountCard",
  "DevStudio",
  "StudioWorkspace",
  "DatabaseManagerDialog"
]);

// Pages requiring System Administrator or Super Administrator privileges (ADMIN or SUPER)
export const ADMIN_PAGES = new Set([
  "UserList",
  "UserCard",
  "RoleList",
  "RoleCard",
  "UserCompanyAccessList",
  "UserCompanyAccessCard",
  "UserGroupList",
  "UserGroupCard",
  "SecurityPolicyList",
  "SecurityPolicyCard",
  "SecurityBindingList",
  "SecurityBindingCard",
  "SessionList",
  "SecurityAuditLogList",
  "UserPersonalizationList",
  "ApiKeyList",
  "ApiKeyCard"
]);

// Administrative Navigation Menus
export const ADMIN_MENUS = new Set([
  "superadminmenu",
  "systemadminmenu"
]);

/**
 * Extracts and normalizes roles array from a user session object.
 */
export function getUserRoles(user) {
  if (!user) return [];
  const raw = user.roles || (user.role ? [user.role] : []);
  if (!Array.isArray(raw)) return [];
  return raw.map((r) => String(r || "").trim().toUpperCase()).filter(Boolean);
}

/**
 * Checks if the user holds Super Administrator privileges.
 */
export function isSuperUser(user) {
  const roles = getUserRoles(user);
  return (
    roles.includes("SUPER") ||
    roles.includes("SUPERADMIN") ||
    roles.includes("SUPER_ADMIN") ||
    String(user?.role || "").toUpperCase() === "SUPER"
  );
}

/**
 * Checks if the user holds System Administrator (or Super) privileges.
 */
export function isAdminUser(user) {
  if (isSuperUser(user)) return true;
  const roles = getUserRoles(user);
  return (
    roles.includes("ADMIN") ||
    roles.includes("GLOBAL ADMIN") ||
    roles.includes("SYSTEM ADMINISTRATOR") ||
    String(user?.role || "").toUpperCase() === "ADMIN" ||
    String(user?.role || "").toUpperCase() === "GLOBAL ADMIN"
  );
}

/**
 * Checks if the user is authorized to enter Developer Studio.
 */
export function canAccessDevStudio(user) {
  return isSuperUser(user);
}

/**
 * Evaluate whether a user is authorized to open a specific page object.
 * Returns { allowed: boolean, reason?: string, requiredRole?: string }
 */
export function canAccessPage(pageName, user) {
  if (!pageName) return { allowed: false, reason: "No page specified." };

  const cleanName = String(pageName).trim();
  const lowerName = cleanName.toLowerCase();

  // 1. Studio and Dev Studio pages
  if (lowerName.includes("studio")) {
    if (!isSuperUser(user)) {
      return {
        allowed: false,
        requiredRole: "SUPER",
        reason: "Developer Studio is strictly restricted to Super Administrators (SUPER). Your role does not possess developer platform entitlements."
      };
    }
    return { allowed: true };
  }

  // 2. Super-only administrative pages
  for (const page of SUPER_ONLY_PAGES) {
    if (page.toLowerCase() === lowerName) {
      if (!isSuperUser(user)) {
        return {
          allowed: false,
          requiredRole: "SUPER",
          reason: `Access Denied: Page "${cleanName}" requires Super Administrator (SUPER) privileges.`
        };
      }
      return { allowed: true };
    }
  }

  // 3. System Administrator pages
  for (const page of ADMIN_PAGES) {
    if (page.toLowerCase() === lowerName) {
      if (!isAdminUser(user)) {
        return {
          allowed: false,
          requiredRole: "ADMIN",
          reason: `Access Denied: Administrative page "${cleanName}" requires Administrator (ADMIN) or SUPER privileges.`
        };
      }
      return { allowed: true };
    }
  }

  // 4. Standard business pages are allowed for authenticated users
  return { allowed: true };
}

/**
 * Checks if the user is authorized to access a navigation menu.
 */
export function canAccessMenu(menuName, user) {
  if (!menuName) return false;
  const lower = String(menuName).trim().toLowerCase();
  if (lower === "superadminmenu" || lower.includes("superadmin")) {
    return isSuperUser(user);
  }
  if (lower === "systemadminmenu" || lower.includes("systemadmin") || lower.includes("adminmenu")) {
    return isAdminUser(user);
  }
  return true;
}

/**
 * Filter a list of page objects or menu items, stripping out unauthorized pages.
 */
export function filterAuthorizedPages(pages, user) {
  if (!Array.isArray(pages)) return [];
  return pages.filter((p) => {
    const pageName = p.page || p.object_name || p.name || p.id;
    return canAccessPage(pageName, user).allowed;
  });
}
