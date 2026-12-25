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

  await page.goto('http://127.0.0.1:3000/#/UserCard:user');
  await page.waitForTimeout(2500);

  // List all inputs and their labels/placeholders/names
  const inputs = await page.evaluate(() => {
    return Array.from(document.querySelectorAll('input')).map(i => ({
      name: i.name,
      value: i.value,
      placeholder: i.placeholder,
      id: i.id,
      ariaLabel: i.getAttribute('aria-label')
    }));
  });
  console.log('Inputs found on page:', inputs);

  // Let's modify the second or third input (e.g. Email Address or Full Name)
  // Find input with value containing user
  const emailInput = page.locator('input[type="email"], input[value*="@"]').first();
  if (await emailInput.isVisible()) {
    console.log('Found email input, value:', await emailInput.inputValue());
  }

  // Let's test modifying any text input on the card
  const textInputs = page.locator('.bos-page input[type="text"]');
  const count = await textInputs.count();
  console.log('Text input count on page:', count);
  if (count > 1) {
    const targetInput = textInputs.nth(2); // e.g. Full Name
    const val = await targetInput.inputValue();
    console.log('Input 2 current value:', val);
    const newVal = val + ' X';
    await targetInput.fill(newVal);
    await page.waitForTimeout(500);

    console.log('Clicking Save...');
    const saveBtn = page.locator('button:has-text("Save")').first();
    await saveBtn.click();
    await page.waitForTimeout(2000);

    const bannerText = await page.evaluate(() => {
      const b = document.querySelector('[role="alert"], .bos-banner, [data-tone]');
      return b ? b.textContent : null;
    });
    console.log('Banner text after save:', bannerText);

    await page.screenshot({ path: 'tests/browser-memory/screenshots/user_card_verified.png' });
    console.log('Verification screenshot saved to tests/browser-memory/screenshots/user_card_verified.png');
  }

  await browser.close();
}

main().catch(console.error);
