/**
 * Shared browser WebAuthn base64url & assertion helpers for `@bos/page-kit` and Shell auth UI.
 */

export function base64UrlToUint8Array(base64url) {
  const padded = String(base64url || "")
    .replace(/-/g, "+")
    .replace(/_/g, "/")
    .padEnd(Math.ceil(String(base64url || "").length / 4) * 4, "=");
  const raw = atob(padded);
  const out = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) {
    out[i] = raw.charCodeAt(i);
  }
  return out;
}

export function arrayBufferToBase64Url(buf) {
  const bytes = buf instanceof Uint8Array ? buf : new Uint8Array(buf);
  let bin = "";
  for (let i = 0; i < bytes.length; i++) {
    bin += String.fromCharCode(bytes[i]);
  }
  return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/g, "");
}

export async function performPasskeyAssertion({ username = "", mediation = undefined, signal = undefined } = {}) {
  if (typeof window === "undefined" || !window.PublicKeyCredential) {
    throw new Error("Passkeys are not supported by this browser.");
  }

  const challRes = await fetch("/api/auth/passkey/challenge", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ username: username || "" }),
    signal
  });
  if (!challRes.ok) {
    throw new Error("Failed to obtain passkey challenge.");
  }
  const challData = await challRes.json();
  const challenge = challData.challenge;
  const publicKey = {
    challenge: base64UrlToUint8Array(challenge),
    timeout: challData.timeout || 60000,
    userVerification: challData.userVerification || "preferred"
  };
  if (Array.isArray(challData.allowCredentials) && challData.allowCredentials.length > 0 && mediation !== "conditional") {
    publicKey.allowCredentials = challData.allowCredentials.map((cred) => ({
      type: cred.type || "public-key",
      id: base64UrlToUint8Array(cred.id)
    }));
  }

  const credOptions = { publicKey };
  if (mediation) credOptions.mediation = mediation;
  if (signal) credOptions.signal = signal;

  const assertion = await navigator.credentials.get(credOptions);
  if (!assertion) {
    throw new Error("Passkey authentication canceled.");
  }

  const credId = assertion.id || arrayBufferToBase64Url(assertion.rawId);
  const clientDataJson = arrayBufferToBase64Url(assertion.response.clientDataJSON);
  const authenticatorData = arrayBufferToBase64Url(assertion.response.authenticatorData);
  const signature = arrayBufferToBase64Url(assertion.response.signature);

  const loginRes = await fetch("/api/auth/passkey/login", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      credential_id: credId,
      challenge,
      username: username || "",
      client_data_json: clientDataJson,
      authenticator_data: authenticatorData,
      signature
    })
  });
  const data = await loginRes.json().catch(() => ({}));
  if (!loginRes.ok || !data.authenticated) {
    throw new Error(data.error || "Passkey verification failed.");
  }
  return data;
}
