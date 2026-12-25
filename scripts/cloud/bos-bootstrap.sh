#!/bin/sh
# ==============================================================================
# BOS Idempotent First-Boot Database Bootstrap
# Provisions kernel tables, default tenant, and bos.core package before
# application/NAS nodes start. First admin is created later via setup token /
# `bosc setup` — do not require a user row to consider the DB "ready".
# ==============================================================================
set -eu

if [ -z "${DATABASE_OWNER_URL:-}" ]; then
  echo "[-] DATABASE_OWNER_URL is required." >&2
  exit 1
fi

APP_USER="${POSTGRES_APP_USER:-bos_app}"
STRATEGY="${BOS_STORAGE_STRATEGY:-shared_rls}"

echo "[+] Waiting for PostgreSQL owner connection..."
ready=0
i=1
while [ "$i" -le 30 ]; do
  if psql "$DATABASE_OWNER_URL" -Atqc "SELECT 1" >/dev/null 2>&1; then
    ready=1
    break
  fi
  sleep 1
  i=$((i + 1))
done
if [ "$ready" -ne 1 ]; then
  echo "[-] PostgreSQL did not become ready within 30s." >&2
  exit 1
fi

echo "[+] Storage strategy for this node: ${STRATEGY}"
echo "    (shared_rls = multi-tenant RLS on one DB; partitioned/schema_per_company/table_per_company are near-irreversible — confirm before first customer data.)"

ALREADY_READY=$(psql "$DATABASE_OWNER_URL" -Atqc "
  SELECT CASE WHEN
    to_regclass('public._bos_meta_packages') IS NOT NULL
    AND to_regclass('public._bos_tenants') IS NOT NULL
    AND EXISTS (SELECT 1 FROM \"_bos_meta_packages\" WHERE package_id = 'bos.core')
    AND EXISTS (SELECT 1 FROM \"_bos_tenants\" WHERE is_active = true)
  THEN 'yes' ELSE 'no' END;
" 2>/dev/null || echo "no")

if [ "$ALREADY_READY" = "yes" ]; then
  echo "[+] BOS database already provisioned (bos.core + tenant present). Skipping install."
  echo "    Day-0: health OK → setup link (bos-app logs or 'bosc setup-token') → wizard → backup attest → invite."
else
  echo "[+] Fresh database detected. Provisioning BOS kernel (strategy=${STRATEGY})..."
  BOS_ENV=setup bosc provision --db "$DATABASE_OWNER_URL" --strategy "$STRATEGY"
  echo "[+] Kernel ready. Day-0 order: health → setup link / 'bosc setup-token' → wizard → backup attest → invite."
  echo "    Headless alternative: 'bosc setup' (do not bake BOS_ADMIN_PASSWORD into .env)."
fi

echo "[+] Ensuring schema/table/sequence grants for non-superuser role '${APP_USER}'..."
psql "$DATABASE_OWNER_URL" -v ON_ERROR_STOP=1 -v app_user="$APP_USER" <<'SQL'
SELECT format('GRANT USAGE, CREATE ON SCHEMA public TO %I', :'app_user')
WHERE EXISTS (SELECT 1 FROM pg_roles WHERE rolname = :'app_user') \gexec
SELECT format('GRANT ALL PRIVILEGES ON ALL TABLES IN SCHEMA public TO %I', :'app_user')
WHERE EXISTS (SELECT 1 FROM pg_roles WHERE rolname = :'app_user') \gexec
SELECT format('GRANT ALL PRIVILEGES ON ALL SEQUENCES IN SCHEMA public TO %I', :'app_user')
WHERE EXISTS (SELECT 1 FROM pg_roles WHERE rolname = :'app_user') \gexec
SELECT format('ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT ALL ON TABLES TO %I', :'app_user')
WHERE EXISTS (SELECT 1 FROM pg_roles WHERE rolname = :'app_user') \gexec
SELECT format('ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT ALL ON SEQUENCES TO %I', :'app_user')
WHERE EXISTS (SELECT 1 FROM pg_roles WHERE rolname = :'app_user') \gexec
SQL

echo "[+] BOS database bootstrap complete."
