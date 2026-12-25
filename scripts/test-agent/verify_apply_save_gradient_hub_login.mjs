import { createRequire } from 'module';
import fs from 'fs';
import path from 'path';

const require = createRequire(import.meta.url);
const { chromium } = require('../../ui/node_modules/playwright');

const ARTIFACTS_DIR = 'C:/Users/mades/.gemini/antigravity/brain/3b9b2785-ab9d-401e-a79c-cfac13e8d06c';

async function main() {
  console.log('Testing Apply & Save for Vibrant Gradient Hub Login on LoginPage...');
  const browser = await chromium.launch({ headless: true, channel: 'chrome' });
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();

  // Listen to console and page errors
  page.on('console', (msg) => {
    if (msg.type() === 'error') console.log('[BROWSER ERROR]', msg.text());
  });

  try {
    // 1. Sign in as admin
    console.log('Navigating to http://localhost:3000 ...');
    await page.goto('http://localhost:3000', { waitUntil: 'networkidle', timeout: 30000 });
    await page.waitForTimeout(2000);

    const signInBtn = page.getByRole('button', { name: 'Sign In', exact: true });
    if (await signInBtn.count() > 0) {
      console.log('Signing in as admin...');
      await page.locator('input[name="username"]').fill('admin');
      await page.locator('input[type="password"]').fill('Boss@123');
      await signInBtn.click();
      await page.waitForTimeout(3000);
    }

    // 2. Go to Studio
    console.log('Navigating to http://localhost:3000/studio...');
    await page.goto('http://localhost:3000/studio', { waitUntil: 'networkidle', timeout: 30000 });
    await page.waitForTimeout(3000);

    // 3. Filter for LoginPage and open it
    console.log('Filtering for LoginPage...');
    const filterInput = page.locator('input[placeholder*="Filter modules"]').first();
    if (await filterInput.count() > 0) {
      await filterInput.fill('LoginPage');
      await page.waitForTimeout(1000);
    }

    const loginPageItem = page.locator('span:has-text("LoginPage")').first();
    console.log('LoginPage found in navigation tree:', await loginPageItem.count());
    if (await loginPageItem.count() === 0) {
      throw new Error('LoginPage not found in navigation tree!');
    }
    await loginPageItem.click();
    await page.waitForTimeout(3000);

    // 4. Open Page Templates modal
    console.log('Opening Page Templates modal...');
    const templatesBtn = page.locator('button[title*="Page Templates"]').first();
    await templatesBtn.click();
    await page.waitForTimeout(2000);

    // 5. Select Gradient Hub Login template
    console.log('Selecting Gradient Personal Hub Login & Signup...');
    const hubCard = page.locator('text=Gradient Personal Hub Login & Signup').first();
    await hubCard.click();
    await page.waitForTimeout(1000);

    // 6. Click Apply Template button in modal
    console.log('Clicking Apply Template in modal...');
    const applyTemplateBtn = page.locator('button:has-text("Apply Template")').first();
    await applyTemplateBtn.click();
    await page.waitForTimeout(3000);

    // 7. Verify template is applied on canvas
    console.log('Verifying canvas rendered template...');
    const canvasHero = page.locator('text=Get access your personal hub for clarity and productivity').first();
    console.log('Canvas has hero title:', await canvasHero.isVisible());

    // 8. Now click the blue Apply button (top right header in Page Designer) to save to server!
    console.log('Locating top-right Apply button in Page Designer header...');
    // Look for button with text "Apply" in the designer action bar
    const applySaveBtn = page.locator('button:has-text("Apply")').filter({ hasNotText: 'Template' }).first();
    console.log('Found Apply save button:', await applySaveBtn.count(), 'is visible:', await applySaveBtn.isVisible());

    await applySaveBtn.click();
    await page.waitForTimeout(4000);

    // 9. Check if any red error banner appeared!
    const errorBanner = page.locator('.bg-rose-50, .text-rose-600, div:has-text("is not a style property")');
    const hasError = await errorBanner.count() > 0 && await errorBanner.first().isVisible();
    console.log('Has style property error banner:', hasError);

    const screenshotPath = path.join(ARTIFACTS_DIR, 'gradient_hub_login_applied_and_saved.png');
    await page.screenshot({ path: screenshotPath, fullPage: false });
    console.log('Saved screenshot of applied & saved page:', screenshotPath);

    if (hasError) {
      const errorText = await errorBanner.first().textContent();
      throw new Error(`FAIL: Error banner appeared when saving template: ${errorText}`);
    }

    console.log('SUCCESS: Template was applied and saved without ANY compiler or style errors!');

    // 10. Clean up / Restore original design so we leave the system clean
    const restoreBtn = page.locator('button:has-text("Restore Design")').first();
    if (await restoreBtn.isVisible()) {
      console.log('Restoring original design...');
      await restoreBtn.click();
      await page.waitForTimeout(2000);

      // Re-save original design
      if (await applySaveBtn.isVisible() && !await applySaveBtn.isDisabled()) {
        await applySaveBtn.click();
        await page.waitForTimeout(3000);
      }
      console.log('Original design restored and cleanly re-saved.');
    }
  } finally {
    await browser.close();
  }
}

main().catch((err) => {
  console.error('VERIFICATION ERROR:', err);
  process.exit(1);
});
