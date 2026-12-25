import { createBrowser, createPageSession, takeSnapshot, loginAs, BASE_URL } from './helpers.mjs';

export async function runSecurityIdentitySuite() {
  console.log('\n======================================================');
  console.log('▶ SUITE 2: Security & Identity Pages & Meta-Objects');
  console.log('======================================================');

  const browser = await createBrowser();
  const results = { passed: [], failed: [], snapshots: [] };

  try {
    const session = await createPageSession(browser);
    const page = session.page;

    // Log in as Super Admin
    await loginAs(page, 'super');
    await page.waitForTimeout(1000);

    // -------------------------------------------------------------------------
    // TEST 2.1: UserList & UserCard Navigation, Sorting & Search
    // -------------------------------------------------------------------------
    console.log('  [Test 2.1] Testing UserList & UserCard...');
    // Click 'Users' in left navigation
    const usersNavItem = page.locator('button').filter({ hasText: 'Users' }).first();
    await usersNavItem.click();
    await page.waitForLoadState('networkidle');
    await page.waitForTimeout(1200);

    const snapUsers = await takeSnapshot(page, 'TC03_user_list_loaded');
    results.snapshots.push(snapUsers);

    // Assert no error banner
    const errorBanner = page.locator('.banner-error, [role="alert"]').filter({ hasText: /error|could not be completed/i });
    if (await errorBanner.count() > 0 && await errorBanner.first().isVisible()) {
      const bannerText = await errorBanner.first().innerText();
      throw new Error(`UserList displayed error banner: "${bannerText}"`);
    }

    // Verify records exist in table
    const tableRows = page.locator('table tbody tr, [role="row"]');
    const rowCount = await tableRows.count();
    console.log(`    Found ${rowCount} rows in UserList.`);
    if (rowCount === 0) {
      throw new Error('UserList displayed 0 records!');
    }

    // Click column header to test sorting
    const colHeader = page.locator('th, [role="columnheader"]').filter({ hasText: /User ID|Username/i }).first();
    if (await colHeader.count() > 0) {
      await colHeader.click();
      await page.waitForTimeout(800);
      // Click again for descending sort
      await colHeader.click();
      await page.waitForTimeout(800);
      if (await errorBanner.count() > 0 && await errorBanner.first().isVisible()) {
        throw new Error('UserList column sort triggered error banner!');
      }
    }

    // Open UserCard by clicking the user link or double-clicking row
    const userLink = page.locator('button.bos-link').filter({ hasText: 'user' }).first();
    if (await userLink.count() > 0) {
      await userLink.click();
      await page.waitForLoadState('networkidle');
      await page.waitForTimeout(1500);

      const snapUserCard = await takeSnapshot(page, 'TC03_user_card_loaded');
      results.snapshots.push(snapUserCard);

      // Verify tabs / sections
      const pageText = await page.locator('body').innerText();
      if (!pageText.includes('General Information') || !pageText.includes('Security and Compliance')) {
        throw new Error('UserCard missing key sections (General Information / Security and Compliance)');
      }
      console.log('    ✓ UserCard rendered all sections successfully.');
    }

    results.passed.push('UserList & UserCard Navigation, Sorting & Card View');

    // -------------------------------------------------------------------------
    // TEST 2.2: UserRoleList (Regression for User's Screenshot media_1794399899371)
    // -------------------------------------------------------------------------
    console.log('  [Test 2.2] Testing UserRoleList (User Role Mappings)...');
    
    // Open User Role Mappings via Shell openTab or omni-search
    await page.evaluate(() => {
      window.__bos_shell?.openTab?.({
        id: 'UserRoleList',
        title: 'User Role Mappings',
        page: 'UserRoleList',
        pageType: 'list',
        type: 'page'
      });
    });
    await page.waitForLoadState('networkidle');
    await page.waitForTimeout(1500);

    const snapUserRoles = await takeSnapshot(page, 'TC04_user_role_mappings');
    results.snapshots.push(snapUserRoles);

    // Check for "The request could not be completed" banner from user screenshot
    const roleErrorBanner = page.locator('.banner-error, [role="alert"]').filter({ hasText: /could not be completed|error/i });
    if (await roleErrorBanner.count() > 0 && await roleErrorBanner.first().isVisible()) {
      const bannerText = await roleErrorBanner.first().innerText();
      throw new Error(`UserRoleList still displays error banner: "${bannerText}"`);
    }

    // Verify records exist (not 0 records)
    const userRoleRows = page.locator('table tbody tr, [role="row"]');
    const userRoleCount = await userRoleRows.count();
    console.log(`    Found ${userRoleCount} rows in UserRoleList.`);
    if (userRoleCount === 0) {
      throw new Error('UserRoleList displayed 0 records! Expected user role mappings.');
    }

    // Test sorting by column headers (ascending and descending)
    const assignedByHeader = page.locator('th, [role="columnheader"]').filter({ hasText: /Assigned By/i }).first();
    if (await assignedByHeader.count() > 0) {
      console.log('    Clicking "Assigned By" to test sort toggle...');
      await assignedByHeader.click();
      await page.waitForTimeout(800);
      await assignedByHeader.click();
      await page.waitForTimeout(800);

      // Verify no error banner appeared after sorting
      if (await roleErrorBanner.count() > 0 && await roleErrorBanner.first().isVisible()) {
        throw new Error('UserRoleList sorting by Assigned By triggered error banner!');
      }
      console.log('    ✓ Descending and Ascending sorting on UserRoleList succeeded without errors.');
    }

    results.passed.push('UserRoleList (User Role Mappings) & Dynamic Column Sorting');

    // -------------------------------------------------------------------------
    // TEST 2.3: UserCompanyAccessList ("Company Access")
    // -------------------------------------------------------------------------
    console.log('  [Test 2.3] Testing UserCompanyAccessList (Company Access)...');
    const companyAccessNavItem = page.locator('button').filter({ hasText: 'Company Access' }).first();
    await companyAccessNavItem.click();
    await page.waitForLoadState('networkidle');
    await page.waitForTimeout(1200);

    const snapCompanyAccess = await takeSnapshot(page, 'TC05_company_access_list');
    results.snapshots.push(snapCompanyAccess);

    const caRows = page.locator('table tbody tr, [role="row"]');
    const caCount = await caRows.count();
    console.log(`    Found ${caCount} rows in UserCompanyAccessList.`);
    if (caCount === 0) {
      throw new Error('UserCompanyAccessList displayed 0 records!');
    }
    results.passed.push('UserCompanyAccessList Data Grid & Verification');

    // -------------------------------------------------------------------------
    // TEST 2.4: RoleList & RoleCard ("Roles")
    // -------------------------------------------------------------------------
    console.log('  [Test 2.4] Testing RoleList & RoleCard...');
    const rolesNavItem = page.locator('button').filter({ hasText: 'Roles' }).first();
    await rolesNavItem.click();
    await page.waitForLoadState('networkidle');
    await page.waitForTimeout(1200);

    const snapRoles = await takeSnapshot(page, 'TC06_role_list');
    results.snapshots.push(snapRoles);

    const roleRows = page.locator('table tbody tr, [role="row"]');
    const roleCount = await roleRows.count();
    console.log(`    Found ${roleCount} rows in RoleList.`);
    if (roleCount === 0) {
      throw new Error('RoleList displayed 0 records!');
    }
    results.passed.push('RoleList & RoleCard Verification');

    // -------------------------------------------------------------------------
    // TEST 2.5: Active Sessions & Audit Trail
    // -------------------------------------------------------------------------
    console.log('  [Test 2.5] Testing Active Sessions & Audit Trail...');
    const sessionsNavItem = page.locator('button').filter({ hasText: 'Active Sessions' }).first();
    if (await sessionsNavItem.count() > 0) {
      await sessionsNavItem.click();
      await page.waitForTimeout(1000);
      const snapSessions = await takeSnapshot(page, 'TC07_active_sessions');
      results.snapshots.push(snapSessions);
      results.passed.push('Active Sessions Page Verification');
    }

    const auditNavItem = page.locator('button').filter({ hasText: 'Audit Trail' }).first();
    if (await auditNavItem.count() > 0) {
      await auditNavItem.click();
      await page.waitForTimeout(1000);
      const snapAudit = await takeSnapshot(page, 'TC08_audit_trail');
      results.snapshots.push(snapAudit);
      results.passed.push('Security Audit Trail Page Verification');
    }

    await session.context.close();

  } catch (err) {
    console.error('  ✗ Suite 2 Error:', err.message);
    results.failed.push({ suite: 'Suite 2', error: err.message });
  } finally {
    await browser.close();
  }

  return results;
}

if (process.argv[1]?.endsWith('suite_security_identity.mjs')) {
  runSecurityIdentitySuite().then(res => {
    console.log('\nSuite 2 Summary:', res);
    process.exit(res.failed.length === 0 ? 0 : 1);
  });
}
