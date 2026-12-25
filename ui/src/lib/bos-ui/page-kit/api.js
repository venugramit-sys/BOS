/**
 * HTTP access used by compiled pages. Authentication and tenant headers are added by the app's
 * global fetch wrapper (main.js), so every call here is a plain relative request.
 */

export class PageApiError extends Error {
  /**
   * @param {number} status
   * @param {{ error?: string, message?: string, code?: string, confirm?: string, field_errors?: Record<string,string>, notifications?: any[] }} body
   */
  constructor(status, body) {
    super(body?.error || body?.message || `Request failed (${status})`);
    this.name = "PageApiError";
    this.status = status;
    this.code = body?.code || "";
    this.confirm = body?.confirm || null;
    this.fieldErrors = body?.field_errors || {};
    this.notifications = body?.notifications || [];
  }
}

async function request(method, url, body, { signal } = {}) {
  const init = { method, signal, headers: {} };
  if (body !== undefined) {
    init.headers["Content-Type"] = "application/json";
    init.body = JSON.stringify(body);
  }
  const res = await fetch(url, init);
  if (res.status === 401) {
    if (typeof window !== "undefined" && window.__bos_shell) {
      window.__bos_shell.signOut();
    }
  }
  const text = await res.text();
  let data = null;
  if (text) {
    try {
      data = JSON.parse(text);
    } catch {
      data = { error: text };
    }
  }
  if (!res.ok) throw new PageApiError(res.status, data);
  return data;
}

const enc = encodeURIComponent;

/** Entity list. `filter` values: plain strings match by substring; `{ $eq: v }` matches exactly. */
const partListCache = new Map();

/** Rows already loaded for a Role Center part table. Consumed by the first list read. */
export function takePartRows(table) {
  const rows = partListCache.get(table) ?? null;
  if (rows) partListCache.delete(table);
  return rows;
}

/** One request for every part list on a Role Center page. */
export async function loadRoleCenterParts(page) {
  const res = await request("GET", `/api/v1/pages/${enc(page)}/parts`);
  for (const [table, payload] of Object.entries(res?.parts ?? {})) {
    partListCache.set(table, payload);
  }
  return res;
}

export function listRecords(table, { page = 1, limit = 50, sort = "", filter = null, fields = null, after = null, signal } = {}) {
  const q = new URLSearchParams({ limit: String(limit) });
  if (after) q.set("after", after);
  else q.set("page", String(page));
  if (sort) q.set("sort", sort);
  if (filter && Object.keys(filter).length) q.set("filter", JSON.stringify(filter));
  if (fields && fields.length) q.set("fields", fields.join(","));
  return request("GET", `/api/entities/${enc(table)}?${q}`, undefined, { signal });
}

/**
 * Query protocol (`POST /api/query`): computes FlowFields (SIFT pushdown) for the selected keys.
 * `filter` supports exact values and `{ $in: [...] }`.
 */
export async function queryRecords(entity, { select, filter, limit = 1000 } = {}) {
  const res = await request("POST", "/api/query", { entity, select, filter, limit });
  return res?.data ?? [];
}

export function getRecord(table, id, { fields = null, signal } = {}) {
  const q = new URLSearchParams();
  if (fields && fields.length) q.set("fields", fields.join(","));
  const qs = q.toString() ? `?${q}` : "";
  return request("GET", `/api/entities/${enc(table)}/${enc(id)}${qs}`, undefined, { signal });
}

export function createRecord(table, data) {
  return request("POST", `/api/entities/${enc(table)}`, data);
}

export function updateRecord(table, id, data) {
  return request("PATCH", `/api/entities/${enc(table)}/${enc(id)}`, data);
}

export function deleteRecord(table, id) {
  return request("DELETE", `/api/entities/${enc(table)}/${enc(id)}`);
}

/**
 * Atomic multi-table batch mutation (`POST /api/v1/entities/batch`).
 * operations: Array<{ op: "insert" | "update" | "delete", table: string, id?: string, data?: any }>
 */
export function batchMutate(operations) {
  return request("POST", "/api/v1/entities/batch", operations);
}

/**
 * Composite page bundle (`GET /api/v1/pages/{page}/bundle`).
 * Returns { page, record, sibling_ids, records, total_count } in a single network round-trip.
 */
export function fetchPageBundle(page, { recordId, page: pageNum, limit, filter, sort, fields, includeSiblings } = {}, { signal } = {}) {
  const q = new URLSearchParams();
  if (recordId) q.set("record_id", recordId);
  if (pageNum) q.set("page", String(pageNum));
  if (limit) q.set("limit", String(limit));
  if (filter && Object.keys(filter).length) q.set("filter", typeof filter === "string" ? filter : JSON.stringify(filter));
  if (sort) q.set("sort", sort);
  if (fields && fields.length) q.set("fields", fields.join(","));
  if (includeSiblings !== undefined) q.set("include_siblings", String(includeSiblings));
  const qs = q.toString() ? `?${q.toString()}` : "";
  return request("GET", `/api/v1/pages/${enc(page)}/bundle${qs}`, undefined, { signal });
}

/** Server-side page trigger / action script (`POST /api/v1/pages/{page}/triggers/{ref}`). */
export function runPageTrigger(page, ref, { record, variables, uiAnswers } = {}) {
  return request("POST", `/api/v1/pages/${enc(page)}/triggers/${enc(ref)}`, {
    record: record ?? {},
    variables: variables ?? {},
    ui_answers: uiAnswers ?? {}
  });
}

/** Codeunit procedure; `target` is `Codeunit` or `Codeunit.Method`. */
export function runCodeunit(target, params, uiAnswers) {
  const [codeunit, method = "Run"] = String(target).split(".");
  return request("POST", `/api/codeunits/${enc(codeunit)}/run`, { method, params: params ?? {}, ui_answers: uiAnswers ?? {} });
}

export async function fetchManifest(etag) {
  const headers = etag ? { "If-None-Match": `"${etag}"` } : {};
  const res = await fetch("/api/v1/pages/manifest", { headers });
  if (res.status === 304) return null;
  const data = await res.json().catch(() => null);
  if (!res.ok) throw new PageApiError(res.status, data);
  return data;
}

export function fetchPageDeltas(page, { signal } = {}) {
  return request("GET", `/api/v1/pages/${enc(page)}/deltas`, undefined, { signal });
}

export function savePageDeltas(page, deltas, scope = "tenant") {
  return request("PUT", `/api/v1/pages/${enc(page)}/deltas`, { deltas, scope });
}
