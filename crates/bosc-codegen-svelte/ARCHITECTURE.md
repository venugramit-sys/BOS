# bosc-codegen-svelte architecture

## Purpose
Generates one Svelte 5 (runes) component per CompiledPageIR. Metadata lives in frozen JS tables (META, C, A, X); no authored text in markup, no CSS classes; imports only from the page-kit module.

## Map
`src/lib.rs` generate/GenerateOptions/GeneratedPage; page-kit contract documented in the module header; `tests/golden.rs` golden output tests.

## Contracts / constraints
Contract with `ui/src/lib/bos-ui/page-kit` (createPage, layout components). Change both sides together and re-run golden tests + `npm run test:page-kit`.

## Specs
crate ARCHITECTURE.md scripts/cloud/DAY0_SETUP.md and crate ARCHITECTURE.md

_Keep current: update when modules, public types or dependencies change._

