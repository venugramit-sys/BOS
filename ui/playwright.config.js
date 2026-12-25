// End-to-end suite: real bosd + Postgres + the built UI. See e2e/README.md.
import { defineConfig, devices } from "@playwright/test";
import { DEV_UI_PORT, NODE_URL } from "./e2e/paths.mjs";

// Default: the node serves the production build (ui/dist, run `npm run build` first), which is
// what ships. E2E_UI=dev runs the Vite dev server (proxying /api to the node) instead.
const devUi = process.env.E2E_UI === "dev";
const baseURL = devUi ? `http://127.0.0.1:${DEV_UI_PORT}` : NODE_URL;

export default defineConfig({
  testDir: "./e2e",
  outputDir: "./e2e/.state/test-results",
  globalSetup: "./e2e/global-setup.mjs",
  fullyParallel: false,
  workers: 1,
  retries: process.env.CI ? 1 : 0,
  timeout: 60_000,
  expect: { timeout: 15_000 },
  reporter: [["list"], ["html", { outputFolder: "./e2e/.state/report", open: "never" }]],
  use: {
    baseURL,
    trace: "retain-on-failure",
    screenshot: "only-on-failure"
  },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"] } }],
  webServer: [
    {
      command: "node e2e/start-node.mjs",
      url: `${NODE_URL}/api/health`,
      // First run may compile the Rust workspace.
      timeout: 20 * 60_000,
      reuseExistingServer: !process.env.CI,
      stdout: "ignore",
      stderr: "pipe"
    },
    ...(devUi
      ? [
          {
            command: `npx vite --port ${DEV_UI_PORT} --strictPort --host 127.0.0.1`,
            url: baseURL,
            env: { BOS_NODE_URL: NODE_URL },
            timeout: 120_000,
            reuseExistingServer: !process.env.CI
          }
        ]
      : [])
  ]
});
