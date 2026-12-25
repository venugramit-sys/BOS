#!/usr/bin/env node
/**
 * Prefer the newest built bosc (release or debug); else cargo run -p bosc-cli.
 * Usage: node scripts/bos-cli.mjs check packages/hello
 */
import { spawnSync } from "node:child_process";
import { existsSync, statSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);
const isWin = process.platform === "win32";
const name = isWin ? "bosc.exe" : "bosc";
const candidates = [
  path.join(root, "target", "release", name),
  path.join(root, "target", "debug", name),
].filter((p) => existsSync(p));

candidates.sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs);

let cmd;
let cmdArgs;
if (candidates.length > 0) {
  cmd = candidates[0];
  cmdArgs = args;
} else {
  cmd = "cargo";
  cmdArgs = ["run", "-q", "-p", "bosc-cli", "--", ...args];
}

const result = spawnSync(cmd, cmdArgs, {
  cwd: root,
  stdio: "inherit",
  env: process.env,
  shell: false,
});
process.exit(result.status ?? 1);
