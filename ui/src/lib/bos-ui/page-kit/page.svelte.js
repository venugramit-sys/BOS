/**
 * `createPage(getCtx, META, C, X)`: the page controller every compiled page creates once.
 *
 * Host context (`ctx`, read through the getter so changes are reactive):
 * - `page`: page name; `recordId`: `_id` of the record to show (card pages)
 * - `mode`: `"view" | "edit" | "create"`; `filters`: exact field filters (links of parts / openPage)
 * - `embedded`: rendered inside another page (part / FactBox); `design`: designer canvas
 * - `openPage(name, { recordId, mode, filters, modal })`, `closePage()`, `navigate(url)`
 */
import { untrack } from "svelte";
import { notify } from "$lib/components/notifications/index.js";
import * as api from "./api.js";
import { focusFieldError } from "./focus.js";
import {
  LIST_TYPES,
  writableKeys,
  extractPageLoadFields,
  newRecordValues,
  initialVariables,
  buildPatch,
  insertRecord,
  changedKeys,
  decimalKeys,
  exactFilter,
  pendingConfirm,
  toastTone,
  normalizeDirectives,
  classifySaveError,
  dataCaption,
  missingRequired,
  evaluateCheckConstraintExpr,
  computeFlowFieldDelta
} from "./record-model.js";
import {
  enqueueOfflineSave,
  isLikelyOfflineError,
} from "./offline-queue.js";

const MAX_CONFIRM_ROUNDS = 8;

function plain(value) {
  return value === undefined ? undefined : structuredClone($state.snapshot(value ?? null));
}

export class PageController {
  // ----- record (card-like pages) -----
  rec = $state({});
  original = $state.raw(null);
  vars = $state({});
  mode = $state("view");

  // ----- rows (list-like pages) -----
  rows = $state.raw([]);
  total = $state(0);
  pageNo = $state(1);
  limit = $state(50);
  sort = $state("");
  search = $state("");
  searchField = $state("");
  userFilters = $state(null);
  selected = $state([]);
  currentId = $state(null);
  rowEdits = $state({});

  // ----- status -----
  loading = $state(false);
  saving = $state(false);
  busyAction = $state("");
  error = $state("");
  errorTitle = $state("");
  errorHint = $state("");
  warning = $state("");
  warningTitle = $state("");
  info = $state("");
  infoTitle = $state("");
  /** @type {null | string | { message: string, yours: Record<string, unknown>, server: Record<string, unknown> | null, keys: string[] }} */
  conflict = $state(null);
  fieldErrors = $state({});
  rowErrors = $state({});
  overrides = $state({ visible: {}, editable: {}, caption: {}, order: {}, style: {} });
  deltas = $state([]);
  prompt = $state(null);
  loaded = $state(false);

  // ----- record navigation (card stepper) -----
  siblingIds = $state([]);
  stepping = $state(false);

  // ----- wizard (NavigatePage) -----
  step = $state(0);
  stepCount = $state(0);
  partRefreshSeq = $state(0);

  #getCtx;
  #loadSeq = 0;
  #loadAbort = null;
  #pageCursors = [null];
  #lastLoadKey = null;
  #lastCtxFiltersKey = null;
  #opened = false;
  /** True after the user edits a create-mode card; avoids "Unsaved" on pristine New. */
  #userTouched = false;
  /** Recursion guard: prevents infinite reactive trigger cascades. */
  #triggerDepth = 0;
  /** Embedded list-part controllers registered by child pages. */
  #parts = new Set();

  /**
   * @param {() => any} getCtx
   * @param {any} META
   * @param {any[]} C
   * @param {Record<number, any>} X
   */
  constructor(getCtx, META, C, X) {
    this.#getCtx = getCtx;
    this.meta = META;
    this.C = C;
    this.x = X;
    this.keys = writableKeys(C);
    this.decimalKeys = decimalKeys(C);
    this.flowKeys = [...new Set(C.filter((c) => c.field?.binding === "flowField").map((c) => c.field.key))];
    this.loadFields = extractPageLoadFields(META, C);
    const initialVars = initialVariables(META);
    const hostVars = this.ctx?.variables ?? this.ctx?.params?.variables ?? {};
    this.vars = { ...initialVars, ...hostVars };
    this.limit = META.page_type === "ListPart" ? 20 : 50;
    // Searchable columns (text-like, stored). The default is the first descriptive one (NAV searches by name
    // more often than by code); the list toolbar lets the user pick another.
    this.searchFields = C.filter((c) => c.field && c.field.binding === "column" && ["text", "email", "phone", "url", "lookup", "select"].includes(c.field.control))
      .map((c) => ({ key: c.field.key, caption: c.caption ?? c.name, pk: Boolean(c.field.is_primary_key) }))
      .filter((f, i, all) => all.findIndex((x) => x.key === f.key) === i);
    this.searchField = (this.searchFields.find((f) => !f.pk) ?? this.searchFields[0])?.key ?? "";

    if (Array.isArray(this.ctx?.deltas) && this.ctx.deltas.length) {
      this.applyDeltas(this.ctx.deltas);
    }

    $effect(() => {
      // Reload whenever the host changes record, mode, filters or parent refresh sequence.
      const c = this.ctx;
      const key = JSON.stringify([c.page, c.recordId ?? null, c.mode ?? null, c.filters ?? null, c.refreshSeq ?? 0]);
      untrack(() => this.load(key));
    });

    let lastDirty = null;
    let draftTimer = null;
    $effect(() => {
      const d = this.dirty;
      const snapshot = d && !this.design ? JSON.stringify(this.isList ? this.rowEdits : this.rec) : "";
      untrack(() => {
        if (d !== lastDirty) {
          lastDirty = d;
          this.ctx?.onDirtyChange?.(d);
        }
        if (typeof window !== "undefined" && !this.design && d) {
          const draftKey = "bos_draft:" + this.meta.name + ":" + (this.ctx?.recordId || "new");
          clearTimeout(draftTimer);
          draftTimer = setTimeout(() => {
            try {
              sessionStorage.setItem(draftKey, JSON.stringify({ savedAt: Date.now(), data: JSON.parse(snapshot) }));
            } catch {}
          }, 250);
        }
      });
      return () => clearTimeout(draftTimer);
    });
  }

  get ctx() {
    return this.#getCtx?.() ?? {};
  }
  get design() {
    return this.ctx.design !== undefined ? Boolean(this.ctx.design) : Boolean(this.meta.design);
  }
  get embedded() {
    return Boolean(this.ctx.embedded);
  }

  registerPart(part) {
    if (part) this.#parts.add(part);
  }

  unregisterPart(part) {
    this.#parts.delete(part);
  }

  /** Persist dirty embedded list parts after the parent card save, including a no-op card save. */
  async saveParts() {
    for (const part of this.#parts) {
      if (!part?.isList) continue;
      if (Object.keys(part.rowEdits || {}).length === 0) continue;
      const ok = await part.saveRows();
      if (!ok) {
        this.error = part.error || "Failed to save related records";
        this.errorTitle = part.errorTitle || "Save Failed";
        return false;
      }
    }
    return true;
  }
  get isList() {
    return LIST_TYPES.has(this.meta.page_type);
  }
  get table() {
    return this.meta.source_sql_table;
  }
  get isNew() {
    return this.mode === "create";
  }
  get dirty() {
    if (this.isList) return Object.keys(this.rowEdits).length > 0;
    if (this.mode === "create") {
      return this.#userTouched || changedKeys(this.original ?? {}, this.rec, this.keys, this.decimalKeys).length > 0;
    }
    return changedKeys(this.original, this.rec, this.keys, this.decimalKeys).length > 0;
  }

