#!/usr/bin/env bash
# Non-destructive PITR restore drill into a scratch data directory.
# Usage: ./restore-drill.sh [target-time-ISO8601]
# Reports wall-clock restore duration for RTO tracking.
set -euo pipefail

STANZA="${PGBACKREST_STANZA:-bos}"
TARGET_DIR="${PGBACKREST_DRILL_DIR:-/var/tmp/bos-pitr-drill}"
TARGET_TIME="${1:-}"
START=$(date +%s)

rm -rf "$TARGET_DIR"
mkdir -p "$TARGET_DIR"

ARGS=(--stanza="$STANZA" --pg1-path="$TARGET_DIR" --type=immediate restore)
if [[ -n "$TARGET_TIME" ]]; then
  ARGS=(--stanza="$STANZA" --pg1-path="$TARGET_DIR" --type=time "--target=$TARGET_TIME" restore)
fi

echo "[bos-pitr-drill] restoring into $TARGET_DIR"
pgbackrest "${ARGS[@]}"
END=$(date +%s)
ELAPSED=$((END - START))
echo "[bos-pitr-drill] restore completed in ${ELAPSED}s (RTO sample)"
echo "drill_seconds=${ELAPSED}" > "${TARGET_DIR}/.bos-restore-drill.metrics"
