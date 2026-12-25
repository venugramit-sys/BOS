/**
 * Page manifest store and compiled-page loader with sub-100ms instant execution architecture:
 * 
 * 1. Inlined Bootstrap Envelope: Hydrates manifest & node info on Tick 0 (0ms) without HTTP roundtrips.
 * 2. ETag-Validated Cache: the localStorage manifest is painted only when its ETag matches the node's
 *    (bootstrap envelope or a 304 revalidation); see manifest-cache.js.
 * 3. Speculation Rules & ModulePreload: Automatically preloads page modules on idle / hover for 0-latency navigation.
 * 4. Resilient SSE Stream: Background updates synchronize silently when catalogs republish.
 */
import { fetchManifest } from "./api.js";
import { readManifestCache, writeManifestCache, selectInitialManifest, resolveRevalidated } from "./manifest-cache.js";

const DEV = import.meta.env?.DEV ?? false;

function hasAuthenticatedSession() {
  if (typeof window === "undefined") return false;
  if (window.__bos_shell?.currentUser) return true;
  try {
    const raw = sessionStorage.getItem("bos_session");
    if (!raw) return false;
    const parsed = JSON.parse(raw);
    return Boolean(parsed?.authenticated || parsed?.user?.id);
  } catch {
    return false;
  }
}

class ManifestStore {
  manifest = $state.raw(null);
  error = $state("");
  version = $state(0);

  #etag = "";
  /** Cached manifest awaiting a 304 from the node before it may be painted. */
  #candidate = null;
  #source = null;
  #loading = null;

  constructor() {
    this.#hydrateFromBootstrapOrCache();
  }

  #hydrateFromBootstrapOrCache() {
    if (typeof document === "undefined") return;

    let bootstrap = null;
    const bootstrapEl = document.getElementById("__BOS_BOOTSTRAP__");
    if (bootstrapEl && bootstrapEl.textContent) {
      try {
        bootstrap = JSON.parse(bootstrapEl.textContent);
      } catch (e) {
        console.warn("[bos-page-kit] Failed to parse bootstrap envelope:", e);
      }
    }
    const storage = typeof localStorage === "undefined" ? null : localStorage;
    const { paint, candidate } = selectInitialManifest(bootstrap, readManifestCache(storage));
    this.#candidate = candidate;
    if (paint) {
      this.manifest = paint.manifest;
      this.#etag = paint.etag;
      this.version = 1;
      this.#saveToLocalCache(paint.manifest, paint.etag);
      this.updateSpeculationRules();
    }
  }

  #saveToLocalCache(manifest, etag) {
    writeManifestCache(typeof localStorage === "undefined" ? null : localStorage, manifest, etag);
  }

  /**
   * Injects or updates Speculation Rules (Chromium) and <link rel="modulepreload"> (all browsers)
   * so that compiled page artifacts are pre-warmed in memory ahead of user navigation.
   */
  updateSpeculationRules() {
    if (typeof document === "undefined" || !this.manifest?.pages || DEV || !hasAuthenticatedSession()) return;
    const urls = Object.values(this.manifest.pages)
      .map((p) => p.url)
      .filter(Boolean);
    if (urls.length === 0) return;

    // Chromium Speculation Rules API
    if (HTMLScriptElement.supports && HTMLScriptElement.supports("speculationrules")) {
      let script = document.getElementById("__bos_speculation_rules__");
      if (!script) {
        script = document.createElement("script");
        script.id = "__bos_speculation_rules__";
        script.type = "speculationrules";
        document.head.appendChild(script);
      }
      script.textContent = JSON.stringify({
        prefetch: [{ source: "list", urls, eagerness: "moderate" }]
      });
    } else {
      // Standard ModulePreload fallback
      const head = document.head;
      for (const url of urls) {
        if (!document.querySelector(`link[rel="modulepreload"][href="${url}"]`)) {
          const link = document.createElement("link");
          link.rel = "modulepreload";
          link.href = url;
          head.appendChild(link);
        }
      }
    }
  }

  /** Loads the manifest once and subscribes to changes (idempotent). */
  start() {
    // If manifest is already hydrated from bootstrap or local cache, start returns immediately
    if (!this.#loading) {
      if (this.manifest) {
        this.#loading = Promise.resolve();
      } else {
        this.#loading = this.refresh();
      }
    } else if (!this.manifest && this.error) {
      this.#loading = this.refresh();
    }

    if (!this.#source && typeof EventSource !== "undefined") {
      this.#source = new EventSource("/api/v1/pages/manifest/stream");
      this.#source.addEventListener("manifest", (e) => {
        if (e.data && e.data !== this.#etag) this.refresh();
      });
      this.#source.onerror = () => {
        // EventSource reconnects by itself; refresh once it is back so no change is missed.
        this.#source.onopen = () => this.refresh();
      };
    }
    return this.#loading;
  }

  async refresh() {
    try {
      // With nothing painted yet, revalidate the cached copy instead of trusting it.
      const candidate = this.manifest ? null : this.#candidate;
      const requestedEtag = this.manifest ? this.#etag : candidate?.etag || "";
      const fetched = await fetchManifest(requestedEtag);
      const next = this.manifest && !fetched ? null : resolveRevalidated(fetched, candidate, requestedEtag);
      this.#candidate = null;
      if (next) {
        this.#etag = next.etag;
        this.manifest = next.manifest;
        this.version += 1;
        this.#saveToLocalCache(next.manifest, next.etag);
        this.updateSpeculationRules();
      }
      this.error = "";
    } catch (e) {
      this.error = e?.message ?? String(e);
    }
  }

  /** Manifest entry of a page (case-insensitive, like BOS object names). */
  entry(name) {
    const pages = this.manifest?.pages;
    if (!pages || !name) return null;
    if (pages[name]) return { name, ...pages[name] };
    const key = Object.keys(pages).find((k) => k.toLowerCase() === String(name).toLowerCase());
    return key ? { name: key, ...pages[key] } : null;
  }
}

