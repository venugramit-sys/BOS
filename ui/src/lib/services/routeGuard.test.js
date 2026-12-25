import test from "node:test";
import assert from "node:assert/strict";
import {
  isSuperUser,
  isAdminUser,
  canAccessDevStudio,
  canAccessPage,
  canAccessMenu,
  filterAuthorizedPages
} from "./routeGuard.js";

test("routeGuard: user role detection", () => {
  const superUser = { roles: ["SUPER"] };
  const adminUser = { roles: ["Admin"] };
  const globalAdminUser = { role: "Global Admin" };
  const regularUser = { roles: ["User"] };
  const emptyUser = {};

  assert.equal(isSuperUser(superUser), true);
  assert.equal(isSuperUser(adminUser), false);
  assert.equal(isSuperUser(regularUser), false);
  assert.equal(isSuperUser(emptyUser), false);

  assert.equal(isAdminUser(superUser), true);
  assert.equal(isAdminUser(adminUser), true);
  assert.equal(isAdminUser(globalAdminUser), true);
  assert.equal(isAdminUser(regularUser), false);
  assert.equal(isAdminUser(emptyUser), false);

  assert.equal(canAccessDevStudio(superUser), true);
  assert.equal(canAccessDevStudio(adminUser), false);
  assert.equal(canAccessDevStudio(regularUser), false);
});

test("routeGuard: super-only pages strictly restricted", () => {
  const regularUser = { roles: ["User"] };
  const adminUser = { roles: ["Admin"] };
  const superUser = { roles: ["SUPER"] };

  const superPages = ["TenantList", "TenantCard", "CoreSetupCard", "AuthSetupCard", "EffectiveRightsInspector"];

  for (const p of superPages) {
    const regCheck = canAccessPage(p, regularUser);
    assert.equal(regCheck.allowed, false, `Regular user should be denied access to ${p}`);
    assert.equal(regCheck.requiredRole, "SUPER");

    const adminCheck = canAccessPage(p, adminUser);
    assert.equal(adminCheck.allowed, false, `Admin user should be denied access to ${p}`);
    assert.equal(adminCheck.requiredRole, "SUPER");

    const superCheck = canAccessPage(p, superUser);
    assert.equal(superCheck.allowed, true, `SUPER user should be granted access to ${p}`);
  }
});

test("routeGuard: admin pages require ADMIN or SUPER", () => {
  const regularUser = { roles: ["User"] };
  const adminUser = { roles: ["Admin"] };
  const superUser = { roles: ["SUPER"] };

  const adminPages = [
    "UserList",
    "UserCard",
    "RoleList",
    "RoleCard",
    "UserCompanyAccessList",
    "UserGroupList",
    "SecurityPolicyList",
    "SecurityBindingList",
    "SessionList",
    "SecurityAuditLogList"
  ];

  for (const p of adminPages) {
    const regCheck = canAccessPage(p, regularUser);
    assert.equal(regCheck.allowed, false, `Regular user should be denied access to ${p}`);
    assert.equal(regCheck.requiredRole, "ADMIN");

    const adminCheck = canAccessPage(p, adminUser);
    assert.equal(adminCheck.allowed, true, `Admin user should be allowed to view ${p}`);

    const superCheck = canAccessPage(p, superUser);
    assert.equal(superCheck.allowed, true, `SUPER user should be allowed to view ${p}`);
  }
});

test("routeGuard: business pages accessible by standard users", () => {
  const regularUser = { roles: ["User"] };
  const businessPages = ["CompanyList", "CurrencyList", "CountryRegionList", "CustomerList", "SalesOrderList"];

  for (const p of businessPages) {
    const check = canAccessPage(p, regularUser);
    assert.equal(check.allowed, true, `Standard user should be allowed to access business page ${p}`);
  }
});

test("routeGuard: navigation menu access checks", () => {
  const regularUser = { roles: ["User"] };
  const adminUser = { roles: ["Admin"] };
  const superUser = { roles: ["SUPER"] };

  assert.equal(canAccessMenu("SuperAdminMenu", regularUser), false);
  assert.equal(canAccessMenu("SystemAdminMenu", regularUser), false);
  assert.equal(canAccessMenu("BusinessUserMenu", regularUser), true);

  assert.equal(canAccessMenu("SuperAdminMenu", adminUser), false);
  assert.equal(canAccessMenu("SystemAdminMenu", adminUser), true);
  assert.equal(canAccessMenu("BusinessUserMenu", adminUser), true);

  assert.equal(canAccessMenu("SuperAdminMenu", superUser), true);
  assert.equal(canAccessMenu("SystemAdminMenu", superUser), true);
  assert.equal(canAccessMenu("BusinessUserMenu", superUser), true);
});

test("routeGuard: filterAuthorizedPages strips restricted pages", () => {
  const regularUser = { roles: ["User"] };
  const allPages = [
    { page: "UserList", name: "UserList" },
    { page: "RoleList", name: "RoleList" },
    { page: "TenantList", name: "TenantList" },
    { page: "CompanyList", name: "CompanyList" },
    { page: "CurrencyList", name: "CurrencyList" },
  ];

  const allowed = filterAuthorizedPages(allPages, regularUser);
  assert.equal(allowed.length, 2);
  assert.deepEqual(allowed.map((p) => p.page), ["CompanyList", "CurrencyList"]);
});

test("routeGuard: user with no roles assigned in database", () => {
  const unassignedUser = { roles: [] };
  const nullRolesUser = { roles: null };

  assert.equal(isSuperUser(unassignedUser), false);
  assert.equal(isAdminUser(unassignedUser), false);
  assert.equal(canAccessDevStudio(unassignedUser), false);
  assert.equal(canAccessMenu("SuperAdminMenu", unassignedUser), false);
  assert.equal(canAccessMenu("SystemAdminMenu", unassignedUser), false);
  assert.equal(canAccessPage("TenantList", unassignedUser).allowed, false);
  assert.equal(canAccessPage("UserList", unassignedUser).allowed, false);

  assert.equal(isSuperUser(nullRolesUser), false);
  assert.equal(isAdminUser(nullRolesUser), false);
  assert.equal(canAccessDevStudio(nullRolesUser), false);
});
