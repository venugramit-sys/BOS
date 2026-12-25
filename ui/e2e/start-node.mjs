// Starts the BOS node for the Playwright suite (used as a `webServer` command).
// - BOS_E2E_NODE_BIN: prebuilt bosd executable; otherwise `cargo run -p bosc-server`.
// - BOS_DATABASE_URL: defaults to a dedicated `bos_e2e` database (created by the node on first start).
// Node output is mirrored to e2e/.state/node.log so global setup can read the one-time setup link
// from nodes that still print it; newer nodes write it to BOS_SETUP_TOKEN_FILE.
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { STATE_DIR, NODE_LOG, SETUP_URL_FILE, NODE_CONFIG, REPO_ROOT, E2E_DATABASE_URL } from "./paths.mjs";

fs.mkdirSync(STATE_DIR, { recursive: true });
fs.rmSync(SETUP_URL_FILE, { force: true });
const log = fs.createWriteStream(NODE_LOG, { flags: "w" });

const config = path.relative(REPO_ROOT, NODE_CONFIG);
const prebuiltCandidates = [
  process.env.BOS_E2E_NODE_BIN,
  path.join(REPO_ROOT, "target", "debug", "bosd.exe"),
  path.join(REPO_ROOT, "target", "debug", "bosd"),
  path.join(REPO_ROOT, "target", "release", "bosd.exe"),
  path.join(REPO_ROOT, "target", "release", "bosd"),
].filter(Boolean);
const bin = prebuiltCandidates.find((p) => fs.existsSync(p));
// Prefer a prebuilt bosd so Playwright does not cargo-rebuild while a dev node locks the exe.
const [cmd, args] = bin
  ? [bin, ["run", "--config", config]]
  : ["cargo", ["run", "-q", "-p", "bosc-server", "--", "run", "--config", config]];
if (bin) {
  process.stdout.write(`e2e start-node: using ${bin}\n`);
}

const child = spawn(cmd, args, {
  cwd: REPO_ROOT,
  env: {
    ...process.env,
    BOS_DATABASE_URL: process.env.BOS_DATABASE_URL || E2E_DATABASE_URL,
    BOS_SETUP_TOKEN_FILE: SETUP_URL_FILE,
    // Avoid colliding with a developer node metrics scrape on :9464.
    BOS_METRICS_BIND: process.env.BOS_METRICS_BIND || "127.0.0.1:9465",
  },
  stdio: ["ignore", "pipe", "pipe"]
});

for (const stream of [child.stdout, child.stderr]) {
  stream.on("data", (chunk) => {
    log.write(chunk);
    process.stdout.write(chunk);
  });
}

const stop = () => {
  if (!child.killed) child.kill();
};
process.on("SIGINT", stop);
process.on("SIGTERM", stop);
process.on("exit", stop);
child.on("exit", (code) => {
  log.end();
  process.exit(code ?? 1);
});
