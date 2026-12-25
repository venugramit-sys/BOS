// Lightweight visual smoke against an already-running local node (default :3000).
// Does not spawn cargo/bosd — use after `npm run dev` / `npm start`.
import { defineConfig, devices } from "@playwright/test";

const baseURL = process.env.BOS_TEST_URL || process.env.BOS_NODE_URL || "http://127.0.0.1:3000";

export default defineConfig({
  testDir: "./e2e",
  testMatch: "**/visual-smoke.spec.js",
  outputDir: "./e2e/.state/visual-smoke-results",
  fullyParallel: false,
  workers: 1,
  retries: 0,
  timeout: 60_000,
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
        // Prefer system Chrome when Playwright's bundled browser is missing (sandbox/CI).
        channel: process.env.PW_CHANNEL || "chrome",
      },
    },
  ],
});

