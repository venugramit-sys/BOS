# bosc-codegen-svelte - agent notes

Scope: Generates one Svelte 5 (runes) component per CompiledPageIR. Metadata lives in frozen JS tables (META, C, A, X); no authored text in markup, no CSS classes; imports only from the page-kit module.
Owner: rust-developer. Specs: crate ARCHITECTURE.md scripts/cloud/DAY0_SETUP.md and crate ARCHITECTURE.md

## Gotchas
- Contract with `ui/src/lib/bos-ui/page-kit` (createPage, layout components). Change both sides together and re-run golden tests + `npm run test:page-kit`.

## Verify
`cargo test -p bosc-codegen-svelte` then `cargo clippy -p bosc-codegen-svelte`.
## Always
- Root rules in ../../AGENTS.md apply (zero mocks, no todo!/unimplemented!, detector loop, docs sync).
- Read ARCHITECTURE.md here before exploring; search with rg/ast-grep and read line ranges, not whole large files.
- If you change module structure or public API, update ARCHITECTURE.md and crate ARCHITECTURE.md files in the same commit.

