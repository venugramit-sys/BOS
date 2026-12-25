# bosc-cli - agent notes

Scope: `bosc` binary: build, run, deploy, test-live, detect-db, provision, create-db, check, lint, fmt, lsp, dts, setup, setup-token, doctor, audit, watch, `package {new|build|install|release|list}`, `node {init|check|run|restore}` subcommands.
Owner: rust-developer. Specs: `ARCHITECTURE.md`, `scripts/cloud/DAY0_SETUP.md`.

## Gotchas
- Thin wiring layer; put logic in library crates, not here.

## Verify
`cargo build -p bosc-cli; cargo run -p bosc-cli -- --help` then `cargo clippy -p bosc-cli`.
## Always
- Root rules in ../../AGENTS.md apply (zero mocks, no todo!/unimplemented!, detector loop, docs sync).
- Read ARCHITECTURE.md here before exploring; search with rg/ast-grep and read line ranges, not whole large files.
- If you change module structure or public API, update ARCHITECTURE.md and crate ARCHITECTURE.md files in the same commit.

