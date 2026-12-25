---
name: bos-package-new
description: Scaffold a new BOS package with bosc package new (empty|vertical|extension), then check and build. Use when creating a new packages/<id> vertical or extension.
---

# bos-package-new

1. Choose package id (`demo.foo`) and template:
   - `vertical` — Setup + sample table/Card/Worksheet + upgrade stub + permissionset (default)
   - `empty` — Setup + SetupCard + permissionset only
   - `extension` — tableextension/pageextension stubs (use `--extends Table[,Page]`; default HelloItem/HelloItemCard). Prefer `bos-package-extend` skill.
   - `document` — document header/lines + Post codeunit
   - `factbox` — list + card + FactBox part
   - `wizard` — Setup + NavigatePage wizard
   - `report` — sample report + row table
2. Scaffold:
   `npm run bos:pkg -- new <id> --template vertical`
   or `cargo run -p bosc-cli -- package new <id> --template vertical`
3. Check (PackCop lite runs inside check):
   `npm run bos:check -- packages/<id>`
   Use `--deny-warnings` in CI to fail missing Setup / money-float warnings.
4. Build + install via `bos-package-build` skill / `npm run bos:pkg -- build|install …`.
5. Optional inner loop: `npm run bos:watch -- packages/<id> --db postgres://postgres:postgres@127.0.0.1:5432/bos_dev`
6. Never edit `packages/bos.core` from another package (PackCop PACK002).
