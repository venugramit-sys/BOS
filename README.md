# BOS (Business Operating System)

Modular, metadata-oriented ERP+ platform: BOS-Script compiler, hybrid execution runtime, and Svelte 5 studio.

## Orientation

| Area | Start here |
| --- | --- |
| Agent rules | [`AGENTS.md`](AGENTS.md), [`.agents/`](.agents/) |
| Day-0 setup (local / dist / Docker) | [`scripts/cloud/DAY0_SETUP.md`](scripts/cloud/DAY0_SETUP.md) |
| Crates | `crates/*/AGENTS.md` + `ARCHITECTURE.md` |
| Packages | [`packages/AGENTS.md`](packages/AGENTS.md) |
| UI | [`ui/AGENTS.md`](ui/AGENTS.md) |

## Day-0 quickstart (repo)

```powershell
# Fresh DB (installs bos.core)
cargo run -p bosc-cli -q -- create-db --name bos_dev --cluster-url postgres://postgres:postgres@127.0.0.1:5432/postgres

# Point nodes/dev.toml [database].url at that DB, then:
cargo run -p bosc-cli -q -- node run --config nodes/dev.toml
# or: npm run dev
```

Copy the **FIRST-TIME SETUP** URL printed at the end of boot (also `data/FIRST_RUN_SETUP.txt`), complete the wizard, then sign in.

Re-issue token: `cargo run -p bosc-cli -q -- setup-token --config nodes/dev.toml`

## Dist package

```powershell
cd dist\bos-server\bin
.\bosc.exe node run --config ..\config\bos-node.toml
.\bosc.exe setup-token   # auto-finds ../config/bos-node.toml
```

## Stack

- **DSL:** BOS-Script (TypeScript-shaped business language)
- **Compiler / CLI:** Rust (`bosc`)
- **Runtime:** Axum + SQLx + QuickJS sandbox + fuel-metered WASM
- **UI:** Svelte 5 runes, `@bos/page-kit`
