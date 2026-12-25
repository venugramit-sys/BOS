const HRD_CACHE_TTL_MS = 60_000;
const hrdCache = new Map();

/**
 * Debounce-friendly Home-Realm Discovery client calling `POST /api/auth/discover`.
 * Returns `{ found, ssoProvider, ssoEnforced, hasPasskey, recommendedMethod }`.
 *
 * @param {string} identifier
 * @param {{ signal?: AbortSignal }} [options]
 */
export async function discoverAccount(identifier, { signal } = {}) {
  const clean = String(identifier || "").trim().toLowerCase();
  if (!clean || clean.length < 3) {
    return {
      found: false,
      ssoProvider: null,
      ssoEnforced: false,
      hasPasskey: false,
      recommendedMethod: "password"
    };
  }

  const cached = hrdCache.get(clean);
  if (cached && Date.now() - cached.at < HRD_CACHE_TTL_MS) {
    return cached.data;
  }

  const res = await fetch("/api/auth/discover", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ identifier: clean }),
    signal
  });
  if (!res.ok) {
    throw new Error(`Discovery HTTP ${res.status}`);
  }
  const raw = await res.json();
  const ssoProvider = raw?.ssoProvider || null;
  const ssoEnforced = Boolean(raw?.ssoEnforced ?? ssoProvider?.enforceSso);
  const data = {
    found: Boolean(raw?.found),
    ssoProvider,
    ssoEnforced,
    hasPasskey: Boolean(raw?.hasPasskey),
    recommendedMethod: raw?.recommendedMethod || (ssoEnforced ? "oidc" : "password")
  };

  hrdCache.set(clean, { at: Date.now(), data });
  if (hrdCache.size > 100) {
    hrdCache.delete(hrdCache.keys().next().value);
  }
  return data;
}
