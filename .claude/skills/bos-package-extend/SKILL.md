---
name: bos-package-extend
description: Scaffold a non-invasive BOS extension pack with bosc package new --template extension --extends. Use when adding fields/UI to an installed host without editing bos.core.
---

# bos-package-extend

1. Identify host table and card/page (e.g. `HelloItem`, `HelloItemCard` or `Customer`, `CustomerCard`).
2. Scaffold:
   ```text
   bosc package new demo.loyalty --template extension --extends HelloItem,HelloItemCard
   ```
   or `npm run bos:pkg -- new demo.loyalty --template extension --extends HelloItem,HelloItemCard`
3. Check + watch (host package must be installable / on `bos.json` dependencies):
   ```text
   bosc check packages/demo.loyalty
   bosc watch packages/demo.loyalty --db postgres://postgres:postgres@127.0.0.1:5432/bos_dev --once
   ```
4. Upgrade-safe: keep `onUpgrade`; use `bosc package check --baseline prior.bospkg` (PACK005/PACK006).
5. Never edit `packages/bos.core` (PACK002). Discover events with `bosc events list packages/bos.core`.
6. Studio: open the extension `.bos` and use **Publish Package** (auto-labeled as extension when buffer contains `*extension`).
