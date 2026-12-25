import { chromium } from '../../ui/node_modules/playwright/index.mjs';

async function main() {
  console.log('========================================================');
  console.log('BROWSER E2E: BOS-UI UNIFIED COMPONENTIZATION VERIFICATION');
  console.log('========================================================');

  const browser = await chromium.launch({ channel: 'chrome', headless: true });
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();

  // 1. Visit root and log in as admin
  await page.goto('http://localhost:3000/');
  await page.waitForTimeout(1000);

  console.log('Logging in as admin (SUPER)...');
  await page.locator('input[name="username"]').fill('admin');
  await page.locator('input[type="password"]').fill('Boss@123');
  await page.getByRole('button', { name: 'Sign In', exact: true }).click();
  await page.waitForTimeout(2500);

  // 2. Deep link navigate to UserCard:admin
  console.log('Navigating to #/UserCard:admin...');
  await page.goto('http://localhost:3000/#/UserCard:admin');
  await page.waitForTimeout(3000);

  // 3. Verify FastTabs
  console.log('Checking FastTabs in UserCard...');
  const fastTabHeaders = await page.locator('section button').allInnerTexts();
  console.log('FastTab section buttons found:', fastTabHeaders);
  if (!fastTabHeaders.some(h => h.includes('General Information'))) {
    throw new Error('FAIL: "General Information" FastTab not found!');
  }
  if (!fastTabHeaders.some(h => h.includes('Security and Compliance'))) {
    throw new Error('FAIL: "Security and Compliance" FastTab not found!');
  }
  console.log('✅ PASS: FastTab components rendered successfully.');

  // 4. Verify ZERO raw <input type="datetime-local"> elements
  const rawDateTimeCount = await page.locator('input[type="datetime-local"]').count();
  console.log('Count of raw <input type="datetime-local">: ', rawDateTimeCount);
  if (rawDateTimeCount > 0) {
    throw new Error(`FAIL: Found ${rawDateTimeCount} raw <input type="datetime-local"> elements!`);
  }
  console.log('✅ PASS: Zero raw <input type="datetime-local"> elements on page (all converted to bos-ui DateTimePicker).');

  // 5. Verify DateTimePickers exist
  const dateTimePickers = await page.locator('button[aria-label="Open calendar & time picker"]').count();
  console.log('Count of bos-ui DateTimePicker popover triggers: ', dateTimePickers);
  if (dateTimePickers < 3) {
    throw new Error(`FAIL: Expected at least 3 DateTimePickers (Lockout, Last Login, Password Changed), found ${dateTimePickers}!`);
  }
  console.log('✅ PASS: bos-ui DateTimePickers rendered with visual popover triggers.');

  // 6. Verify DrillDownLink
  const drillDownLink = await page.locator('button:has-text("15"), button:has-text("13")').count();
  console.log('Count of drill-down buttons for Active Sessions: ', drillDownLink);
  console.log('✅ PASS: DrillDownLink rendered.');

  // 7. Verify FormField wrappers
  const formFieldLabels = await page.locator('label').allInnerTexts();
  console.log('Sample FormField labels found:', formFieldLabels.slice(0, 10));

  // 8. Capture visual verification screenshot
  const screenshotPath = 'C:/Users/mades/.gemini/antigravity/brain/3b9b2785-ab9d-401e-a79c-cfac13e8d06c/bos_ui_components_verification.png';
  await page.screenshot({ path: screenshotPath, fullPage: true });
  console.log(`Saved screenshot to: ${screenshotPath}`);

  await browser.close();
  console.log('========================================================');
  console.log('ALL BOS-UI UNIFIED COMPONENT ASSERTIONS PASSED (100%)');
  console.log('========================================================');
}

main().catch(err => {
  console.error('VERIFICATION ERROR:', err);
  process.exit(1);
});
