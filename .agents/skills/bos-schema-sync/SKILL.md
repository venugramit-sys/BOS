---
name: bos-schema-sync
description: Preview and apply BOS schema changes (deploy / schema sync / package install dry-run) safely. Use when tables, fields, keys or relations change.
---

# bos-schema-sync

1. Read crates/bosc-codegen-db/ARCHITECTURE.md and crate ARCHITECTURE.md (relevant section).
2. Prefer package-level preview when shipping a `.bospkg`:
   `node scripts/bos-cli.mjs package install <path|.bospkg> --db <url> --dry-run`
   Or one-shot: `node scripts/bos-cli.mjs package release <dir> --db <url> --dry-run`
3. For raw schema scripts: dry run first:
   `node scripts/bos-cli.mjs deploy -i <schema.bos> --dry-run` and classify safe vs destructive.
4. Destructive steps (drop/rename/type narrowing) need explicit owner approval; never pass `--allow-destructive` on your own.
5. Apply to a LOCAL dev DB only after a clean preview.
6. Run `cargo test -p bosc-codegen-db -q` and, if runtime changed, `cargo test -p bosc-runtime -q`.
7. Update crate ARCHITECTURE.md if behaviour changed; report steps applied / blocked.
