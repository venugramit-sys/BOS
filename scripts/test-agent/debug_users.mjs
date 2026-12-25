import { chromium } from '../../ui/node_modules/playwright/index.mjs';

async function main() {
  const browser = await chromium.launch({ channel: 'chrome', headless: true });
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();

  await page.goto('http://localhost:3000/');
  await page.waitForTimeout(1000);

  await page.locator('input[name="username"]').fill('admin');
  await page.locator('input[type="password"]').fill('Boss@123');
  await page.getByRole('button', { name: 'Sign In', exact: true }).click();
  await page.waitForTimeout(2500);

  // Click "Users" in left sidebar
  const usersNav = page.locator('button:has-text("Users")').first();
  await usersNav.click();
  await page.waitForTimeout(2000);

  console.log('Open tabs:', await page.locator('.workspace-tabs button, [role="tab"]').allInnerTexts());
  console.log('Tables found:', await page.locator('table').count());
  console.log('Page buttons:', await page.locator('button').allInnerTexts());

  await page.screenshot({ path: 'scripts/test-agent/debug_users.png' });
  await browser.close();
}

main().catch(console.error);
