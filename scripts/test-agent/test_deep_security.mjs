import { chromium } from '../../ui/node_modules/playwright/index.mjs';

async function main() {
  console.log('========================================================');
  console.log('BROWSER E2E: DEEP SECURITY & URL TAMPER TESTS');
  console.log('========================================================');

  const browser = await chromium.launch({ channel: 'chrome', headless: true });
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();

  // 1. Visit root
  await page.goto('http://localhost:3000/');
  await page.waitForTimeout(1000);

  // 2. Sign in as Bob (Standard User)
  console.log('Logging in as bob_business (USER)...');
  await page.locator('input[name="username"]').fill('bob_business');
  await page.locator('input[type="password"]').fill('Boss@123');
  await page.getByRole('button', { name: 'Sign In', exact: true }).click();
  await page.waitForTimeout(2000);

  // 3. Inspect Bob User Menu
  console.log('Inspecting Bob user menu...');
  // Click on the NavUser account trigger (bottom-left)
  const navUserBtn = page.locator('.nav-user-container button').first();
  await navUserBtn.click();
  await page.waitForTimeout(500);

  const userMenuText = await page.locator('.nav-user-container [role="menu"]').innerText();
  console.log('Bob UserMenu popover text:\n', userMenuText);
  if (userMenuText.includes('Dev Studio')) {
    throw new Error('FAIL: Bob should NOT see Dev Studio in user menu!');
  }
  console.log('✅ PASS: Bob does NOT see Dev Studio in user menu.');
  // Close menu
  await page.keyboard.press('Escape');
  await page.waitForTimeout(500);

  // 4. URL TAMPER 1: Bob types /#/studio in browser
  console.log('Bob attempting URL tamper to /#/studio...');
  await page.goto('http://localhost:3000/#/studio');
  await page.waitForTimeout(1500);

  const studioTamperContent = await page.evaluate(() => document.body.innerText);
  if (!studioTamperContent.includes('Developer Studio Access Denied') && !studioTamperContent.includes('403')) {
    throw new Error('FAIL: Bob was able to bypass studio security by URL tamper!');
  }
  console.log('✅ PASS: URL tamper to /#/studio blocked with 403 Developer Studio Access Denied.');

  // Click Return to Workspace
  await page.locator('button:has-text("Return to Workspace")').click();
  await page.waitForTimeout(1000);

  // 5. URL TAMPER 2: Bob types /#/UserList in browser
  console.log('Bob attempting URL tamper to /#/UserList...');
  await page.goto('http://localhost:3000/#/UserList');
  await page.waitForTimeout(2000);

  const userListContent = await page.evaluate(() => document.body.innerText);
  if (!userListContent.includes('Access Denied') && !userListContent.includes('403')) {
    throw new Error('FAIL: Bob was able to access UserList by URL tamper!');
  }
  console.log('✅ PASS: URL tamper to /#/UserList blocked with 403 Access Denied (Read permission required).');

  // 6. Sign Out
  await navUserBtn.click();
  await page.waitForTimeout(500);
  await page.locator('button:has-text("Log Out")').click();
  await page.waitForTimeout(1500);

  // 7. Sign in as Admin (SUPER)
  console.log('\nLogging in as admin (SUPER)...');
  await page.locator('input[name="username"]').fill('admin');
  await page.locator('input[type="password"]').fill('Boss@123');
  await page.getByRole('button', { name: 'Sign In', exact: true }).click();
  await page.waitForTimeout(2000);

  // 8. Inspect Admin User Menu
  console.log('Inspecting Admin user menu...');
  const adminNavUserBtn = page.locator('.nav-user-container button').first();
  await adminNavUserBtn.click();
  await page.waitForTimeout(500);

  const adminMenuText = await page.locator('.nav-user-container [role="menu"]').innerText();
  console.log('Admin UserMenu popover text:\n', adminMenuText);
  if (!adminMenuText.includes('Dev Studio')) {
    throw new Error('FAIL: Admin (SUPER) MUST have Dev Studio in user menu!');
  }
  console.log('✅ PASS: Admin (SUPER) sees Dev Studio in user menu.');
  await page.keyboard.press('Escape');
  await page.waitForTimeout(500);

  // 9. Admin visits /#/UserList
  console.log('Admin navigating to /#/UserList...');
  await page.goto('http://localhost:3000/#/UserList');
  await page.waitForTimeout(2500);

  const adminUserListContent = await page.evaluate(() => document.body.innerText);
  if (adminUserListContent.includes('Access Denied')) {
    throw new Error('FAIL: Admin (SUPER) was denied access to UserList!');
  }
  console.log('✅ PASS: Admin (SUPER) views UserList page successfully.');

  // Take screenshot for visual audit
  await page.screenshot({ path: 'reports/deep_security_verification.png', fullPage: true });
  console.log('Screenshot captured at reports/deep_security_verification.png');

  await browser.close();
  console.log('\n========================================================');
  console.log('ALL BROWSER E2E SECURITY & URL TAMPER TESTS PASSED!');
  console.log('========================================================');
}

main().catch(err => {
  console.error(err);
  process.exit(1);
});
