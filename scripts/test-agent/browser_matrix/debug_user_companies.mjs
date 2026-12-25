import { createBrowser, createPageSession, loginAs } from './helpers.mjs';

async function main() {
  const browser = await createBrowser();
  const { page } = await createPageSession(browser);
  await loginAs(page, 'user');
  
  const cronus = page.locator('button:has-text("Cronus"), button:has-text("CRONUS")');
  console.log('cronus button count:', await cronus.count());
  for (let i = 0; i < await cronus.count(); i++) {
    const info = await cronus.nth(i).evaluate(el => ({
      text: el.innerText,
      cls: el.className,
      parent: el.parentElement?.className,
      visible: el.offsetParent !== null
    }));
    console.log(`Match ${i}:`, JSON.stringify(info, null, 2));
  }

  // Also check if .nav-switcher-container has any dropdown open
  const switcherPopover = page.locator('.nav-switcher-container [role="menu"]');
  console.log('Switcher popover count:', await switcherPopover.count());
  
  await browser.close();
}
main();
