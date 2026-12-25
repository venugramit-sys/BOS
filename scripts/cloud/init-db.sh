#!/bin/sh
# Creates the non-superuser application role. Password comes from the environment.
set -eu
if [ -z "${POSTGRES_APP_PASSWORD:-}" ]; then
  echo "POSTGRES_APP_PASSWORD is required" >&2
  exit 1
fi
psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname "$POSTGRES_DB" \
  -v app_pass="$POSTGRES_APP_PASSWORD" <<'SQL'
SELECT format(
  'CREATE ROLE bos_app WITH LOGIN PASSWORD %L NOSUPERUSER NOCREATEDB NOBYPASSRLS INHERIT',
  :'app_pass'
) WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'bos_app') \gexec
GRANT USAGE, CREATE ON SCHEMA public TO bos_app;
GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO bos_app;
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO bos_app;
ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO bos_app;
ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT USAGE, SELECT ON SEQUENCES TO bos_app;
SQL
