#!/usr/bin/env bash
# Measure cold start to /api/health and idle RSS for a bosd/bosc process.
# Usage:
#   ./scripts/perf/measure-node.sh
#   BOS_BASE_URL=http://127.0.0.1:3000 ./scripts/perf/measure-node.sh
#   LAUNCH_CMD='cargo run -p bosc-server -- --config nodes/dev.toml' PROCESS_NAME=bosd ./scripts/perf/measure-node.sh
set -euo pipefail

BASE_URL="${BOS_BASE_URL:-http://127.0.0.1:3000}"
HEALTH_PATH="${BOS_HEALTH_PATH:-/api/health}"
LAUNCH_CMD="${LAUNCH_CMD:-}"
PROCESS_NAME="${PROCESS_NAME:-bosd}"
TIMEOUT_SEC="${TIMEOUT_SEC:-60}"
HEALTH_URL="${BASE_URL}${HEALTH_PATH}"

start_ns=$(date +%s%N)
pid=""
if [[ -n "$LAUNCH_CMD" ]]; then
  echo "Launching: $LAUNCH_CMD"
  bash -lc "$LAUNCH_CMD" &
  pid=$!
fi

deadline=$(( $(date +%s) + TIMEOUT_SEC ))
ready=0
while [[ $(date +%s) -lt $deadline ]]; do
  if curl -fsS "$HEALTH_URL" >/dev/null 2>&1; then
    ready=1
    break
  fi
  sleep 0.1
done

if [[ "$ready" -ne 1 ]]; then
  echo "Timed out waiting for $HEALTH_URL" >&2
  exit 1
fi

end_ns=$(date +%s%N)
cold_ms=$(awk -v s="$start_ns" -v e="$end_ns" 'BEGIN { printf "%.1f", (e-s)/1000000 }')
echo "cold_start_ms=${cold_ms}"

rss_mb="n/a"
target_pid=""
if [[ -n "$pid" ]] && kill -0 "$pid" 2>/dev/null; then
  target_pid="$pid"
elif pgrep -x "$PROCESS_NAME" >/dev/null 2>&1; then
  target_pid=$(pgrep -x "$PROCESS_NAME" | head -n1)
fi

if [[ -n "$target_pid" ]] && [[ -r "/proc/${target_pid}/status" ]]; then
  rss_kb=$(awk '/VmRSS:/ {print $2}' "/proc/${target_pid}/status")
  rss_mb=$(awk -v k="$rss_kb" 'BEGIN { printf "%.2f", k/1024 }')
  echo "idle_rss_mb=${rss_mb} pid=${target_pid} name=${PROCESS_NAME}"
else
  echo "idle_rss_mb=n/a (process '${PROCESS_NAME}' not found)"
fi

echo "health_url=${HEALTH_URL} status=200"
echo "fingerprint=$(hostname) os=$(uname -srm)"
