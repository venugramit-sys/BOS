# bosc-cli architecture

## Purpose
`bosc` binary: build, run, deploy, test-live, detect-db, provision, create-db, check, lint, fmt, lsp, dts, setup, setup-token, doctor, audit, watch, `package {new|build|install|list}`, `node {init|check|run|…}` subcommands. PackCop lite runs inside `check`/`package build` (`packcop.rs`). Scaffold templates live in `package_scaffold.rs`; `watch_cmd.rs` polls → check → non-destructive install.

## Map
`src/main.rs` clap commands wiring syntax -> analyzer -> codegen-db -> runtime. Studio Monaco calls the node object LSP (`POST /api/v1/objects/lsp`) for references and rename; `bosc lsp` remains the language-server entry for external editors. `package build` copies the `dependencies` array from `bos.json` into the bundle manifest before the checksum is computed. `node run` reads `[security] require_signed_packages` and `package_public_key` from `bos-node.toml`; the flag stays off unless the node config turns it on.

## Contracts / constraints
Thin wiring layer; put logic in library crates, not here.

## Specs
ARCHITECTURE.md / scripts/cloud/DAY0_SETUP.md

_Keep current: update when modules, public types or dependencies change._

