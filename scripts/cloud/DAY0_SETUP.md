# BOS Day-0 Setup (local, on-prem, Docker)

Same first-run path everywhere. Do **not** bake `BOS_ADMIN_PASSWORD` into `.env`.

## Order

1. Health OK (`/api/health` or `bosc doctor`)
2. Open one-time setup link (or run `bosc setup-token`)
3. Complete the 4-step workspace wizard (company → admin → starter kit → irreversible confirms)
4. Attest backup (Assisted Setup) before inviting users

## Local (repo)

```powershell
# Fresh DB (installs bos.core automatically; fails if packages/bos.core is missing)
cargo run -p bosc-cli -q -- create-db --name bos_dev --cluster-url postgres://postgres:postgres@127.0.0.1:5432/postgres

# Point nodes/dev.toml [database].url at that DB, then:
npm run dev
# or: cargo run -p bosc-cli -q -- node run --config nodes/dev.toml
```

Copy the printed `/?setup_token=...` URL at the **end** of boot (also written to `data/FIRST_RUN_SETUP.txt`). Complete the wizard in the browser.

Re-issue if the link expired:

```powershell
cargo run -p bosc-cli -q -- setup-token --config nodes/dev.toml
```

Headless alternative:

```powershell
cargo run -p bosc-cli -q -- setup --config nodes/dev.toml --admin-password "YourStrongPassword"
```

## Dist package (`dist/bos-server`)

Layout: `bin/`, `config/bos-node.toml`, `ui/dist`, `packages/`. Always pass the config (or rely on auto-discovery of `../config/bos-node.toml` from `bin/`).

```powershell
cd dist\bos-server\bin
.\bosc.exe create-db --name bos_test --cluster-url postgres://postgres:postgres@127.0.0.1:5432/postgres
# ensure config\bos-node.toml [database].url ends with /bos_test
.\bosc.exe node run --config ..\config\bos-node.toml
# → banner + data\FIRST_RUN_SETUP.txt with URL and raw token

# If you missed the banner (or node already running):
.\bosc.exe setup-token
# same as: .\bosc.exe setup-token --config ..\config\bos-node.toml
```

Do **not** run `.\bosc.exe setup-token` with no discoverable config — older builds fell back to an empty DB URL (`relative URL without a base`). Current builds refuse with an actionable hint.

## On-prem binary

1. Set `[network].public_origin = "https://erp.yourcompany.local"` in the node TOML (and CORS origins).
2. Create/provision the Postgres DB (owner role for DDL; `bos_app` for runtime when using that model). `bosc setup` and `bosc setup-token` use `[database].owner_url` when it is set; `--db` replaces both URLs. The owner need not be a superuser, but then its URL must not go through a transaction pooler.
3. `bosc node run --config /etc/bos/bos-node.toml`
4. Open the printed HTTPS setup URL, or `bosc setup-token --config /etc/bos/bos-node.toml`.

## Docker / India VPS

```bash
./scripts/cloud/deploy-india-vps.sh
# after healthy:
docker compose logs bos-app | less   # find setup_token URL
# or:
docker compose exec bos-app bosc setup-token --config /home/bos/app/config/bos-node.toml
```

Then: wizard → Assisted Setup backup attestation → invite admins/users.

## Verify Day-1

- Banner **Get Started** items are clickable and open target pages.
- Invites fail with `INVITES_HELD` until Ops backup attestation.
- After attest, guided invite works.
- `bosc setup-token` refuses once the workspace is claimed.
