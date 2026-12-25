#!/usr/bin/env bash
# BOS pgBackRest full/diff backup with optional stanza create.
# Requires: pgbackrest, stanza [bos], repo1 cipher pass via PGBACKREST_REPO1_CIPHER_PASS.
set -euo pipefail

STANZA="${PGBACKREST_STANZA:-bos}"
TYPE="${1:-diff}"

if ! command -v pgbackrest >/dev/null 2>&1; then
  echo "pgbackrest not installed" >&2
  exit 1
fi

if ! pgbackrest --stanza="$STANZA" info >/dev/null 2>&1; then
  echo "[bos-pitr] creating stanza $STANZA"
  pgbackrest --stanza="$STANZA" stanza-create
fi

echo "[bos-pitr] starting $TYPE backup for stanza $STANZA"
pgbackrest --stanza="$STANZA" --type="$TYPE" backup
pgbackrest --stanza="$STANZA" info
echo "[bos-pitr] done"
