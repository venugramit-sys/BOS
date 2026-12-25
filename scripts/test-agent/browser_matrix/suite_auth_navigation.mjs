import { createBrowser, createPageSession, takeSnapshot, loginAs, BASE_URL } from './helpers.mjs';

export async function runAuthNavigationSuite() {
  console.log('\n======================================================');
  console.log('▶ SUITE 1: Authentication, Navigation & Company Access');
  console.log('======================================================');

  const browser = await createBrowser();
  const results = { passed: [], failed: [], snapshots: [] };

  try {
    // -------------------------------------------------------------------------
    // TEST 1: Super Admin Login & Company Switcher Popover Bounds
    // -------------------------------------------------------------------------
    console.log('  [Test 1.1] Super Admin Login & Multi-Company Switcher...');
    const superSession = await createPageSession(browser);
    const superPage = superSession.page;

    await loginAs(superPage, 'super');
    await superPage.waitForTimeout(1000);
    const snap1 = await takeSnapshot(superPage, 'TC01_super_admin_workspace');
    results.snapshots.push(snap1);

    // Check company selector
    const switcherBtn = superPage.locator('.nav-switcher-container button');
    const hasSwitcher = await switcherBtn.count() > 0;
    if (!hasSwitcher) {
      throw new Error('Super Admin should have interactive company switcher button');
    }
    await switcherBtn.first().click();
    await superPage.waitForTimeout(500);

    const snap2 = await takeSnapshot(superPage, 'TC01_company_switcher_open');
    results.snapshots.push(snap2);

    // Verify popover contains both companies
    const cronusItem = superPage.locator('button:has-text("Cronus International Ltd"), button:has-text("CRONUS")');
    const mainCompItem = superPage.locator('button:has-text("Main Company"), button:has-text("MAIN_COMPANY")');
    if (await cronusItem.count() === 0 || await mainCompItem.count() === 0) {
      throw new Error('Super Admin company switcher must list both CRONUS and MAIN_COMPANY');
    }

    // Verify popover bounding box is completely within viewport/container (no side edge clipping)
    const popover = superPage.locator('.nav-switcher-container [role="menu"]');
    if (await popover.count() > 0) {
      const box = await popover.boundingBox();
      if (box) {
        if (box.x < 0 || box.x + box.width > 300) {
          throw new Error(`Company popover side edge clipped! Box: x=${box.x}, width=${box.width}`);
        }
      }
    }
    // Close switcher
    await superPage.keyboard.press('Escape');
    await superSession.context.close();

    results.passed.push('Super Admin Login & Multi-Company Switcher');
    console.log('    ✓ Super Admin company switcher verified with unclipped side edges.');

    // -------------------------------------------------------------------------
    // TEST 2: Business User Login, Single-Company Isolation & Dev Studio 403 Forbidden
    // -------------------------------------------------------------------------
    console.log('  [Test 1.2] Business User Login, Single-Company Isolation & /studio Guard...');
    const userSession = await createPageSession(browser);
    const userPage = userSession.page;

    await loginAs(userPage, 'user');
    await userPage.waitForTimeout(1000);
    const snap3 = await takeSnapshot(userPage, 'TC02_user_workspace');
    results.snapshots.push(snap3);

    // Verify company selector has only MAIN_COMPANY and NO multiple companies popover
    const userShellState = await userPage.evaluate(() => ({
      companies: window.__bos_shell?.companies,
      activeCompany: window.__bos_shell?.activeCompany,
      currentUser: window.__bos_shell?.currentUser
    }));

    if (!userShellState.companies || userShellState.companies.length !== 1) {
      throw new Error(`Expected exactly 1 company for 'user', found: ${JSON.stringify(userShellState.companies)}`);
    }
    if (userShellState.companies[0].code !== 'MAIN_COMPANY') {
      throw new Error(`Expected 'MAIN_COMPANY', found: ${userShellState.companies[0].code}`);
    }

    const userPopover = userPage.locator('.nav-switcher-container [role="menu"]');
    if (await userPopover.count() > 0) {
      throw new Error('Company switcher dropdown popover should NOT exist for single-company user');
    }

    // Direct navigation to /studio as standard user
    console.log('    Navigating to /studio as user (expecting styled 403 error card)...');
    await userPage.goto(`${BASE_URL}/studio`);
    await userPage.waitForTimeout(1000);
    const snap4 = await takeSnapshot(userPage, 'TC02_user_studio_forbidden');
    results.snapshots.push(snap4);

    const bodyText = await userPage.locator('body').innerText();
    if (!bodyText.includes('You do not have permissions to access this functionality')) {
      throw new Error(`Expected 'You do not have permissions to access this functionality', got: ${bodyText.slice(0, 200)}`);
    }

    const returnBackBtn = userPage.locator('button:has-text("Return Back")');
    if (await returnBackBtn.count() === 0) {
      throw new Error('Return Back button is missing on the styled 403 forbidden page!');
    }

    // Click Return Back button and assert it returns to workspace
    await returnBackBtn.first().click();
    await userPage.waitForLoadState('networkidle');
    await userPage.waitForTimeout(1000);

    const urlAfterReturn = userPage.url();
    if (!urlAfterReturn.includes('/') || urlAfterReturn.includes('/studio')) {
      throw new Error(`Return Back button failed to navigate away from /studio, current URL: ${urlAfterReturn}`);
    }

    await userSession.context.close();
    results.passed.push('Business User Company Isolation & Styled 403 Dev Studio Guard');
    console.log('    ✓ Business user company isolation and styled 403 error page with Return Back verified.');

  } catch (err) {
    console.error('  ✗ Suite 1 Error:', err.message);
    results.failed.push({ suite: 'Suite 1', error: err.message });
  } finally {
    await browser.close();
  }

  return results;
}

if (process.argv[1]?.endsWith('suite_auth_navigation.mjs')) {
  runAuthNavigationSuite().then(res => {
    console.log('\nSuite 1 Summary:', res);
    process.exit(res.failed.length === 0 ? 0 : 1);
  });
}
