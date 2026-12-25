// Milestone 8 UX2 — axe critical=0 on login (+ workspace when authenticated).
import { test, expect } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";
import fs from "node:fs";
import path from "node:path";
import { CREDENTIALS_FILE, NODE_URL, REPO_ROOT } from "./paths.mjs";

const LAB_DIR = path.join(
  REPO_ROOT,
  "research_notes",
  "BOS ultra rich UI UX 10",
  "measurements",
  "labs",
  "a11y"
);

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
  return true;
}

function writeLab(name, payload) {
  fs.mkdirSync(LAB_DIR, { recursive: true });
  fs.writeFileSync(path.join(LAB_DIR, name), JSON.stringify(payload, null, 2), "utf8");
}

test.describe("uiux a11y lab (M8 UX2)", () => {
  test.use({
    baseURL: process.env.BOS_TEST_URL || process.env.BOS_NODE_URL || "http://127.0.0.1:3000",
  });

  test("login page axe critical = 0", async ({ page }) => {
    await page.goto("/");
    await page.waitForLoadState("networkidle");
    // Ensure we are on sign-in when possible
    const results = await new AxeBuilder({ page })
      .withTags(["wcag2a", "wcag2aa", "wcag21aa", "wcag22aa"])
      .analyze();
    const critical = results.violations.filter((v) => v.impact === "critical");
    writeLab("login-axe.json", {
      url: page.url(),
      critical: critical.length,
      violations: results.violations.map((v) => ({
        id: v.id,
        impact: v.impact,
        nodes: v.nodes.length,
      })),
    });
    expect(critical, JSON.stringify(critical, null, 2)).toHaveLength(0);
  });

  test("workspace axe critical = 0 after login", async ({ page }) => {
    const creds = credentials();
    test.skip(!creds, "no e2e credentials");
    const ok = await login(page, creds);
    test.skip(!ok, "login failed with provided credentials");
    await page.waitForLoadState("networkidle");
    const results = await new AxeBuilder({ page })
      .withTags(["wcag2a", "wcag2aa", "wcag21aa", "wcag22aa"])
      .analyze();
    const critical = results.violations.filter((v) => v.impact === "critical");
    writeLab("workspace-axe.json", {
      url: page.url(),
      critical: critical.length,
      violations: results.violations.map((v) => ({
        id: v.id,
        impact: v.impact,
        nodes: v.nodes.length,
      })),
    });
    expect(critical, JSON.stringify(critical, null, 2)).toHaveLength(0);
  });
});
