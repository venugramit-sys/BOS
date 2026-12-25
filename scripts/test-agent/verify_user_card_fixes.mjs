import { chromium } from '../../ui/node_modules/playwright/index.mjs';

async function main() {
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });

  console.log('1. Navigating to login...');
  await page.goto('http://127.0.0.1:3000/#/SignIn');
  await page.waitForTimeout(1000);

  console.log('2. Logging in as admin...');
  await page.fill('input[name="username"]', 'admin');
  await page.fill('input[name="password"]', 'Boss@123');
  await page.click('button:has-text("Sign in")');
  await page.waitForTimeout(2000);

  console.log('3. Navigating to User Profile (#/UserCard:user)...');
  await page.goto('http://127.0.0.1:3000/#/UserCard:user');
  await page.waitForTimeout(2500);

  // Check 1: Is Password field present on the card?
  const passwordInputs = await page.locator('input[type="password"]').count();
  console.log('Password input count on UserCard:', passwordInputs);

  // Check 2: Is there a standalone "Unlock Account" button on the command bar?
  const standaloneUnlockBtn = await page.locator('button:has-text("Unlock Account")').isVisible();
  console.log('Standalone Unlock Account button visible on top bar:', standaloneUnlockBtn);

  // Check 3: Is "Actions" dropdown present, and does it contain "Unlock Account"?
  const actionsMenuBtn = page.locator('button:has-text("Actions")').first();
  await actionsMenuBtn.click();
  await page.waitForTimeout(500);
  const unlockInDropdown = await page.locator('[role="menuitem"]:has-text("Unlock Account")').isVisible();
  console.log('Unlock Account present inside Actions dropdown:', unlockInDropdown);

  // Close actions menu
  await page.keyboard.press('Escape');

  // Check 4: Test modifying a field and saving!
  console.log('4. Modifying Full Name and testing Save...');
  const fullNameInput = page.locator('input[name="fullName"], [data-field="fullName"] input').first();
  if (await fullNameInput.isVisible()) {
    const originalValue = await fullNameInput.inputValue();
    const updatedValue = originalValue.includes('Verified') ? 'Enterprise User' : 'Enterprise User Verified';
    await fullNameInput.fill(updatedValue);
    
    // Click Save
    const saveBtn = page.locator('button:has-text("Save")').first();
    await saveBtn.click();
    await page.waitForTimeout(2000);

    // Check if error banner appears
    const warningBanner = await page.locator('text="This record was changed by someone else"').isVisible();
    const versionErrorBanner = await page.locator('text="_system_version"').isVisible();
    console.log('Warning banner visible:', warningBanner);
    console.log('Version error visible:', versionErrorBanner);

    // Take verification screenshot
    await page.screenshot({ path: 'tests/browser-memory/screenshots/user_card_verified.png' });
    console.log('Screenshot saved to tests/browser-memory/screenshots/user_card_verified.png');
  } else {
    console.log('Full Name input not found');
  }

  await browser.close();
}

main().catch(console.error);
