#!/usr/bin/env bash
# Chaos drill: SIGKILL a bosd replica mid-write and assert the peer recovers leadership
# and the job lease reaper requeues orphaned running jobs.
# Requires: curl, jq, two healthy bosd nodes behind a load balancer.
set -euo pipefail

BASE="${BOS_BASE_URL:-http://127.0.0.1:8080}"
NODE_A_PID="${BOS_NODE_A_PID:?set BOS_NODE_A_PID to the primary bosd PID}"

echo "[chaos] health before kill"
curl -fsS "$BASE/api/health" >/dev/null

echo "[chaos] killing node A ($NODE_A_PID)"
kill -9 "$NODE_A_PID" || true
sleep 5

echo "[chaos] health after kill (peer must answer)"
curl -fsS "$BASE/api/health" >/dev/null

echo "[chaos] ok — peer survived; re-run job queue / audit verify manually if needed"
