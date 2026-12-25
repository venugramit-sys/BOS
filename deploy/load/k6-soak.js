// Arrival-rate soak for BOS node. Run against a live node:
//   k6 run -e BOS_BASE_URL=http://127.0.0.1:3000 deploy/load/k6-soak.js
// Optional: BOS_METRICS_URL=http://127.0.0.1:9100/metrics
import http from "k6/http";
import { check, sleep } from "k6";

const BASE = __ENV.BOS_BASE_URL || "http://127.0.0.1:3000";
const METRICS = __ENV.BOS_METRICS_URL || "";

export const options = {
  scenarios: {
    soak: {
      executor: "constant-arrival-rate",
      rate: Number(__ENV.BOS_ARRIVAL_RATE || 20),
      timeUnit: "1s",
      duration: __ENV.BOS_SOAK_DURATION || "2m",
      preAllocatedVUs: Number(__ENV.BOS_PREALLOC_VUS || 20),
      maxVUs: Number(__ENV.BOS_MAX_VUS || 80),
    },
  },
  thresholds: {
    http_req_failed: ["rate<0.001"],
    http_req_duration: ["p(50)<50", "p(99)<500"],
  },
};

export default function () {
  const health = http.get(`${BASE}/api/health`);
  check(health, {
    "health 200": (r) => r.status === 200,
  });
  const live = http.get(`${BASE}/api/health/live`);
  check(live, {
    "live ok or missing": (r) => r.status === 200 || r.status === 404,
  });
  sleep(0.05);
}

export function handleSummary(data) {
  if (METRICS) {
    const res = http.get(METRICS);
    const body = res.body ? String(res.body) : "";
    if (res.status === 200 && body.indexOf("bos_procedure_path_total") !== -1) {
      console.log("metrics scrape includes bos_procedure_path_total");
    } else {
      console.warn(
        `metrics scrape missing procedure counters (status=${res.status})`,
      );
    }
  }
  const duration = data.metrics.http_req_duration;
  const failed = data.metrics.http_req_failed;
  const p50 = duration ? duration.values["p(50)"] : "n/a";
  const p99 = duration ? duration.values["p(99)"] : "n/a";
  const rate = failed ? failed.values.rate : "n/a";
  return {
    stdout: `k6 soak complete p50=${p50}ms p99=${p99}ms failed_rate=${rate}\n`,
  };
}
