# bosc-analyzer - agent notes

Scope: Semantic analysis: AST -> IR (`SemanticAnalyzer`), page lowering/merging/resolution, page lowering/merging/resolution, client page expressions, script pipeline, AOT QuickJS bytecode compiler. (Page printer lives in bosc-designer.)
Owner: rust-developer. Specs: ARCHITECTURE.md crate ARCHITECTURE.md

## Gotchas
- Depends on bosc-syntax, bosc-ir, bosc-codegen-db. Printer round-trip test covers every page in the repo.

## Verify
`cargo test -p bosc-analyzer` then `cargo clippy -p bosc-analyzer`.
## Always
- Root rules in ../../AGENTS.md apply (zero mocks, no todo!/unimplemented!, detector loop, docs sync).
- Read ARCHITECTURE.md here before exploring; search with rg/ast-grep and read line ranges, not whole large files.
- If you change module structure or public API, update ARCHITECTURE.md and crate ARCHITECTURE.md files in the same commit.

