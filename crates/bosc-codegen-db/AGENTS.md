# bosc-codegen-db - agent notes

Scope: PostgreSQL code generation from IR: DDL (`PostgresGenerator`), schema diff/migration planner (safe vs destructive steps), relations -> real FKs, codeunit -> PL/pgSQL pushdown (AMDP-style).
Owner: rust-developer. Specs: crate ARCHITECTURE.md scripts/cloud/DAY0_SETUP.md and crate ARCHITECTURE.md

## Gotchas
- Destructive migration steps must stay explicitly classified. Generated SQL must respect the tenancy strategy (StorageStrategyIR).

## Verify
`cargo test -p bosc-codegen-db` then `cargo clippy -p bosc-codegen-db`.
## Always
- Root rules in ../../AGENTS.md apply (zero mocks, no todo!/unimplemented!, detector loop, docs sync).
- Read ARCHITECTURE.md here before exploring; search with rg/ast-grep and read line ranges, not whole large files.
- If you change module structure or public API, update ARCHITECTURE.md and crate ARCHITECTURE.md files in the same commit.

