#!/usr/bin/env node
/**
 * PR-oriented package CI gate (Milestone 7c): check → build → optional sign → install --dry-run.
 * Usage: node scripts/bos-pkg-ci.mjs [packageDir]
 * Env: BOS_CI_PACKAGE (default packages/hello), BOS_CI_DB, BOS_CI_BASELINE, BOS_PACKAGE_SIGNING_KEY
 */
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const bosCli = path.join(root, "scripts", "bos-cli.mjs");
const pkgDir = process.argv[2] || process.env.BOS_CI_PACKAGE || path.join("packages", "hello");
const db =
  process.env.BOS_CI_DB ||
  "postgres://postgres:postgres@127.0.0.1:5432/bos_publish_gates";
const baseline = process.env.BOS_CI_BASELINE || "";

function run(args) {
  console.log("+ bosc", args.join(" "));
  const result = spawnSync(process.execPath, [bosCli, ...args], {
    cwd: root,
    stdio: "inherit",
    env: process.env,
  });
  if ((result.status ?? 1) !== 0) {
    process.exit(result.status ?? 1);
  }
}

if (!existsSync(path.join(root, pkgDir)) && !existsSync(pkgDir)) {
  console.error(`Package path not found: ${pkgDir}`);
  process.exit(2);
}

const checkArgs = ["package", "check", pkgDir, "--deny-warnings"];
if (baseline) {
  checkArgs.push("--baseline", baseline);
}
run(checkArgs);
run(["package", "build", pkgDir]);

if (process.env.BOS_PACKAGE_SIGNING_KEY) {
  // Sign newest .bospkg under the package dir if present
  const { readdirSync } = await import("node:fs");
  const abs = path.isAbsolute(pkgDir) ? pkgDir : path.join(root, pkgDir);
  const bospkg = readdirSync(abs).find((f) => f.endsWith(".bospkg"));
  if (bospkg) {
    run(["package", "sign", path.join(pkgDir, bospkg)]);
  }
}

run(["package", "install", pkgDir, "--db", db, "--dry-run"]);
console.log("bos:pkg:ci OK");
