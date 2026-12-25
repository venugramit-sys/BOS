import path from "node:path";

export const E2E_DIR = import.meta.dirname;
export const UI_ROOT = path.resolve(E2E_DIR, "..");
export const REPO_ROOT = path.resolve(UI_ROOT, "..");
export const STATE_DIR = path.join(E2E_DIR, ".state");
export const NODE_LOG = path.join(STATE_DIR, "node.log");
export const SETUP_URL_FILE = path.join(STATE_DIR, "setup-url.txt");
export const CREDENTIALS_FILE = path.join(STATE_DIR, "credentials.json");
export const NODE_CONFIG = path.join(E2E_DIR, "node.toml");
export const E2E_DATABASE_URL = "postgres://postgres:postgres@127.0.0.1:5432/bos_e2e";

// Must match [network].port in node.toml.
export const NODE_PORT = 3100;
export const NODE_URL = `http://127.0.0.1:${NODE_PORT}`;
export const DEV_UI_PORT = 5174;
