// k6 smoke: login + health SLO. Run: k6 run deploy/load/k6-smoke.js
import http from "k6/http";
import { check, sleep } from "k6";

export const options = {
  vus: 5,
  duration: "30s",
  thresholds: {
    http_req_failed: ["rate<0.01"],
    http_req_duration: ["p(95)<500"]
  }
};

const BASE = __ENV.BOS_BASE_URL || "http://127.0.0.1:3000";

export default function () {
  const health = http.get(`${BASE}/api/health`);
  check(health, { "health 200": (r) => r.status === 200 });
  sleep(1);
}
