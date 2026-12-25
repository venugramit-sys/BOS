# bosc-designer architecture

## Purpose
Studio WYSIWYG source manipulation and round-trip printers: byte-span outline and formatting-preserving edits for pages (`page_source.rs`), reports (`report_source.rs`), and canonical IR-to-BOS page printing (`page_print.rs`).

## Map
`src/lib.rs` re-exports; `src/span_edit.rs` (`LineIndex`, `SpliceEdit`, `apply_non_overlapping_splices`, `validate_bos_source`); `src/page_source.rs` & `src/report_source.rs` (batched non-overlapping reverse-byte-order span edits on single outline pass + single final parse validation); `src/page_print.rs`.

## Contracts / constraints
Depends only on `bosc-syntax`, `bosc-ir`, and `serde` (compiles in parallel with `bosc-analyzer` and `bosc-codegen-db`). Round-trip tests verify `lower(parse(print(ir))) == ir` across all repository pages.
