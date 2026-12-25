/**
 * Milestone 6 visual smoke (partial).
 * Always: /api/health + login page screenshot.
 * When BOS_E2E_USER + BOS_E2E_PASSWORD are set: login → workspace → Studio Publish control.
 *
 *   npm run test:visual:smoke
 *   $env:BOS_E2E_USER="…"; $env:BOS_E2E_PASSWORD="…"; npm run test:visual:smoke
 */
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

const API = process.env.BOS_TEST_URL || "http://127.0.0.1:3000";
process.env.BOS_TEST_URL = API;
const UI = (process.env.BOS_UI_URL || API).replace(/\/$/, "");
const SHOT_DIR = path.resolve("tests/browser-memory/visual-smoke");
const user = process.env.BOS_E2E_USER;
const pass = process.env.BOS_E2E_PASSWORD;

const { createBrowser, createPageSession } = await import(
  pathToFileURL(path.resolve("scripts/test-agent/browser_matrix/helpers.mjs")).href
);

fs.mkdirSync(SHOT_DIR, { recursive: true });

const health = await fetch(`${new URL(API).origin}/api/health`);
if (!health.ok) throw new Error(`health ${health.status}`);
console.log("✓ /api/health", health.status);

const browser = await createBrowser();
const { page } = await createPageSession(browser);
try {
  await page.goto(`${UI}/`, { waitUntil: "networkidle" });
  await page.screenshot({ path: path.join(SHOT_DIR, "00-login.png"), fullPage: false });
  const hasLogin = (await page.locator('input[type="password"]').count()) > 0;
  if (hasLogin) console.log("✓ login page reachable");
  else console.log("· already authenticated session");

  if (!user || !pass) {
    console.log(
      "· Skipping authenticated Studio path (set BOS_E2E_USER + BOS_E2E_PASSWORD for full smoke)."
    );
    console.log("✓ visual smoke (unauthenticated) passed →", SHOT_DIR);
    process.exit(0);
  }

  // Inject credentials into helpers.USERS via direct fill (same UX as helpers.loginAs)
  const userField = page.locator('input[type="text"]').first();
  const passField = page.locator('input[type="password"]').first();
  await userField.fill(user);
  await passField.fill(pass);
  await page.locator('button:has-text("Sign In")').first().click();
  await page.waitForFunction(() => Boolean(window.__bos_shell?.token), null, { timeout: 20_000 });
  await page.screenshot({ path: path.join(SHOT_DIR, "01-workspace.png"), fullPage: false });
  console.log("✓ logged in");

  const hello = page.locator("text=/Hello Item|Hello Items|Hello Setup/i").first();
  if ((await hello.count()) > 0) {
    await hello.click().catch(() => {});
    await page.screenshot({ path: path.join(SHOT_DIR, "02-hello-surface.png"), fullPage: false });
    console.log("✓ HelloWorld surface");
  } else {
    console.log("· HelloWorld not installed (ok)");
  }

  let studioOk = false;
  for (const route of ["/studio", "/#/studio", "/dev-studio.html"]) {
    await page.goto(`${UI}${route}`, { waitUntil: "domcontentloaded" });
    await page.waitForTimeout(800);
    const publish = page.locator(
      'button:has-text("Publish Package"), button:has-text("Publish Extension"), [title*="Publish Package"], [title*="Studio Publish"]'
    );
    if ((await publish.count()) > 0) {
      studioOk = true;
      break;
    }
  }
  if (!studioOk) {
    const nav = page.locator('button:has-text("Studio"), a:has-text("Studio"), text=Design Studio');
    if ((await nav.count()) > 0) {
      await nav.first().click();
      await page.waitForTimeout(1000);
      studioOk =
        (await page.locator('button:has-text("Publish Package"), button:has-text("Publish"), [title*="Publish"]').count()) >
        0;
    }
  }
  await page.screenshot({ path: path.join(SHOT_DIR, "03-studio-publish.png"), fullPage: false });
  if (!studioOk) throw new Error("Studio Publish control not found after login");
  console.log("✓ Studio Publish control");
  console.log("✓ visual smoke (authenticated) passed →", SHOT_DIR);
} finally {
  await browser.close();
}
