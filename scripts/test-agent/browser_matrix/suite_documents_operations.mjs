import { createBrowser, createPageSession, takeSnapshot, loginAs, BASE_URL } from './helpers.mjs';

export async function runDocumentsOperationsSuite() {
  console.log('\n======================================================');
  console.log('▶ SUITE 5: Documents & Operational Business Pages');
  console.log('======================================================');

  const browser = await createBrowser();
  const results = { passed: [], failed: [], snapshots: [] };

  try {
    const session = await createPageSession(browser);
    const page = session.page;

    await loginAs(page, 'super');
    await page.waitForTimeout(1000);

    const errorBanner = page.locator('.banner-error, [role="alert"]').filter({ hasText: /error|could not be completed/i });

    // -------------------------------------------------------------------------
    // TEST 5.1: VendorCard (Procurement Master)
    // -------------------------------------------------------------------------
    console.log('  [Test 5.1] Testing VendorCard (Procurement)...');
    await page.evaluate(() => {
      window.__bos_shell?.openTab?.({
        id: 'VendorCard',
        title: 'Vendor Details',
        page: 'VendorCard',
        pageType: 'card',
        type: 'page'
      });
    });
    await page.waitForLoadState('networkidle');
    await page.waitForTimeout(1500);

    const snapVendor = await takeSnapshot(page, 'TC18_vendor_card');
    results.snapshots.push(snapVendor);

    if (await errorBanner.count() > 0 && await errorBanner.first().isVisible()) {
      const bannerText = await errorBanner.first().innerText();
      throw new Error(`VendorCard displayed error banner: "${bannerText}"`);
    }

    results.passed.push('VendorCard (Procurement Master) Verification');

    // -------------------------------------------------------------------------
    // TEST 5.2: PurchaseOrderCard (Operational Document)
    // -------------------------------------------------------------------------
    console.log('  [Test 5.2] Testing PurchaseOrderCard (Operational Document)...');
    await page.evaluate(() => {
      window.__bos_shell?.openTab?.({
        id: 'PurchaseOrderCard',
        title: 'Purchase Order',
        page: 'PurchaseOrderCard',
        pageType: 'card',
        type: 'page'
      });
    });
    await page.waitForLoadState('networkidle');
    await page.waitForTimeout(1500);

    const snapPO = await takeSnapshot(page, 'TC19_purchase_order_card');
    results.snapshots.push(snapPO);

    if (await errorBanner.count() > 0 && await errorBanner.first().isVisible()) {
      const bannerText = await errorBanner.first().innerText();
      throw new Error(`PurchaseOrderCard displayed error banner: "${bannerText}"`);
    }

    results.passed.push('PurchaseOrderCard (Operational Document) Verification');

    // -------------------------------------------------------------------------
    // TEST 5.3: CompanyTransactionList (Multi-Company Separation)
    // -------------------------------------------------------------------------
    console.log('  [Test 5.3] Testing CompanyTransactionList...');
    await page.evaluate(() => {
      window.__bos_shell?.openTab?.({
        id: 'CompanyTransactionList',
        title: 'Company Transactions',
        page: 'CompanyTransactionList',
        pageType: 'list',
        type: 'page'
      });
    });
    await page.waitForLoadState('networkidle');
    await page.waitForTimeout(1500);

    const snapTx = await takeSnapshot(page, 'TC20_company_transaction_list');
    results.snapshots.push(snapTx);

    if (await errorBanner.count() > 0 && await errorBanner.first().isVisible()) {
      const bannerText = await errorBanner.first().innerText();
      throw new Error(`CompanyTransactionList displayed error banner: "${bannerText}"`);
    }

    results.passed.push('CompanyTransactionList Multi-Company Ledger Verification');

    await session.context.close();

  } catch (err) {
    console.error('  ✗ Suite 5 Error:', err.message);
    results.failed.push({ suite: 'Suite 5', error: err.message });
  } finally {
    await browser.close();
  }

  return results;
}

if (process.argv[1]?.endsWith('suite_documents_operations.mjs')) {
  runDocumentsOperationsSuite().then(res => {
    console.log('\nSuite 5 Summary:', res);
    process.exit(res.failed.length === 0 ? 0 : 1);
  });
}
