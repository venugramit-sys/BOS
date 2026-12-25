import { chromium } from '../../../ui/node_modules/playwright/index.mjs';
import fs from 'node:fs';
import path from 'node:path';

export const BASE_URL = process.env.BOS_TEST_URL || 'http://127.0.0.1:3000';
export const SCREENSHOTS_DIR = 'tests/browser-memory/screenshots/browser_matrix';

if (!fs.existsSync(SCREENSHOTS_DIR)) {
  fs.mkdirSync(SCREENSHOTS_DIR, { recursive: true });
}

export const USERS = {
  super: {
    username: 'admin',
    password: 'Boss@123',
    expectedRoles: ['SUPER', 'ADMIN'],
    expectedCompanyCount: 2
  },
  admin: {
    username: 'alice_admin',
    password: 'Boss@123',
    expectedRoles: ['ADMIN'],
    expectedCompanyCount: 1
  },
  user: {
    username: 'user',
    password: 'Welcome@123',
    expectedRoles: ['USER'],
    expectedCompanyCount: 1
  }
};

export async function createBrowser() {
  const options = {
    headless: true,
    args: ['--no-sandbox', '--disable-setuid-sandbox']
  };
  try {
    return await chromium.launch(options);
  } catch {
    return await chromium.launch({ ...options, channel: 'chrome' });
  }
}

export async function createPageSession(browser) {
  const context = await browser.newContext({
    viewport: { width: 1440, height: 900 }
  });
  const page = await context.newPage();

  const consoleErrors = [];
  page.on('console', msg => {
    if (msg.type() === 'error') {
      consoleErrors.push(msg.text());
    }
  });

  return { context, page, consoleErrors };
}

export async function takeSnapshot(page, name) {
  const file = path.join(SCREENSHOTS_DIR, `${name}.png`);
  await page.screenshot({ path: file, fullPage: false });
  return file;
}

export async function loginAs(page, userKey) {
  const u = USERS[userKey];
  if (!u) throw new Error(`Unknown test user: ${userKey}`);

  await page.goto(`${BASE_URL}/`);
  await page.waitForLoadState('networkidle');

  // Check if already signed in
  const isSignInVisible = await page.locator('input[type="password"]').count();
  if (isSignInVisible === 0) {
    // Attempt sign out if already logged in as a different user
    const avatar = page.locator('.nav-user-container button');
    if (await avatar.count() > 0) {
      await avatar.first().click();
      await page.waitForTimeout(300);
      const logOutBtn = page.locator('button:has-text("Log Out"), [role="menuitem"]:has-text("Log Out")');
      if (await logOutBtn.count() > 0) {
        await logOutBtn.first().click();
        await page.locator('input[type="password"]').first().waitFor({ state: 'visible', timeout: 10000 });
      }
    }
  }

  // Fill credentials
  const userField = page.locator('input[type="text"]').first();
  const passField = page.locator('input[type="password"]').first();

  await userField.waitFor({ state: 'visible', timeout: 10000 });
  await passField.waitFor({ state: 'visible', timeout: 10000 });

  await userField.fill(u.username);
  await passField.fill(u.password);
  await page.waitForTimeout(200);

  // Click Sign In
  const signInBtn = page.locator('button:has-text("Sign In")').first();
  await signInBtn.click();

  // Wait for workspace shell and active session token
  await page.waitForFunction(
    (expectedUser) =>
      Boolean(window.__bos_shell?.token) &&
      String(window.__bos_shell?.currentUser?.username || window.__bos_shell?.currentUser?.id || '').toLowerCase() ===
        String(expectedUser).toLowerCase(),
    u.username,
    { timeout: 15000 }
  );
  await page.waitForLoadState('networkidle');
  await page.waitForTimeout(800);

  return u;
}