  /** True when a control (or page) declares a named server trigger. */
  #hasTrigger(list, name) {
    const want = String(name || "").toLowerCase();
    return (list ?? []).some((t) => String(typeof t === "string" ? t : t?.name || "").toLowerCase() === want);
  }
  get caption() {
    return this.meta.caption;
  }
  get dataCaption() {
    return this.isList ? "" : dataCaption(this.meta, this.rec);
  }
  get current() {
    return this.rows.find((r) => r._id === this.currentId) ?? null;
  }

  get siblingIndex() {
    return this.rec?._id ? this.siblingIds.indexOf(this.rec._id) : -1;
  }
  get hasPrevRecord() {
    return !this.isList && this.siblingIndex > 0;
  }
  get hasNextRecord() {
    return !this.isList && this.siblingIndex >= 0 && this.siblingIndex < this.siblingIds.length - 1;
  }
  get recordPositionText() {
    if (this.isList || this.siblingIndex < 0) return "";
    return `${this.siblingIndex + 1} of ${this.siblingIds.length}`;
  }
  get canNavigateRecords() {
    return !this.isList && this.siblingIds.length > 1;
  }

  async prevRecord() {
    if (!this.hasPrevRecord || this.stepping) return;
    if (this.dirty) {
      const ok = await this.save();
      if (!ok) return;
    }
    const prevId = this.siblingIds[this.siblingIndex - 1];
    if (!prevId) return;
    this.stepping = true;
    try {
      const rec = await this.#fetchRecord(prevId);
      if (rec) {
        this.#setRecord(rec);
        if (this.ctx?.onRecordChange) this.ctx.onRecordChange(rec._id ?? prevId);
      }
    } finally {
      this.stepping = false;
    }
  }

  async nextRecord() {
    if (!this.hasNextRecord || this.stepping) return;
    if (this.dirty) {
      const ok = await this.save();
      if (!ok) return;
    }
    const nextId = this.siblingIds[this.siblingIndex + 1];
    if (!nextId) return;
    this.stepping = true;
    try {
      const rec = await this.#fetchRecord(nextId);
      if (rec) {
        this.#setRecord(rec);
        if (this.ctx?.onRecordChange) this.ctx.onRecordChange(rec._id ?? nextId);
      }
    } finally {
      this.stepping = false;
    }
  }

  async jumpToIndex(index) {
    if (this.stepping || !this.siblingIds || this.siblingIds.length === 0) return;
    const clamped = Math.max(0, Math.min(index, this.siblingIds.length - 1));
    if (clamped === this.siblingIndex) return;
    if (this.dirty) {
      const ok = await this.save();
      if (!ok) return;
    }
    const targetId = this.siblingIds[clamped];
    if (!targetId) return;
    this.stepping = true;
    try {
      const rec = await this.#fetchRecord(targetId);
      if (rec) {
        this.#setRecord(rec);
        if (this.ctx?.onRecordChange) this.ctx.onRecordChange(rec._id ?? targetId);
      }
    } finally {
      this.stepping = false;
    }
  }

  /** NAV default order: the primary key. */
  get keySort() {
    return (this.meta.primary_key ?? []).map((k) => `${k}:asc`).join(",");
  }
  /** Lists edited in place (NAV Worksheet / ListPart / list without a card page). */
  get inlineEdit() {
    const t = this.meta.page_type;
    return t === "Worksheet" || t === "ListPart" || !this.meta.card_page;
  }
  get pageCount() {
    return Math.max(1, Math.ceil(this.total / this.limit));
  }

  /** Active exact/operator filters (initialized from ctx.filters, modifiable on list pages). */
  get filters() {
    return this.userFilters ?? (this.ctx.filters ?? {});
  }

  // ----------------------------------------------------
  // LOADING
  // ----------------------------------------------------

  destroy() {
    this.#loadAbort?.abort();
    this.#loadAbort = null;
  }

  async load(key = null) {
    if (key !== null && key === this.#lastLoadKey && (this.loading || this.loaded)) return;
    if (key !== null) this.#lastLoadKey = key;
    const ctxFiltersKey = JSON.stringify(this.ctx.filters ?? {});
    if (ctxFiltersKey !== this.#lastCtxFiltersKey) {
      this.#lastCtxFiltersKey = ctxFiltersKey;
      this.userFilters = null;
    }
    this.#loadAbort?.abort();
    const ac = new AbortController();
    this.#loadAbort = ac;
    const { signal } = ac;
    const seq = ++this.#loadSeq;
    this.error = "";
    this.conflict = null;
    this.fieldErrors = {};
    this.rowErrors = {};
    if (this.meta?.name && !this.design && typeof window !== "undefined") {
      api.fetchPageDeltas(this.meta.name, { signal })
        .then((res) => {
          if (signal.aborted || seq !== this.#loadSeq) return;
          if (Array.isArray(res?.deltas) && res.deltas.length) {
            this.applyDeltas(res.deltas);
          }
        })
        .catch(() => {});
    }
    if (!this.table || this.ctx.unbound || (this.meta.page_type === "StandardDialog" && !this.ctx.recordId && Object.keys(this.filters).length === 0)) {
      this.loaded = true;
      this.rec = {};
      this.original = null;
      this.mode = "view";
      await this.#openTrigger();
      return;
    }
    this.loading = true;
    try {
      if (this.isList) {
        await this.loadRows(seq, signal);
      } else {
        await this.#loadRecord(seq, signal);
      }
      if (seq === this.#loadSeq && !signal.aborted) {
        this.loaded = true;
        await this.#openTrigger();
      }
    } catch (e) {
      if (e?.name === "AbortError" || signal.aborted) return;
      if (seq === this.#loadSeq) {
        if (e?.status === 401 || e?.code === "UNAUTHENTICATED" || String(e?.message).includes("Authentication required")) {
          // Handled centrally by session guard -> signOut
          return;
        }
        this.error = e.message ?? String(e);
      }
    } finally {
      if (seq === this.#loadSeq) this.loading = false;
    }
  }

  /** NAV OnOpenPage: once per page instance, never on the designer canvas (scripts may write or navigate). */
  async #openTrigger() {
    if (this.#opened || this.design) return;
    this.#opened = true;
    if (this.#hasTrigger(this.meta.triggers, "onOpenPage")) {
      await this.runTrigger("onOpenPage", this.rec).catch((e) => this.#toastError(e));
    }
  }

  #listFilter() {
    const filter = exactFilter(this.filters);
    if (this.search && this.searchField) filter[this.searchField] = this.search;
    return filter;
  }

  async loadRows(seq = this.#loadSeq, signal = undefined) {
    const activeSignal = signal && !signal.aborted
      ? signal
      : (this.#loadAbort?.signal && !this.#loadAbort.signal.aborted ? this.#loadAbort.signal : undefined);
    const filter = this.#listFilter();
    const cached = this.embedded && this.pageNo === 1 && !this.search && Object.keys(filter).length === 0
      ? api.takePartRows(this.table)
      : null;
    if (cached) {
      if (seq !== this.#loadSeq || activeSignal?.aborted) return;
      this.rows = cached.records ?? [];
      this.total = cached.total ?? this.rows.length;
      this.rowEdits = {};
      if (!this.rows.some((r) => r._id === this.currentId)) this.currentId = this.rows[0]?._id ?? null;
      this.selected = this.selected.filter((id) => this.rows.some((r) => r._id === id));
      return;
    }
    const after = this.pageNo > 1 ? this.#pageCursors[this.pageNo - 1] : null;
    const res = await api.listRecords(this.table, { page: this.pageNo, limit: this.limit, sort: this.sort || this.keySort, filter, fields: this.loadFields, after, signal: activeSignal });
    if (seq !== this.#loadSeq || activeSignal?.aborted) return;
    this.rows = res?.records ?? [];
    this.total = res?.total ?? this.rows.length;
    const last = this.rows[this.rows.length - 1]?._id;
    if (last) this.#pageCursors[this.pageNo] = last;
    this.rowEdits = {};
    if (!this.rows.some((r) => r._id === this.currentId)) this.currentId = this.rows[0]?._id ?? null;
    this.selected = this.selected.filter((id) => this.rows.some((r) => r._id === id));
  }

  async #loadRecord(seq, signal = this.#loadAbort?.signal) {
    const ctx = this.ctx;
    if (ctx.mode === "create") {
      this.#startNew();
      return;
    }
    let record = null;
    let bundled = false;
    if (ctx.recordIds && Array.isArray(ctx.recordIds)) {
      this.siblingIds = ctx.recordIds;
    } else if (this.meta?.name && !this.design && typeof window !== "undefined") {
      try {
        const bundle = await api.fetchPageBundle(
          this.meta.name,
          {
            recordId: ctx.recordId,
            filter: exactFilter(this.filters),
            sort: this.keySort || "_id:asc",
            fields: this.loadFields,
            includeSiblings: true,
          },
          { signal }
        );
        if (seq !== this.#loadSeq || signal?.aborted) return;
        record = bundle?.record ?? null;
        if (Array.isArray(bundle?.sibling_ids)) {
          this.siblingIds = bundle.sibling_ids;
        }
        bundled = true;
      } catch (err) {
        if (err?.name === "AbortError" || signal?.aborted) throw err;
        const msg = String(err?.message || "");
        const missingBundleRoute = err?.status === 405 || (err?.status === 404 && !msg.includes("Record not found"));
        if (!missingBundleRoute) throw err;
      }
    }

    if (!bundled) {
      if (!ctx.recordIds && this.table && !this.isList && this.siblingIds.length === 0) {
        api.listRecords(this.table, {
          page: 1,
          limit: 200,
          fields: ["_id"],
          sort: this.keySort || "_id:asc",
          filter: exactFilter(this.filters),
          signal
        }).then((res) => {
          if (!signal?.aborted && res?.records) {
            this.siblingIds = res.records.map((r) => r._id);
          }
        }).catch(() => {});
      }

      if (ctx.recordId) {
        record = await api.getRecord(this.table, ctx.recordId, { fields: this.loadFields, signal });
      } else {
        // NAV semantics: a card without an explicit record shows the first record of its filter.
        const res = await api.listRecords(this.table, { page: 1, limit: 1, sort: this.keySort, filter: exactFilter(this.filters), fields: this.loadFields, signal });
        record = res?.records?.[0] ?? null;
      }
    }
    if (seq !== this.#loadSeq || signal?.aborted) return;
    if (!record) {
      if (this.meta.insert_allowed && !this.embedded) this.#startNew();
      else {
        this.rec = {};
        this.original = null;
        this.mode = "view";
      }
      return;
    }
    this.#setRecord(record);
    this.mode = ctx.mode === "view" || !this.meta.modify_allowed ? "view" : "edit";
    if (!this.design && this.#hasTrigger(this.meta.triggers, "onAfterGetRecord")) {
      await this.runTrigger("onAfterGetRecord", this.rec).catch((e) => this.#toastError(e));
    }
  }

  /** Adds FlowField values (sums, counts) to records: one query for all of them. */
  async #withFlowFields(records) {
    // FlowFields are inlined into the single SQL query server-side (D01 / L1-1)
    return records;
  }

  async #fetchRecord(id) {
    return await api.getRecord(this.table, id, { fields: this.loadFields });
  }

  #setRecord(record) {
    this.original = plain(record);
    this.rec = plain(record);
    this.fieldErrors = {};
    this.conflict = null;
  }

  #startNew() {
    const values = newRecordValues(this.C, this.filters);
    this.original = null;
    this.rec = values;
    this.mode = "create";
    this.#userTouched = false;
    this.fieldErrors = {};
    if (typeof window !== "undefined" && !this.design) {
      try {
        const cached = sessionStorage.getItem("bos_draft:" + this.meta.name + ":new");
        if (cached) {
          const parsed = JSON.parse(cached);
          if (parsed?.data && typeof parsed.data === "object") {
            Object.assign(this.rec, parsed.data);
          }
        }
      } catch {}
    }
  }

  // ----------------------------------------------------
  // FIELD STATE
  // ----------------------------------------------------

  /** Value of a field on the current record (variables live on `vars`). */
  valueOf(field, row = null) {
    if (field.binding === "variable") return this.vars[field.key];
    const key = field.key;
    const snake = field.snakeKey ?? (field.snakeKey = String(key).replace(/([a-z0-9])([A-Z])/g, "$1_$2").toLowerCase());
    if (row) {
      const edit = this.rowEdits[row._id];
      if (edit) {
        if (edit[key] !== undefined) return edit[key];
        if (edit[snake] !== undefined) return edit[snake];
      }
      return row[key] ?? row[snake];
    }
    return this.rec[key] ?? this.rec[snake];
  }


  visible(c, row = null) {
    if (this.overrides.visible[c.name] === false) return false;
    if (this.overrides.visible[c.name] === true) return true;
    if (!c.visible) return false;
    const show = this.x[c.i]?.show;
    return show ? this.evaluate(show, row) : true;
  }

  enabled(c, row = null) {
    const fn = this.x[c.i]?.enable;
    return fn ? this.evaluate(fn, row) : true;
  }

  editable(c, row = null) {
    const f = c.field;
    if (!f || this.design) return false;
    if (this.overrides.editable[c.name] !== undefined) return this.overrides.editable[c.name];
    const isNew = this.mode === "create" || row?._new;
    if (!f.editable && !(isNew && f.is_primary_key)) return false;
    if (f.binding === "variable") return this.enabled(c, row);
    if (this.isList ? (!this.meta.modify_allowed || this.ctx.mode === "view") && !row?._new : this.mode === "view") return false;
    if (f.is_primary_key && !isNew) return false;
    const fn = this.x[c.i]?.editable;
    if (fn && !this.evaluate(fn, row)) return false;
    return this.enabled(c, row);
  }

  /** Evaluates a compiled SQL scalar check constraint synchronously in the browser (0 ms). */
  evaluateClientCheck(c, value) {
    return evaluateCheckConstraintExpr(c?.field?.check_constraint, value, c?.caption || c?.name);
  }

  /** Applies declarative UI Delta JSON patches (tenant customization / user personalization) in 0 ms. */
  applyDeltas(deltasList = []) {
    this.deltas = Array.isArray(deltasList) ? deltasList : [];
    const nextVisible = { ...this.overrides.visible };
    const nextEditable = { ...this.overrides.editable };
    const nextCaption = { ...this.overrides.caption };
    const nextOrder = { ...this.overrides.order };
    const nextStyle = { ...this.overrides.style };

    for (const d of this.deltas) {
      const target = d?.field || d?.control || d?.target;
      if (!target) continue;
      switch (d.op) {
        case "hide":
          nextVisible[target] = false;
          break;
        case "show":
          nextVisible[target] = true;
          break;
        case "visible":
          nextVisible[target] = Boolean(d.value);
          break;
        case "editable":
          nextEditable[target] = Boolean(d.value);
          break;
        case "caption":
          if (typeof d.value === "string") nextCaption[target] = d.value;
          break;
        case "move":
        case "order":
          if (typeof d.order === "number" || typeof d.value === "number") {
            nextOrder[target] = d.order ?? d.value;
          }
          break;
        case "style":
          if (d.style !== undefined || d.value !== undefined) {
            nextStyle[target] = d.style ?? d.value;
          }
          break;
      }
    }
    this.overrides = {
      visible: nextVisible,
      editable: nextEditable,
      caption: nextCaption,
      order: nextOrder,
      style: nextStyle,
    };
    if (Array.isArray(this.C)) {
      for (const ctrl of this.C) {
        if (!ctrl?.name) continue;
        if (nextCaption[ctrl.name] !== undefined) ctrl.caption = nextCaption[ctrl.name];
        if (nextOrder[ctrl.name] !== undefined) ctrl.order = nextOrder[ctrl.name];
      }
    }
  }

  captionOf(c) {
    return this.overrides.caption?.[c?.name] ?? c?.caption ?? c?.name ?? "";
  }

  orderOf(c) {
    return this.overrides.order?.[c?.name] ?? c?.order;
  }

  styleResult(c, row = null) {
    if (c?.name && this.overrides.style?.[c.name] !== undefined) {
      return this.overrides.style[c.name];
    }
    const fn = this.x[c.i]?.style;
    if (!fn) return undefined;
    try {
      return fn(this.recordOf(row), this.vars);
    } catch {
      return undefined;
    }
  }

  evaluate(fn, row = null) {
    try {
      const v = fn(this.recordOf(row), this.vars);
      return v === true || (v !== false && v !== null && v !== undefined && v !== "" && v !== "false" && v !== 0);
    } catch {
      return false;
    }
  }

  /** Record a trigger sees for `row` (list rows include their unsaved edits). */
  recordOf(row = null) {
    return row ? { ...row, ...(this.rowEdits[row._id] ?? {}) } : this.rec;
  }

  /** All list/repeater rows merged with their active in-memory edits (cloned so grid edits never mutate `this.rows`). */
  effectiveRows() {
    const edits = this.rowEdits || {};
    return this.rows.map((r) => ({ ...r, ...(edits[r._id] ?? {}) }));
  }

  /**
   * Recalculates bound FlowFields on the current record using child rows in 0 ms.
   * Called when subparts / repeater lines change without waiting for an API round trip.
   */
  recalculateFlowFields(childRows, childTableOrPage = null) {
    if (!this.rec || !Array.isArray(childRows)) return;
    for (const c of this.C || []) {
      const f = c.field;
      if (f?.binding === "flowField" && (f.calculation || f.func)) {
        if (childTableOrPage) {
          const dd = f.drill_down;
          if (dd?.table && !childTableOrPage.toLowerCase().includes(dd.table.toLowerCase())) {
            continue;
          }
        }
        const nextVal = computeFlowFieldDelta(childRows, f, this.rec);
        this.rec[f.key] = nextVal;
      }
    }
  }

  /** Writes a field value locally (no server round trip; see `validate`). */
  setValue(c, value, row = null) {
    this.#userTouched = true;
    const f = c.field;
    if (f.binding === "variable") {
      this.vars[f.key] = value;
    } else if (row) {
      if (!this.rowEdits[row._id]) this.rowEdits[row._id] = {};
      this.rowEdits[row._id][f.key] = value;
      this.ctx?.onLinesChange?.(this.effectiveRows());
    } else {
      this.rec[f.key] = value;
    }
    const toRemove = [f.key, f.source, c.name].filter(Boolean);
    for (const k of toRemove) {
      if (this.fieldErrors[k] !== undefined) {
        delete this.fieldErrors[k];
      }
    }
    if (row?._id && this.rowErrors[row._id]) {
      const nextRowErrs = { ...this.rowErrors[row._id] };
      let changed = false;
      for (const k of toRemove) {
        if (nextRowErrs[k] !== undefined) {
          delete nextRowErrs[k];
          changed = true;
        }
      }
      if (nextRowErrs._row !== undefined) {
        delete nextRowErrs._row;
        changed = true;
      }
      if (changed) {
        if (Object.keys(nextRowErrs).length === 0) {
          const { [row._id]: _gone, ...rest } = this.rowErrors;
          this.rowErrors = rest;
        } else {
          this.rowErrors = { ...this.rowErrors, [row._id]: nextRowErrs };
        }
      }
    }
    // Auto-clear active page error banner and hint on user input
    if (this.error) {
      this.error = "";
      this.errorTitle = "";
      this.errorHint = "";
    }
  }

  #controlHasOnValidate(c) {
    if (this.#hasTrigger(c?.triggers, "onValidate")) return true;
    const needle = `control.${String(c?.name || "").toLowerCase()}.onvalidate`;
    return (this.meta?.triggers ?? []).some((t) => {
      const n = String(typeof t === "string" ? t : t?.name || "").toLowerCase();
      return n === needle || n.endsWith(`.${String(c?.name || "").toLowerCase()}.onvalidate`);
    });
  }

  /** Runs client-side scalar check constraints first (0 ms), then server-side `onValidate` if authored. */
  async validate(c, row = null) {
    if (this.design) return true;
    const f = c.field;
    const setRowErr = (msg) => {
      if (!row?._id) return;
      this.rowErrors = {
        ...this.rowErrors,
        [row._id]: { ...(this.rowErrors[row._id] ?? {}), [f.key]: msg }
      };
    };
    const clearRowErr = () => {
      if (!row?._id || !this.rowErrors[row._id]?.[f.key]) return;
      const next = { ...this.rowErrors[row._id] };
      delete next[f.key];
      if (Object.keys(next).length === 0) {
        const { [row._id]: _gone, ...rest } = this.rowErrors;
        this.rowErrors = rest;
      } else {
        this.rowErrors = { ...this.rowErrors, [row._id]: next };
      }
    };
    if (f?.check_constraint) {
      const val = this.valueOf(f, row);
      const clientErr = this.evaluateClientCheck(c, val);
      if (clientErr) {
        this.fieldErrors = { ...this.fieldErrors, [f.key]: clientErr, [c.name]: clientErr };
        setRowErr(clientErr);
        return false;
      }
    }
    if (!this.#controlHasOnValidate(c)) {
      clearRowErr();
      return true;
    }
    try {
      const res = await this.runTrigger(`control.${c.name}.onValidate`, this.recordOf(row));
      if (res?.record && !row) Object.assign(this.rec, res.record);
      if (res?.record && row) this.rowEdits = { ...this.rowEdits, [row._id]: { ...(this.rowEdits[row._id] ?? {}), ...res.record } };
      clearRowErr();
      return true;
    } catch (e) {
      const msg = e.message ?? String(e);
      this.fieldErrors = { ...this.fieldErrors, [f.key]: msg, [c.name]: msg };
      setRowErr(msg);
      return false;
    }
  }

  /** Run every control onValidate or client check_constraint before insert/update so Save cannot bypass blur. */
  async #validateAllControls(row = null) {
    let ok = true;
    const serverControls = [];
    for (const c of this.C || []) {
      if (!c?.field) continue;
      const hasServer = this.#controlHasOnValidate(c);
      if (c.field.check_constraint) {
        const val = this.valueOf(c.field, row);
        const clientErr = this.evaluateClientCheck(c, val);
        if (clientErr) {
          this.fieldErrors = { ...this.fieldErrors, [c.field.key]: clientErr, [c.name]: clientErr };
          if (row?._id) {
            this.rowErrors = {
              ...this.rowErrors,
              [row._id]: { ...(this.rowErrors[row._id] ?? {}), [c.field.key]: clientErr }
            };
          }
          ok = false;
          continue;
        }
      }
      if (hasServer) serverControls.push(c);
    }
    if (serverControls.length > 0) {
      const results = await Promise.all(serverControls.map((c) => this.validate(c, row)));
      if (results.some((passed) => !passed)) ok = false;
    }
    return ok;
  }

  #focusInvalidField(fieldKey) {
    if (fieldKey && typeof document !== "undefined") {
      setTimeout(() => {
        focusFieldError(document, fieldKey);
      }, 50);
    }
  }

  /** `setValue` followed by `validate` (pickers, switches, lookups: one gesture commits the value). */
  async commit(c, value, row = null) {
    this.setValue(c, value, row);
    return await this.validate(c, row);
  }

  // ----------------------------------------------------
  // SAVE / DELETE / NEW
  // ----------------------------------------------------

  async validateAll() {
    if (!this.table || this.design) return { valid: true, errorCount: 0 };
    if (this.isList) {
      const nextRowErrors = { ...this.rowErrors };
      let errorCount = 0;
      for (const [id, edits] of Object.entries(this.rowEdits || {})) {
        const baseRow = this.rows.find((r) => r._id === id);
        if (!baseRow) continue;
        const mergedRow = { ...baseRow, ...edits };
        for (const c of this.C || []) {
          if (c.field?.binding === "column" && c.field?.required && c.field?.editable !== false) {
            const v = mergedRow[c.field.key];
            if (v === null || v === undefined || v === "") {
              nextRowErrors[id] = { ...(nextRowErrors[id] ?? {}), [c.field.key]: `${c.caption || c.name} is required` };
              errorCount += 1;
            }
          }
        }
        const ok = await this.#validateAllControls(baseRow);
        if (!ok) errorCount += 1;
      }
      this.rowErrors = nextRowErrors;
      return { valid: errorCount === 0 && Object.keys(this.rowErrors).length === 0, errorCount };
    }
    const missingControls = this.C
      .filter((c) => c.field?.binding === "column" && c.field?.required && c.field?.editable !== false)
      .filter((c) => {
        const v = c.field.binding === "variable" ? this.vars?.[c.field.key] : this.rec?.[c.field.key];
        return v === null || v === undefined || v === "";
      });
    const errMap = { ...this.fieldErrors };
    for (const c of missingControls) {
      const msg = `${c.caption || c.name} is required`;
      errMap[c.field.key] = msg;
      if (c.field.source) errMap[c.field.source] = msg;
      errMap[c.name] = msg;
    }
    this.fieldErrors = errMap;
    await this.#validateAllControls();
    const errorCount = Object.keys(this.fieldErrors || {}).length;
    return { valid: missingControls.length === 0 && errorCount === 0, errorCount };
  }

  async save() {
    if (!this.table || this.design) return true;
    if (this.isList) return this.saveRows();
    const missingControls = this.C
      .filter((c) => c.field?.binding === "column" && c.field?.required && c.field?.editable !== false)
      .filter((c) => {
        const v = c.field.binding === "variable" ? this.vars?.[c.field.key] : this.rec?.[c.field.key];
        return v === null || v === undefined || v === "";
      });
    if (missingControls.length) {
      const errMap = { ...this.fieldErrors };
      for (const c of missingControls) {
        errMap[c.field.key] = `${c.caption || c.name} is required`;
        if (c.field.source) errMap[c.field.source] = `${c.caption || c.name} is required`;
        errMap[c.name] = `${c.caption || c.name} is required`;
      }
      this.fieldErrors = errMap;
      const missingNames = missingControls.map((c) => c.caption || c.name).join(", ");
      this.error = `Please fill in required fields: ${missingNames}`;
      this.errorTitle = "Required fields missing";
      const first = missingControls[0];
      this.#focusInvalidField(first.name || first.field.key);
      return false;
    }
    if (!(await this.#validateAllControls())) {
      this.error = "";
      this.#focusInvalidField(Object.keys(this.fieldErrors)[0]);
      return false;
    }
    this.saving = true;
    this.error = "";
    try {
      if (this.mode === "create") {
        const body = insertRecord(this.rec, this.keys, this.filters, this.meta?.primary_key, this.decimalKeys);
        this.#attachPassword(body);
        const res = await api.createRecord(this.table, body);
        const id = res?._id ?? res?.id;
        this.#notify(res);
        if (id) {
          const inlineRec = this.flowKeys.length === 0 && res?.data && typeof res.data === "object" && res.data._id ? res.data : null;
          this.#setRecord(inlineRec ?? (await this.#fetchRecord(id)));
          this.mode = this.meta.modify_allowed ? "edit" : "view";
          this.#userTouched = false;
          this.ctx.onRecordChange?.(id);
        }
        this.ctx.onChanged?.();
        if (typeof window !== "undefined" && (this.table === "company" || this.table === "tenant")) {
          window.__bos_shell?.refreshSystem?.({ force: true });
        }
      } else {
        const body = buildPatch(this.original, this.rec, this.keys, this.decimalKeys);
        this.#attachPassword(body);
        if (Object.keys(body).filter((k) => k !== "_system_version").length === 0) return await this.saveParts();
        const res = await api.updateRecord(this.table, this.original._id, body);
        this.#notify(res);
        const inlineRec = this.flowKeys.length === 0 && res?.data && typeof res.data === "object" && res.data._id ? res.data : null;
        this.#setRecord(inlineRec ?? (await this.#fetchRecord(this.original._id)));
        this.ctx.onChanged?.();
        if (typeof window !== "undefined" && (this.table === "company" || this.table === "tenant")) {
          window.__bos_shell?.refreshSystem?.({ force: true });
        }
        if (typeof window !== "undefined") {
          try { sessionStorage.removeItem("bos_draft:" + this.meta.name + ":" + (this.ctx?.recordId || "new")); } catch {}
        }
      }
      this.#clearPassword();
      return await this.saveParts();
    } catch (e) {
      this.#saveFailed(e);
      return false;
    } finally {
      this.saving = false;
    }
  }

  #saveFailed(e) {
    const r = classifySaveError(e);
    if (r.kind === "conflict" || r.kind === "version") {
      const keys = this.isList
        ? []
        : changedKeys(this.original ?? {}, this.rec, this.keys, this.decimalKeys);
      const yours = {};
      for (const k of keys) yours[k] = this.rec?.[k];
      this.conflict = {
        message: r.message,
        yours,
        server: null,
        keys,
      };
      void this.#hydrateConflictServer();
    } else if (r.kind === "fields") {
      const controlKeys = new Set();
      for (const c of this.meta?.controls || []) {
        const n = c.field_name || c.name;
        if (!n) continue;
        controlKeys.add(n);
        controlKeys.add(String(n).replace(/([a-z0-9])([A-Z])/g, "$1_$2").toLowerCase());
        controlKeys.add(String(n).replace(/_([a-z0-9])/g, (_, ch) => ch.toUpperCase()));
      }
      for (const k of this.keys || []) {
        controlKeys.add(k);
      }
      const mapped = {};
      const unmapped = [];
      for (const [k, v] of Object.entries(r.fields)) {
        if (controlKeys.has(k)) mapped[k] = v;
        else if (!unmapped.includes(v)) unmapped.push(v);
      }
      if (Object.keys(mapped).length) {
        this.fieldErrors = { ...this.fieldErrors, ...mapped };
        this.#focusInvalidField(Object.keys(mapped)[0]);
      }
      // Unmapped / system-column errors (e.g. _company_id) or list/worksheet pages must always surface as a banner.
      const fallbackMsg = unmapped[0] || r.message || Object.values(mapped)[0] || "Failed to save changes";
      this.error = this.isList ? fallbackMsg : (Object.keys(mapped).length && !unmapped.length ? "" : fallbackMsg);
    } else {
      this.error = r.message;
      if (
        !this.isList &&
        this.original?._id &&
        isLikelyOfflineError(e) &&
        this.dirty
      ) {
        try {
          const body = buildPatch(this.original, this.rec, this.keys, this.decimalKeys);
          enqueueOfflineSave({
            table: this.table,
            recordId: String(this.original._id),
            body,
            page: this.meta?.name,
          });
          notify.warning("Saved locally — will sync when connection returns", {
            title: "Offline queue",
          });
        } catch {
          /* ignore queue failures */
        }
      }
    }
    if (this.isList && this.error) {
      notify.error(this.error, { title: this.errorTitle || "Save Failed" });
    }
  }

  async #hydrateConflictServer() {
    if (this.isList || !this.original?._id) return;
    try {
      const server = await this.#fetchRecord(this.original._id);
      if (this.conflict && typeof this.conflict === "object") {
        this.conflict = { ...this.conflict, server: plain(server) };
      }
    } catch {
      /* keep dialog with yours-only */
    }
  }

  /** VT-ERR-01: discard local edits and load server version. */
  async resolveConflictUseServer() {
    await this.reload();
  }

  /** VT-ERR-01: keep local field values, rebase `_system_version` from server, save. */
  async resolveConflictOverwrite() {
    if (this.isList || !this.original?._id) {
      await this.reload();
      return false;
    }
    const keys =
      (typeof this.conflict === "object" && this.conflict?.keys) ||
      changedKeys(this.original ?? {}, this.rec, this.keys, this.decimalKeys);
    const mine = {};
    for (const k of keys) mine[k] = this.rec?.[k];
    let server = typeof this.conflict === "object" ? this.conflict?.server : null;
    if (!server) {
      try {
        server = await this.#fetchRecord(this.original._id);
      } catch (e) {
        this.error = String(e?.message ?? e ?? "Could not load server version");
        return false;
      }
    }
    const base = plain(server);
    this.original = base;
    this.rec = { ...base, ...mine };
    this.conflict = null;
    this.#userTouched = true;
    return await this.save();
  }

  get conflictMessage() {
    if (!this.conflict) return "";
    if (typeof this.conflict === "string") return this.conflict;
    return this.conflict.message || "This record was changed by someone else";
  }

  async saveRows() {
    this.saving = true;
    this.error = "";
    this.errorTitle = "";
    try {
      const entries = Object.entries(this.rowEdits);
      if (entries.length === 0) return true;

      // Pre-save instant validation across all edited/new rows
      const effective = this.effectiveRows();
      const nextRowErrors = { ...this.rowErrors };
      let firstValidationError = "";

      for (const [id, edits] of entries) {
        const baseRow = this.rows.find((r) => r._id === id);
        if (!baseRow) continue;
        const mergedRow = { ...baseRow, ...edits };
        // Check required fields (skip non-editable server/auto-assigned PKs)
        for (const c of this.C || []) {
          if (c.field?.binding === "column" && c.field?.required && c.field?.editable !== false) {
            const v = mergedRow[c.field.key];
            if (v === null || v === undefined || v === "") {
              const msg = `${c.caption || c.name} is required`;
              nextRowErrors[id] = { ...(nextRowErrors[id] ?? {}), [c.field.key]: msg };
              if (!firstValidationError) firstValidationError = msg;
            }
          }
        }
        // Check check_constraint and onValidate triggers
        const valid = await this.#validateAllControls(baseRow);
        if (!valid && !firstValidationError) {
          const rErrs = this.rowErrors[id] || {};
          firstValidationError = Object.values(rErrs)[0] || Object.values(this.fieldErrors)[0] || "Validation failed";
        }
      }

      // Check composite / single primary key duplicates across all effective rows
      const pkFields = (this.meta?.primary_key ?? []).filter(Boolean);
      if (pkFields.length > 0) {
        const seen = new Map();
        for (const row of effective) {
          const vals = pkFields.map((k) => row?.[k]);
          if (vals.some((v) => v === null || v === undefined || v === "")) continue;
          const sig = JSON.stringify(vals);
          if (!seen.has(sig)) seen.set(sig, []);
          seen.get(sig).push(row);
        }
        for (const [, dupRows] of seen.entries()) {
          if (dupRows.length > 1) {
            const label = pkFields.map((k) => dupRows[0][k]).join(", ");
            const msg = `Duplicate key: (${label}) already exists`;
            if (!firstValidationError) firstValidationError = msg;
            for (const dup of dupRows) {
              if (!dup._id) continue;
              const patch = { ...(nextRowErrors[dup._id] ?? {}) };
              for (const k of pkFields) patch[k] = msg;
              nextRowErrors[dup._id] = patch;
            }
          }
        }
      }

      if (firstValidationError || Object.keys(nextRowErrors).length > 0) {
        // Only block if there are actual errors in nextRowErrors or firstValidationError
        const hasAnyError = firstValidationError || Object.values(nextRowErrors).some((m) => Object.keys(m || {}).length > 0);
        if (hasAnyError) {
          this.rowErrors = nextRowErrors;
          this.errorTitle = "Validation Failed";
          this.error = firstValidationError || "Please fix validation errors before saving";
          notify.error(this.error, { title: "Validation Failed" });
          return false;
        }
      }

      // Attempt atomic batch mutation in a single transaction and round-trip
      const ops = [];
      for (const [id, edits] of entries) {
        const row = this.rows.find((r) => r._id === id);
        if (!row) continue;
        if (row._new) {
          ops.push({ op: "insert", table: this.table, data: insertRecord({ ...row, ...edits }, this.keys, this.filters, this.meta?.primary_key, this.decimalKeys) });
        } else {
          ops.push({ op: "update", table: this.table, id, data: buildPatch(row, { ...row, ...edits }, this.keys, this.decimalKeys) });
        }
      }

      if (ops.length > 0) {
        try {
          const batchRes = await api.batchMutate(ops);
          if (batchRes && batchRes.success) {
            this.rowEdits = {};
            this.rowErrors = {};
            this.ctx.onChanged?.();
            if (typeof window !== "undefined" && (this.table === "company" || this.table === "tenant")) {
              window.__bos_shell?.refreshSystem?.({ force: true });
            }
            await this.loadRows();
            return true;
          }
          if (batchRes && batchRes.success === false) {
            throw new Error(batchRes.message || batchRes.error || "Failed to save changes");
          }
        } catch (err) {
          // If batch endpoint is not supported by a legacy server (404/405), fall through to sequential save
          if (err.status !== 404 && err.status !== 405) {
            throw err;
          }
        }
      }

      // Sequential fallback
      let saved = 0;
      try {
        for (const [id, edits] of Object.entries(this.rowEdits)) {
          const row = this.rows.find((r) => r._id === id);
          let stored = null;
          if (row) {
            if (row._new) {
              const res = await api.createRecord(this.table, insertRecord({ ...row, ...edits }, this.keys, this.filters, this.meta?.primary_key, this.decimalKeys));
              stored = { ...row, ...edits, _id: res?._id ?? res?.id ?? id, _new: false };
            } else {
              await api.updateRecord(this.table, id, buildPatch(row, { ...row, ...edits }, this.keys, this.decimalKeys));
              stored = { ...row, ...edits };
            }
            saved += 1;
          }
          const { [id]: _done, ...rest } = this.rowEdits;
          this.rowEdits = rest;
          if (stored) {
            this.rows = this.rows.map((r) => (r._id === id ? stored : r));
            if (this.currentId === id) this.currentId = stored._id;
          }
        }
      } finally {
        if (saved) this.ctx.onChanged?.();
      }
      await this.loadRows();
      return true;
    } catch (e) {
      this.#saveFailed(e);
      return false;
    } finally {
      this.saving = false;
    }
  }

  /** Reloads the record discarding local changes (also resolves a concurrency conflict). */
  async reload() {
    this.#userTouched = false;
    this.rowEdits = {};
    this.rowErrors = {};
    this.fieldErrors = {};
    this.partRefreshSeq += 1;
    if (typeof window !== "undefined") {
      try {
        sessionStorage.removeItem("bos_draft:" + this.meta.name + ":" + (this.ctx?.recordId || "new"));
      } catch {}
    }
    await this.load();
  }

  async deleteCurrent(row = null) {
    if (!this.meta.delete_allowed) return;
    if (!row && this.isList && this.selected.length > 0 && (this.selected.length > 1 || !this.selected.includes(this.currentId))) {
      const selectedRows = this.rows.filter((r) => this.selected.includes(r._id) && !r._new);
      if (selectedRows.length === 1) {
        return this.deleteCurrent(selectedRows[0]);
      }
      if (selectedRows.length > 1) {
        if (!(await this.ask(`Delete ${selectedRows.length} selected ${this.meta.source_table ?? "record"} records?`))) return;
        for (const item of selectedRows) {
          try {
            await api.deleteRecord(this.table, item._id);
          } catch (e) {
            this.#toastError(e);
            await this.loadRows();
            return;
          }
        }
        notify.success(`Deleted ${selectedRows.length} records`, { title: "Deleted" });
        this.selected = [];
        this.ctx.onChanged?.();
        await this.loadRows();
        return;
      }
    }
    const target = row ?? (this.isList ? this.current : this.original);
    if (!target?._id) return;
    if (!(await this.ask(`Delete this ${this.meta.source_table ?? "record"}?`))) return;
    if (!this.isList) {
      try {
        await api.deleteRecord(this.table, target._id);
        const caption = dataCaption(this.meta, target) || this.meta.source_table || "record";
        notify.success(`Deleted ${caption}`, { title: "Deleted" });
        this.ctx.onChanged?.();
        if (typeof window !== "undefined" && (this.table === "company" || this.table === "tenant")) {
          window.__bos_shell?.refreshSystem?.({ force: true });
        }
        if (this.embedded) await this.load();
        else this.ctx.closePage?.();
      } catch (e) {
        this.#toastError(e);
      }
      return;
    }

    const snapshot = {
      rows: this.rows,
      total: this.total,
      currentId: this.currentId,
      selected: this.selected,
      rowEdits: this.rowEdits,
    };
    const nextRows = this.rows.filter((r) => r._id !== target._id);
    this.rows = nextRows;
    this.total = Math.max(0, this.total - 1);
    this.selected = this.selected.filter((id) => id !== target._id);
    if (this.rowEdits[target._id]) {
      const { [target._id]: _gone, ...rest } = this.rowEdits;
      this.rowEdits = rest;
    }
    if (this.currentId === target._id) {
      this.currentId = nextRows[0]?._id ?? null;
    }

    try {
      await api.deleteRecord(this.table, target._id);
      const caption = dataCaption(this.meta, target) || this.meta.source_table || "record";
      notify.success(`Deleted ${caption}`, { title: "Deleted" });
      this.ctx.onChanged?.();
      if (nextRows.length === 0 && this.pageNo > 1) {
        this.pageNo -= 1;
        await this.loadRows();
      } else if (this.total > nextRows.length && nextRows.length < this.limit) {
        await this.loadRows();
      }
    } catch (e) {
      this.rows = snapshot.rows;
      this.total = snapshot.total;
      this.currentId = snapshot.currentId;
      this.selected = snapshot.selected;
      this.rowEdits = snapshot.rowEdits;
      this.#toastError(e);
    }
  }

  newRecord() {
    if (!this.meta.insert_allowed) return;
    if (!this.embedded && this.isList && this.meta.card_page) {
      this.ctx.openPage?.(this.meta.card_page, { mode: "create", filters: this.filters });
      return;
    }
    if (this.isList && this.inlineEdit) {
      const id = `new-${crypto.randomUUID()}`;
      this.rows = [{ _id: id, _new: true, ...newRecordValues(this.C, this.filters) }, ...this.rows];
      this.rowEdits = { ...this.rowEdits, [id]: {} };
      this.currentId = id;
      this.ctx?.onLinesChange?.(this.effectiveRows());
      return;
    }
    if (this.isList) {
      this.ctx.openPage?.(this.meta.card_page, { mode: "create", filters: this.filters });
      return;
    }
    this.#startNew();
  }

  /** Opens the card page of a list row (NAV CardPageId). */
  openRow(row) {
    if (!row || row._new) return;
    this.currentId = row._id;
    if (this.meta.card_page) {
      this.ctx.openPage?.(this.meta.card_page, {
        recordId: row._id,
        recordIds: this.rows.map((r) => r._id),
        mode: this.meta.modify_allowed ? "edit" : "view"
      });
    }
  }

  setSort(key) {
    const [k, dir] = this.sort.split(":");
    this.sort = k === key ? (dir === "desc" ? "" : `${key}:desc`) : `${key}:asc`;
    this.pageNo = 1;
    this.loadRows().catch((e) => (this.error = e.message));
  }

  setPage(n) {
    this.pageNo = Math.min(Math.max(1, n), this.pageCount);
    this.loadRows().catch((e) => (this.error = e.message));
  }

  #searchTimer = null;

  applySearch(text, immediate = false) {
    this.search = text;
    this.pageNo = 1;
    if (this.#searchTimer) clearTimeout(this.#searchTimer);
    if (immediate) {
      this.loadRows().catch((e) => (this.error = e.message));
    } else {
      this.#searchTimer = setTimeout(() => {
        this.loadRows().catch((e) => (this.error = e.message));
      }, 250);
    }
  }

  setFilter(field, value) {
    const next = { ...this.filters };
    if (value === undefined || value === "") {
      delete next[field];
    } else {
      next[field] = value;
    }
    this.userFilters = next;
    this.pageNo = 1;
    return this.loadRows().catch((e) => (this.error = e.message));
  }

  removeFilter(field) {
    const next = { ...this.filters };
    delete next[field];
    this.userFilters = next;
    this.pageNo = 1;
    return this.loadRows().catch((e) => (this.error = e.message));
  }

  clearFilters() {
    this.userFilters = {};
    this.pageNo = 1;
    return this.loadRows().catch((e) => (this.error = e.message));
  }

  // ----------------------------------------------------
  // ACTIONS & TRIGGERS
  // ----------------------------------------------------

  /** Asks the user (rendered by PageFrame with a ConfirmDialog). */
  ask(question) {
    return new Promise((resolve) => {
      this.prompt = {
        question,
        resolve: (answer) => {
          this.prompt = null;
          resolve(answer);
        }
      };
    });
  }

  /** Runs a server-side trigger, answering `ctx.ui.confirm` questions interactively. */
  async runTrigger(ref, record) {
    if (this.design) return null;
    if (this.#triggerDepth >= 10) {
      throw new Error(`BOS Trigger Recursion Guard: Maximum trigger depth of 10 exceeded while executing '${ref}'. Check for circular dependencies in field validation or triggers.`);
    }
    this.#triggerDepth++;
    try {
      const answers = {};
      for (let round = 0; round < MAX_CONFIRM_ROUNDS; round++) {
        try {
          const res = await api.runPageTrigger(this.meta.name, ref, { record: plain(record), variables: plain(this.vars), uiAnswers: answers });
          this.#applyTriggerResult(res);
          return res;
        } catch (e) {
          const question = pendingConfirm(e);
          if (!question || question in answers) throw e;
          answers[question] = await this.ask(question);
        }
      }
      throw new Error("Too many confirmation questions");
    } finally {
      this.#triggerDepth--;
    }
  }

  async #runCodeunit(target, params) {
    const answers = {};
    for (let round = 0; round < MAX_CONFIRM_ROUNDS; round++) {
      try {
        const res = await api.runCodeunit(target, params, answers);
        this.#notify(res);
        return res;
      } catch (e) {
        const question = pendingConfirm(e);
        if (!question || question in answers) throw e;
        answers[question] = await this.ask(question);
      }
    }
    throw new Error("Too many confirmation questions");
  }

  #applyTriggerResult(res) {
    if (!res) return;
    if (res.variables && typeof res.variables === "object") this.vars = { ...this.vars, ...res.variables };
    this.#notify(res);
    for (const d of normalizeDirectives(res.directives)) {
      switch (d.type) {
        case "modal":
          this.ctx.openPage?.(d.page, { filters: d.params ?? {}, modal: true });
          break;
        case "navigate":
          if (typeof d.url === "string" && d.url.startsWith("/")) (this.ctx.navigate ?? ((u) => window.location.assign(u)))(d.url);
          break;
        case "fieldVisible":
          this.overrides = { ...this.overrides, visible: { ...this.overrides.visible, [d.field]: d.value } };
          break;
        case "fieldEditable":
          this.overrides = { ...this.overrides, editable: { ...this.overrides.editable, [d.field]: d.value } };
          break;
      }
    }
  }

  #attachPassword(body) {
    const pwd = typeof this.vars?.password === "string" ? this.vars.password.trim() : "";
    if (pwd) body.password = pwd;
  }

  #clearPassword() {
    if (this.vars && this.vars.password) this.vars = { ...this.vars, password: "" };
  }

  #notify(payload) {
    const list = Array.isArray(payload)
      ? payload
      : [...(payload?.notifications || []), ...(payload?.messages || [])];
    const seen = new Set();
    for (const m of list) {
      const sev = (m.type ?? m.severity ?? "info").toLowerCase();
      const msg = m.message ?? m.description ?? "";
      const title = m.title ?? "";
      if (!msg || seen.has(msg)) continue;
      seen.add(msg);
      if (sev === "error" || sev === "danger") {
        notify.error(msg, { title: title || "Notification", page: this });
      } else if (sev === "warning") {
        notify.warning(msg, { title: title || "Warning", page: this });
      } else if (sev === "success") {
        this.info = msg;
        this.infoTitle = title || "Success";
        notify.success(msg, { title: title || "Success" });
      } else {
        this.info = msg;
        this.infoTitle = title || "Information";
        notify.info(msg, { title: title || "Information" });
      }
    }
  }

  #toastError(e) {
    notify.error(e, { title: "Action Failed", page: this });
  }

  actionVisible(a) {
    if (!a) return true;
    if (a.visible === false || a.properties?.visible === "false") return false;
    return a.show ? this.evaluate(a.show, this.isList ? this.current : null) : true;
  }

  actionEnabled(a) {
    if (!a) return true;
    if (this.busyAction) return false;
    if (a.properties?.enabled === "false" || a.properties?.disabled === "true") return false;
    if (a.selection === "single" && this.isList && !this.current) return false;
    if (a.selection === "multiple" && this.isList && this.selected.length === 0) return false;
    return a.enable ? this.evaluate(a.enable, this.isList ? this.current : null) : true;
  }

  /** Runs a page action: confirm → script / codeunit / page navigation (actionrefs run their target). */
  async runAction(action, actions = []) {
    let a = action;
    if (a.target) a = actions.find((x) => x.name.toLowerCase() === a.target.toLowerCase()) ?? a;
    if (this.design || !this.actionEnabled(a)) return;
    const confirmMsg = a.confirm || a.properties?.confirm;
    if (confirmMsg && !(await this.ask(confirmMsg))) return;
    const row = this.isList ? this.current : null;
    const record = row ?? this.rec;
    this.busyAction = a.name;
    this.error = "";
    this.errorTitle = "";
    this.errorHint = "";
    this.warning = "";
    this.warningTitle = "";
    this.info = "";
    this.infoTitle = "";
    try {
      const codeunitTarget = a.run_codeunit || a.properties?.runCodeunit || a.properties?.codeunit;
      const openPageTarget = a.open_page || a.properties?.openPage || a.properties?.open_page;
      const runReportTarget = a.run_report || a.properties?.runReport || a.properties?.run_report || a.properties?.report;
      const hasScript = a.has_script || a.triggers?.includes("onAction") || a.triggers?.includes("onClick");

      if (!this.isList && this.dirty && this.mode !== "view" && (this.meta.modify_allowed || (this.mode === "create" && this.meta.insert_allowed)) && (hasScript || codeunitTarget)) {
        if (!(await this.save())) return;
      }
      let res = null;
      if (hasScript) {
        res = await this.runTrigger(`action.${a.name}`, record);
        if (res?.record && !this.isList) Object.assign(this.rec, res.record);
      }
      if (codeunitTarget) {
        const params = { record: plain(record), records: this.isList ? plain(this.rows.filter((r) => this.selected.includes(r._id))) : undefined };
        await this.#runCodeunit(codeunitTarget, params);
      }
      if (!hasScript && !codeunitTarget && !openPageTarget && !runReportTarget) {
        const actName = String(a.name || "").toLowerCase();
        if (actName.includes("google") || actName.includes("facebook") || actName.includes("apple") || actName.includes("social")) {
          this.info = "Single Sign-On (SSO) is not configured for this server node. Please sign in with your User ID and Password.";
          this.infoTitle = "SSO Not Configured";
          notify.info("Single Sign-On (SSO) is not configured for this server node. Please sign in with your User ID and Password.", { title: "SSO Not Configured" });
        }
      }
      const dynamicOpenPage =
        res?.return_value?.openPage ||
        res?.return_value?.open_page ||
        res?.openPage ||
        res?.open_page ||
        openPageTarget;
      if (dynamicOpenPage) {
        const values = {};
        for (const l of a.links ?? []) values[l.field] = l.value(record, this.vars);
        const openOpts = { filters: values, mode: (a.run_page_mode ?? a.properties?.runPageMode ?? "View").toLowerCase() };
        if (this.isList && Object.keys(values).length === 0 && record?._id && !record._new) {
          openOpts.recordId = record._id;
          openOpts.recordIds = this.rows.map((r) => r._id);
        }
        this.ctx.openPage?.(String(dynamicOpenPage), openOpts);
      }
      if (runReportTarget) {
        const values = {};
        for (const l of a.links ?? []) values[l.field] = l.value(record, this.vars);
        if (record && !values["No"] && record.No) {
          values["No"] = record.No;
        }
        if (this.ctx?.openReport) {
          this.ctx.openReport(runReportTarget, { filters: values, record: plain(record) });
        } else if (typeof window !== "undefined") {
          window.dispatchEvent(new CustomEvent("bos:open-report", {
            detail: { reportName: runReportTarget, filters: values, record: plain(record) }
          }));
        }
      }
      if (hasScript || codeunitTarget) {
        this.partRefreshSeq += 1;
        if (this.isList) await this.loadRows();
        else if (this.original?._id) this.#setRecord(await this.#fetchRecord(this.original._id));
      }
      if (this.ctx?.onActionComplete) {
        await this.ctx.onActionComplete(a.name, res, this);
      }
    } catch (e) {
      if (this.ctx?.onActionError) {
        await this.ctx.onActionError(a.name, e, this);
      } else {
        this.#toastError(e);
      }
    } finally {
      this.busyAction = "";
    }
  }
}

/** Entry point used by generated pages. */
export function createPage(getCtx, META, C, X) {
  return new PageController(getCtx, META, C, X);
}
