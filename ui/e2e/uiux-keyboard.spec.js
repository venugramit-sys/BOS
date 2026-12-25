// Milestone 8 UX2/UX3 — keyboard ERP loops (Ctrl+K, Escape, focusable shell).
import { test, expect } from "@playwright/test";
import fs from "node:fs";
import path from "node:path";
import { CREDENTIALS_FILE, REPO_ROOT } from "./paths.mjs";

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

test.describe("uiux keyboard lab (M8 UX2/UX3)", () => {
  test.use({
    baseURL: process.env.BOS_TEST_URL || process.env.BOS_NODE_URL || "http://127.0.0.1:3000",
  });

  test("Ctrl+K opens command palette; Escape closes", async ({ page }) => {
    const creds = credentials();
    test.skip(!creds, "no e2e credentials");
    const ok = await login(page, creds);
    test.skip(!ok, "login failed with provided credentials — set BOS_E2E_USER/PASSWORD");
    await page.waitForLoadState("networkidle");

    await page.keyboard.press("Control+KeyK");
    const dialog = page.getByRole("dialog");
    await expect(dialog).toBeVisible({ timeout: 10_000 });
    const search = page.getByPlaceholder(/search pages and commands/i);
    await expect(search).toBeVisible();
    await search.fill("hello");
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0, { timeout: 5_000 });

    fs.mkdirSync(LAB_DIR, { recursive: true });
    fs.writeFileSync(
      path.join(LAB_DIR, "keyboard-ctrlk.md"),
      [
        "# Keyboard lab — Ctrl+K",
        "",
        "- Opened command palette via Control+K",
        "- Filtered with placeholder Search pages and commands",
        "- Closed with Escape",
        `- Captured: ${new Date().toISOString()}`,
        "",
      ].join("\n"),
      "utf8"
    );
  });
});
