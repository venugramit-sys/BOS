import { chromium } from '../../ui/node_modules/playwright/index.mjs';

async function main() {
  const browser = await chromium.launch({ channel: 'chrome', headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  await page.goto('http://localhost:3000/');
  await page.waitForTimeout(1000);

  await page.locator('input[name="username"]').fill('admin');
  await page.locator('input[type="password"]').fill('Boss@123');
  await page.getByRole('button', { name: 'Sign In', exact: true }).click();
  await page.waitForTimeout(2500);

  // Click on user menu button at bottom left
  const userBtn = page.locator('.nav-user-container button').first();
  await userBtn.click();
  await page.waitForTimeout(600);

  // Check popover bounding box
  const popover = page.locator('.nav-user-container div[role="menu"]');
  const isVisible = await popover.isVisible();
  const box = await popover.boundingBox();
  console.log('User Menu Popover Visible:', isVisible, 'Bounding Box:', box);

  const screenshotPath = 'C:/Users/mades/.gemini/antigravity/brain/3b9b2785-ab9d-401e-a79c-cfac13e8d06c/user_menu_verification.png';
  await page.screenshot({ path: screenshotPath });
  console.log('Saved user menu screenshot to:', screenshotPath);

  await browser.close();
}

main().catch(err => {
  console.error(err);
  process.exit(1);
});
