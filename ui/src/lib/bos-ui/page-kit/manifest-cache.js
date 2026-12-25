/**
 * localStorage cache of the page manifest, keyed by the manifest ETag.
 *
 * A cached manifest is never painted on its own: it is used only when the node confirms
 * that its ETag is current, either through the inlined bootstrap envelope or with a
 * `304 Not Modified` answer to `If-None-Match`. Entries without an ETag or written by an
 * older shape are dropped.
 */

export const MANIFEST_CACHE_KEY = "bos_manifest_cache";
export const MANIFEST_CACHE_SCHEMA = 2;

/** Cached `{ manifest, etag }`, or null (invalid entries are removed). */
export function readManifestCache(storage) {
  if (!storage) return null;
  let raw;
  try {
    raw = storage.getItem(MANIFEST_CACHE_KEY);
  } catch {
    return null;
  }
  if (!raw) return null;
  try {
    const parsed = JSON.parse(raw);
    if (
      parsed?.schema === MANIFEST_CACHE_SCHEMA &&
      typeof parsed.etag === "string" &&
      parsed.etag &&
      parsed.manifest &&
      typeof parsed.manifest === "object"
    ) {
      return { manifest: parsed.manifest, etag: parsed.etag };
    }
  } catch {
    // corrupt entry: dropped below
  }
  clearManifestCache(storage);
  return null;
}

export function writeManifestCache(storage, manifest, etag) {
  if (!storage) return;
  if (!manifest || !etag) {
    clearManifestCache(storage);
    return;
  }
  try {
    storage.setItem(MANIFEST_CACHE_KEY, JSON.stringify({ schema: MANIFEST_CACHE_SCHEMA, etag, manifest }));
  } catch {
    // quota errors: the cache is an optimization only
  }
}

export function clearManifestCache(storage) {
  try {
    storage?.removeItem(MANIFEST_CACHE_KEY);
  } catch {
    // storage access errors
  }
}

/**
 * Manifest to paint before any request.
 * - Bootstrap with a manifest: always authoritative.
 * - Bootstrap with only an ETag: the cache is used when its ETag matches.
 * - No bootstrap: nothing is painted; the cache becomes a revalidation candidate.
 * @returns {{ paint: { manifest: any, etag: string } | null, candidate: { manifest: any, etag: string } | null }}
 */
export function selectInitialManifest(bootstrap, cached) {
  const bootEtag = bootstrap?.manifestEtag || bootstrap?.manifest?.etag || "";
  if (bootstrap?.manifest) {
    return { paint: { manifest: bootstrap.manifest, etag: bootEtag }, candidate: null };
  }
  if (bootEtag) {
    return { paint: cached && cached.etag === bootEtag ? cached : null, candidate: null };
  }
  return { paint: null, candidate: cached };
}

/**
 * Manifest to adopt after `fetchManifest(etag)`: the fresh body, or the candidate when the
 * node answered 304 for the candidate's ETag. Null when nothing usable is known.
 */
export function resolveRevalidated(fetched, candidate, requestedEtag) {
  if (fetched) return { manifest: fetched, etag: fetched.etag || "" };
  if (candidate && candidate.etag === requestedEtag) return candidate;
  return null;
}
