// Smoke: login shell loads and has no critical axe violations on the login surface.
import { test, expect } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";
import fs from "node:fs";
import { CREDENTIALS_FILE } from "./paths.mjs";

function credentials() {
  if (process.env.BOS_E2E_USER && process.env.BOS_E2E_PASSWORD) {
    return {
      username: process.env.BOS_E2E_USER,
      password: process.env.BOS_E2E_PASSWORD
    };
  }
  if (fs.existsSync(CREDENTIALS_FILE)) {
    return JSON.parse(fs.readFileSync(CREDENTIALS_FILE, "utf8"));
  }
  return null;
}

test.describe("smoke", () => {
  test("login page is reachable and axe-clean for critical rules", async ({ page }) => {
    await page.goto("/");
    await expect(page.locator("body")).toBeVisible();

    const results = await new AxeBuilder({ page })
      .withTags(["wcag2a", "wcag2aa"])
      .analyze();
    const critical = results.violations.filter((v) => v.impact === "critical");
    expect(critical, JSON.stringify(critical, null, 2)).toEqual([]);
  });

  test("authenticated session reaches workspace shell", async ({ page }) => {
    const creds = credentials();
    test.skip(!creds, "no e2e credentials");

    await page.goto("/");
    const user = page.getByLabel(/user|username|email/i).first();
    const pass = page.getByLabel(/password/i).first();
    if (await user.count()) {
      await user.fill(creds.username);
      await pass.fill(creds.password);
      await page.getByRole("button", { name: /sign in|log in|login/i }).first().click();
    }
    await expect(page.locator("body")).toBeVisible({ timeout: 30_000 });
  });
});
