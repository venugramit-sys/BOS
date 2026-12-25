import { chromium } from '../../ui/node_modules/playwright/index.mjs';

async function main() {
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });

  await page.goto('http://127.0.0.1:3000/#/SignIn');
  await page.waitForTimeout(1000);
  await page.fill('input[name="username"]', 'admin');
  await page.fill('input[name="password"]', 'Boss@123');
  await page.click('button:has-text("Sign in")');
  await page.waitForTimeout(2000);

  // Navigate using left nav: click "Users" in left nav
  console.log('Clicking Users in left nav...');
  const usersNav = page.locator('button:has-text("Users"), a:has-text("Users")').first();
  await usersNav.click();
  await page.waitForTimeout(2000);

  // Double click or click row 1 in users list
  console.log('Opening user card...');
  const firstRow = page.locator('.bos-datasheet-row, tr[data-row-id], [role="row"]').nth(1);
  await firstRow.dblclick();
  await page.waitForTimeout(2500);

  await page.screenshot({ path: 'tests/browser-memory/screenshots/debug_user_card.png' });
  console.log('Saved debug screenshot to tests/browser-memory/screenshots/debug_user_card.png');

  const textInputs = page.locator('input');
  console.log('Input count:', await textInputs.count());
  for (let i = 0; i < await textInputs.count(); i++) {
    console.log(`Input ${i}: val="${await textInputs.nth(i).inputValue()}"`);
  }

  await browser.close();
}

main().catch(console.error);
