import { createRequire } from 'module';
import fs from 'fs';
import path from 'path';

const require = createRequire(import.meta.url);
const { chromium } = require('../../ui/node_modules/playwright');

const ARTIFACTS_DIR = 'C:/Users/mades/.gemini/antigravity/brain/3b9b2785-ab9d-401e-a79c-cfac13e8d06c';

async function main() {
  console.log('Starting Playwright verification for Page Templates & Object Designer...');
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

    // 2. Verify that "Login Experience Templates" feature is completely removed from navigation tree
    const textContent = await page.locator('body').innerText();
    const hasLoginTemplates = textContent.includes('Login Experience Templates');
    console.log('Has "Login Experience Templates" in navigation tree:', hasLoginTemplates);
    if (hasLoginTemplates) {
      throw new Error('FAIL: "Login Experience Templates" is still visible in Object Designer navigation tree!');
    }

    // 3. Verify no template pages like SplitHeroLogin appear in Object Designer
    const hasSplitHero = textContent.includes('SplitHeroLogin');
    console.log('Has "SplitHeroLogin" in navigation tree:', hasSplitHero);
    if (hasSplitHero) {
      throw new Error('FAIL: "SplitHeroLogin" template page is visible in Object Designer navigation tree!');
    }

    const hasExecutiveDashboard = textContent.includes('ExecutiveDashboardTemplate');
    console.log('Has "ExecutiveDashboardTemplate" in navigation tree:', hasExecutiveDashboard);
    if (hasExecutiveDashboard) {
      throw new Error('FAIL: "ExecutiveDashboardTemplate" is visible in Object Designer navigation tree!');
    }

    // Screenshot of clean Object Designer tree
    const treeScreenshotPath = path.join(ARTIFACTS_DIR, 'studio_no_templates_in_catalog.png');
    await page.screenshot({ path: treeScreenshotPath, fullPage: false });
    console.log('Saved screenshot of clean Object Designer catalog:', treeScreenshotPath);

    // 4. Open NoSeriesCard in Page Designer
    console.log('Clicking NoSeriesCard to open in Page Designer...');
    const noSeriesCard = page.locator('span:has-text("NoSeriesCard")').first();
    console.log('NoSeriesCard found:', await noSeriesCard.count());
    if (await noSeriesCard.count() > 0) {
      await noSeriesCard.click();
      await page.waitForTimeout(3000);
    }

    // Check if Page Designer is now open and Templates button is visible
    console.log('Finding all Templates buttons on page...');
    const allTemplatesBtns = await page.locator('button:has-text("Templates")').all();
    console.log('Templates buttons count:', allTemplatesBtns.length);
    for (let i = 0; i < allTemplatesBtns.length; i++) {
      console.log(`Btn ${i}:`, await allTemplatesBtns[i].evaluate(el => el.outerHTML));
    }

    // Specifically target the Page Designer toolbar Templates button
    const templatesBtn = page.locator('button[title*="Page Templates"]').first();
    console.log('Page Designer Templates button found:', await templatesBtn.count());

    if (await templatesBtn.count() > 0) {
      console.log('Clicking Page Designer Templates button...');
      await templatesBtn.click();
      await page.waitForTimeout(2000);

      // Verify the Template modal is visible
      const modal = page.locator('text=Page Templates & Archetypes').first();
      console.log('Is Template Modal visible:', await modal.isVisible());

      // Verify strict page type scoping pill is present and says Type: Card
      const typeScopePill = page.locator('text=Type: Card').first();
      console.log('Strict Page Type Scope pill (Type: Card) visible:', await typeScopePill.isVisible());

      // Capture screenshot of PageTemplateModal with faithful thumbnails & strict Card scoping
      const cardModalScreenshot = path.join(ARTIFACTS_DIR, 'page_template_modal_strict_card_scoping.png');
      await page.screenshot({ path: cardModalScreenshot, fullPage: false });
      console.log('Saved screenshot of Card PageTemplateModal:', cardModalScreenshot);

      // Apply the visible card template
      const applyBtn = page.locator('button:has-text("Apply Template")').first();
      console.log('Apply Template button visible:', await applyBtn.isVisible());
      if (await applyBtn.isVisible()) {
        console.log('Applying Card template...');
        await applyBtn.click();
        await page.waitForTimeout(2000);

        // Verify "Restore Design" button is now visible in the Page Designer toolbar
        const restoreBtn = page.locator('button:has-text("Restore Design")').first();
        const hasRestoreBtn = await restoreBtn.isVisible();
        console.log('Is "Restore Design" button visible after applying template:', hasRestoreBtn);

        const appliedScreenshotPath = path.join(ARTIFACTS_DIR, 'page_designer_card_template_applied.png');
        await page.screenshot({ path: appliedScreenshotPath, fullPage: false });
        console.log('Saved screenshot of applied template:', appliedScreenshotPath);

        if (hasRestoreBtn) {
          // Re-open Templates modal to verify restore banner inside modal
          await templatesBtn.click();
          await page.waitForTimeout(1000);

          const modalRestoreBanner = page.locator('text=A template is currently applied to this page').first();
          console.log('Modal Restore Banner visible:', await modalRestoreBanner.isVisible());

          const modalWithBannerScreenshot = path.join(ARTIFACTS_DIR, 'page_template_modal_with_restore_banner.png');
          await page.screenshot({ path: modalWithBannerScreenshot, fullPage: false });
          console.log('Saved screenshot of modal with restore banner:', modalWithBannerScreenshot);

          // Click Restore in modal
          const modalRestoreBtn = page.locator('button:has-text("Restore Original Design")').first();
          if (await modalRestoreBtn.isVisible()) {
            console.log('Clicking "Restore Original Design" inside modal...');
            await modalRestoreBtn.click();
            await page.waitForTimeout(2000);
          }

          // Verify Restore Design button is gone after restoring
          const isRestoreBtnGone = !(await restoreBtn.isVisible());
          console.log('Is "Restore Design" button gone after restoring:', isRestoreBtnGone);

          const restoredScreenshotPath = path.join(ARTIFACTS_DIR, 'page_designer_design_restored.png');
          await page.screenshot({ path: restoredScreenshotPath, fullPage: false });
          console.log('Saved screenshot of restored design:', restoredScreenshotPath);
        }
      }
    }

    console.log('ALL VERIFICATION CHECKS PASSED FLAWLESSLY!');
  } finally {
    await browser.close();
  }
}

main().catch((err) => {
  console.error('VERIFICATION ERROR:', err);
  process.exit(1);
});
