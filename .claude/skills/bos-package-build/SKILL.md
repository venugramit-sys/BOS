---
name: bos-package-build
description: Build, check, preview, install and proactively test a BOS package (.bospkg) with bosc and runtime verification. Use when creating or changing anything under packages/ or .bos meta-objects.
---

# bos-package-build

1. Read `packages/<id>/bos.json` and verify dependencies and meta-objects.
2. Check the package (PackCop):
   `node scripts/bos-cli.mjs package check packages/<id> --deny-warnings`
   With a prior artifact: add `--baseline packages/<id>.bospkg` (and `--allow-drop TABLE` only when intentional).
3. Preferred one-shot ship (Milestone 7c):
   `node scripts/bos-cli.mjs package release packages/<id> --db postgres://postgres:postgres@localhost:5432/bos_dev`
   (runs check → build → sign → install dry-run → install). Use `--dry-run` to stop after preview; `--skip-sign` only for local unsigned labs.
4. Or step-by-step:
   - Build: `node scripts/bos-cli.mjs package build packages/<id>`
   - Preview: `node scripts/bos-cli.mjs package install packages/<id> --db <url> --dry-run`
   - Install: `node scripts/bos-cli.mjs package install packages/<id> --db <url>`
5. Never treat Studio **Apply to node** as a signed release; use **Ship update** or `package release` for N→N+1.
6. Proactive Verification Tests against Delivery:
   - Run procedure checks via API (`/api/codeunits/<name>/run`).
   - Run page action triggers with valid and boundary payloads.
   - Confirm footer actions use `inFooterBar = true` where required.
7. If any test fails, fix `.bos` source, re-run preview, then release until green before handoff.
8. Report: package version, objects compiled/tested, preview outcome, publish_id when present. Never install into shared/production DB without owner approval.
