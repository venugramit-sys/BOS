import { createBrowser, createPageSession, takeSnapshot, loginAs, BASE_URL } from './helpers.mjs';

export async function runMasterSetupSuite() {
  console.log('\n======================================================');
  console.log('▶ SUITE 4: Master Data & System Setup Pages');
  console.log('======================================================');

  const browser = await createBrowser();
  const results = { passed: [], failed: [], snapshots: [] };

  try {
    const session = await createPageSession(browser);
    const page = session.page;

    await loginAs(page, 'super');
    await page.waitForTimeout(1000);

    // -------------------------------------------------------------------------
    // TEST 4.1: CurrencyList & CurrencyCard
    // -------------------------------------------------------------------------
    console.log('  [Test 4.1] Testing CurrencyList & CurrencyCard...');
    await page.evaluate(() => {
      window.__bos_shell?.openTab?.({
        id: 'CurrencyList',
        title: 'Currencies',
        page: 'CurrencyList',
        pageType: 'list',
        type: 'page'
      });
    });
    await page.waitForLoadState('networkidle');
    await page.waitForTimeout(1500);

    const snapCurrency = await takeSnapshot(page, 'TC12_currency_list');
    results.snapshots.push(snapCurrency);

    // Check for error banner
    const errorBanner = page.locator('.banner-error, [role="alert"]').filter({ hasText: /error|could not be completed/i });
    if (await errorBanner.count() > 0 && await errorBanner.first().isVisible()) {
      const bannerText = await errorBanner.first().innerText();
      throw new Error(`CurrencyList displayed error banner: "${bannerText}"`);
    }

    const curRows = page.locator('table tbody tr, [role="row"]');
    const curCount = await curRows.count();
    console.log(`    Found ${curCount} rows in CurrencyList.`);

    // If empty, create a currency using the UI "New" button
    if (curCount === 0) {
      console.log('    Creating a currency via New button...');
      const newBtn = page.locator('button').filter({ hasText: 'New' }).first();
      await newBtn.click();
      await page.waitForTimeout(1000);

      const codeInput = page.locator('input[name="code"]');
      await codeInput.fill('USD');
      await codeInput.blur();

      const descInput = page.locator('input[name="description"]');
      if (await descInput.count() > 0) {
        await descInput.fill('US Dollar');
        await descInput.blur();
      }

      const saveBtn = page.locator('button').filter({ hasText: 'Save' }).first();
      await saveBtn.click();
      await page.waitForTimeout(1500);
      console.log('    ✓ Created USD currency via UI.');
    }

    results.passed.push('CurrencyList & CurrencyCard Verification');

    // -------------------------------------------------------------------------
    // TEST 4.2: CountryRegionList & CountryRegionCard
    // -------------------------------------------------------------------------
    console.log('  [Test 4.2] Testing CountryRegionList...');
    await page.evaluate(() => {
      window.__bos_shell?.openTab?.({
        id: 'CountryRegionList',
        title: 'Countries/Regions',
        page: 'CountryRegionList',
        pageType: 'list',
        type: 'page'
      });
    });
    await page.waitForLoadState('networkidle');
    await page.waitForTimeout(1500);

    const snapCountry = await takeSnapshot(page, 'TC13_country_region_list');
    results.snapshots.push(snapCountry);

    if (await errorBanner.count() > 0 && await errorBanner.first().isVisible()) {
      const bannerText = await errorBanner.first().innerText();
      throw new Error(`CountryRegionList displayed error banner: "${bannerText}"`);
    }

    results.passed.push('CountryRegionList Page Verification');

    // -------------------------------------------------------------------------
    // TEST 4.3: NoSeriesList ("Number Series")
    // -------------------------------------------------------------------------
    console.log('  [Test 4.3] Testing NoSeriesList (Number Series)...');
    await page.evaluate(() => {
      window.__bos_shell?.openTab?.({
        id: 'NoSeriesList',
        title: 'Number Series',
        page: 'NoSeriesList',
        pageType: 'list',
        type: 'page'
      });
    });
    await page.waitForLoadState('networkidle');
    await page.waitForTimeout(1500);

    const snapNoSeries = await takeSnapshot(page, 'TC14_no_series_list');
    results.snapshots.push(snapNoSeries);

    if (await errorBanner.count() > 0 && await errorBanner.first().isVisible()) {
      const bannerText = await errorBanner.first().innerText();
      throw new Error(`NoSeriesList displayed error banner: "${bannerText}"`);
    }

    results.passed.push('NoSeriesList Page Verification');

    // -------------------------------------------------------------------------
    // TEST 4.4: DimensionList ("Dimensions")
    // -------------------------------------------------------------------------
    console.log('  [Test 4.4] Testing DimensionList (Dimensions)...');
    await page.evaluate(() => {
      window.__bos_shell?.openTab?.({
        id: 'DimensionList',
        title: 'Dimensions',
        page: 'DimensionList',
        pageType: 'list',
        type: 'page'
      });
    });
    await page.waitForLoadState('networkidle');
    await page.waitForTimeout(1500);

    const snapDimensions = await takeSnapshot(page, 'TC15_dimension_list');
    results.snapshots.push(snapDimensions);

    if (await errorBanner.count() > 0 && await errorBanner.first().isVisible()) {
      const bannerText = await errorBanner.first().innerText();
      throw new Error(`DimensionList displayed error banner: "${bannerText}"`);
    }

    results.passed.push('DimensionList Page Verification');

    // -------------------------------------------------------------------------
    // TEST 4.5: CoreSetupCard & AuthSetupCard
    // -------------------------------------------------------------------------
    console.log('  [Test 4.5] Testing CoreSetupCard & AuthSetupCard...');
    await page.evaluate(() => {
      window.__bos_shell?.openTab?.({
        id: 'CoreSetupCard',
        title: 'Core Setup',
        page: 'CoreSetupCard',
        pageType: 'card',
        type: 'page'
      });
    });
    await page.waitForLoadState('networkidle');
    await page.waitForTimeout(1500);

    const snapCoreSetup = await takeSnapshot(page, 'TC16_core_setup_card');
    results.snapshots.push(snapCoreSetup);

    await page.evaluate(() => {
      window.__bos_shell?.openTab?.({
        id: 'AuthSetupCard',
        title: 'Auth Setup',
        page: 'AuthSetupCard',
        pageType: 'card',
        type: 'page'
      });
    });
    await page.waitForLoadState('networkidle');
    await page.waitForTimeout(1500);

    const snapAuthSetup = await takeSnapshot(page, 'TC17_auth_setup_card');
    results.snapshots.push(snapAuthSetup);

    results.passed.push('CoreSetupCard & AuthSetupCard Verification');

    await session.context.close();

  } catch (err) {
    console.error('  ✗ Suite 4 Error:', err.message);
    results.failed.push({ suite: 'Suite 4', error: err.message });
  } finally {
    await browser.close();
  }

  return results;
}

if (process.argv[1]?.endsWith('suite_master_setup.mjs')) {
  runMasterSetupSuite().then(res => {
    console.log('\nSuite 4 Summary:', res);
    process.exit(res.failed.length === 0 ? 0 : 1);
  });
}
