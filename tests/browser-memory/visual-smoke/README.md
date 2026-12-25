# Visual smoke screenshots (Milestone 6 partial)

Run:

```powershell
npm run test:visual:smoke
# Full authenticated path (Studio Publish):
$env:BOS_E2E_USER="…"; $env:BOS_E2E_PASSWORD="…"; npm run test:visual:smoke
```

Artifacts:

| File | Meaning |
| --- | --- |
| `00-login.png` | Login page reachable (always) |
| `01-workspace.png` | Post-login shell (when creds set) |
| `02-hello-surface.png` | HelloWorld UI if installed |
| `03-studio-publish.png` | Studio Publish Package control |

Playwright alternate (spawns e2e node): `npm run test:visual:smoke:playwright` / `test:visual:smoke:e2e-node`.

Full visual golden suite remains open on the roadmap; HA/geo WAL and stretch cold-start/RSS are deferred.
