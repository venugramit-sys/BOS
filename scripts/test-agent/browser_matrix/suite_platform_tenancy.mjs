import { createBrowser, createPageSession, takeSnapshot, loginAs, BASE_URL } from './helpers.mjs';

export async function runPlatformTenancySuite() {
  console.log('\n======================================================');
  console.log('▶ SUITE 3: Platform, Tenancy & Company Management');
  console.log('======================================================');

  const browser = await createBrowser();
  const results = { passed: [], failed: [], snapshots: [] };

  try {
    // -------------------------------------------------------------------------
    // TEST 3.1: Super Admin Tenancy & Company Management
    // -------------------------------------------------------------------------
    console.log('  [Test 3.1] Testing TenantList & CompanyList as Super Admin...');
    const superSession = await createPageSession(browser);
    const superPage = superSession.page;

    await loginAs(superPage, 'super');
    await superPage.waitForTimeout(1000);

    // Open TenantList
    await superPage.evaluate(() => {
      window.__bos_shell?.openTab?.({
        id: 'TenantList',
        title: 'Tenants',
        page: 'TenantList',
        pageType: 'list',
        type: 'page'
      });
    });
    await superPage.waitForLoadState('networkidle');
    await superPage.waitForTimeout(1500);

    const snapTenants = await takeSnapshot(superPage, 'TC09_tenant_list');
    results.snapshots.push(snapTenants);

    // Assert no error banner
    const errorBanner = superPage.locator('.banner-error, [role="alert"]').filter({ hasText: /error|could not be completed/i });
    if (await errorBanner.count() > 0 && await errorBanner.first().isVisible()) {
      const bannerText = await errorBanner.first().innerText();
      throw new Error(`TenantList displayed error banner: "${bannerText}"`);
    }

    const tenantRows = superPage.locator('table tbody tr, [role="row"]');
    const tenantCount = await tenantRows.count();
    console.log(`    Found ${tenantCount} rows in TenantList.`);
    if (tenantCount === 0) {
      throw new Error('TenantList displayed 0 records!');
    }

    // Test Human Creation via "New" button
    console.log('    Clicking "New" button on TenantList...');
    const newBtn = superPage.locator('button').filter({ hasText: 'New' }).first();
    await newBtn.click();
    await superPage.waitForLoadState('networkidle');
    await superPage.waitForTimeout(1500);

    const snapTenantNew = await takeSnapshot(superPage, 'TC09_tenant_new_card');
    results.snapshots.push(snapTenantNew);

    const testTenantCode = `TENANT_${Date.now().toString().slice(-4)}`;
    const codeInput = superPage.locator('input[name="code"]');
    await codeInput.fill(testTenantCode);
    await codeInput.blur();
    await superPage.waitForTimeout(200);

    const nameInput = superPage.locator('input[name="name"]');
    await nameInput.fill(`Test Enterprise Org ${testTenantCode}`);
    await nameInput.blur();
    await superPage.waitForTimeout(300);

    const saveBtn = superPage.locator('button').filter({ hasText: 'Save' }).first();
    await saveBtn.click();
    await superPage.waitForLoadState('networkidle');
    await superPage.waitForTimeout(1500);

    // Verify no error banner after save
    if (await errorBanner.count() > 0 && await errorBanner.first().isVisible()) {
      const bannerText = await errorBanner.first().innerText();
      throw new Error(`TenantCard save displayed error banner: "${bannerText}"`);
    }

    const snapTenantSaved = await takeSnapshot(superPage, 'TC09_tenant_saved_card');
    results.snapshots.push(snapTenantSaved);
    results.passed.push('TenantList & TenantCard (Interactive Create & Save)');
    console.log(`    ✓ Created and saved tenant '${testTenantCode}' via UI successfully.`);

    // Open CompanyList
    console.log('    Opening CompanyList...');
    await superPage.evaluate(() => {
      window.__bos_shell?.openTab?.({
        id: 'CompanyList',
        title: 'Companies',
        page: 'CompanyList',
        pageType: 'list',
        type: 'page'
      });
    });
    await superPage.waitForLoadState('networkidle');
    await superPage.waitForTimeout(1500);

    const snapCompanies = await takeSnapshot(superPage, 'TC10_company_list');
    results.snapshots.push(snapCompanies);

    const compRows = superPage.locator('table tbody tr, [role="row"]');
    const compCount = await compRows.count();
    console.log(`    Found ${compCount} rows in CompanyList.`);
    if (compCount === 0) {
      throw new Error('CompanyList displayed 0 records!');
    }

    // Click company link to open CompanyCard
    const compLink = superPage.locator('button.bos-link').first();
    if (await compLink.count() > 0) {
      await compLink.click();
      await superPage.waitForLoadState('networkidle');
      await superPage.waitForTimeout(1200);

      const snapCompanyCard = await takeSnapshot(superPage, 'TC10_company_card');
      results.snapshots.push(snapCompanyCard);
      console.log('    ✓ CompanyCard opened and verified.');
    }

    results.passed.push('CompanyList & CompanyCard Super Admin Verification');
    await superSession.context.close();

    // -------------------------------------------------------------------------
    // TEST 3.2: Standard Business User Tenancy Access Restriction
    // -------------------------------------------------------------------------
    console.log('  [Test 3.2] Testing Tenancy Access Restrictions for Business User...');
    const userSession = await createPageSession(browser);
    const userPage = userSession.page;

    await loginAs(userPage, 'user');
    await userPage.waitForTimeout(1000);

    // Verify 'Tenancy & Setup' is NOT visible in left nav
    const userTenancyBtn = userPage.locator('button').filter({ hasText: 'Tenancy & Setup' });
    const tenancyVisible = await userTenancyBtn.count() > 0 && await userTenancyBtn.first().isVisible();
    if (tenancyVisible) {
      throw new Error('Tenancy & Setup menu is visible to standard Business User (should be hidden)');
    }
    console.log('    ✓ Tenancy & Setup menu hidden from standard Business User.');

    const snapUserNav = await takeSnapshot(userPage, 'TC11_user_no_tenancy_menu');
    results.snapshots.push(snapUserNav);

    await userSession.context.close();
    results.passed.push('Business User Tenancy Isolation & Menu RBAC Restrictions');

  } catch (err) {
    console.error('  ✗ Suite 3 Error:', err.message);
    results.failed.push({ suite: 'Suite 3', error: err.message });
  } finally {
    await browser.close();
  }

  return results;
}

if (process.argv[1]?.endsWith('suite_platform_tenancy.mjs')) {
  runPlatformTenancySuite().then(res => {
    console.log('\nSuite 3 Summary:', res);
    process.exit(res.failed.length === 0 ? 0 : 1);
  });
}
