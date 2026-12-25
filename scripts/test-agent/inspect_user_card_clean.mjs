import { chromium } from '../../ui/node_modules/playwright/index.mjs';

async function main() {
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage();
  await page.goto('http://127.0.0.1:3000/');
  await page.waitForTimeout(1000);
  await page.locator('input[type="password"]').fill('Boss@123');
  await page.locator('button:has-text("Login"), button:has-text("Sign In")').first().click();
  await page.waitForTimeout(2500);

  // Open Users
  await page.locator('button:has-text("Users")').first().click();
  await page.waitForTimeout(2000);

  // Click row 1
  await page.locator('table tbody tr').first().click();
  await page.waitForTimeout(500);

  // Click Card button
  await page.locator('button:has-text("Card")').first().click();
  await page.waitForTimeout(2500);

  console.log('URL:', page.url());
  console.log('Tabs:', await page.locator('.workspace-tabs button, [role="tab"]').allInnerTexts());

  const inputs = await page.locator('input').evaluateAll(els => els.map(e => ({
    name: e.name || e.getAttribute('data-field') || '',
    type: e.type,
    value: e.value,
    disabled: e.disabled,
    readOnly: e.readOnly,
    required: e.required
  })));
  console.log('Inputs found:', JSON.stringify(inputs.filter(i => i.name), null, 2));

  const unlockCount = await page.locator('button:has-text("Unlock Account")').count();
  console.log('Unlock Account button count:', unlockCount);

  const saveDisabled = await page.locator('button:has-text("Save")').first().getAttribute('disabled');
  console.log('Save disabled:', saveDisabled !== null);

  await page.screenshot({ path: 'tests/browser-memory/screenshots/live_run_nov9/TC03_user_card_verified.png' });
  await browser.close();
}

main().catch(console.error);
