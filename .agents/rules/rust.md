---
trigger: glob
description: "Rust crate rules for crates/bosc-*"
globs: "crates/**/*.rs, crates/**/Cargo.toml, Cargo.toml"
---
# Rust (crates/bosc-*)
- Read the crate's AGENTS.md + ARCHITECTURE.md first; crate ARCHITECTURE.md files for cross-crate flow.
- Zero mocks; no todo!/unimplemented!/dummy returns; no bare .unwrap() in production paths; thiserror/anyhow.
- Send + Sync, idiomatic, zero-cost; public API and meta-objects must match docs/.
- Big files (parser/, quickjs_engine/, lib.rs in runtime/analyzer, meta_manager/, server/): locate with rg/ast-grep or Serena symbols, then read line ranges only.
- Verify: cargo check -q / cargo test -p <crate> -q / cargo clippy -p <crate> -q. Prefer per-crate runs over the whole workspace.
- Never read target*/, Cargo.lock, or stale-docs-2/.
