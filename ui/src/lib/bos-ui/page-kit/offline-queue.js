/**
 * Lean offline edit queue (Milestone 8 remainings / VT-ERR-02).
 * Stores failed network saves in sessionStorage; flush when connectivity returns.
 */

const KEY = "bos_offline_queue_v1";

/**
 * @typedef {{ id: string, table: string, recordId: string, body: object, page?: string, enqueuedAt: string }} OfflineEntry
 */

/** @returns {OfflineEntry[]} */
export function readOfflineQueue() {
  if (typeof sessionStorage === "undefined") return [];
  try {
    const raw = JSON.parse(sessionStorage.getItem(KEY) || "[]");
    return Array.isArray(raw) ? raw : [];
  } catch {
    return [];
  }
}

/** @param {OfflineEntry[]} entries */
function writeOfflineQueue(entries) {
  if (typeof sessionStorage === "undefined") return;
  sessionStorage.setItem(KEY, JSON.stringify(entries.slice(0, 50)));
}

/**
 * @param {Omit<OfflineEntry, "id" | "enqueuedAt">} entry
 * @returns {string} id
 */
export function enqueueOfflineSave(entry) {
  const id = `off_${Date.now()}_${Math.random().toString(36).slice(2, 7)}`;
  const next = [
    { ...entry, id, enqueuedAt: new Date().toISOString() },
    ...readOfflineQueue().filter(
      (e) => !(e.table === entry.table && e.recordId === entry.recordId)
    ),
  ];
  writeOfflineQueue(next);
  return id;
}

export function offlineQueueCount() {
  return readOfflineQueue().length;
}

/**
 * @param {(entry: OfflineEntry) => Promise<boolean>} sender
 * @returns {Promise<{ flushed: number, remaining: number }>}
 */
export async function flushOfflineQueue(sender) {
  const queue = readOfflineQueue();
  if (!queue.length) return { flushed: 0, remaining: 0 };
  const left = [];
  let flushed = 0;
  for (const entry of queue) {
    try {
      const ok = await sender(entry);
      if (ok) flushed += 1;
      else left.push(entry);
    } catch {
      left.push(entry);
    }
  }
  writeOfflineQueue(left);
  return { flushed, remaining: left.length };
}

/** Network-ish save failures that should queue rather than only toast. */
export function isLikelyOfflineError(error) {
  if (typeof navigator !== "undefined" && navigator.onLine === false) return true;
  const status = error?.status;
  if (status === 0 || status === 408 || status === 502 || status === 503 || status === 504) {
    return true;
  }
  const msg = String(error?.message ?? error ?? "").toLowerCase();
  return (
    msg.includes("failed to fetch") ||
    msg.includes("networkerror") ||
    msg.includes("network request failed") ||
    msg.includes("load failed")
  );
}
