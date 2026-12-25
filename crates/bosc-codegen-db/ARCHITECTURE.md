# bosc-codegen-db architecture

## Purpose
PostgreSQL code generation from IR: DDL (`PostgresGenerator`), schema diff/migration planner (safe vs destructive steps), relations -> real FKs, codeunit -> PL/pgSQL pushdown (AMDP-style).

## Map
`src/lib.rs` PostgresGenerator (re-exports `flowfield_subquery_expr`, `SCHEMA_SUPPORT_DDL`); `src/table_ddl.rs` table, SIFT, FlowField, and trigger DDL; `src/objects_ddl.rs` views, state-machine history, permission sets, PL/pgSQL; `src/kernel.rs` system kernel tables; `src/migration.rs` diff planner; `src/relations.rs`; `src/pushdown.rs`; `src/aot_queries.rs` AOT prepared statements; `src/sanitize.rs` DDL validation and 63-byte `truncate_pg_ident`.

## Contracts / constraints
Destructive migration steps must stay explicitly classified. Generated SQL must respect the tenancy strategy (StorageStrategyIR). Setup-table DDL auto-seeds a `PRIMARY` row using `bos.current_tenant_id` or the nil UUID placeholder when unset; callers that seed after install (e.g. `seed_company_archetype`) must treat setup PKs as globally unique and claim nil-tenant PRIMARY rows.

## Specs
crate ARCHITECTURE.md scripts/cloud/DAY0_SETUP.md and crate ARCHITECTURE.md

_Keep current: update when modules, public types or dependencies change._

