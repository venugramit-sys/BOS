# bosc-analyzer architecture

## Purpose
Semantic analysis: AST -> IR (`SemanticAnalyzer`), page lowering/merging/resolution, client page expressions, single-pass Oxc TypeScript erasure + decimal AST lowering + loop `getMany` hoisting + opt-in `@pushdown`, strictly opt-in `@wasm` AST transpiler, and AOT QuickJS bytecode compiler. Source outline, edits, and printers live in `bosc-designer`.

## Map
`src/lib.rs` SemanticAnalyzer/AnalyzerError (`analyze_and_lower` fail-fast for build/deploy + `lower_recovering`/`lower_units_recovering`/`lower_units_with_catalog` infallible multi-file & cross-package lowering with per-file diagnostics, cross-object `BOS2023`–`BOS2027` checks, interface arity validation, and `ReportResolver` integration); `src/lower/` (`mod.rs`, `table.rs`, `codeunit.rs`, `objects.rs`, `sql_expr.rs` recursive arbitrary-depth SQL & Query generator with quote escaping); `page_lower.rs` (Page triggers/actions compiled via `script_pipeline`), `page_merger.rs` (pageextension), `page_resolver.rs` -> CompiledPageIR; `page_expr.rs`, `page_check.rs` (`check_pages_units_with_catalog`), `report_merger.rs`, `report_resolver.rs`; `script_pipeline.rs` (single-pass `oxc_parser` TS erasure, `TSEnumDeclaration` -> `Object.freeze`, `150.50m` literals, scoped local-record & `rec.<dec>`/`xRec.<dec>` compound/negation/null-safe equality decimal lowering + `BOS5010`, `for...of` `getMany` hoisting `BOS5001`, Oxc `ActionIR` & guard `CHECK` SQL extraction, single-pass opt-in `@wasm` WAT caching -> `MethodIR.wasm_bytes`, opt-in `@pushdown` -> `PushdownStmtIR`); `wasm_transpiler.rs` (`transpile_oxc_function_to_wat` + cached `wasm_bytes` reuse, `BOS3310`); `bytecode_compiler.rs` (32 MB capped thread-local QuickJS `Runtime`, `line_map` emission -> `BytecodeArtifactIR.line_map`).

## Contracts / constraints
Depends on `bosc-syntax`, `bosc-ir` (no `bosc-codegen-db` dependency). Page printer round-trip tests run in `bosc-designer`.

## Specs
ARCHITECTURE.md crate ARCHITECTURE.md

_Keep current: update when modules, public types or dependencies change._

