# bosc-ir architecture

## Purpose
Serializable intermediate representation shared by all crates: tables, fields, FlowFields, triggers, state machines, package manifests/bundles/artifacts, and page IR (authored v2 + compiled).

## Map
`src/lib.rs` ModelIR, TableIR, ColumnIR, FlowFieldIR, TriggerIR (`source_file`, `body_line`), MethodIR (`source_file`, `body_line`, `wasm_bytes`), BytecodeArtifactIR (`line_map: Vec<BytecodeLineMapEntryIR>` + `map_generated_line`), StateMachineIR, JobIR, WasmPluginIR, PackageManifestIR, PackageBundleIR, `SourceSpanIR`, `DiagnosticSeverity`, `CompilerDiagnosticIR` (`file: Option<String>`), canonical non-overlapping `diag_codes` (`BOS1001`–`BOS5010` incl. `BOS1004`/`BOS1005`, `BOS2020`–`BOS2027`, `BOS4010`, checked unique via `ALL_DIAG_CODES`), `ExecutionModeIR`, `PushdownStmtIR` (`MethodIR.pushdown_body`); `object_kinds()` is the single catalog of parser kinds, table types, and page types. `src/page.rs` PageIR/PageExtensionIR (authored) and CompiledPageIR/ResolvedControlIR. `src/report.rs` ReportIR/ReportExtensionIR. `src/dsl_schema.rs` (`DslSchemaSpec`, cached `dsl_schema_ref() -> &'static DslSchemaSpec`) is the single machine-readable DSL schema covering all 21 meta-objects, blocks, properties, enum options, field types, decorators, page-type control allow-lists, and client expression functions for Studio Monaco IntelliSense and `bosc lsp`.

`JobIR` is a cron definition (`cron`, `codeunit`, `procedure`, `next_run_at`). `WasmPluginIR` is a module loaded from `path` with `memory_limit_mb`. Both are `#[serde(default)]` on `ModelIR`.

## Contracts / constraints
Persisted in `_bos_meta_objects.definition`: new fields must be `#[serde(default)]` so old JSON loads. Changing IR is effectively a data contract change.

## Specs
ARCHITECTURE.md crate ARCHITECTURE.md

_Keep current: update when modules, public types or dependencies change._

