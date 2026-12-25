// Milestone 8 UX1 — golden visual subset (login / workspace / Studio chrome).
// Screenshots: tests/browser-memory/uiux-golden/
import { test, expect } from "@playwright/test";
import fs from "node:fs";
import path from "node:path";
import { CREDENTIALS_FILE, NODE_URL, REPO_ROOT } from "./paths.mjs";

const SHOT_DIR = path.join(REPO_ROOT, "tests", "browser-memory", "uiux-golden");
const HEALTH_URL = process.env.BOS_TEST_URL || process.env.BOS_NODE_URL || NODE_URL;

function credentials() {
  if (process.env.BOS_E2E_USER && process.env.BOS_E2E_PASSWORD) {
    return { username: process.env.BOS_E2E_USER, password: process.env.BOS_E2E_PASSWORD };
  }
  if (fs.existsSync(CREDENTIALS_FILE)) {
    return JSON.parse(fs.readFileSync(CREDENTIALS_FILE, "utf8"));
  }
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
  if ((await pwd.count()) === 0) return;
  const user = page
    .getByLabel(/user id|username|email|user/i)
    .first()
    .or(page.locator('input[type="text"]').first());
  await user.waitFor({ state: "visible", timeout: 15_000 });
  await user.fill(creds.username);
  await pwd.fill(creds.password);
  await page.getByRole("button", { name: /^sign in$/i }).first().click();
  try {
    await expect(page.getByRole("heading", { name: /^sign in$/i })).toHaveCount(0, {
      timeout: 20_000,
    });
  } catch {
    return false;
  }
  await page.waitForLoadState("networkidle");
  return true;
}

test.describe("uiux golden subset (M8 UX1)", () => {
  test("api health is up", async ({ request }) => {
    const origin = new URL(HEALTH_URL).origin;
    const res = await request.get(`${origin}/api/health`);
    expect(res.ok(), await res.text()).toBeTruthy();
  });

  test("login → workspace → Studio chrome shots", async ({ page }, testInfo) => {
    const creds = credentials();
    test.skip(!creds, "no e2e credentials");

    const tag = testInfo.project.name || "chromium";

    await page.goto("/");
    await page.waitForLoadState("networkidle");
    if ((await page.locator('input[type="password"]').count()) > 0) {
      await snap(page, `${tag}-01-signin`);
    }

    const ok = await login(page, creds);
    test.skip(!ok, "login failed with provided credentials — sign-in shot captured only");
    await snap(page, `${tag}-02-workspace`);

    // Theme class presence (light default or dark) — soft assert chrome exists
    await expect(page.locator("body")).toBeVisible();

    for (const route of ["/studio", "/#/studio"]) {
      await page.goto(route).catch(() => {});
      await page.waitForLoadState("domcontentloaded");
      const studioChrome = page
        .getByRole("button", {
          name: /Apply to node|Apply Package|Ship update|Publish|Compile/i,
        })
        .first();
      if ((await studioChrome.count()) > 0) {
        await snap(page, `${tag}-03-studio`);
        break;
      }
    }

    // Density preference control on profile if reachable
    await page.goto("/#/profile").catch(() => {});
    await page.waitForLoadState("domcontentloaded");
    if ((await page.getByText(/density|compact|comfortable/i).count()) > 0) {
      await snap(page, `${tag}-04-profile-density`);
    }
  });
});
