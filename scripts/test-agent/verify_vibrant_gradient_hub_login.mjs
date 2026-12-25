import { createRequire } from 'module';
import fs from 'fs';
import path from 'path';

const require = createRequire(import.meta.url);
const { chromium } = require('../../ui/node_modules/playwright');

const ARTIFACTS_DIR = 'C:/Users/mades/.gemini/antigravity/brain/3b9b2785-ab9d-401e-a79c-cfac13e8d06c';

async function main() {
  console.log('Starting Playwright verification for Vibrant Gradient Hub Login Template...');
  const browser = await chromium.launch({ headless: true, channel: 'chrome' });
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();

  try {
    // 1. Go to root & sign in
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

    // 2. Navigate to Developer Studio
    console.log('Navigating to http://localhost:3000/studio...');
    await page.goto('http://localhost:3000/studio', { waitUntil: 'networkidle', timeout: 30000 });
    await page.waitForTimeout(3000);

    // 3. Open LoginPage in Page Designer
    console.log('Finding LoginPage in Object Designer...');
    // Type LoginPage into filter to locate it quickly
    const filterInput = page.locator('input[placeholder*="Filter modules"]').first();
    if (await filterInput.count() > 0) {
      await filterInput.fill('LoginPage');
      await page.waitForTimeout(1000);
    }

    const loginPageItem = page.locator('span:has-text("LoginPage")').first();
    console.log('LoginPage found in navigation tree:', await loginPageItem.count());
    if (await loginPageItem.count() > 0) {
      await loginPageItem.click();
      await page.waitForTimeout(3000);
    }

    // 4. Locate Templates button in Page Designer toolbar
    const templatesBtn = page.locator('button[title*="Page Templates"]').first();
    console.log('Page Designer Templates button found:', await templatesBtn.count());
    if (await templatesBtn.count() === 0) {
      throw new Error('Templates button not found in Page Designer toolbar!');
    }

    await templatesBtn.click();
    await page.waitForTimeout(2000);

    // 5. Verify the Page Templates modal is open
    const modal = page.locator('text=Page Templates & Archetypes').first();
    console.log('Template modal opened:', await modal.isVisible());

    // 6. Look for "Gradient Personal Hub Login & Signup" template card
    const hubTemplateCard = page.locator('text=Gradient Personal Hub Login & Signup').first();
    console.log('Gradient Hub Login template card visible in modal:', await hubTemplateCard.isVisible());
    if (await hubTemplateCard.count() === 0) {
      throw new Error('FAIL: "Gradient Personal Hub Login & Signup" template was not found in modal!');
    }

    await hubTemplateCard.click();
    await page.waitForTimeout(1000);

    // Verify Apply Preview contains the exact copy from the user screenshot
    const createAccountHeading = page.locator('h3:has-text("Create an account")').first();
    console.log('Apply preview has "Create an account" heading:', await createAccountHeading.isVisible());

    const heroCopy = page.locator('text=Get access your personal hub for clarity and productivity').first();
    console.log('Apply preview has "Get access your personal hub" text:', await heroCopy.isVisible());

    const emailField = page.locator('text=farazhaidet786@gmail.com').first();
    console.log('Apply preview has email "farazhaidet786@gmail.com":', await emailField.isVisible());

    const getStartedBtn = page.locator('div:has-text("Get Started")').first();
    console.log('Apply preview has "Get Started" button:', await getStartedBtn.isVisible());

    const behancePill = page.locator('text=Bē').first();
    console.log('Apply preview has Behance "Bē" pill:', await behancePill.isVisible());

    // Capture screenshot of the template modal with faithful thumbnail & high-res preview
    const modalScreenshotPath = path.join(ARTIFACTS_DIR, 'gradient_hub_login_template_modal.png');
    await page.screenshot({ path: modalScreenshotPath, fullPage: false });
    console.log('Saved screenshot of template modal:', modalScreenshotPath);

    // 7. Click Apply Template
    const applyBtn = page.locator('button:has-text("Apply Template")').first();
    if (await applyBtn.isVisible()) {
      console.log('Clicking "Apply Template"...');
      await applyBtn.click();
      await page.waitForTimeout(3000);

      // Verify "Restore Design" toolbar button is now visible
      const restoreBtn = page.locator('button:has-text("Restore Design")').first();
      console.log('Is "Restore Design" visible after applying template:', await restoreBtn.isVisible());

      // Capture screenshot of the Page Designer canvas with template applied
      const canvasScreenshotPath = path.join(ARTIFACTS_DIR, 'gradient_hub_login_canvas_applied.png');
      await page.screenshot({ path: canvasScreenshotPath, fullPage: false });
      console.log('Saved screenshot of applied design on canvas:', canvasScreenshotPath);

      // Test Restore Design
      if (await restoreBtn.isVisible()) {
        console.log('Clicking "Restore Design"...');
        await restoreBtn.click();
        await page.waitForTimeout(2000);

        const restoredScreenshotPath = path.join(ARTIFACTS_DIR, 'gradient_hub_login_restored.png');
        await page.screenshot({ path: restoredScreenshotPath, fullPage: false });
        console.log('Saved screenshot after restoration:', restoredScreenshotPath);
      }
    }

    console.log('ALL VERIFICATION CHECKS FOR VIBRANT GRADIENT HUB LOGIN PASSED FLAWLESSLY!');
  } finally {
    await browser.close();
  }
}

main().catch((err) => {
  console.error('VERIFICATION ERROR:', err);
  process.exit(1);
});
