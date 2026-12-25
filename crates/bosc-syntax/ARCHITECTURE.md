# bosc-syntax architecture

## Purpose
Lexer, tokens, AST and recursive-descent parser for BOS-Script (`.bos`, `.bl.bos`). No dependencies besides serde.

## Map
`src/token.rs` tokens (16-byte `Copy` `Span` with `u32` offsets, exact `DecimalLit(String)` replacing `FloatLit`); `src/lexer.rs` Lexer (nested `${...}` template tracking, full escapes, `DecimalLit`, regex-vs-division disambiguation including `in` / `}` / template tails, plus `tokenize_for_parser` / `tokenize_for_parser_lossy` / `scan_raw_js_body` zero-allocation `{...}` scanner for `codeunit`/`tablelogic`/`tablelogicextension` methods plus triggers, guards, and field `validate` blocks across `table`, `page`, `report`, and `statemachine` definitions); `src/ast.rs` AST types (Oxc-backed raw `Block.raw_source` + `body_line`/`body_column`, unified `@annotations` on top-level items, `KeyDef` with optional index name & `unique`); `src/parser/` (`mod.rs` zero-alloc `advance` + `Parser::with_source` + hardened `recover_member`/`synchronize_*`, `expr.rs`, `codeunit.rs`, `state_machine.rs`, `query_view.rs`, `security_meta.rs`, `table.rs`, `page.rs`, `report.rs`); `src/lib.rs` re-exports + parser tests.

## Contracts / constraints
Grammar changes ripple to analyzer, IR, designer and page printer round-trip tests (`bosc-designer/src/page_print_tests.rs`). `Block.raw_source` preserves exact un-dedented source slices with `body_line`/`body_column`.

## Specs
crate ARCHITECTURE.md scripts/cloud/DAY0_SETUP.md and crate ARCHITECTURE.md

_Keep current: update when modules, public types or dependencies change._