export const pageManifest = new ManifestStore();

/**
 * Speculatively preloads a specific page component by name (e.g. on menu hover or route focus).
 */
export function prefetchPage(name) {
  const entry = pageManifest.entry(name);
  if (!entry || !entry.url || typeof document === "undefined" || DEV || !hasAuthenticatedSession()) return;
  if (!document.querySelector(`link[rel="modulepreload"][href="${entry.url}"]`)) {
    const link = document.createElement("link");
    link.rel = "modulepreload";
    link.href = entry.url;
    document.head.appendChild(link);
  }
}

/**
 * Speculatively preloads all registered pages in the manifest.
 */
export function prefetchAllPages() {
  pageManifest.updateSpeculationRules();
}

const modules = new Map();

async function importWithRetry(targetUrl, attempts = 3) {
  let lastErr;
  for (let i = 0; i < attempts; i++) {
    try {
      const fetchUrl = i === 0 ? targetUrl : `${targetUrl}${targetUrl.includes("?") ? "&" : "?"}retry=${Date.now()}`;
      const m = await import(/* @vite-ignore */ fetchUrl);
      return m.default;
    } catch (e) {
      lastErr = e;
      if (i < attempts - 1) {
        await new Promise((r) => setTimeout(r, 200 * (i + 1)));
      }
    }
  }
  throw lastErr;
}

/**
 * Imports the compiled component of `name`. Resolves to `{ component, entry }`.
 * Throws when the page does not exist or failed to compile.
 */
export async function loadPageComponent(name) {
  await pageManifest.start();
  let entry = pageManifest.entry(name);
  if (!entry) {
    await pageManifest.refresh();
    entry = pageManifest.entry(name);
  }
  if (!entry) {
    if (pageManifest.error) throw new Error(`Page manifest unavailable: ${pageManifest.error}`);
    throw new Error(`Page "${name}" does not exist`);
  }
  if (entry.errors > 0) throw new Error(`Page "${entry.name}" has ${entry.errors} compile error(s); open it in the Studio to fix them`);
  const url = DEV ? `/@bos-page/${entry.name}.svelte` : entry.url;
  const key = DEV ? `${url}#${entry.hash}` : `${url}#${entry.hash}`;
  if (!modules.has(key)) {
    const promise = importWithRetry(url);
    promise.catch(() => modules.delete(key));
    modules.set(key, promise);
  }
  return { component: await modules.get(key), entry };
}

/**
 * Imports the component of an unsaved page compiled by `POST /api/v1/pages/preview` (designer canvas).
 * Production imports the node's preview module; the Vite dev server compiles the generated source
 * itself (so it shares the dev runtime and hot-reloads).
 */
export async function loadPreview(result) {
  if (DEV) {
    const res = await fetch("/__bos-dev/preview", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ hash: result.hash, source: result.source })
    });
    if (!res.ok) throw new Error(`preview failed: ${res.status}`);
    const { url } = await res.json();
    return (await import(/* @vite-ignore */ url)).default;
  }
  const cleanUrl = String(result.url ?? "").split("?")[0];
  if (!/^\/page-artifacts\/[0-9a-f]{16}\/preview\/[A-Za-z0-9_.-]+\.js$/.test(cleanUrl)) throw new Error("invalid preview URL");
  const fetchUrl = `${cleanUrl}?t=${result.hash || Date.now()}`;
  return (await import(/* @vite-ignore */ fetchUrl)).default;
}
