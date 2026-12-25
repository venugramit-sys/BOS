import { chromium } from '../../ui/node_modules/playwright/index.mjs';

async function main() {
  const browser = await chromium.launch({ channel: 'chrome', headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  
  // 1. Go to root
  console.log('Navigating to http://localhost:3000 ...');
  await page.goto('http://localhost:3000');
  await page.waitForTimeout(2000);

  // 2. Sign in as admin
  const signInBtn = page.getByRole('button', { name: 'Sign In', exact: true });
  if (await signInBtn.count() > 0) {
    console.log('Signing in as admin...');
    await page.locator('input[name="username"]').fill('admin');
    await page.locator('input[type="password"]').fill('Boss@123');
    await signInBtn.click();
    await page.waitForTimeout(3000);
  }

  // 3. Navigate to /studio
  console.log('Navigating to http://localhost:3000/studio ...');
  await page.goto('http://localhost:3000/studio');
  await page.waitForTimeout(4000);

  // Take screenshot of whole studio page
  await page.screenshot({ path: 'C:/Users/mades/.gemini/antigravity/brain/3b9b2785-ab9d-401e-a79c-cfac13e8d06c/studio_header_and_features_verification.png', fullPage: false });
  console.log('Saved screenshot to studio_header_and_features_verification.png');

  // Ensure we expand Tables if collapsed and hover Company table to capture the 3 action buttons
  const companyRow = page.locator('div[role="treeitem"]:has-text("Company")').first();
  if (await companyRow.count() > 0) {
    console.log('Hovering over Company table row...');
    await companyRow.hover();
    await page.waitForTimeout(600);
    await page.screenshot({ path: 'C:/Users/mades/.gemini/antigravity/brain/3b9b2785-ab9d-401e-a79c-cfac13e8d06c/studio_table_action_panel_verification.png', fullPage: false });
    console.log('Saved screenshot of Company hover actions to studio_table_action_panel_verification.png');
  }

  // Also click the module action dropdown (MoreVertical) and take a screenshot of open menu
  const moreBtn = page.locator('button[title^="Actions for bos.core"]');
  if (await moreBtn.count() > 0) {
    console.log('Found Actions for bos.core button! Clicking...');
    await moreBtn.click();
    await page.waitForTimeout(600);
    await page.screenshot({ path: 'C:/Users/mades/.gemini/antigravity/brain/3b9b2785-ab9d-401e-a79c-cfac13e8d06c/studio_module_dropdown_verification.png', fullPage: false });
    console.log('Saved screenshot of dropdown to studio_module_dropdown_verification.png');
  } else {
    console.log('Actions button not found, checking visible buttons...');
  }

  // Extract navigation pane text for bos.core
  const navText = await page.evaluate(() => {
    const nav = document.querySelector('[role="tree"]');
    return nav ? nav.innerText : document.body.innerText;
  });
  console.log('Navigation Pane snippet:\n', navText.slice(0, 1000));

  await browser.close();
}

main().catch(console.error);
