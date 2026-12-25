# bosc-runtime - agent notes

Scope: BosEngine and Axum server: DB manager and sessions, schema sync, meta manager, package manager + vault, QuickJS engine (sandbox), WASM engine, event engine, execution engine, page artifacts/compiler/designer/routes, object designer parse/edit/lsp, node config, notifications, sidecar host, BNW worker, bytecode and prepared-statement caches.
Owner: rust-developer. Specs: ARCHITECTURE.md ARCHITECTURE.md crate ARCHITECTURE.md scripts/cloud/DAY0_SETUP.md and crate ARCHITECTURE.md

## Gotchas
- Security-sensitive: auth, tenancy/RLS, CORS live here (see reports/cto_proposals_d1_d2_d3_d9.md). Integration tests in `tests/` need a real PostgreSQL: set `BOS_TEST_DATABASE_URL` to a provisioned throwaway database (`bosc provision --db <url>`) and a role that may create databases. Without it, `iter2_phase_c`, `iter4_phase_e` and `object_lifecycle` fall back to the local default or `bos-node.toml` database.

## Verify
`cargo test -p bosc-runtime (integration tests need DATABASE_URL / local Postgres)` then `cargo clippy -p bosc-runtime`.
## Always
- Root rules in ../../AGENTS.md apply (zero mocks, no todo!/unimplemented!, detector loop, docs sync).
- Read ARCHITECTURE.md here before exploring; search with rg/ast-grep and read line ranges, not whole large files.
- If you change module structure or public API, update ARCHITECTURE.md and crate ARCHITECTURE.md files in the same commit.


