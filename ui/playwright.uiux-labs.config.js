// Milestone 8 UIUX a11y + keyboard labs against an already-running node (no e2e provision).
import { defineConfig, devices } from "@playwright/test";

const baseURL = process.env.BOS_TEST_URL || process.env.BOS_NODE_URL || "http://127.0.0.1:3000";

export default defineConfig({
  testDir: "./e2e",
  testMatch: ["**/uiux-a11y.spec.js", "**/uiux-keyboard.spec.js"],
  outputDir: "./e2e/.state/uiux-labs-results",
  fullyParallel: false,
  workers: 1,
  retries: 0,
  timeout: 90_000,
  expect: { timeout: 15_000 },
  reporter: [["list"]],
  use: {
    baseURL,
    trace: "retain-on-failure",
    screenshot: "only-on-failure",
  },
  projects: [
    {
      name: "chromium",
      use: {
        ...devices["Desktop Chrome"],
        channel: process.env.PW_CHANNEL || "chrome",
      },
    },
  ],
});
