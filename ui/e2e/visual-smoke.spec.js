// Milestone 6 visual smoke (partial suite): health → login → workspace → Studio Publish Package.
// Screenshots land under tests/browser-memory/visual-smoke/ (repo root).
import { test, expect } from "@playwright/test";
import fs from "node:fs";
import path from "node:path";
import { CREDENTIALS_FILE, NODE_URL, REPO_ROOT } from "./paths.mjs";

const SHOT_DIR = path.join(REPO_ROOT, "tests", "browser-memory", "visual-smoke");
const HEALTH_URL = process.env.BOS_TEST_URL || process.env.BOS_NODE_URL || NODE_URL;

function credentials() {
  if (process.env.BOS_E2E_USER && process.env.BOS_E2E_PASSWORD) {
    return { username: process.env.BOS_E2E_USER, password: process.env.BOS_E2E_PASSWORD };
  }
  if (fs.existsSync(CREDENTIALS_FILE)) {
    return JSON.parse(fs.readFileSync(CREDENTIALS_FILE, "utf8"));
  }
  // Default for visual-smoke.config.js against a local `npm run dev` node.
  return {
    username: process.env.BOS_DEV_USER || "admin",
    password: process.env.BOS_DEV_PASSWORD || "Boss@123",
  };
}

async function snap(page, name) {
  fs.mkdirSync(SHOT_DIR, { recursive: true });
  const file = path.join(SHOT_DIR, `${name}.png`);
  await page.screenshot({ path: file, fullPage: false });
  return file;
}

async function login(page, creds) {
  await page.goto("/");
  await page.waitForLoadState("networkidle");
  const pwd = page.locator('input[type="password"]').first();
  if ((await pwd.count()) === 0) {
    // Already authenticated
    return;
  }
  const user =
    page.getByLabel(/user id|username|email|user/i).first().or(page.locator('input[type="text"]').first());
  await user.waitFor({ state: "visible", timeout: 15_000 });
  await user.fill(creds.username);
  await pwd.fill(creds.password);
  await page.getByRole("button", { name: /^sign in$/i }).first().click();
  // Leave the Sign In card
  await expect(page.getByRole("heading", { name: /^sign in$/i })).toHaveCount(0, {
    timeout: 30_000,
  });
  await page.waitForLoadState("networkidle");
}

test.describe("visual smoke (M6 partial)", () => {
  test("api health is up", async ({ request }) => {
    const origin = new URL(HEALTH_URL).origin;
    const res = await request.get(`${origin}/api/health`);
    expect(res.ok(), await res.text()).toBeTruthy();
  });

  test("login → workspace → Studio Apply / Ship update controls", async ({ page }) => {
    const creds = credentials();
    test.skip(!creds, "no e2e credentials (set BOS_E2E_USER/PASSWORD or provision bos_e2e)");

    await login(page, creds);
    await snap(page, "01-workspace");

    // HelloWorld surfaces if the hello pack is installed on this node — soft check.
    const hello = page.getByText(/Hello Item|Hello Items|Hello Setup/i).first();
    if (await hello.count()) {
      await hello.click({ timeout: 5_000 }).catch(() => {});
      await snap(page, "02-hello-surface");
    }

    // Studio: try common routes — Milestone 7c labels Apply to node + Ship update
    let studioOk = false;
    for (const route of ["/studio", "/dev-studio.html", "/#/studio"]) {
      await page.goto(route).catch(() => {});
      await page.waitForLoadState("domcontentloaded");
      const apply = page.getByRole("button", {
        name: /Apply to node|Apply Package|Apply Extension|Apply|Ship update|Publish Package|Publish/i,
      });
      if (await apply.count()) {
        studioOk = true;
        await expect(apply.first()).toBeVisible({ timeout: 15_000 });
        await snap(page, "03-studio-apply-ship");
        break;
      }
      const byTitle = page.locator(
        '[title*="Apply to node"], [title*="Ship update"], [title*="Publish Package"], [title*="Studio Publish"]',
      );
      if (await byTitle.count()) {
        studioOk = true;
        await expect(byTitle.first()).toBeVisible({ timeout: 15_000 });
        await snap(page, "03-studio-apply-ship");
        break;
      }
    }
    expect(studioOk, "Studio Apply/Ship controls not found on /studio routes").toBeTruthy();
  });
});

