// Provisions the e2e database once through the node's real first-run setup API and stores the
// generated administrator credentials in e2e/.state (git-ignored). Later runs reuse them.
// BOS_E2E_USER / BOS_E2E_PASSWORD take precedence (e.g. a CI database provisioned elsewhere).
import crypto from "node:crypto";
import fs from "node:fs";
import { CREDENTIALS_FILE, NODE_LOG, NODE_URL, SETUP_URL_FILE, STATE_DIR } from "./paths.mjs";

function readSetupToken() {
  const sources = [SETUP_URL_FILE, NODE_LOG].filter((f) => fs.existsSync(f));
  for (const file of sources) {
    const matches = [...fs.readFileSync(file, "utf8").matchAll(/setup_token=([A-Za-z0-9_-]+)/g)];
    if (matches.length) return matches.at(-1)[1];
  }
  return "";
}

async function provision() {
  const token = readSetupToken();
  if (!token) {
    throw new Error(`Node needs first-run setup but no setup link was found in ${SETUP_URL_FILE} or ${NODE_LOG}`);
  }
  const credentials = {
    username: "e2e.admin",
    password: `${crypto.randomBytes(18).toString("base64url")}aA1!`
  };
  const res = await fetch(`${NODE_URL}/api/setup/provision`, {
    method: "POST",
    headers: { "Content-Type": "application/json", "x-bos-setup-token": token, Origin: NODE_URL },
    body: JSON.stringify({
      tenant_code: "DEFAULT",
      tenant_name: "E2E Organization",
      company_code: "E2E",
      company_name: "E2E Company",
      company_template: "business_ready",
      base_currency: "INR",
      country_code: "IN",
      fiscal_year_start_month: 4,
      storage_strategy: "shared_rls",
      admin_username: credentials.username,
      admin_password: credentials.password,
      admin_display_name: "E2E Administrator",
      setup_token: token
    })
  });
  if (!res.ok) throw new Error(`setup/provision failed: ${res.status} ${await res.text()}`);
  fs.mkdirSync(STATE_DIR, { recursive: true });
  fs.writeFileSync(CREDENTIALS_FILE, JSON.stringify(credentials, null, 2), { mode: 0o600 });
  return credentials;
}

export default async function globalSetup() {
  if (process.env.BOS_E2E_USER && process.env.BOS_E2E_PASSWORD) return;
  const status = await (await fetch(`${NODE_URL}/api/setup/status`)).json();
  if (status.needsSetup || status.needsBootstrap) {
    await provision();
    return;
  }
  if (!fs.existsSync(CREDENTIALS_FILE)) {
    throw new Error(
      `The e2e database is already provisioned but ${CREDENTIALS_FILE} is missing. ` +
        "Set BOS_E2E_USER and BOS_E2E_PASSWORD, or drop the bos_e2e database so setup runs again."
    );
  }
}
