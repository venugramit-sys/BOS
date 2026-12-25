# BOS processor SLO measurement runbook

Publish results before claiming stretch roadmap numbers (`<50 ms` cold start, `<25 MB` idle RSS, P99 read `<2 ms`).

## Profiles

| Profile | Build | Wasmtime | Use |
| :--- | :--- | :--- | :--- |
| **Slim** (default) | `cargo build -p bosc-server -p bosc-cli` | Off | Light nodes; `@wasm` refused at runtime |
| **Full / compute** | `cargo build -p bosc-server -p bosc-cli --features full` | On | Distribution zip, `@wasm` packages |

## Capture cold start + idle RSS

Windows:

```powershell
# Start the node separately, then:
npm run perf:measure
# or with launch:
powershell -File scripts/perf/measure-node.ps1 -LaunchCmd 'cargo run -p bosc-server --features full -- --config nodes/dev.toml' -ProcessName bosd
```

Linux/macOS:

```bash
chmod +x scripts/perf/measure-node.sh
BOS_BASE_URL=http://127.0.0.1:3000 ./scripts/perf/measure-node.sh
```

Record: `cold_start_ms`, `idle_rss_mb`, hostname/OS fingerprint, git SHA, slim vs full.

## Capture load p50/p99

```bash
# Node must be up.
npm run test:load          # short smoke
BOS_SOAK_DURATION=2m BOS_ARRIVAL_RATE=20 npm run test:load:soak
# Optional procedure counters:
BOS_METRICS_URL=http://127.0.0.1:9100/metrics npm run test:load:soak
```

## Result template

```
date:
git_sha:
profile: slim | full
hardware:
cold_start_ms_p50:
cold_start_ms_p99:   # repeat N launches if publishing p99
idle_rss_mb:
k6_p50_ms:
k6_p99_ms:
k6_failed_rate:
bos_procedure_path_total:  # optional scrape
notes:
```

Store published captures under `research_notes/Lighter faster BOS processor/measurements/`.

First filed capture: `measurements/2026-12-09_aziz-xps_debug-full.md` (AZIZ-XPS, debug+wasm, git `a363723`).
