<script>
  /**
   * Worksheet — Enterprise high-speed spreadsheet grid for BOS.
   * Features:
   * - Zero-Shift in-place cell editing (flush borderless inputs, floating portal dropdowns)
   * - Semantic cell renderers (status badges, formatted localized dates, right-aligned numbers)
   * - Synchronized column & header alignment
   * - Hover header options menu (Sort, Pin, Autosize width, Excel value checklist)
   * - Top workspace toolbar (Omni-search, active filter chips, column visibility picker, CSV export)
   * - Multi-row selection checkboxes & floating bulk action bar (copy, delete, deselect)
   * - Dynamic totals footer with aggregate function switcher (Sum, Avg, Min, Max, Count)
   * - QuickEntry traversal (Enter walks quickEntry fields, wraps to new row)
   * - F8 copy above, Ctrl+D duplicate row above, Space toggle boolean
   * - 2D rectangular range selection (mouse drag / Shift+Arrows)
   * - Excel TSV Clipboard (Ctrl+C / Ctrl+V with row spillover allocation)
   * - Drag fill handle (linear numeric & date extension)
   * - Virtualized rows with top/bottom padding
   * - Multi-column sticky frozen panes (freezeCount)
   */
  import { tick, untrack } from "svelte";
  import { cn } from "$lib/utils.js";
  import { Popover } from "bits-ui";
  import {
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    ListFilter,
    Pencil,
    AlertCircle,
    Copy,
    Plus,
    Search,
    Download,
    SlidersHorizontal,
    Trash2,
    MoreVertical,
    MoreHorizontal,
    Check,
    X,
    Pin,
    PinOff,
    Maximize2,
    Rows3,
    FileSpreadsheet,
    RotateCcw,
    Keyboard,
    ExternalLink
  } from "lucide-svelte";
  import Badge from "../badge/Badge.svelte";
  import Checkbox from "../checkbox/Checkbox.svelte";
  import ContextMenu from "../context-menu/ContextMenu.svelte";
  import { Combobox } from "../combobox/index.js";
  import { listRecords } from "../page-kit/api.js";
  import { WorksheetHistory } from "./history.js";
  import FindReplaceDialog from "./FindReplaceDialog.svelte";
  import { computeDataBar, computeColorScale, evaluateCellRules } from "./conditionalFormat.js";
  import {
    NEW_ROW_KEY,
    applyColumnLayout,
    autosizeColumnWidth,
    columnAggregate,
    columnLocked,
    checkCell,
    coerceCell,
    columnTotal,
    columnsFromIr,
    compareCells,
    multiColumnCompare,
    defaultColumnWidth,
    displayCell,
    distinctColumnValues,
    draftPayload,
    duplicateKeyProblems,
    exportToCsv,
    extendFill,
    fieldProblem,
    fieldProblems,
    formatNumber,
    getStatusTone,
    hiddenSharedNote,
    inRange,
    isBadgeColumn,
    matchOption,
    moveCell,
    nextTypeQuery,
    normalizeRange,
    pageStep,
    parseTsv,
    revealColumnScroll,
    pastePlan,
    rowMatches,
    selectionStats,
    toTsv
  } from "./model.js";
  import { formatISODate } from "../date-picker/evaluator.js";

  let {
    columns: sourceColumnsRaw = [],
    rows = $bindable([]),
    rowKey = "id",
    label = "Worksheet",
    layoutKey = "",
    editable = true,
    showNewRow = true,
    freezeCount = 0,
    showFilter = true,
    showStatusBar = true,
    showTotals: showTotalsProp = false,
    showToolbar = true,
    sortable = true,
    allowFill = true,
    allowColumnReorder = true,
    allowMultiSort = true,
    allowFindReplace = true,
    allowUndoRedo = true,
    conditionalRules = {},
    primaryKeys = [],
    rowErrors = {},
    showRequiredMark = true,
    totalCount = null,
    offset = 0,
    emptyTitle = "No records",
    emptyDescription = "New rows start on the star line.",
    workDate = "",
    onCommitCell = null,
    onInsertRow = null,
    onDeleteRow = null,
    onPreviousPage = null,
    onNextPage = null,
    onActiveRow = null,
    onSelectionChange = null,
    onOpenCard = null,
    onDrillDown = null,
    selectedKey = $bindable(null),
    focusKey = $bindable(""),
    class: className = ""
  } = $props();

  // Normalize columns (supports raw BOS IR or worksheet descriptors)
  const sourceColumns = $derived(columnsFromIr(sourceColumnsRaw));

  let density = $state("standard");
  let rowHeight = $derived(density === "compact" ? 26 : density === "comfortable" ? 38 : 32);
  const gutterWidth = 56;

  let showFilterBar = $state(false);
  let showShortcuts = $state(false);
  let copyFeedback = $state(false);
  let filterRules = $state([]);

  const FILTER_OPERATORS = [
    { value: "contains", label: "contains", symbol: "∋" },
    { value: "equals", label: "= equals", symbol: "=" },
    { value: "starts_with", label: "starts with", symbol: "a*" },
    { value: "ends_with", label: "ends with", symbol: "*z" },
    { value: "greater_than", label: "> greater than", symbol: ">" },
    { value: "greater_equal", label: ">= at least", symbol: ">=" },
    { value: "less_than", label: "< less than", symbol: "<" },
    { value: "less_equal", label: "<= at most", symbol: "<=" },
    { value: "range", label: "range (min..max)", symbol: ".." },
    { value: "not_equals", label: "!= does not equal", symbol: "≠" },
    { value: "is_blank", label: "is blank", symbol: "∅" },
    { value: "is_not_blank", label: "is not blank", symbol: "∃" }
  ];

  let menuOpen = $state(false);
  let columnMenuOpen = $state("");
  let checklistSearch = $state("");
  let typeQuery = $state("");
  let selectActive = $state("");
  let typedAt = 0;
  let rootEl = $state(null);
  let scrollEl = $state(null);
  let scrollTop = $state(0);
  let viewportHeight = $state(360);
  let narrow = $state(false);
  let query = $state("");
  let filters = $state({});
  let checklistFilters = $state({});
  let aggregateModes = $state({});
  let selectedRowKeys = $state(new Set());
  let sortRules = $state([]);
  let sortKey = $derived(sortRules[0]?.key || "");
  let sortDir = $derived(sortRules[0]?.dir || "asc");
  let widths = $state({});
  let focusCol = $state(0);
  let anchorKey = $state("");
  let anchorCol = $state(0);
  let editing = $state(null);
  let draft = $state("");
  let comboSearchQuery = $state("");
  let cellError = $state("");
  let cancelEdit = false;
  let newDraft = $state({});
  let dirty = $state({});
  let fillTarget = $state(null);
  let fillListeners = null;
  let layout = $state(null);
  let issuesOnly = $state(false);
  let layoutLoaded = false;
  let isDraggingRange = $state(false);

  // Gold Standard: History, Find & Replace, Drag-and-Drop, Conditional Formatting
  const history = new WorksheetHistory(50);
  let showFindReplace = $state(false);
  let findReplaceMode = $state("find");
  let draggedColKey = $state("");
  let dropTargetColKey = $state("");
  let dropSide = $state("left");

  let storageKey = $derived(`bos.worksheet.layout.${layoutKey || label}`);
  let columns = $derived(applyColumnLayout(sourceColumns, layout));
  let pinned = $derived(Number.isInteger(layout?.freezeCount) ? layout.freezeCount : freezeCount);
  let sharedNote = $derived(hiddenSharedNote(sourceColumns, layout));
  let workNote = $derived(workDate && workDate !== formatISODate(new Date()) ? `Work date is ${workDate}. It is not today.` : "");

  let columnStats = $derived.by(() => {
    const stats = {};
    for (const col of columns) {
      if (col.editor !== "number") continue;
      let min = Infinity;
      let max = -Infinity;
      let count = 0;
      for (const r of rows) {
        const n = Number(r[col.key] ?? (col.fieldName ? r[col.fieldName] : NaN));
        if (!Number.isFinite(n)) continue;
        if (n < min) min = n;
        if (n > max) max = n;
        count += 1;
      }
      if (count > 0) {
        stats[col.key] = { min, max };
      }
    }
    return stats;
  });

  let problemByKey = $derived.by(() => {
    const map = duplicateKeyProblems(rows, sourceColumns, primaryKeys, rowKey);
    for (const row of rows) {
      const id = row?._id ?? row?.[rowKey];
      if (id == null || id === "") continue;
      const k = String(id);
      const problems = fieldProblems(row, sourceColumns);
      const seenKeys = new Set(problems.map((p) => p.key));
      const extErrs = rowErrors?.[k];
      if (extErrs && typeof extErrs === "object") {
        for (const [fKey, msg] of Object.entries(extErrs)) {
          if (!msg) continue;
          const col = sourceColumns.find((c) => c.key === fKey || c.fieldName === fKey);
          const colKey = col?.key || fKey;
          if (seenKeys.has(colKey)) continue;
          seenKeys.add(colKey);
          problems.push({ key: colKey, label: col?.label || fKey, message: String(msg) });
        }
      }
      if (problems.length) {
        const existing = map.get(k) || [];
        map.set(k, [...existing, ...problems]);
      }
    }
    return map;
  });
  let issueCount = $derived([...problemByKey.values()].reduce((total, list) => total + list.length, 0));

  let view = $derived.by(() => {
    const filtered = rows.filter((row) => {
      if (issuesOnly) {
        const id = row?._id ?? row?.[rowKey];
        if (id == null || id === "" || !problemByKey.get(String(id))?.length) return false;
      }
      return rowMatches(row, columns, filters, query, checklistFilters);
    });
    const sorted = sortRules.length > 0
      ? [...filtered].sort((a, b) => multiColumnCompare(a, b, columns, sortRules))
      : filtered;
    const entries = sorted.map((record, index) => ({
      record,
      key: identity(record, index),
      isNew: false
    }));
    if (showNewRow && editable) entries.push({ record: null, key: NEW_ROW_KEY, isNew: true });
    return entries;
  });

  let focusIndex = $derived.by(() => {
    const index = view.findIndex((entry) => entry.key === focusKey);
    return index < 0 ? 0 : index;
  });

  let range = $derived.by(() => {
    const anchor = view.findIndex((entry) => entry.key === anchorKey);
    const focus = view.findIndex((entry) => entry.key === focusKey);
    if (anchor < 0 || focus < 0) return { r1: focusIndex, r2: focusIndex, c1: focusCol, c2: focusCol };
    return normalizeRange({ row: anchor, col: anchorCol }, { row: focus, col: focusCol });
  });

  let windowed = $derived.by(() => {
    if (view.length < 48) return { start: 0, end: view.length, padTop: 0, padBottom: 0 };
    const start = Math.max(0, Math.floor(scrollTop / rowHeight) - 6);
    const count = Math.ceil(viewportHeight / rowHeight) + 12;
    const end = Math.min(view.length, start + count);
    return {
      start,
      end,
      padTop: start * rowHeight,
      padBottom: Math.max(0, (view.length - end) * rowHeight)
    };
  });

  let activeEntry = $derived(view[focusIndex] || null);

  let matrix = $derived.by(() => {
    const lines = [];
    for (let row = range.r1; row <= range.r2; row += 1) {
      const entry = view[row];
      if (!entry) continue;
      const line = [];
      for (let col = range.c1; col <= range.c2; col += 1) {
        const column = columns[col];
        if (!column) continue;
        line.push(readValue(entry, column));
      }
      lines.push(line);
    }
    return lines;
  });

  let stats = $derived(selectionStats(matrix));
  let recordTotal = $derived(totalCount == null ? rows.length : totalCount);
  let tableWidth = $derived(gutterWidth + columns.reduce((sum, column) => sum + widthOf(column), 0));
  let activeFilters = $derived(columns.filter((column) => String(filters[column.key] || "").trim()));
  let hasActiveChecklists = $derived(Object.keys(checklistFilters).some((k) => checklistFilters[k]?.length));
  let totalFilterCount = $derived(
    (query ? 1 : 0) +
    activeFilters.length +
    Object.keys(checklistFilters).filter((k) => checklistFilters[k]?.length).length
  );
  let showTotals = $derived(Boolean(showTotalsProp));


  let allRecordEntries = $derived(view.filter((e) => !e.isNew));
  let allSelected = $derived(allRecordEntries.length > 0 && allRecordEntries.every((e) => selectedRowKeys.has(e.key)));
  let someSelected = $derived(selectedRowKeys.size > 0 && !allSelected);

  $effect(() => {
    const media = window.matchMedia("(max-width: 767px)");
    const apply = () => (narrow = media.matches);
    apply();
    media.addEventListener("change", apply);
    return () => media.removeEventListener("change", apply);
  });

  $effect(() => {
    const el = scrollEl;
    if (!el) return;
    viewportHeight = el.clientHeight;
    const observer = new ResizeObserver(() => {
      viewportHeight = el.clientHeight;
    });
    observer.observe(el);
    return () => observer.disconnect();
  });

  let hasInitialFocused = false;
  $effect(() => {
    if (!view.length || !columns.length) return;
    if (!view.some((entry) => entry.key === focusKey)) {
      focusKey = view[0].key;
      anchorKey = view[0].key;
      focusCol = 0;
      anchorCol = 0;
    }
    if (!hasInitialFocused && scrollEl) {
      hasInitialFocused = true;
      tick().then(() => {
        focusGrid();
      });
    }
  });

  $effect(() => {
    const key = storageKey;
    if (layoutLoaded) return;
    layoutLoaded = true;
    try {
      const raw = localStorage.getItem(key);
      layout = raw ? JSON.parse(raw) : null;
      if (layout?.density) density = layout.density;
    } catch {
      layout = null;
    }
  });

  $effect(() => {
    const entry = view.find((item) => item.key === focusKey);
    const record = entry && !entry.isNew ? entry.record : null;
    untrack(() => onActiveRow)?.(record);
  });

  $effect(() => {
    // Track rows & external errors; when rows reload/discard cleanly with zero issues, reset transient sheet state.
    const _r = rows;
    const hasExtErrors = Object.keys(rowErrors || {}).length > 0;
    if (!hasExtErrors) {
      untrack(() => {
        if (Object.keys(dirty).length > 0) dirty = {};
        if (Object.keys(newDraft).length > 0) newDraft = {};
        if (editing && !rows.some((r) => (r._id ?? r[rowKey]) === editing.key)) editing = null;
        if (issueCount === 0 && cellError) cellError = "";
      });
    }
  });

  function rememberLayout(next) {
    layout = next;
    try {
      localStorage.setItem(storageKey, JSON.stringify(next));
    } catch {
      /* ignore storage failure */
    }
  }

  function layoutBase() {
    const order = layout?.order?.length ? [...layout.order] : sourceColumns.map((column) => column.key);
    for (const column of sourceColumns) {
      if (!order.includes(column.key)) order.push(column.key);
    }
    return {
      order,
      hidden: [...(layout?.hidden || [])],
      freezeCount: Number.isInteger(layout?.freezeCount) ? layout.freezeCount : freezeCount,
      quickEntry: { ...(layout?.quickEntry || {}) },
      density: layout?.density || density
    };
  }

  function setDensity(mode) {
    density = mode;
    const next = layoutBase();
    next.density = mode;
    rememberLayout(next);
  }

  function toggleColumn(key) {
    const column = sourceColumns.find((item) => item.key === key);
    if (!column || column.keepVisible) return;
    const next = layoutBase();
    next.hidden = next.hidden.includes(key) ? next.hidden.filter((item) => item !== key) : [...next.hidden, key];
    rememberLayout(next);
  }

  function freezeThrough(index) {
    const next = layoutBase();
    next.freezeCount = index + 1;
    rememberLayout(next);
  }

  function resetLayout() {
    layout = null;
    widths = {};
    try {
      localStorage.removeItem(storageKey);
    } catch {
      /* ignore */
    }
  }

  function identity(record, index) {
    const id = record?._id ?? record?.[rowKey];
    if (id != null && id !== "") return String(id);
    return `row-${index}`;
  }

  function readValue(entry, column) {
    if (!entry || !column) return "";
    if (entry.isNew) return newDraft[column.key] ?? newDraft[column.fieldName] ?? "";
    const record = entry.record;
    if (!record) return "";
    const value =
      record[column.key] ??
      (column.fieldName ? record[column.fieldName] : undefined) ??
      record[String(column.key || "").replace(/_([a-z])/g, (_, c) => c.toUpperCase())];
    return value == null ? "" : value;
  }

  function writeValue(entry, column, value) {
    if (entry.isNew) {
      newDraft = { ...newDraft, [column.key]: value };
      return;
    }
    entry.record[column.key] = value;
    if (column.fieldName && column.fieldName !== column.key) {
      entry.record[column.fieldName] = value;
    }
  }

  function same(left, right) {
    return String(left ?? "") === String(right ?? "");
  }

  function widthOf(column) {
    return widths[column.key] || column.width || defaultColumnWidth(column);
  }

  function columnOffset(index) {
    let offsetPx = gutterWidth;
    for (let i = 0; i < index; i += 1) offsetPx += widthOf(columns[i]);
    return offsetPx;
  }

  function frozenWidth() {
    let total = gutterWidth;
    for (let i = 0; i < Math.min(pinned, columns.length); i += 1) total += widthOf(columns[i]);
    return total;
  }

  async function focusGrid() {
    await tick();
    const cell = scrollEl?.querySelector(`[data-sheet-cell="${focusKey}:${focusCol}"]`);
    if (cell instanceof HTMLElement) cell.focus({ preventScroll: true });
    else scrollEl?.focus({ preventScroll: true });
  }

  function reveal(key = focusKey, col = focusCol) {
    const el = scrollEl;
    if (!el) return;
    const rowIndex = view.findIndex((entry) => entry.key === key);
    if (rowIndex >= 0) {
      const top = rowIndex * rowHeight;
      const bottom = top + rowHeight;
      if (top < el.scrollTop) el.scrollTop = top;
      else if (bottom > el.scrollTop + el.clientHeight - rowHeight) el.scrollTop = bottom - el.clientHeight + rowHeight;
    }
    const column = columns[col];
    if (!column) return;
    const columnLeft = columnOffset(col);
    const box = { width: widthOf(column) };
    const frozen = col < pinned ? 0 : frozenWidth();
    const next = revealColumnScroll(el.scrollLeft, el.clientWidth, columnLeft, box.width, frozen, 12);
    if (Math.abs(next - el.scrollLeft) > 0.5) el.scrollLeft = next;
  }

  function clearTypeahead() {
    typeQuery = "";
    selectActive = "";
    typedAt = 0;
  }

  function rememberType(char, fresh) {
    const now = Date.now();
    typeQuery = fresh ? String(char) : nextTypeQuery(typeQuery, String(char), now - typedAt);
    typedAt = now;
  }

  async function focusEditor(selectAll = false) {
    await tick();
    const input = document.querySelector("[data-sheet-editor] input, [data-sheet-editor] textarea, [data-sheet-editor] [role='combobox']");
    if (!input) return;
    input.focus();
    if (input instanceof HTMLInputElement || input instanceof HTMLTextAreaElement) {
      if (selectAll) input.setSelectionRange(0, input.value.length);
      else {
        const end = input.value.length;
        input.setSelectionRange?.(end, end);
      }
    }
  }

  function stepSelect(step) {
    const column = columns[editing?.col ?? focusCol];
    const options = column?.options || [];
    if (!column || !options.length) return;
    const current = selectActive || draft;
    let index = options.findIndex((option) => String(option.value) === String(current));
    if (index < 0) index = step > 0 ? -1 : 0;
    index = Math.max(0, Math.min(options.length - 1, index + step));
    selectActive = String(options[index].value);
    draft = selectActive;
  }

  function pushTyped(column, char) {
    if (column.editor === "select" || column.editor === "lookup") {
      rememberType(char, false);
      selectActive = matchOption(column.options, typeQuery);
      draft = selectActive || typeQuery;
      menuOpen = true;
      return;
    }
    draft = `${draft ?? ""}${char}`;
    typeQuery = String(draft);
    typedAt = Date.now();
    focusEditor();
  }

  function beginEdit(entry, colIndex, initial) {
    const column = columns[colIndex];
    if (!editable || !entry || !column || columnLocked(column, entry.isNew ? newDraft : entry.record) || column.editor === "checkbox") return;
    cancelEdit = false;
    if (editing?.key === entry.key && editing?.col === colIndex) {
      if (initial == null) return;
      pushTyped(column, initial);
      return;
    }
    const current = readValue(entry, column);
    const currentText = current == null ? "" : String(current);
    editing = { key: entry.key, col: colIndex, original: current ?? "" };
    focusKey = entry.key;
    focusCol = colIndex;
    cellError = "";

    if (column.editor === "lookup" || Boolean(column.lookup)) {
      draft = currentText;
      comboSearchQuery = initial != null ? String(initial) : "";
      menuOpen = true;
      return;
    }

    if (column.editor === "select") {
      draft = currentText;
      if (initial == null) {
        clearTypeahead();
        selectActive = currentText;
        menuOpen = true;
      } else {
        rememberType(initial, true);
        selectActive = matchOption(column.options, typeQuery);
        draft = selectActive || typeQuery;
        menuOpen = true;
      }
      focusEditor(true);
      return;
    }

    if (initial == null) {
      draft = currentText;
      focusEditor(true);
    } else {
      draft = String(initial);
      typeQuery = String(initial);
      typedAt = Date.now();
      focusEditor(false);
    }
  }

  function selectCell(entry, colIndex, keepAnchor = false) {
    if (!entry) return;
    focusKey = entry.key;
    focusCol = colIndex;
    if (!keepAnchor) {
      anchorKey = entry.key;
      anchorCol = colIndex;
    }
    if (editing && (editing.key !== entry.key || editing.col !== colIndex)) {
      commitActive();
    }
    reveal(entry.key, colIndex);
    focusGrid();
  }

  const lookupCache = new Map();
  async function fetchColumnLookup(col, query = "") {
    const lk = col.lookup;
    if (!lk) {
      const opts = (col.options || []).map((o) => ({
        [col.valueKey || "id"]: o.value,
        [col.labelKey || "name"]: o.label || o.value
      }));
      if (!query) return opts;
      const q = String(query).toLowerCase();
      return opts.filter((o) => String(o[col.labelKey || "name"]).toLowerCase().includes(q) || String(o[col.valueKey || "id"]).toLowerCase().includes(q));
    }
    const q = String(query ?? "").trim();
    const cacheKey = `${lk.sql_table}|${lk.sql_field}|${q.toLowerCase()}`;
    const hit = lookupCache.get(cacheKey);
    if (hit && Date.now() - hit.at < 30_000) return hit.promise;

    const promise = (async () => {
      try {
        const labelKey = col.labelKey || (lk.display_fields?.find((k) => k !== lk.sql_field) ?? lk.sql_field);
        if (!q) {
          const res = await listRecords(lk.sql_table, { limit: 50, sort: `${lk.sql_field}:asc` });
          return res?.records ?? [];
        }
        const keys = [...new Set([lk.sql_field, labelKey])];
        const results = await Promise.all(
          keys.map((k) => listRecords(lk.sql_table, { limit: 25, filter: { [k]: q } }).catch(() => null))
        );
        const seen = new Set();
        const out = [];
        for (const r of results) {
          for (const rec of r?.records ?? []) {
            const id = rec[lk.sql_field];
            if (seen.has(id)) continue;
            seen.add(id);
            out.push(rec);
          }
        }
        return out;
      } catch (err) {
        return [];
      }
    })();

    lookupCache.set(cacheKey, { at: Date.now(), promise });
    promise.catch(() => lookupCache.delete(cacheKey));
    return promise;
  }

  async function commitActive() {
    if (!editing) return;
    const currentEdit = editing;
    editing = null;
    menuOpen = false;
    clearTypeahead();
    if (cancelEdit) {
      cancelEdit = false;
      return;
    }
    const entry = view.find((item) => item.key === currentEdit.key);
    const column = columns[currentEdit.col];
    if (!entry || !column) return;
    const text = draft;
    const coerced = coerceCell(column, text, workDate);
    if (coerced.error) {
      cellError = coerced.error;
      return;
    }
    const check = checkCell(column, coerced.value, entry.isNew ? newDraft : entry.record);
    if (check) {
      cellError = check;
      return;
    }
    if (entry.isNew) {
      if (same(currentEdit.original, coerced.value) && Object.keys(newDraft).length === 0) {
        return;
      }
      writeValue(entry, column, coerced.value);
      const updatedDraft = { ...newDraft, [column.key]: coerced.value };
      if (column.fieldName && column.fieldName !== column.key) {
        updatedDraft[column.fieldName] = coerced.value;
      }
      newDraft = updatedDraft;

      const hasAnyValue = Object.values(updatedDraft).some((v) => v !== "" && v != null);
      if (!hasAnyValue) return;

      if (onInsertRow) {
        try {
          const insertedRecord = await onInsertRow(updatedDraft);
          newDraft = {};
          if (insertedRecord) {
            await tick();
            const newKey = identity(insertedRecord, rows.length - 1);
            focusKey = newKey;
            anchorKey = newKey;
          }
        } catch (error) {
          cellError = error?.message || "Failed to create new record";
          return;
        }
      } else {
        const id = `new-${crypto.randomUUID()}`;
        const newRecord = { _id: id, ...updatedDraft };
        rows = [...rows, newRecord];
        newDraft = {};
        await tick();
        const newKey = identity(newRecord, rows.length - 1);
        focusKey = newKey;
        anchorKey = newKey;
      }
      cellError = "";
      return;
    }
    if (same(currentEdit.original, coerced.value)) return;
    if (onCommitCell) {
      try {
        const result = await onCommitCell(entry.record, column.key, coerced.value, currentEdit.original);
        if (result && result.ok === false) {
          cellError = result.message || "Validation failed";
          writeValue(entry, column, coerced.value);
          dirty = { ...dirty, [entry.key]: true };
          return;
        }
      } catch (error) {
        cellError = error?.message || "This value was not saved";
        return;
      }
    }
    if (allowUndoRedo) {
      history.push({
        type: "cell",
        entryKey: entry.key,
        colKey: column.key,
        oldValue: currentEdit.original,
        newValue: coerced.value
      });
    }
    writeValue(entry, column, coerced.value);
    dirty = { ...dirty, [entry.key]: true };
    await tick();
    const rowProbs = problemByKey.get(entry.key);
    if (rowProbs?.length) {
      const colProb = rowProbs.find((p) => p.key === column.key || p.key === column.fieldName) || rowProbs[0];
      cellError = colProb?.message || "";
    } else {
      cellError = "";
    }
  }

  async function moveEntry(step, mode = "entry") {
    await commitActive();
    const openCheck = (col) => !columnLocked(col, activeEntry?.isNew ? newDraft : activeEntry?.record);
    let target = moveCell(columns, focusIndex, focusCol, view.length, step, mode, openCheck);
    if (!target) return;

    if (target.row >= view.length) {
      if (showNewRow && editable) {
        target = { row: view.length - 1, col: 0 };
      } else {
        return;
      }
    }
    const nextEntry = view[target.row];
    if (!nextEntry) return;
    focusKey = nextEntry.key;
    focusCol = target.col;
    anchorKey = nextEntry.key;
    anchorCol = target.col;
    reveal(focusKey, focusCol);
    focusGrid();
  }

  async function toggleCheck(entry, column) {
    if (!editable || !entry || !column || columnLocked(column, entry.isNew ? newDraft : entry.record)) return;
    const current = Boolean(readValue(entry, column));
    const next = !current;
    if (!entry.isNew && onCommitCell) {
      try {
        const result = await onCommitCell(entry.record, column.key, next, current);
        if (result && result.ok === false) {
          cellError = result.message || "This value was not saved";
          return;
        }
      } catch (error) {
        cellError = error?.message || "This value was not saved";
        return;
      }
    }
    if (allowUndoRedo) {
      history.push({
        type: "cell",
        entryKey: entry.key,
        colKey: column.key,
        oldValue: current,
        newValue: next
      });
    }
    writeValue(entry, column, next);
    if (!entry.isNew) dirty = { ...dirty, [entry.key]: true };
  }

  function startResize(event, column) {
    event.preventDefault();
    event.stopPropagation();
    const startX = event.clientX;
    const startW = widthOf(column);
    const move = (pointer) => {
      widths = { ...widths, [column.key]: Math.max(72, Math.round(startW + pointer.clientX - startX)) };
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  }

  function toggleSort(column, event = null) {
    if (!sortable) return;
    const isShift = allowMultiSort && Boolean(event?.shiftKey);
    const existingIdx = sortRules.findIndex((r) => r.key === column.key);

    if (isShift) {
      if (existingIdx >= 0) {
        if (sortRules[existingIdx].dir === "asc") {
          sortRules[existingIdx].dir = "desc";
          sortRules = [...sortRules];
        } else {
          sortRules = sortRules.filter((_, i) => i !== existingIdx);
        }
      } else {
        sortRules = [...sortRules, { key: column.key, dir: "asc" }];
      }
    } else {
      if (sortRules.length === 1 && sortRules[0].key === column.key) {
        if (sortRules[0].dir === "asc") {
          sortRules = [{ key: column.key, dir: "desc" }];
        } else {
          sortRules = [];
        }
      } else {
        sortRules = [{ key: column.key, dir: "asc" }];
      }
    }
  }

  function reorderColumn(fromKey, toKey, side = "left") {
    if (!allowColumnReorder || !fromKey || !toKey || fromKey === toKey) return;
    const base = layoutBase();
    let currentOrder = [...base.order];
    for (const c of sourceColumns) {
      if (!currentOrder.includes(c.key)) currentOrder.push(c.key);
    }
    const fromIdx = currentOrder.indexOf(fromKey);
    if (fromIdx < 0) return;
    currentOrder.splice(fromIdx, 1);
    let toIdx = currentOrder.indexOf(toKey);
    if (toIdx < 0) toIdx = currentOrder.length;
    else if (side === "right") toIdx += 1;
    currentOrder.splice(toIdx, 0, fromKey);
    base.order = currentOrder;
    rememberLayout(base);
  }

  function autosizeColumn(col) {
    const calculated = autosizeColumnWidth(rows, col);
    widths = { ...widths, [col.key]: calculated };
    const next = layoutBase();
    rememberLayout(next);
  }

  async function undoAction() {
    if (!allowUndoRedo || !history.canUndo) return;
    const action = history.undo();
    if (!action) return;

    if (action.type === "cell") {
      const entry = view.find((e) => e.key === action.entryKey);
      const column = columns.find((c) => c.key === action.colKey);
      if (entry && column) {
        if (onCommitCell && !entry.isNew) {
          await onCommitCell(entry.record, column.key, action.oldValue, action.newValue);
        }
        writeValue(entry, column, action.oldValue);
        dirty = { ...dirty, [entry.key]: true };
        focusKey = entry.key;
        focusCol = columns.indexOf(column);
        reveal(focusKey, focusCol);
      }
    } else if (action.type === "batch") {
      for (const ch of action.changes) {
        const entry = view.find((e) => e.key === ch.entryKey);
        const column = columns.find((c) => c.key === ch.colKey);
        if (entry && column) {
          if (onCommitCell && !entry.isNew) {
            await onCommitCell(entry.record, column.key, ch.oldValue, ch.newValue);
          }
          writeValue(entry, column, ch.oldValue);
          dirty = { ...dirty, [entry.key]: true };
        }
      }
    }
  }

  async function redoAction() {
    if (!allowUndoRedo || !history.canRedo) return;
    const action = history.redo();
    if (!action) return;

    if (action.type === "cell") {
      const entry = view.find((e) => e.key === action.entryKey);
      const column = columns.find((c) => c.key === action.colKey);
      if (entry && column) {
        if (onCommitCell && !entry.isNew) {
          await onCommitCell(entry.record, column.key, action.newValue, action.oldValue);
        }
        writeValue(entry, column, action.newValue);
        dirty = { ...dirty, [entry.key]: true };
        focusKey = entry.key;
        focusCol = columns.indexOf(column);
        reveal(focusKey, focusCol);
      }
    } else if (action.type === "batch") {
      for (const ch of action.changes) {
        const entry = view.find((e) => e.key === ch.entryKey);
        const column = columns.find((c) => c.key === ch.colKey);
        if (entry && column) {
          if (onCommitCell && !entry.isNew) {
            await onCommitCell(entry.record, column.key, ch.newValue, ch.oldValue);
          }
          writeValue(entry, column, ch.newValue);
          dirty = { ...dirty, [entry.key]: true };
        }
      }
    }
  }

  async function handleFindNavigate(match) {
    if (!match) return;
    focusKey = match.entryKey;
    focusCol = match.colIndex;
    reveal(match.entryKey, match.colIndex);
    focusGrid();
  }

  async function handleFindReplace(match, replacement) {
    if (!match || !editable) return;
    const entry = view.find((e) => e.key === match.entryKey);
    const col = columns[match.colIndex];
    if (!entry || !col || columnLocked(col, entry.record)) return;

    const oldVal = readValue(entry, col);
    if (onCommitCell && !entry.isNew) {
      await onCommitCell(entry.record, col.key, replacement, oldVal);
    }
    writeValue(entry, col, replacement);
    dirty = { ...dirty, [entry.key]: true };
    if (allowUndoRedo) {
      history.push({
        type: "cell",
        entryKey: entry.key,
        colKey: col.key,
        oldValue: oldVal,
        newValue: replacement
      });
    }
  }

  async function handleFindReplaceAll(allMatches, replacement) {
    if (!allMatches?.length || !editable) return;
    const changes = [];
    for (const match of allMatches) {
      const entry = view.find((e) => e.key === match.entryKey);
      const col = columns[match.colIndex];
      if (!entry || !col || columnLocked(col, entry.record)) continue;
      const oldVal = readValue(entry, col);
      if (onCommitCell && !entry.isNew) {
        await onCommitCell(entry.record, col.key, replacement, oldVal);
      }
      writeValue(entry, col, replacement);
      dirty = { ...dirty, [entry.key]: true };
      changes.push({ entryKey: entry.key, colKey: col.key, oldValue: oldVal, newValue: replacement });
    }
    if (allowUndoRedo && changes.length) {
      history.push({ type: "batch", changes });
    }
  }

  function toggleFilterBar() {
    showFilterBar = !showFilterBar;
    if (showFilterBar && filterRules.length === 0 && columns.length > 0) {
      addFilterRule();
    }
  }

  function addFilterRule(defaultColKey = "") {
    const usedKeys = new Set(filterRules.map((r) => r.colKey));
    const candidate = columns.find((c) => !usedKeys.has(c.key)) || columns[0];
    const colKey = defaultColKey || candidate?.key || "";
    const newId = `filter_${Date.now()}_${Math.random().toString(36).slice(2, 6)}`;
    filterRules = [
      ...filterRules,
      {
        id: newId,
        colKey,
        op: "contains",
        value: ""
      }
    ];
  }

  function removeFilterRule(id) {
    filterRules = filterRules.filter((r) => r.id !== id);
    syncFilterRulesToFilters();
  }

  function updateFilterRule(id, updates) {
    filterRules = filterRules.map((r) => (r.id === id ? { ...r, ...updates } : r));
    syncFilterRulesToFilters();
  }

  function syncFilterRulesToFilters() {
    const nextFilters = {};
    for (const rule of filterRules) {
      if (!rule.colKey) continue;
      const val = String(rule.value || "").trim();
      if (rule.op !== "is_blank" && rule.op !== "is_not_blank" && !val) continue;

      let expr = val;
      if (rule.op === "equals") expr = `=${val}`;
      else if (rule.op === "starts_with") expr = `${val}*`;
      else if (rule.op === "ends_with") expr = `*${val}`;
      else if (rule.op === "greater_than") expr = `>${val}`;
      else if (rule.op === "greater_equal") expr = `>=${val}`;
      else if (rule.op === "less_than") expr = `<${val}`;
      else if (rule.op === "less_equal") expr = `<=${val}`;
      else if (rule.op === "not_equals") expr = `<>${val}`;
      else if (rule.op === "range") expr = val;
      else if (rule.op === "is_blank") expr = "=";
      else if (rule.op === "is_not_blank") expr = "<>";
      else if (rule.op === "contains") expr = val;

      nextFilters[rule.colKey] = expr;
    }
    filters = nextFilters;
  }

  function removeColumnFilter(key) {
    filterRules = filterRules.filter((r) => r.colKey !== key);
    const next = { ...filters };
    delete next[key];
    filters = next;
  }

  function clearAllFilters() {
    filterRules = [];
    filters = {};
    checklistFilters = {};
    query = "";
  }

  function autosizeAllColumns() {
    const nextWidths = { ...widths };
    for (const col of columns) {
      nextWidths[col.key] = autosizeColumnWidth(rows, col);
    }
    widths = nextWidths;
  }

  function focusNewRow() {
    const starEntry = view.find((e) => e.isNew);
    if (!starEntry) return;
    focusKey = starEntry.key;
    anchorKey = starEntry.key;
    focusCol = 0;
    reveal(starEntry.key, 0);
    beginEdit(starEntry, 0);
  }

  function handleExportCsv() {
    const exportRows = view.map((v) => v.record).filter(Boolean);
    const csv = exportToCsv(exportRows, columns);
    const blob = new Blob([csv], { type: "text/csv;charset=utf-8;" });
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.setAttribute("href", url);
    link.setAttribute("download", `${label.toLowerCase().replace(/\s+/g, "_")}_export.csv`);
    document.body.appendChild(link);
    link.click();
    document.body.removeChild(link);
    URL.revokeObjectURL(url);
  }

  function handleExportTsv() {
    const exportRows = view.map((v) => v.record).filter(Boolean);
    const headerLine = columns.map((c) => c.label || c.key).join("\t");
    const lines = exportRows.map((r) =>
      columns.map((c) => {
        const raw = r[c.key] ?? (c.fieldName ? r[c.fieldName] : undefined);
        return displayCell(c, raw);
      }).join("\t")
    );
    const tsv = [headerLine, ...lines].join("\n");
    const blob = new Blob([tsv], { type: "text/tab-separated-values;charset=utf-8;" });
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.setAttribute("href", url);
    link.setAttribute("download", `${label.toLowerCase().replace(/\s+/g, "_")}_export.tsv`);
    document.body.appendChild(link);
    link.click();
    document.body.removeChild(link);
    URL.revokeObjectURL(url);
  }

  async function handleCopyVisible() {
    const exportRows = view.map((v) => v.record).filter(Boolean);
    const headerLine = columns.map((c) => c.label || c.key).join("\t");
    const lines = exportRows.map((r) =>
      columns.map((c) => {
        const raw = r[c.key] ?? (c.fieldName ? r[c.fieldName] : undefined);
        return displayCell(c, raw);
      }).join("\t")
    );
    const tsv = [headerLine, ...lines].join("\n");
    try {
      await navigator.clipboard.writeText(tsv);
      copyFeedback = true;
      setTimeout(() => (copyFeedback = false), 2000);
    } catch {
      /* clipboard write may fail if permissions denied */
    }
  }

  function toggleSelectAll() {
    if (allSelected) {
      selectedRowKeys = new Set();
    } else {
      selectedRowKeys = new Set(allRecordEntries.map((e) => e.key));
    }
    onSelectionChange?.(selectedRowKeys);
  }

  function toggleSelectRow(key) {
    const next = new Set(selectedRowKeys);
    if (next.has(key)) next.delete(key);
    else {
      next.add(key);
      focusKey = key;
      const entry = view.find((e) => e.key === key);
      if (entry && !entry.isNew) onActiveRow?.(entry.record);
    }
    selectedRowKeys = next;
    onSelectionChange?.(selectedRowKeys);
  }

  function clearSelection() {
    selectedRowKeys = new Set();
    onSelectionChange?.(selectedRowKeys);
  }

  async function copySelectedRows() {
    const selectedEntries = view.filter((e) => selectedRowKeys.has(e.key) && !e.isNew);
    if (!selectedEntries.length) return;
    const tsv = toTsv(
      selectedEntries.map((e) => columns.map((col) => readValue(e, col))),
      columns.map((c) => c.label)
    );
    try {
      await navigator.clipboard.writeText(tsv);
    } catch {
      /* ignore clipboard error */
    }
  }

  async function deleteSelectedRows() {
    const toDelete = view.filter((e) => selectedRowKeys.has(e.key) && !e.isNew);
    for (const entry of toDelete) {
      if (onDeleteRow) {
        try {
          await onDeleteRow(entry.record);
        } catch {
          /* ignore */
        }
      }
    }
    if (!onDeleteRow) {
      const keysToDelete = new Set(selectedRowKeys);
      rows = rows.filter((r) => !keysToDelete.has(identity(r, -1)));
    }
    selectedRowKeys = new Set();
    onSelectionChange?.(selectedRowKeys);
  }

  function stopFill() {
    fillListeners?.();
    fillListeners = null;
    fillTarget = null;
  }

  function startFill(event) {
    event.preventDefault();
    event.stopPropagation();
    fillTarget = range.r2;
    const move = (pointer) => {
      const hit = document.elementFromPoint(pointer.clientX, pointer.clientY);
      const row = hit?.closest?.("[data-sheet-row]");
      if (row) fillTarget = Number(row.dataset.sheetRow);
    };
    const up = async () => {
      const target = fillTarget;
      stopFill();
      if (target == null || target <= range.r2) return;
      const extra = target - range.r2;
      const touchedKeys = new Set();
      const batchChanges = [];
      let firstFillErr = "";
      for (let col = range.c1; col <= range.c2; col += 1) {
        const column = columns[col];
        if (!column || column.editable === false) continue;
        const source = [];
        for (let row = range.r1; row <= range.r2; row += 1) source.push(readValue(view[row], column));
        const filled = extendFill(source, extra);
        for (let index = 0; index < filled.length; index += 1) {
          const entry = view[range.r2 + 1 + index];
          if (!entry || entry.isNew || columnLocked(column, entry.record)) continue;
          const original = readValue(entry, column);
          const coerced = coerceCell(column, filled[index], workDate);
          if (coerced.error) {
            if (!firstFillErr) firstFillErr = coerced.error;
            continue;
          }
          if (same(original, coerced.value)) continue;
          if (onCommitCell) {
            try {
              const result = await onCommitCell(entry.record, column.key, coerced.value, original);
              if (result && result.ok === false && !firstFillErr) {
                firstFillErr = result.message || "Validation failed";
              }
            } catch (error) {
              if (!firstFillErr) firstFillErr = error?.message || "This value was not saved";
            }
          }
          writeValue(entry, column, coerced.value);
          dirty = { ...dirty, [entry.key]: true };
          touchedKeys.add(entry.key);
          batchChanges.push({ rowKey: entry.key, colKey: column.key, oldValue: original, newValue: coerced.value });
        }
      }
      if (batchChanges.length > 0 && allowUndoRedo) {
        history.push({ type: "batch", changes: batchChanges });
      }
      await tick();
      if (!firstFillErr) {
        for (const k of touchedKeys) {
          const probs = problemByKey.get(k);
          if (probs?.length) {
            firstFillErr = probs[0].message;
            break;
          }
        }
      }
      cellError = firstFillErr || "";
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    fillListeners = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
  }

  async function copyCellAbove() {
    if (!editable || focusIndex <= 0) return;
    const entry = view[focusIndex];
    const above = view[focusIndex - 1];
    const column = columns[focusCol];
    if (!entry || !above || !column || column.editable === false || columnLocked(column, entry.isNew ? newDraft : entry.record)) return;
    const aboveVal = readValue(above, column);
    const original = readValue(entry, column);
    if (same(original, aboveVal)) return;
    if (!entry.isNew && onCommitCell) {
      try {
        const result = await onCommitCell(entry.record, column.key, aboveVal, original);
        if (result && result.ok === false) {
          cellError = result.message || "Validation failed";
          writeValue(entry, column, aboveVal);
          dirty = { ...dirty, [entry.key]: true };
          return;
        }
      } catch (error) {
        cellError = error?.message || "This value was not saved";
        return;
      }
    }
    if (allowUndoRedo && !entry.isNew) {
      history.push({ type: "cell", entryKey: entry.key, colKey: column.key, oldValue: original, newValue: aboveVal });
    }
    writeValue(entry, column, aboveVal);
    if (!entry.isNew) dirty = { ...dirty, [entry.key]: true };
  }

  async function duplicateRow() {
    if (!editable || !view.length) return;
    const entry = view[focusIndex];
    if (!entry) return;
    const sourceEntry = entry.isNew ? (focusIndex > 0 ? view[focusIndex - 1] : null) : entry;
    if (!sourceEntry || sourceEntry.isNew) return;
    const copyData = {};
    for (const col of sourceColumns) {
      if (col.editable === false) continue;
      const val = readValue(sourceEntry, col);
      if (val !== undefined && val !== null && val !== "") {
        copyData[col.key] = val;
      }
    }
    if (entry.isNew) {
      newDraft = { ...newDraft, ...copyData };
      return;
    }
    if (onInsertRow) {
      try {
        const created = await onInsertRow(copyData);
        if (created) {
          await tick();
          const newKey = identity(created, rows.length - 1);
          focusKey = newKey;
          anchorKey = newKey;
          reveal(newKey, focusCol);
          await focusGrid();
        }
      } catch (error) {
        cellError = error?.message || "Failed to duplicate row";
      }
    } else {
      const id = `new-${crypto.randomUUID()}`;
      const newRecord = { _id: id, ...copyData };
      rows = [...rows, newRecord];
      await tick();
      const newKey = identity(newRecord, rows.length - 1);
      focusKey = newKey;
      anchorKey = newKey;
      reveal(newKey, focusCol);
      await focusGrid();
    }
  }

  async function pasteFromClipboard() {
    if (!editable || !navigator.clipboard?.readText) return;
    let text = "";
    try {
      text = await navigator.clipboard.readText();
    } catch {
      return;
    }
    if (!text) return;
    const plan = pastePlan(view, columns, focusIndex, focusCol, text);
    if (!plan?.length) return;
    const batchChanges = [];
    let firstErr = "";
    for (const item of plan) {
      const entry = view[item.row];
      const column = columns[item.col];
      if (!entry || entry.isNew || !column || column.editable === false || columnLocked(column, entry.record)) continue;
      const original = readValue(entry, column);
      const coerced = coerceCell(column, item.value, workDate);
      if (coerced.error) {
        if (!firstErr) firstErr = coerced.error;
        continue;
      }
      if (same(original, coerced.value)) continue;
      if (onCommitCell) {
        try {
          const result = await onCommitCell(entry.record, column.key, coerced.value, original);
          if (result && result.ok === false && !firstErr) {
            firstErr = result.message || "Validation failed";
          }
        } catch (error) {
          if (!firstErr) firstErr = error?.message || "This value was not saved";
        }
      }
      writeValue(entry, column, coerced.value);
      dirty = { ...dirty, [entry.key]: true };
      batchChanges.push({ rowKey: entry.key, colKey: column.key, oldValue: original, newValue: coerced.value });
    }
    if (batchChanges.length > 0 && allowUndoRedo) {
      history.push({ type: "batch", changes: batchChanges });
    }
    if (firstErr) cellError = firstErr;
  }

  function onWindowKeydown(event) {
    if (!rootEl || rootEl.closest("[inert], .hidden") || rootEl.getClientRects().length === 0) return;
    const active = document.activeElement;
    if (active && active !== document.body && !rootEl.contains(active) && active.closest('[role="dialog"], dialog')) {
      return;
    }
    const key = event.key;
    const mod = event.ctrlKey || event.metaKey;

    // Escape closes any open Worksheet dialog/overlay regardless of focus location
    if (key === "Escape") {
      if (showShortcuts) {
        event.preventDefault();
        event.stopPropagation();
        showShortcuts = false;
        focusGrid();
        return;
      }
      if (showFindReplace) {
        event.preventDefault();
        event.stopPropagation();
        showFindReplace = false;
        focusGrid();
        return;
      }
      if (columnMenuOpen) {
        event.preventDefault();
        event.stopPropagation();
        columnMenuOpen = "";
        focusGrid();
        return;
      }
      return;
    }

    // Intercept browser-consumed shortcuts (Chrome: Ctrl+D Bookmark, Ctrl+F Find, Ctrl+H History, Ctrl+G Find Next, F1 Help, F3/Shift+F3 Find)
    if (mod && key.toLowerCase() === "d") {
      event.preventDefault();
      event.stopPropagation();
      duplicateRow();
      return;
    }
    if (mod && key.toLowerCase() === "f") {
      event.preventDefault();
      event.stopPropagation();
      if (allowFindReplace) {
        showFindReplace = true;
        findReplaceMode = "find";
      }
      return;
    }
    if (mod && key.toLowerCase() === "h") {
      event.preventDefault();
      event.stopPropagation();
      if (allowFindReplace) {
        showFindReplace = true;
        findReplaceMode = "replace";
      }
      return;
    }
    if (mod && key.toLowerCase() === "g") {
      event.preventDefault();
      event.stopPropagation();
      if (allowFindReplace) {
        showFindReplace = true;
        findReplaceMode = "find";
      }
      return;
    }
    if (key === "F1") {
      event.preventDefault();
      event.stopPropagation();
      showShortcuts = true;
      return;
    }
    if (key === "F3") {
      event.preventDefault();
      event.stopPropagation();
      if (event.shiftKey) {
        toggleFilterBar();
      } else {
        const searchInput = rootEl.querySelector('input[placeholder*="Search records"]');
        if (searchInput instanceof HTMLInputElement) searchInput.focus();
      }
      return;
    }
  }

  $effect(() => {
    window.addEventListener("keydown", onWindowKeydown, { capture: true });
    return () => window.removeEventListener("keydown", onWindowKeydown, { capture: true });
  });

  function onGridKeydown(event) {
    const field = event.target?.closest?.("input, textarea, select, [data-sheet-editor]");
    if (field) return;
    if (!view.length || !columns.length) return;
    const key = event.key;

    if (event.shiftKey && key === "F3") {
      event.preventDefault();
      toggleFilterBar();
      return;
    } else if (!event.shiftKey && key === "F3") {
      event.preventDefault();
      const searchInput = rootEl?.querySelector('input[placeholder*="Search records"]');
      if (searchInput instanceof HTMLInputElement) searchInput.focus();
      return;
    } else if (key === "F1" || (key === "?" && !event.ctrlKey && !event.altKey && !event.metaKey)) {
      event.preventDefault();
      showShortcuts = true;
    } else if (event.altKey && event.ctrlKey && key === "ArrowDown") {
      event.preventDefault();
      const entry = view[focusIndex];
      if (entry && !entry.isNew && onOpenCard) onOpenCard(entry.record, columns[focusCol]);
    } else if (key === "ArrowUp") {
      event.preventDefault();
      const nextRow = Math.max(0, focusIndex - 1);
      selectCell(view[nextRow], focusCol, event.shiftKey);
    } else if (key === "ArrowDown") {
      event.preventDefault();
      const nextRow = Math.min(view.length - 1, focusIndex + 1);
      selectCell(view[nextRow], focusCol, event.shiftKey);
    } else if (key === "ArrowLeft") {
      event.preventDefault();
      const nextCol = Math.max(0, focusCol - 1);
      selectCell(view[focusIndex], nextCol, event.shiftKey);
    } else if (key === "ArrowRight") {
      event.preventDefault();
      const nextCol = Math.min(columns.length - 1, focusCol + 1);
      selectCell(view[focusIndex], nextCol, event.shiftKey);
    } else if (key === "Enter") {
      event.preventDefault();
      const entry = view[focusIndex];
      if (entry) beginEdit(entry, focusCol);
    } else if (key === "F2") {
      event.preventDefault();
      const entry = view[focusIndex];
      if (entry) beginEdit(entry, focusCol);
    } else if (key === "F4" || (event.altKey && key === "ArrowDown")) {
      event.preventDefault();
      const entry = view[focusIndex];
      const col = columns[focusCol];
      if (entry && col && (col.editor === "lookup" || Boolean(col.lookup) || col.editor === "select")) {
        beginEdit(entry, focusCol);
        menuOpen = true;
      }
    } else if (key === "Tab") {
      event.preventDefault();
      moveEntry(event.shiftKey ? -1 : 1, "any");
    } else if (key === " " && columns[focusCol]?.editor === "checkbox") {
      event.preventDefault();
      const entry = view[focusIndex];
      if (entry) toggleCheck(entry, columns[focusCol]);
    } else if ((event.ctrlKey || event.metaKey) && key.toLowerCase() === "z") {
      event.preventDefault();
      if (event.shiftKey) redoAction();
      else undoAction();
    } else if ((event.ctrlKey || event.metaKey) && key.toLowerCase() === "y") {
      event.preventDefault();
      redoAction();
    } else if ((event.ctrlKey || event.metaKey) && key.toLowerCase() === "f") {
      event.preventDefault();
      showFindReplace = true;
      findReplaceMode = "find";
    } else if ((event.ctrlKey || event.metaKey) && key.toLowerCase() === "h") {
      event.preventDefault();
      showFindReplace = true;
      findReplaceMode = "replace";
    } else if (key === "F8") {
      event.preventDefault();
      copyCellAbove();
    } else if ((event.ctrlKey || event.metaKey) && key.toLowerCase() === "d") {
      event.preventDefault();
      event.stopPropagation();
      duplicateRow();
    } else if ((event.ctrlKey || event.metaKey) && key.toLowerCase() === "v") {
      event.preventDefault();
      pasteFromClipboard();
    } else if ((event.ctrlKey || event.metaKey) && key.toLowerCase() === "c") {
      event.preventDefault();
      const tsv = toTsv(matrix);
      navigator.clipboard?.writeText?.(tsv);
    } else if (!event.ctrlKey && !event.altKey && !event.metaKey && key.length === 1) {
      const entry = view[focusIndex];
      if (entry && !columnLocked(columns[focusCol], entry.isNew ? newDraft : entry.record)) {
        event.preventDefault();
        beginEdit(entry, focusCol, key);
      }
    }
  }

  function onEditorKey(event) {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      if (menuOpen) {
        menuOpen = false;
        return;
      }
      cancelEdit = true;
      editing = null;
      menuOpen = false;
      clearTypeahead();
      cellError = "";
      focusGrid();
    } else if ((event.key === "ArrowDown" || event.key === "ArrowUp") && menuOpen && (columns[editing?.col]?.editor === "select" || columns[editing?.col]?.editor === "lookup")) {
      event.preventDefault();
      event.stopPropagation();
      stepSelect(event.key === "ArrowDown" ? 1 : -1);
    } else if (event.key === "Enter") {
      event.preventDefault();
      event.stopPropagation();
      moveEntry(event.shiftKey ? -1 : 1, "entry");
    } else if (event.key === "Tab") {
      event.preventDefault();
      event.stopPropagation();
      moveEntry(event.shiftKey ? -1 : 1, "any");
    }
  }
</script>

<div bind:this={rootEl} class={cn("relative flex h-full min-h-0 w-full flex-col overflow-hidden rounded-lg border border-slate-200 bg-white text-xs dark:border-slate-800 dark:bg-slate-950", className)}>
  <!-- Top Workspace Toolbar -->
  {#if showToolbar}
    <div class="flex items-center justify-between gap-3 border-b border-slate-200/80 bg-slate-50/70 px-3 py-1.5 dark:border-slate-800 dark:bg-slate-900/50">
      <!-- Left: Omni-Search Bar & Optional Issue Filter -->
      <div class="flex items-center gap-2">
        <div class="relative w-64 sm:w-72" data-bos-search>
          <Search class="absolute left-2.5 top-1/2 -translate-y-1/2 size-3.5 text-slate-400" />
          <input
            type="text"
            bind:value={query}
            placeholder="Search records across all fields..."
            class="h-7.5 w-full rounded-md border border-slate-200 bg-white pl-8 pr-7 text-xs shadow-2xs outline-none focus:border-indigo-500 focus:ring-1 focus:ring-indigo-500 dark:border-slate-700 dark:bg-slate-950 dark:text-slate-200 placeholder:text-slate-400 transition"
          />
          {#if query}
            <button
              type="button"
              class="absolute right-2 top-1/2 -translate-y-1/2 text-slate-400 hover:text-slate-600 dark:hover:text-slate-200 cursor-pointer"
              onclick={() => (query = "")}
              title="Clear search"
            >
              <X class="size-3.5" />
            </button>
          {/if}
        </div>

        {#if issueCount > 0}
          <button
            type="button"
            class={cn(
              "flex items-center gap-1 rounded-md px-2 py-1 text-xs font-medium transition cursor-pointer",
              issuesOnly
                ? "bg-rose-600 text-white shadow-xs"
                : "bg-rose-50 text-rose-700 hover:bg-rose-100 dark:bg-rose-950/60 dark:text-rose-300 dark:hover:bg-rose-900/60 border border-rose-200 dark:border-rose-900"
            )}
            onclick={() => (issuesOnly = !issuesOnly)}
            title="Filter rows with issues"
          >
            <AlertCircle class="size-3" />
            <span>{issueCount} {issueCount === 1 ? "issue" : "issues"}</span>
          </button>
        {/if}
      </div>

      <!-- Right: Professional Toolset (Filter, Density, Columns, Tools Menu) -->
      <div class="flex items-center gap-1.5">
      <!-- Filter Button -->
      <button
        type="button"
        class={cn(
          "flex items-center gap-1.5 rounded-md border px-2.5 py-1 text-xs font-medium transition cursor-pointer",
          showFilterBar || totalFilterCount > 0
            ? "border-indigo-300 bg-indigo-50/80 text-indigo-700 dark:border-indigo-800 dark:bg-indigo-950/60 dark:text-indigo-300"
            : "border-slate-200 bg-white text-slate-700 shadow-xs hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-900 dark:text-slate-300 dark:hover:bg-slate-800"
        )}
        onclick={toggleFilterBar}
        title="Toggle filter pane (Shift+F3)"
      >
        <ListFilter class="size-3.5" />
        <span>Filter</span>
        {#if totalFilterCount > 0}
          <span class="ml-0.5 rounded-full bg-indigo-600 px-1.5 py-0.2 text-[10px] font-bold text-white leading-none">
            {totalFilterCount}
          </span>
        {/if}
      </button>

      <!-- Columns Visibility Popover -->
      <Popover.Root>
        <Popover.Trigger
          type="button"
          class="flex items-center gap-1.5 rounded-md border border-slate-200 bg-white px-2.5 py-1 text-xs font-medium text-slate-700 shadow-xs hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-900 dark:text-slate-300 dark:hover:bg-slate-800 cursor-pointer"
        >
          <SlidersHorizontal class="size-3.5 text-slate-500" />
          <span>Columns</span>
        </Popover.Trigger>
        <Popover.Portal>
          <Popover.Content
            class="z-50 w-56 rounded-lg border border-slate-200 bg-white p-2 shadow-xl dark:border-slate-800 dark:bg-slate-900 text-xs"
            sideOffset={4}
            align="end"
          >
            <div class="mb-2 flex items-center justify-between font-semibold text-slate-700 dark:text-slate-200">
              <span>Visible Columns</span>
              <button
                type="button"
                class="text-[11px] text-indigo-600 hover:underline dark:text-indigo-400 cursor-pointer"
                onclick={resetLayout}
              >
                Reset
              </button>
            </div>
            <div class="max-h-60 overflow-y-auto space-y-1">
              {#each sourceColumns as col (col.key)}
                {@const isHidden = layout?.hidden?.includes(col.key)}
                <label class="flex items-center gap-2 rounded px-1.5 py-1 hover:bg-slate-100 dark:hover:bg-slate-800 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={!isHidden}
                    disabled={col.keepVisible}
                    class="rounded text-indigo-600 focus:ring-0"
                    onchange={() => toggleColumn(col.key)}
                  />
                  <span class={cn("truncate", col.keepVisible && "text-slate-400")}>{col.label}</span>
                </label>
              {/each}
            </div>
          </Popover.Content>
        </Popover.Portal>
      </Popover.Root>

      <!-- Tools & Actions Popover (MoreHorizontal) -->
      <Popover.Root>
        <Popover.Trigger
          type="button"
          class="flex items-center justify-center rounded-md border border-slate-200 bg-white p-1 text-slate-700 shadow-xs hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-900 dark:text-slate-300 dark:hover:bg-slate-800 cursor-pointer size-7"
          title="Tools and options"
          aria-label="Worksheet tools"
        >
          <MoreHorizontal class="size-4 text-slate-500" />
        </Popover.Trigger>
        <Popover.Portal>
          <Popover.Content
            class="z-50 w-52 rounded-lg border border-slate-200 bg-white p-1.5 shadow-xl dark:border-slate-800 dark:bg-slate-900 text-xs"
            sideOffset={4}
            align="end"
          >
            <div class="px-2 py-1 font-semibold text-slate-500 text-[10px] uppercase tracking-wider">
              Data & Export
            </div>
            <button
              type="button"
              class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-slate-700 hover:bg-slate-100 dark:text-slate-200 dark:hover:bg-slate-800 cursor-pointer"
              onclick={handleExportCsv}
            >
              <Download class="size-3.5 text-slate-500" />
              <span>Export as CSV (.csv)</span>
            </button>
            <button
              type="button"
              class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-slate-700 hover:bg-slate-100 dark:text-slate-200 dark:hover:bg-slate-800 cursor-pointer"
              onclick={handleExportTsv}
            >
              <FileSpreadsheet class="size-3.5 text-slate-500" />
              <span>Export as TSV (.tsv)</span>
            </button>
            <button
              type="button"
              class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-slate-700 hover:bg-slate-100 dark:text-slate-200 dark:hover:bg-slate-800 cursor-pointer"
              onclick={handleCopyVisible}
            >
              <Copy class="size-3.5 text-slate-500" />
              <span>{copyFeedback ? "Copied to clipboard!" : "Copy visible records"}</span>
            </button>

            <div class="my-1 h-px bg-slate-200 dark:bg-slate-800"></div>

            <div class="px-2 py-1 font-semibold text-slate-500 text-[10px] uppercase tracking-wider">
              Search & History
            </div>
            <button
              type="button"
              class="flex w-full items-center justify-between rounded px-2 py-1.5 text-left text-slate-700 hover:bg-slate-100 dark:text-slate-200 dark:hover:bg-slate-800 cursor-pointer"
              onclick={() => { showFindReplace = true; findReplaceMode = "find"; }}
            >
              <div class="flex items-center gap-2">
                <Search class="size-3.5 text-slate-500" />
                <span>Find & Replace</span>
              </div>
              <kbd class="font-mono text-[9px] text-slate-400">Ctrl+F</kbd>
            </button>
            {#if allowUndoRedo}
              <button
                type="button"
                class="flex w-full items-center justify-between rounded px-2 py-1.5 text-left text-slate-700 hover:bg-slate-100 dark:text-slate-200 dark:hover:bg-slate-800 cursor-pointer disabled:opacity-40"
                disabled={!history.canUndo}
                onclick={undoAction}
              >
                <span>Undo</span>
                <kbd class="font-mono text-[9px] text-slate-400">Ctrl+Z</kbd>
              </button>
              <button
                type="button"
                class="flex w-full items-center justify-between rounded px-2 py-1.5 text-left text-slate-700 hover:bg-slate-100 dark:text-slate-200 dark:hover:bg-slate-800 cursor-pointer disabled:opacity-40"
                disabled={!history.canRedo}
                onclick={redoAction}
              >
                <span>Redo</span>
                <kbd class="font-mono text-[9px] text-slate-400">Ctrl+Y</kbd>
              </button>
            {/if}

            <div class="my-1 h-px bg-slate-200 dark:bg-slate-800"></div>

            <div class="px-2 py-1 font-semibold text-slate-500 text-[10px] uppercase tracking-wider">
              Grid View
            </div>
            <button
              type="button"
              class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-slate-700 hover:bg-slate-100 dark:text-slate-200 dark:hover:bg-slate-800 cursor-pointer"
              onclick={autosizeAllColumns}
            >
              <Maximize2 class="size-3.5 text-slate-500" />
              <span>Autosize all columns</span>
            </button>
            <button
              type="button"
              class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-slate-700 hover:bg-slate-100 dark:text-slate-200 dark:hover:bg-slate-800 cursor-pointer"
              onclick={resetLayout}
            >
              <RotateCcw class="size-3.5 text-slate-500" />
              <span>Reset column layout</span>
            </button>

            <div class="my-1 h-px bg-slate-200 dark:bg-slate-800"></div>

            <div class="px-2 py-1 font-semibold text-slate-500 text-[10px] uppercase tracking-wider">
              Row Density
            </div>
            {#each [
              { id: "compact", label: "Compact (26px)" },
              { id: "standard", label: "Standard (32px)" },
              { id: "comfortable", label: "Comfortable (38px)" }
            ] as opt}
              <button
                type="button"
                class={cn(
                  "flex w-full items-center justify-between rounded px-2 py-1.5 text-left text-xs transition cursor-pointer",
                  density === opt.id
                    ? "bg-indigo-50 font-medium text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300"
                    : "hover:bg-slate-100 text-slate-700 dark:hover:bg-slate-800 dark:text-slate-200"
                )}
                onclick={() => setDensity(opt.id)}
              >
                <span>{opt.label}</span>
                {#if density === opt.id}
                  <Check class="size-3 text-indigo-600 dark:text-indigo-400" />
                {/if}
              </button>
            {/each}

            <div class="my-1 h-px bg-slate-200 dark:bg-slate-800"></div>

            <button
              type="button"
              class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-slate-700 hover:bg-slate-100 dark:text-slate-200 dark:hover:bg-slate-800 cursor-pointer"
              onclick={() => (showShortcuts = true)}
            >
              <Keyboard class="size-3.5 text-slate-500" />
              <span>Keyboard shortcuts (F1)</span>
            </button>
          </Popover.Content>
        </Popover.Portal>
      </Popover.Root>
    </div>
  </div>
  {/if}

  <!-- Collapsible MS Dynamics NAV / Business Central Multi-Column Filter Pane -->
  {#if showFilterBar}
    <div class="border-b border-slate-200 bg-slate-50/95 px-3 py-2.5 dark:border-slate-800 dark:bg-slate-900/90 shadow-xs transition-all">
      <div class="flex items-center justify-between pb-2 mb-2 border-b border-slate-200/80 dark:border-slate-800">
        <div class="flex items-center gap-2">
          <ListFilter class="size-4 text-indigo-600 dark:text-indigo-400" />
          <span class="font-semibold text-xs text-slate-800 dark:text-slate-200">
            Filter List By
          </span>
          {#if filterRules.length > 0}
            <span class="rounded-full bg-indigo-100 px-2 py-0.2 text-[10px] font-bold text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300">
              {filterRules.length} {filterRules.length === 1 ? "rule" : "rules"}
            </span>
          {/if}
        </div>

        <div class="flex items-center gap-2">
          <button
            type="button"
            class="flex items-center gap-1 rounded-md bg-indigo-50 px-2.5 py-1 text-xs font-semibold text-indigo-600 hover:bg-indigo-100 dark:bg-indigo-950/60 dark:text-indigo-400 dark:hover:bg-indigo-900 cursor-pointer transition"
            onclick={() => addFilterRule()}
          >
            <Plus class="size-3.5" />
            <span>Add filter</span>
          </button>

          {#if filterRules.length > 0 || totalFilterCount > 0}
            <button
              type="button"
              class="flex items-center gap-1 rounded-md px-2 py-1 text-xs text-slate-500 hover:text-rose-600 hover:bg-slate-100 dark:hover:bg-slate-800 cursor-pointer transition"
              onclick={clearAllFilters}
              title="Reset all filters"
            >
              <RotateCcw class="size-3.5" />
              <span>Reset filters</span>
            </button>
          {/if}

          <button
            type="button"
            class="rounded p-1 text-slate-400 hover:text-slate-600 dark:hover:text-slate-200 cursor-pointer"
            onclick={() => (showFilterBar = false)}
            title="Close filter pane (Shift+F3)"
          >
            <X class="size-4" />
          </button>
        </div>
      </div>

      <!-- Active Filter Rules List -->
      {#if filterRules.length === 0}
        <div class="flex items-center justify-between py-2 text-xs text-slate-500">
          <span>No active column filters. Click <strong>Add filter</strong> to filter records by any field.</span>
          <button
            type="button"
            class="text-indigo-600 font-medium hover:underline dark:text-indigo-400 cursor-pointer"
            onclick={() => addFilterRule()}
          >
            + Add your first filter
          </button>
        </div>
      {:else}
        <div class="space-y-2 max-h-56 overflow-y-auto pr-1">
          {#each filterRules as rule (rule.id)}
            <div class="flex flex-wrap items-center gap-2 rounded-md bg-white p-1.5 border border-slate-200 shadow-2xs dark:bg-slate-950 dark:border-slate-800">
              <!-- Column Selector -->
              <select
                value={rule.colKey}
                class="h-7 rounded border border-slate-200 bg-slate-50/50 px-2 text-xs text-slate-800 font-medium outline-none focus:border-indigo-500 dark:border-slate-700 dark:bg-slate-900 dark:text-slate-200 cursor-pointer"
                onchange={(e) => updateFilterRule(rule.id, { colKey: e.currentTarget.value })}
              >
                {#each columns as col}
                  <option value={col.key}>{col.label}</option>
                {/each}
              </select>

              <!-- Operator Selector -->
              <select
                value={rule.op}
                class="h-7 rounded border border-slate-200 bg-slate-50/50 px-2 text-xs text-slate-800 outline-none focus:border-indigo-500 dark:border-slate-700 dark:bg-slate-900 dark:text-slate-200 cursor-pointer"
                onchange={(e) => updateFilterRule(rule.id, { op: e.currentTarget.value })}
              >
                {#each FILTER_OPERATORS as op}
                  <option value={op.value}>{op.label}</option>
                {/each}
              </select>

              <!-- Value Input -->
              {#if rule.op !== "is_blank" && rule.op !== "is_not_blank"}
                <div class="relative flex-1 min-w-[140px]">
                  <input
                    type="text"
                    value={rule.value}
                    placeholder={
                      rule.op === "range"
                        ? "e.g. 10..50 or 01-01..31-12"
                        : "Type filter expression..."
                    }
                    class="h-7 w-full rounded border border-slate-200 bg-white px-2 pr-6 text-xs text-slate-800 outline-none focus:border-indigo-500 focus:ring-1 focus:ring-indigo-500 dark:border-slate-700 dark:bg-slate-950 dark:text-slate-200"
                    oninput={(e) => updateFilterRule(rule.id, { value: e.currentTarget.value })}
                  />
                  {#if rule.value}
                    <button
                      type="button"
                      class="absolute right-1.5 top-1/2 -translate-y-1/2 text-slate-400 hover:text-slate-600 dark:hover:text-slate-200 cursor-pointer"
                      onclick={() => updateFilterRule(rule.id, { value: "" })}
                    >
                      <X class="size-3" />
                    </button>
                  {/if}
                </div>
              {/if}

              <!-- Delete Rule Button -->
              <button
                type="button"
                class="flex size-7 items-center justify-center rounded text-slate-400 hover:bg-rose-50 hover:text-rose-600 dark:hover:bg-rose-950/40 dark:hover:text-rose-400 transition cursor-pointer"
                onclick={() => removeFilterRule(rule.id)}
                title="Remove filter"
              >
                <Trash2 class="size-3.5" />
              </button>
            </div>
          {/each}
        </div>

        <div class="mt-2 flex items-center">
          <button
            type="button"
            class="flex items-center gap-1 text-xs text-indigo-600 font-medium hover:underline dark:text-indigo-400 cursor-pointer"
            onclick={() => addFilterRule()}
          >
            <Plus class="size-3.5" />
            <span>Add another filter</span>
          </button>
        </div>
      {/if}
    </div>
  {/if}

  <!-- Active Filter Chips Bar -->
  {#if activeFilters.length > 0 || hasActiveChecklists || query}
    <div class="flex flex-wrap items-center gap-1.5 border-b border-slate-200 bg-slate-50/70 px-3 py-1.5 dark:border-slate-800 dark:bg-slate-900/40">
      <span class="text-[11px] font-medium text-slate-500">Active filters:</span>
      {#if query}
        <span class="inline-flex items-center gap-1 rounded-full bg-slate-200 px-2 py-0.5 text-[11px] text-slate-800 dark:bg-slate-800 dark:text-slate-200">
          <span>Search: <strong>"{query}"</strong></span>
          <button type="button" class="ml-0.5 hover:text-slate-950 dark:hover:text-white cursor-pointer" onclick={() => (query = "")}>×</button>
        </span>
      {/if}
      {#each activeFilters as col (col.key)}
        {@const rule = filterRules.find((r) => r.colKey === col.key)}
        {@const opObj = rule ? FILTER_OPERATORS.find((o) => o.value === rule.op) : null}
        <span class="inline-flex items-center gap-1 rounded-full bg-indigo-50 px-2 py-0.5 text-[11px] text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300">
          <span class="font-medium">{col.label}:</span>
          <span>{rule ? `${opObj?.label || rule.op} "${rule.value || ''}"` : filters[col.key]}</span>
          <button
            type="button"
            class="ml-0.5 hover:text-indigo-950 dark:hover:text-white cursor-pointer"
            onclick={() => removeColumnFilter(col.key)}
          >
            ×
          </button>
        </span>
      {/each}
      {#each Object.entries(checklistFilters) as [colKey, vals] (colKey)}
        {#if vals?.length}
          {@const col = columns.find((c) => c.key === colKey)}
          <span class="inline-flex items-center gap-1 rounded-full bg-indigo-50 px-2 py-0.5 text-[11px] text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300">
            <span class="font-medium">{col?.label || colKey}:</span>
            <span>{vals.join(", ")}</span>
            <button
              type="button"
              class="ml-0.5 hover:text-indigo-950 dark:hover:text-white cursor-pointer"
              onclick={() => { checklistFilters = { ...checklistFilters, [colKey]: undefined }; }}
            >
              ×
            </button>
          </span>
        {/if}
      {/each}
      <button
        type="button"
        class="text-[11px] font-medium text-indigo-600 hover:text-indigo-800 hover:underline dark:text-indigo-400 cursor-pointer ml-1"
        onclick={clearAllFilters}
      >
        Clear all
      </button>
    </div>
  {/if}

  <!-- Error Notice -->
  {#if cellError}
    <div class="flex items-center justify-between border-b border-rose-200 bg-rose-50 px-3 py-1 text-xs text-rose-700 dark:border-rose-900/60 dark:bg-rose-950/60 dark:text-rose-300">
      <span>{cellError}</span>
      <button type="button" class="text-xs hover:underline cursor-pointer" onclick={() => (cellError = "")}>Dismiss</button>
    </div>
  {/if}

  <!-- Main Grid Scroll Container -->
  <div
    bind:this={scrollEl}
    class="relative flex-1 overflow-auto outline-none"
    tabindex="0"
    role="grid"
    aria-label={label}
    onscroll={(e) => (scrollTop = e.currentTarget.scrollTop)}
    onkeydown={onGridKeydown}
  >
    <div style="width: {tableWidth}px; min-width: 100%; position: relative;">
      <!-- Sticky Header -->
      <div class="sticky top-0 z-20 flex border-b border-slate-200 bg-slate-100 font-semibold text-slate-700 dark:border-slate-800 dark:bg-slate-900 dark:text-slate-300">
        <!-- Row Gutter Corner with Select-All Checkbox -->
        <div class="sticky left-0 z-30 flex h-8 w-14 flex-none items-center justify-between border-r border-slate-200 bg-slate-100 px-2 shadow-[2px_0_4px_-1px_rgba(0,0,0,0.1)] dark:border-slate-800 dark:bg-slate-900">
          <input
            type="checkbox"
            checked={allSelected}
            indeterminate={someSelected}
            class="rounded text-indigo-600 focus:ring-0 cursor-pointer"
            onchange={toggleSelectAll}
            title="Select all records"
          />
          <span class="font-mono text-[10px] text-slate-400">#</span>
        </div>

        <!-- Columns -->
        {#each columns as col, ci (col.key)}
          {@const isPinned = ci < pinned}
          {@const leftPos = columnOffset(ci)}
          {@const hasFilter = Boolean(checklistFilters[col.key]?.length || filters[col.key])}
          {@const sortIndex = sortRules.findIndex((r) => r.key === col.key)}
          {@const sortRule = sortIndex >= 0 ? sortRules[sortIndex] : null}
          {@const isDraggingThis = draggedColKey === col.key}
          {@const isDropTarget = dropTargetColKey === col.key}
          <div
            class={cn(
              "group relative flex h-8 items-center border-r border-slate-200 px-2 select-none dark:border-slate-800 transition-colors",
              isPinned && "sticky z-25 bg-slate-100 dark:bg-slate-900",
              ci === pinned - 1 && "shadow-[2px_0_4px_-1px_rgba(0,0,0,0.1)]",
              isDraggingThis && "opacity-40 bg-indigo-50/50 dark:bg-indigo-950/30",
              !isPinned && allowColumnReorder && "cursor-grab active:cursor-grabbing"
            )}
            style="width: {widthOf(col)}px; flex-none; {isPinned ? `left: ${leftPos}px;` : ''}"
            role="columnheader"
            draggable={allowColumnReorder && !isPinned}
            ondragstart={(e) => {
              draggedColKey = col.key;
              e.dataTransfer.setData("text/plain", col.key);
              e.dataTransfer.effectAllowed = "move";
            }}
            ondragover={(e) => {
              if (!draggedColKey || draggedColKey === col.key) return;
              e.preventDefault();
              e.dataTransfer.dropEffect = "move";
              const rect = e.currentTarget.getBoundingClientRect();
              const midX = rect.left + rect.width / 2;
              dropSide = e.clientX < midX ? "left" : "right";
              dropTargetColKey = col.key;
            }}
            ondragleave={() => {
              if (dropTargetColKey === col.key) dropTargetColKey = "";
            }}
            ondragend={() => {
              draggedColKey = "";
              dropTargetColKey = "";
            }}
            ondrop={(e) => {
              e.preventDefault();
              if (!draggedColKey || !dropTargetColKey || draggedColKey === dropTargetColKey) {
                draggedColKey = "";
                dropTargetColKey = "";
                return;
              }
              reorderColumn(draggedColKey, dropTargetColKey, dropSide);
              draggedColKey = "";
              dropTargetColKey = "";
            }}
          >
            <!-- Drop Insertion Indicator Line -->
            {#if isDropTarget}
              <div
                class={cn(
                  "absolute top-0 bottom-0 w-1 bg-indigo-600 z-30 pointer-events-none ring-2 ring-indigo-300 dark:ring-indigo-700",
                  dropSide === "left" ? "left-0" : "right-0"
                )}
              ></div>
            {/if}

            <!-- Sort Trigger Header Button -->
            <button
              type="button"
              class={cn(
                "flex flex-1 items-center gap-1 truncate text-xs font-semibold hover:text-slate-950 dark:hover:text-white cursor-pointer",
                col.editor === "number" ? "justify-end text-right" : "text-left"
              )}
              onclick={(e) => toggleSort(col, e)}
              title="Click to sort, Shift+Click to add secondary sort"
            >
              <span class="truncate">{col.label}</span>
              {#if sortRule}
                <span class="inline-flex items-center gap-0.5 text-indigo-600 dark:text-indigo-400 font-bold text-[10px]">
                  {#if sortRules.length > 1}
                    <span class="size-3.5 rounded-full bg-indigo-100 dark:bg-indigo-900/60 flex items-center justify-center text-[9px] font-mono leading-none">
                      {sortIndex + 1}
                    </span>
                  {/if}
                  {sortRule.dir === "asc" ? "▲" : "▼"}
                </span>
              {/if}
            </button>

            <!-- Column Header Options Menu (⋮) -->
            <Popover.Root
              open={columnMenuOpen === col.key}
              onOpenChange={(open) => {
                columnMenuOpen = open ? col.key : "";
                if (open) checklistSearch = "";
              }}
            >
              <Popover.Trigger
                type="button"
                class={cn(
                  "ml-1 flex size-5 items-center justify-center rounded text-slate-400 hover:bg-slate-200 hover:text-slate-700 dark:hover:bg-slate-800 dark:hover:text-slate-200 cursor-pointer",
                  (hasFilter || columnMenuOpen === col.key)
                    ? "opacity-100 text-indigo-600 dark:text-indigo-400"
                    : "opacity-0 group-hover:opacity-100 transition-opacity"
                )}
                aria-label={`Column menu for ${col.label}`}
              >
                <MoreVertical class="size-3.5" />
              </Popover.Trigger>
              <Popover.Portal>
                <Popover.Content
                  class="z-50 w-64 rounded-lg border border-slate-200 bg-white p-2 shadow-xl dark:border-slate-800 dark:bg-slate-900 text-xs"
                  sideOffset={4}
                  align="start"
                >
                  {#if columnMenuOpen === col.key}
                    {@const distinctVals = distinctColumnValues(rows, col)}
                    {@const filteredVals = distinctVals.filter((v) => v.label.toLowerCase().includes(checklistSearch.toLowerCase()))}
                    {@const selectedSet = new Set(checklistFilters[col.key] || distinctVals.map((v) => v.label))}
                    {@const allChecked = distinctVals.every((v) => selectedSet.has(v.label))}

                    <!-- Sort Actions -->
                    <div class="space-y-0.5">
                      <button
                        type="button"
                        class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left hover:bg-slate-100 dark:hover:bg-slate-800 cursor-pointer"
                        onclick={() => { sortRules = [{ key: col.key, dir: "asc" }]; columnMenuOpen = ""; }}
                      >
                        <span class="font-mono text-[10px] font-bold">A→Z</span>
                        <span>Sort Ascending</span>
                      </button>
                      <button
                        type="button"
                        class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left hover:bg-slate-100 dark:hover:bg-slate-800 cursor-pointer"
                        onclick={() => { sortRules = [{ key: col.key, dir: "desc" }]; columnMenuOpen = ""; }}
                      >
                        <span class="font-mono text-[10px] font-bold">Z→A</span>
                        <span>Sort Descending</span>
                      </button>
                      {#if sortRule}
                        <button
                          type="button"
                          class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-slate-500 hover:bg-slate-100 dark:hover:bg-slate-800 cursor-pointer"
                          onclick={() => { sortRules = sortRules.filter((r) => r.key !== col.key); columnMenuOpen = ""; }}
                        >
                          <X class="size-3" />
                          <span>Clear Sort</span>
                        </button>
                      {/if}
                    </div>

                    <div class="my-1.5 h-px bg-slate-200 dark:bg-slate-800"></div>

                    <!-- Pin & Autosize Actions -->
                    <div class="space-y-0.5">
                      <button
                        type="button"
                        class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left hover:bg-slate-100 dark:hover:bg-slate-800 cursor-pointer"
                        onclick={() => { freezeThrough(ci); columnMenuOpen = ""; }}
                      >
                        <Pin class="size-3" />
                        <span>Pin through this column</span>
                      </button>
                      {#if pinned > 0}
                        <button
                          type="button"
                          class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-slate-500 hover:bg-slate-100 dark:hover:bg-slate-800 cursor-pointer"
                          onclick={() => { freezeThrough(-1); columnMenuOpen = ""; }}
                        >
                          <PinOff class="size-3" />
                          <span>Unpin all columns</span>
                        </button>
                      {/if}
                      <button
                        type="button"
                        class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left hover:bg-slate-100 dark:hover:bg-slate-800 cursor-pointer"
                        onclick={() => {
                          widths = { ...widths, [col.key]: autosizeColumnWidth(rows, col) };
                          columnMenuOpen = "";
                        }}
                      >
                        <Maximize2 class="size-3" />
                        <span>Autosize column width</span>
                      </button>
                    </div>

                    <div class="my-1.5 h-px bg-slate-200 dark:bg-slate-800"></div>

                    <!-- Excel-style Value Checklist Filter -->
                    <div>
                      <div class="mb-1 flex items-center justify-between text-[11px] font-semibold text-slate-600 dark:text-slate-300">
                        <span>Filter Values</span>
                        {#if checklistFilters[col.key]?.length}
                          <button
                            type="button"
                            class="text-indigo-600 hover:underline dark:text-indigo-400 cursor-pointer"
                            onclick={() => { checklistFilters = { ...checklistFilters, [col.key]: undefined }; }}
                          >
                            Clear
                          </button>
                        {/if}
                      </div>

                      <div class="relative mb-1.5">
                        <input
                          type="text"
                          placeholder="Search values..."
                          bind:value={checklistSearch}
                          class="h-7 w-full rounded border border-slate-200 bg-slate-50 px-2 text-xs outline-none focus:border-indigo-500 focus:bg-white dark:border-slate-700 dark:bg-slate-950"
                        />
                      </div>

                      <div class="max-h-40 overflow-y-auto space-y-0.5 pr-1">
                        <label class="flex items-center gap-2 rounded px-1.5 py-0.5 hover:bg-slate-100 dark:hover:bg-slate-800 cursor-pointer">
                          <input
                            type="checkbox"
                            checked={allChecked}
                            class="rounded text-indigo-600 focus:ring-0"
                            onchange={(e) => {
                              if (e.currentTarget.checked) {
                                checklistFilters = { ...checklistFilters, [col.key]: undefined };
                              } else {
                                checklistFilters = { ...checklistFilters, [col.key]: [] };
                              }
                            }}
                          />
                          <span class="font-medium text-slate-800 dark:text-slate-200">(Select All)</span>
                        </label>

                        {#each filteredVals as item (item.label)}
                          <label class="flex items-center justify-between rounded px-1.5 py-0.5 hover:bg-slate-100 dark:hover:bg-slate-800 cursor-pointer">
                            <div class="flex items-center gap-2 truncate">
                              <input
                                type="checkbox"
                                checked={selectedSet.has(item.label)}
                                class="rounded text-indigo-600 focus:ring-0"
                                onchange={(e) => {
                                  let next = new Set(checklistFilters[col.key] || distinctVals.map((v) => v.label));
                                  if (e.currentTarget.checked) next.add(item.label);
                                  else next.delete(item.label);
                                  if (next.size === distinctVals.length) {
                                    checklistFilters = { ...checklistFilters, [col.key]: undefined };
                                  } else {
                                    checklistFilters = { ...checklistFilters, [col.key]: Array.from(next) };
                                  }
                                }}
                              />
                              <span class="truncate">{item.label}</span>
                            </div>
                            <span class="rounded bg-slate-100 px-1 py-0.2 text-[10px] text-slate-500 dark:bg-slate-800">
                              {item.count}
                            </span>
                          </label>
                        {/each}
                      </div>
                    </div>
                  {/if}
                </Popover.Content>
              </Popover.Portal>
            </Popover.Root>

            <!-- Column Resizer -->
            <div
              class="absolute right-0 top-0 h-full w-1.5 cursor-col-resize hover:bg-indigo-500"
              onpointerdown={(e) => startResize(e, col)}
              ondblclick={() => autosizeColumn(col)}
              title="Double-click to auto-fit width"
              role="separator"
              tabindex="-1"
            ></div>
          </div>
        {/each}
      </div>

      <!-- Virtualized Rows -->
      {#if windowed.padTop > 0}
        <div style="height: {windowed.padTop}px;"></div>
      {/if}

      {#each view.slice(windowed.start, windowed.end) as entry, relIdx (entry.key)}
        {@const absIdx = windowed.start + relIdx}
        {@const isCurrentRow = focusKey === entry.key}
        {@const hasDirty = dirty[entry.key]}
        {@const problems = problemByKey.get(entry.key)}
        {@const isRowSelected = selectedRowKeys.has(entry.key)}

        <div
          class={cn(
            "group group/row relative flex border-b border-slate-100 hover:bg-slate-50/80 dark:border-slate-900 dark:hover:bg-slate-900/40",
            isCurrentRow && "bg-indigo-50/30 dark:bg-indigo-950/20",
            isRowSelected && "bg-indigo-50/60 dark:bg-indigo-950/40"
          )}
          style="height: {rowHeight}px;"
          data-sheet-row={absIdx}
          role="row"
          aria-selected={isCurrentRow}
        >
          <!-- Row Gutter with Row Checkbox & Number -->
          <div
            class={cn(
              "sticky left-0 z-10 flex h-full w-14 flex-none items-center justify-between border-r border-slate-200 bg-slate-50 px-2 font-mono text-[11px] text-slate-400 select-none shadow-[2px_0_4px_-1px_rgba(0,0,0,0.06)] dark:border-slate-800 dark:bg-slate-950",
              hasDirty && "border-l-2 border-l-indigo-500",
              problems?.length && "text-rose-500 font-bold",
              isRowSelected && "bg-indigo-100/50 dark:bg-indigo-950/60 text-indigo-700 dark:text-indigo-300"
            )}
          >
            {#if entry.isNew}
              <span class="text-amber-500 font-bold ml-1">*</span>
              <span></span>
            {:else}
              <input
                type="checkbox"
                checked={isRowSelected}
                class="rounded text-indigo-600 focus:ring-0 cursor-pointer"
                onchange={() => toggleSelectRow(entry.key)}
              />
              {#if onOpenCard}
                <button
                  type="button"
                  onclick={(e) => { e.stopPropagation(); onOpenCard(entry.record, columns[focusCol]); }}
                  class="opacity-0 group-hover/row:opacity-100 focus:opacity-100 data-[active=true]:opacity-100 p-0.5 rounded text-indigo-600 dark:text-indigo-400 hover:bg-indigo-100 dark:hover:bg-indigo-900/50 transition-opacity cursor-pointer"
                  data-active={isCurrentRow}
                  title="Open Card (Ctrl+Alt+Down)"
                  aria-label="Open Card"
                >
                  <ExternalLink class="size-3" />
                </button>
              {:else}
                <span>{absIdx + 1}</span>
              {/if}
            {/if}
          </div>

          <!-- Cells -->
          {#each columns as col, ci (col.key)}
            {@const isPinned = ci < pinned}
            {@const leftPos = columnOffset(ci)}
            {@const isFocused = isCurrentRow && focusCol === ci}
            {@const isSelectedRange = inRange(range, absIdx, ci)}
            {@const isEditingThis = editing?.key === entry.key && editing?.col === ci}
            {@const cellVal = readValue(entry, col)}
            {@const isLocked = columnLocked(col, entry.isNew ? newDraft : entry.record)}
            {@const cellProblems = problems?.filter((p) => p.key === col.key || p.key === col.fieldName) || []}
            {@const hasError = cellProblems.length > 0}
            {@const errorTitleText = hasError ? cellProblems.map((p) => p.message).join("\n") : undefined}
            {@const cRule = conditionalRules[col.key]}
            {@const stat = columnStats[col.key]}
            {@const dataBar = cRule?.dataBar && stat ? computeDataBar(cellVal, stat.min, stat.max, cRule.barColor) : null}
            {@const colorScale = cRule?.colorScale && stat ? computeColorScale(cellVal, stat.min, stat.max) : ""}
            {@const cellRuleMatch = cRule?.rules ? evaluateCellRules(cellVal, cRule.rules) : null}

            <div
              class={cn(
                "relative flex h-full items-center border-r border-slate-100 px-2 select-none outline-none focus:outline-none bg-white dark:bg-slate-950 dark:border-slate-900",
                col.editor === "number" && "justify-end text-right",
                isPinned && "sticky z-15",
                ci === pinned - 1 && "shadow-[2px_0_4px_-1px_rgba(0,0,0,0.06)]",
                isSelectedRange && !isFocused && "bg-indigo-100/50 dark:bg-indigo-900/30",
                isFocused && "ring-2 ring-inset ring-indigo-500 bg-white dark:bg-slate-950 shadow-xs",
                isFocused ? (isPinned ? "z-16" : "z-10") : (isPinned ? "z-15" : "z-0"),
                isLocked && !isFocused && "bg-slate-50/50 text-slate-400 dark:bg-slate-900/30 dark:text-slate-500",
                hasError && "ring-1 ring-inset ring-rose-500/80 bg-rose-50/50 dark:bg-rose-950/30"
              )}
              title={errorTitleText}
              style="width: {widthOf(col)}px; flex-none; {isPinned ? `left: ${leftPos}px;` : ''} {colorScale ? `background-color: ${colorScale};` : ''} {cellRuleMatch?.style || ''}"
              data-sheet-cell="{entry.key}:{ci}"
              tabindex="-1"
              role="gridcell"
              aria-readonly={isLocked}
              onclick={() => selectCell(entry, ci)}
              ondblclick={() => beginEdit(entry, ci)}
            >
              <!-- Conditional Formatting Data Bar -->
              {#if dataBar}
                <div class="absolute top-0 bottom-0 pointer-events-none rounded-xs opacity-75" style={dataBar.style}></div>
              {/if}
              {#if isEditingThis}
                <!-- Zero-Shift In-Place Cell Editor -->
                <div class="relative flex h-full w-full items-center bg-white dark:bg-slate-950" role="presentation" data-sheet-editor onkeydown={onEditorKey}>
                  {#if col.editor === "checkbox"}
                    <Checkbox
                      checked={Boolean(cellVal)}
                      aria-label={col.label || col.key || "Toggle cell"}
                      onCheckedChange={() => toggleCheck(entry, col)}
                    />
                  {:else if col.editor === "lookup" || Boolean(col.lookup)}
                    <div class="w-full h-full flex items-center min-w-0" data-sheet-combobox>
                      <Combobox
                        value={draft}
                        cellMode={true}
                        valueKey={col.valueKey || col.lookup?.sql_field || "id"}
                        labelKey={col.labelKey || col.lookup?.sql_field || "name"}
                        columns={col.lookupColumns && col.lookupColumns.length ? col.lookupColumns : [{ key: col.valueKey || col.lookup?.sql_field || "id", label: col.label || "Code", primary: true, mono: true }]}
                        fetchItems={(q) => fetchColumnLookup(col, q)}
                        density="sm"
                        variant="ghost"
                        showFactBox={false}
                        clearable={false}
                        placeholder="Select {col.label}..."
                        bind:open={menuOpen}
                        bind:searchQuery={comboSearchQuery}
                        onSelect={async (item) => {
                          const valKey = col.valueKey || col.lookup?.sql_field || "id";
                          draft = item ? (item[valKey] ?? "") : "";
                          menuOpen = false;
                          await commitActive();
                          await focusGrid();
                        }}
                        onClear={async () => {
                          draft = "";
                          menuOpen = false;
                          await commitActive();
                          await focusGrid();
                        }}
                        onCancel={() => {
                          cancelEdit = true;
                          editing = null;
                          menuOpen = false;
                          clearTypeahead();
                          cellError = "";
                          focusGrid();
                        }}
                      />
                    </div>
                  {:else if col.editor === "select"}
                    <!-- Flush text input matching cell layout with floating dropdown -->
                    <input
                      type="text"
                      bind:value={draft}
                      class="h-full w-full border-0 bg-transparent px-0 text-xs outline-none focus:ring-0"
                      onblur={() => {
                        setTimeout(() => { if (!menuOpen) commitActive(); }, 150);
                      }}
                    />
                    <button
                      type="button"
                      class="ml-1 text-slate-400 hover:text-slate-700 cursor-pointer shrink-0"
                      onclick={() => (menuOpen = !menuOpen)}
                      tabindex="-1"
                    >
                      <ChevronDown class="size-3" />
                    </button>

                    {#if menuOpen && (col.options || []).length}
                      <div
                        class="absolute top-full left-0 z-50 mt-1 max-h-48 min-w-[160px] w-full overflow-auto rounded-md border border-slate-200 bg-white p-1 shadow-lg dark:border-slate-700 dark:bg-slate-900"
                        role="listbox"
                      >
                        {#each col.options as opt (opt.value)}
                          {@const isSelected = String(opt.value) === String(draft || selectActive)}
                          <button
                            type="button"
                            class={cn(
                              "flex w-full items-center justify-between rounded px-2 py-1 text-left text-xs transition cursor-pointer",
                              isSelected
                                ? "bg-indigo-50 font-medium text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300"
                                : "hover:bg-slate-100 text-slate-700 dark:hover:bg-slate-800 dark:text-slate-200"
                            )}
                            onmousedown={(e) => {
                              e.preventDefault();
                              draft = opt.value;
                              menuOpen = false;
                              commitActive();
                            }}
                          >
                            <span>{opt.label || opt.value}</span>
                            {#if isSelected}
                              <Check class="size-3 text-indigo-600" />
                            {/if}
                          </button>
                        {/each}
                      </div>
                    {/if}
                  {:else}
                    <input
                      type="text"
                      bind:value={draft}
                      class={cn(
                        "h-full w-full border-0 bg-transparent px-0 text-xs outline-none focus:ring-0",
                        col.editor === "number" && "font-mono text-right"
                      )}
                      onblur={commitActive}
                    />
                  {/if}
                </div>
              {:else if col.editor === "checkbox"}
                <div class="flex items-center justify-center w-full h-full" onclick={(e) => { e.stopPropagation(); focusKey = entry.key; focusCol = ci; }}>
                  <Checkbox
                    checked={Boolean(cellVal)}
                    disabled={isLocked || !editable}
                    aria-label={col.label || col.key || "Toggle value"}
                    onCheckedChange={() => toggleCheck(entry, col)}
                  />
                </div>
              {:else if isBadgeColumn(col) && cellVal != null && String(cellVal).trim() !== ""}
                <!-- Semantic Status Badge Pill -->
                <Badge tone={getStatusTone(cellVal) || "neutral"} dot>
                  {displayCell(col, cellVal)}
                </Badge>
              {:else}
                <div class={cn("w-full h-full flex items-center justify-between min-w-0 relative z-1", cellRuleMatch?.className)}>
                  <span class={cn("truncate flex-1 min-w-0", col.editor === "number" && "text-right font-mono")}>
                    {displayCell(col, cellVal)}
                  </span>
                  {#if (col.editor === "lookup" || Boolean(col.lookup) || col.editor === "select") && !isLocked}
                    <button
                      type="button"
                      class={cn(
                        "ml-1 text-slate-400 hover:text-slate-700 dark:hover:text-slate-200 cursor-pointer shrink-0 p-0.5 rounded hover:bg-slate-100 dark:hover:bg-slate-800 transition-opacity",
                        isFocused ? "opacity-100" : "opacity-0 group-hover/cell:opacity-60"
                      )}
                      onclick={(e) => {
                        e.stopPropagation();
                        beginEdit(entry, ci);
                        menuOpen = true;
                      }}
                      tabindex="-1"
                      aria-label="Open lookup"
                    >
                      <ChevronDown class="size-3" />
                    </button>
                  {/if}
                </div>
              {/if}

              <!-- Fill Handle on bottom-right-most cell of active range -->
              {#if allowFill && isFocused && absIdx === range.r2 && ci === range.c2 && !isEditingThis}
                <div
                  class="absolute -bottom-1 -right-1 z-30 size-2 cursor-crosshair rounded-xs bg-indigo-600 ring-1 ring-white"
                  onpointerdown={startFill}
                  role="button"
                  tabindex="-1"
                  aria-label="Drag to fill values"
                ></div>
              {/if}
            </div>
          {/each}
        </div>
      {/each}

      {#if windowed.padBottom > 0}
        <div style="height: {windowed.padBottom}px;"></div>
      {/if}

      <!-- Sticky Totals Footer with Dynamic Aggregate Switcher -->
      {#if showTotals}
        <div class="sticky bottom-0 z-20 flex border-t-2 border-slate-300 bg-slate-100 font-semibold text-slate-800 dark:border-slate-700 dark:bg-slate-900 dark:text-slate-200">
          <div class="sticky left-0 z-30 flex h-8 w-14 flex-none items-center justify-center border-r border-slate-200 bg-slate-200 text-[10px] font-bold text-slate-600 shadow-[2px_0_4px_-1px_rgba(0,0,0,0.06)] dark:border-slate-800 dark:bg-slate-800 dark:text-slate-400">
            Σ
          </div>
          {#each columns as col, ci (col.key)}
            {@const isPinned = ci < pinned}
            {@const leftPos = columnOffset(ci)}
            {@const op = aggregateModes[col.key] || col.total || "sum"}
            <div
              class={cn(
                "group/total relative flex h-8 items-center border-r border-slate-200 px-2 font-mono text-xs dark:border-slate-800",
                isPinned && "sticky z-25 bg-slate-100 dark:bg-slate-900",
                col.editor === "number" && "justify-end text-right"
              )}
              style="width: {widthOf(col)}px; flex-none; {isPinned ? `left: ${leftPos}px;` : ''}"
            >
              {#if col.total || aggregateModes[col.key]}
                <button
                  type="button"
                  class="hover:text-indigo-600 flex items-center gap-1 cursor-pointer"
                  onclick={() => {
                    const ops = ["sum", "avg", "min", "max", "count"];
                    const nextOp = ops[(ops.indexOf(op) + 1) % ops.length];
                    aggregateModes = { ...aggregateModes, [col.key]: nextOp };
                  }}
                  title="Click to toggle aggregate (Sum, Avg, Min, Max, Count)"
                >
                  <span class="text-[9px] text-slate-400 uppercase font-sans font-normal">{op}:</span>
                  <span>{formatNumber(columnAggregate(rows, col, op), col.decimals)}</span>
                </button>
              {/if}
            </div>
          {/each}
        </div>
      {/if}
    </div>
  </div>

  <!-- Floating Bulk Action Bar -->
  {#if selectedRowKeys.size >= 1}
    <div class="absolute bottom-10 left-1/2 -translate-x-1/2 z-40 flex items-center gap-3 rounded-full border border-slate-300 bg-slate-900 px-4 py-2 text-xs text-white shadow-2xl dark:border-slate-700 animate-in fade-in slide-in-from-bottom-2">
      <span class="font-medium">{selectedRowKeys.size} {selectedRowKeys.size === 1 ? "row" : "rows"} selected</span>
      <div class="h-4 w-px bg-slate-700"></div>
      <button
        type="button"
        class="flex items-center gap-1 font-medium hover:text-indigo-300 transition cursor-pointer"
        onclick={copySelectedRows}
      >
        <Copy class="size-3.5" />
        <span>Copy</span>
      </button>
      {#if editable}
        <button
          type="button"
          class="flex items-center gap-1 font-medium text-rose-400 hover:text-rose-300 transition cursor-pointer"
          onclick={deleteSelectedRows}
        >
          <Trash2 class="size-3.5" />
          <span>Delete</span>
        </button>
      {/if}
      <button
        type="button"
        class="text-slate-400 hover:text-white transition ml-1 cursor-pointer"
        onclick={clearSelection}
      >
        Deselect
      </button>
    </div>
  {/if}

  <!-- Status Bar / Aggregate Stats -->
  {#if showStatusBar}
    <div class="flex items-center justify-between border-t border-slate-200 bg-slate-50 px-3 py-1 text-[11px] text-slate-500 dark:border-slate-800 dark:bg-slate-900/60">
      <div class="flex items-center gap-3">
        {#if workNote}
          <span class="text-amber-600 dark:text-amber-400">{workNote}</span>
        {/if}
        {#if sharedNote}
          <span class="text-slate-400">{sharedNote}</span>
        {/if}
      </div>

      <div class="flex items-center gap-3 font-mono">
        {#if stats.count > 1}
          <span>Count: <strong class="text-slate-800 dark:text-slate-200">{stats.count}</strong></span>
          {#if stats.numeric > 0}
            <span>Sum: <strong class="text-slate-800 dark:text-slate-200">{formatNumber(stats.sum, 2)}</strong></span>
            <span>Avg: <strong class="text-slate-800 dark:text-slate-200">{formatNumber(stats.average, 2)}</strong></span>
          {/if}
        {/if}
      </div>
    </div>
  {/if}

  <!-- In-Grid Find & Replace Dialog -->
  {#if allowFindReplace}
    <FindReplaceDialog
      bind:open={showFindReplace}
      bind:mode={findReplaceMode}
      columns={columns}
      rows={view}
      activeKey={focusKey}
      activeCol={focusCol}
      onNavigate={handleFindNavigate}
      onReplace={handleFindReplace}
      onReplaceAll={handleFindReplaceAll}
      onClose={() => focusGrid()}
    />
  {/if}
</div>

<!-- Keyboard Shortcuts Modal -->
{#if showShortcuts}
  <div
    class="fixed inset-0 z-50 flex items-center justify-center bg-slate-900/50 backdrop-blur-xs p-4"
    role="dialog"
    tabindex="-1"
    aria-modal="true"
    aria-label="Keyboard Shortcuts"
    onkeydown={(e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        showShortcuts = false;
        focusGrid();
      }
    }}
  >
    <div class="relative w-full max-w-lg rounded-xl border border-slate-200 bg-white p-5 shadow-2xl dark:border-slate-800 dark:bg-slate-900 text-slate-800 dark:text-slate-100">
      <div class="flex items-center justify-between pb-3 border-b border-slate-200 dark:border-slate-800">
        <div class="flex items-center gap-2">
          <Keyboard class="size-4 text-indigo-600 dark:text-indigo-400" />
          <h3 class="font-semibold text-sm">Worksheet Keyboard Shortcuts</h3>
        </div>
        <button
          type="button"
          class="rounded p-1 text-slate-400 hover:bg-slate-100 hover:text-slate-700 dark:hover:bg-slate-800 dark:hover:text-slate-200 cursor-pointer"
          onclick={() => (showShortcuts = false)}
        >
          <X class="size-4" />
        </button>
      </div>

      <div class="mt-4 grid grid-cols-2 gap-4 text-xs">
        <div>
          <h4 class="font-semibold text-slate-500 dark:text-slate-400 uppercase tracking-wider text-[10px] mb-2">
            Navigation
          </h4>
          <dl class="space-y-1.5">
            <div class="flex items-center justify-between">
              <span class="text-slate-600 dark:text-slate-300">Move selection</span>
              <kbd class="rounded border border-slate-300 bg-slate-100 px-1.5 py-0.5 font-mono text-[10px] dark:border-slate-700 dark:bg-slate-800">↑ ↓ ← →</kbd>
            </div>
            <div class="flex items-center justify-between">
              <span class="text-slate-600 dark:text-slate-300">Next cell</span>
              <kbd class="rounded border border-slate-300 bg-slate-100 px-1.5 py-0.5 font-mono text-[10px] dark:border-slate-700 dark:bg-slate-800">Tab</kbd>
            </div>
            <div class="flex items-center justify-between">
              <span class="text-slate-600 dark:text-slate-300">Previous cell</span>
              <kbd class="rounded border border-slate-300 bg-slate-100 px-1.5 py-0.5 font-mono text-[10px] dark:border-slate-700 dark:bg-slate-800">Shift + Tab</kbd>
            </div>
            <div class="flex items-center justify-between">
              <span class="text-slate-600 dark:text-slate-300">QuickEntry / Next row</span>
              <kbd class="rounded border border-slate-300 bg-slate-100 px-1.5 py-0.5 font-mono text-[10px] dark:border-slate-700 dark:bg-slate-800">Enter</kbd>
            </div>
            <div class="flex items-center justify-between">
              <span class="text-slate-600 dark:text-slate-300">Find in grid</span>
              <kbd class="rounded border border-slate-300 bg-slate-100 px-1.5 py-0.5 font-mono text-[10px] dark:border-slate-700 dark:bg-slate-800">Ctrl + F</kbd>
            </div>
            <div class="flex items-center justify-between">
              <span class="text-slate-600 dark:text-slate-300">Find & Replace</span>
              <kbd class="rounded border border-slate-300 bg-slate-100 px-1.5 py-0.5 font-mono text-[10px] dark:border-slate-700 dark:bg-slate-800">Ctrl + H</kbd>
            </div>
            <div class="flex items-center justify-between">
              <span class="text-slate-600 dark:text-slate-300">Toggle filter pane</span>
              <kbd class="rounded border border-slate-300 bg-slate-100 px-1.5 py-0.5 font-mono text-[10px] dark:border-slate-700 dark:bg-slate-800">Shift + F3</kbd>
            </div>
            <div class="flex items-center justify-between">
              <span class="text-slate-600 dark:text-slate-300">Focus search</span>
              <kbd class="rounded border border-slate-300 bg-slate-100 px-1.5 py-0.5 font-mono text-[10px] dark:border-slate-700 dark:bg-slate-800">F3</kbd>
            </div>
            <div class="flex items-center justify-between">
              <span class="text-slate-600 dark:text-slate-300">Range select</span>
              <kbd class="rounded border border-slate-300 bg-slate-100 px-1.5 py-0.5 font-mono text-[10px] dark:border-slate-700 dark:bg-slate-800">Shift + Arrows</kbd>
            </div>
          </dl>
        </div>

        <div>
          <h4 class="font-semibold text-slate-500 dark:text-slate-400 uppercase tracking-wider text-[10px] mb-2">
            Editing & Actions
          </h4>
          <dl class="space-y-1.5">
            <div class="flex items-center justify-between">
              <span class="text-slate-600 dark:text-slate-300">Edit cell</span>
              <kbd class="rounded border border-slate-300 bg-slate-100 px-1.5 py-0.5 font-mono text-[10px] dark:border-slate-700 dark:bg-slate-800">Enter / F2</kbd>
            </div>
            <div class="flex items-center justify-between">
              <span class="text-slate-600 dark:text-slate-300">Undo edit</span>
              <kbd class="rounded border border-slate-300 bg-slate-100 px-1.5 py-0.5 font-mono text-[10px] dark:border-slate-700 dark:bg-slate-800">Ctrl + Z</kbd>
            </div>
            <div class="flex items-center justify-between">
              <span class="text-slate-600 dark:text-slate-300">Redo edit</span>
              <kbd class="rounded border border-slate-300 bg-slate-100 px-1.5 py-0.5 font-mono text-[10px] dark:border-slate-700 dark:bg-slate-800">Ctrl + Y</kbd>
            </div>
            <div class="flex items-center justify-between">
              <span class="text-slate-600 dark:text-slate-300">Copy above</span>
              <kbd class="rounded border border-slate-300 bg-slate-100 px-1.5 py-0.5 font-mono text-[10px] dark:border-slate-700 dark:bg-slate-800">F8</kbd>
            </div>
            <div class="flex items-center justify-between">
              <span class="text-slate-600 dark:text-slate-300">Duplicate row</span>
              <kbd class="rounded border border-slate-300 bg-slate-100 px-1.5 py-0.5 font-mono text-[10px] dark:border-slate-700 dark:bg-slate-800">Ctrl + D</kbd>
            </div>
            <div class="flex items-center justify-between">
              <span class="text-slate-600 dark:text-slate-300">Toggle boolean</span>
              <kbd class="rounded border border-slate-300 bg-slate-100 px-1.5 py-0.5 font-mono text-[10px] dark:border-slate-700 dark:bg-slate-800">Space</kbd>
            </div>
            <div class="flex items-center justify-between">
              <span class="text-slate-600 dark:text-slate-300">Copy (TSV)</span>
              <kbd class="rounded border border-slate-300 bg-slate-100 px-1.5 py-0.5 font-mono text-[10px] dark:border-slate-700 dark:bg-slate-800">Ctrl + C</kbd>
            </div>
            <div class="flex items-center justify-between">
              <span class="text-slate-600 dark:text-slate-300">Paste (TSV)</span>
              <kbd class="rounded border border-slate-300 bg-slate-100 px-1.5 py-0.5 font-mono text-[10px] dark:border-slate-700 dark:bg-slate-800">Ctrl + V</kbd>
            </div>
            <div class="flex items-center justify-between">
              <span class="text-slate-600 dark:text-slate-300">Cancel editing</span>
              <kbd class="rounded border border-slate-300 bg-slate-100 px-1.5 py-0.5 font-mono text-[10px] dark:border-slate-700 dark:bg-slate-800">Esc</kbd>
            </div>
          </dl>
        </div>
      </div>

      <div class="mt-5 flex justify-end">
        <button
          type="button"
          class="rounded-md bg-slate-100 px-3 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-200 dark:bg-slate-800 dark:text-slate-300 dark:hover:bg-slate-700 cursor-pointer"
          onclick={() => (showShortcuts = false)}
        >
          Got it
        </button>
      </div>
    </div>
  </div>
{/if}
