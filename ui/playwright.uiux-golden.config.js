// Milestone 8 UX1 golden visual subset against an already-running local node (default :3000).
import { defineConfig, devices } from "@playwright/test";

const baseURL = process.env.BOS_TEST_URL || process.env.BOS_NODE_URL || "http://127.0.0.1:3000";

export default defineConfig({
  testDir: "./e2e",
  testMatch: "**/uiux-golden.spec.js",
  outputDir: "./e2e/.state/uiux-golden-results",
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
    reducedMotion: "reduce",
  },
  projects: [
    {
      name: "chromium-desktop",
      use: {
        ...devices["Desktop Chrome"],
        viewport: { width: 1366, height: 768 },
        channel: process.env.PW_CHANNEL || "chrome",
      },
    },
    {
      name: "chromium-mobile",
      use: {
        ...devices["Pixel 5"],
        viewport: { width: 375, height: 812 },
        channel: process.env.PW_CHANNEL || "chrome",
      },
    },
  ],
});
