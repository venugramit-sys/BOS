<script>
  import { untrack } from "svelte";
  /**
   * `repeater(...)`: the records of a list-like page.
   * - List / ListPart / Worksheet: a table from `sm` up, cards on phones; sort, search, paging,
   *   selection and inline editing (Worksheet, ListPart, lists without a card page, new rows).
   * - Board: lanes by the first option (enum) column; drag a card or pick its lane to move it.
   * - Timeline: rows ordered by the first date column, grouped by day.
   */
  import { ArrowDown, ArrowUp, ArrowUpDown, ChevronLeft, ChevronRight, Filter, Plus, Search, Trash2, X, TableProperties, FileSpreadsheet } from "lucide-svelte";
  import { SearchInput } from "$lib/bos-ui/search-input/index.js";
  import { Select } from "$lib/bos-ui/select/index.js";
  import { Input } from "$lib/bos-ui/input/index.js";
  import { RecordNavigator } from "$lib/bos-ui/record-navigator/index.js";
  import { Checkbox } from "$lib/bos-ui/checkbox/index.js";
  import { Spinner } from "$lib/bos-ui/spinner/index.js";
  import PageSkeleton from "./PageSkeleton.svelte";
  import { EmptyState } from "$lib/bos-ui/empty-state/index.js";
  import Worksheet from "$lib/bos-ui/worksheet/Worksheet.svelte";
  import { themeStore } from "$lib/bos-ui/theme/index.js";
  import { listRowReady, newRecordValues } from "./record-model.js";
  import FieldInput from "./FieldInput.svelte";
  import { formatValue, formatDate } from "./format.js";
  import { nodeAttrs, isShown, isHidden, boxStyle, boxClass } from "./node.js";

  let { p, c, visible = undefined, columns = [] } = $props();

  const type = $derived(p.meta.page_type);
  const layout = $derived(type === "Board" ? "board" : type === "Timeline" ? "timeline" : "table");
  const selectable = $derived((type === "List" || type === "Worksheet") && !p.embedded);
  const dateCol = $derived(columns.find((x) => x.field && (x.field.control === "date" || x.field.control === "dateTime")));
  const laneCol = $derived(columns.find((x) => x.field?.control === "select" && x.field.options?.length) ?? null);
  // Timelines read newest first; set before the controller's first load runs.
  untrack(() => {
    if (layout === "timeline" && dateCol && !p.sort) p.sort = `${dateCol.field.key}:desc`;
  });

  const shown = $derived(isShown(p, c, visible));
  const cols = $derived(columns.filter((x) => x.field && isShown(p, x, undefined)));
  const titleCol = $derived(cols[0] ?? null);
  const inlineEdit = (row) => p.inlineEdit || row._new;
  const sortKey = $derived(p.sort.split(":")[0]);
  const sortDir = $derived(p.sort.split(":")[1] ?? "asc");
  const first = $derived(p.total === 0 ? 0 : (p.pageNo - 1) * p.limit + 1);
  const last = $derived(Math.min(p.pageNo * p.limit, p.total));
  const allSelected = $derived(p.rows.length > 0 && p.rows.every((r) => p.selected.includes(r._id)));
  const useWorksheet = $derived(
    type === "Worksheet" ||
      type === "List" ||
      (type === "ListPart" && (p.meta.editable !== false || p.meta.insert_allowed !== false))
  );
  let viewMode = $state(untrack(() => (useWorksheet ? "worksheet" : "table")));
  $effect(() => {
    if (useWorksheet) viewMode = "worksheet";
  });

  let searchText = $state(untrack(() => p.search));
  let searchTimer;

  const VIRTUAL_THRESHOLD = 60;
  const ROW_HEIGHT = 38;
  const OVERSCAN = 10;
  let tableScrollTop = $state(0);
  let tableViewportHeight = $state(520);

  const isVirtualized = $derived(p.rows.length > VIRTUAL_THRESHOLD);
  const virtualSlice = $derived.by(() => {
    const rows = p.rows;
    if (!isVirtualized) {
      return {
        items: rows.map((row, index) => ({ row, index })),
        topPad: 0,
        bottomPad: 0,
      };
    }
    const start = Math.max(0, Math.floor(tableScrollTop / ROW_HEIGHT) - OVERSCAN);
    const visibleCount = Math.ceil(tableViewportHeight / ROW_HEIGHT) + OVERSCAN * 2;
    const end = Math.min(rows.length, start + visibleCount);
    const items = [];
    for (let i = start; i < end; i++) {
      items.push({ row: rows[i], index: i });
    }
    return {
      items,
      topPad: start * ROW_HEIGHT,
      bottomPad: Math.max(0, (rows.length - end) * ROW_HEIGHT),
    };
  });

  const OP_LABELS = { $eq: "=", $ne: "≠", $gt: ">", $gte: "≥", $lt: "<", $lte: "≤", $contains: "~" };
  const OP_OPTIONS = [
    { value: "$eq", label: "=" },
    { value: "$ne", label: "≠" },
    { value: "$contains", label: "contains" },
    { value: "$gt", label: ">" },
    { value: "$gte", label: "≥" },
    { value: "$lt", label: "<" },
    { value: "$lte", label: "≤" }
  ];

  function toSnake(name) {
    return String(name).replace(/([a-z0-9])([A-Z])/g, "$1_$2").toLowerCase();
  }

  function findCol(field) {
    const snake = toSnake(field);
    return columns.find((x) => x.field && (x.field.key === field || x.field.source === field || x.field.key === snake)) ?? null;
  }

  const activeFilters = $derived.by(() => {
    const out = [];
    for (const [field, val] of Object.entries(p.filters ?? {})) {
      if (val === undefined) continue;
      const col = findCol(field);
      const caption = col?.caption ?? col?.field?.source ?? field;
      if (val === null) {
        out.push({ field, caption, op: "$eq", opLabel: "is", rawValue: "", displayValue: "null" });
      } else if (typeof val === "object" && !Array.isArray(val)) {
        const entries = Object.entries(val).filter(([k]) => k.startsWith("$"));
        if (entries.length > 0) {
          const [op, raw] = entries[0];
          const rawStr = raw === null || raw === undefined ? "" : String(raw);
          out.push({ field, caption, op, opLabel: OP_LABELS[op] ?? op, rawValue: rawStr, displayValue: rawStr });
        }
      } else {
        const rawStr = String(val);
        out.push({ field, caption, op: "$eq", opLabel: "=", rawValue: rawStr, displayValue: rawStr });
      }
    }
    return out;
  });

  let filterOpen = $state(false);
  let filterField = $state("");
  let filterOp = $state("$eq");
  let filterVal = $state("");

  const selectedFilterCol = $derived(findCol(filterField));

  function openFilterEditor(entry = null) {
    if (entry) {
      filterField = entry.field;
      filterOp = entry.op;
      filterVal = entry.rawValue;
    } else {
      filterField = cols[0]?.field?.key ?? "";
      filterOp = "$eq";
      filterVal = "";
    }
    filterOpen = true;
  }

  function applyFilterForm(e) {
    e.preventDefault();
    if (!filterField) return;
    if (filterVal === "") {
      p.removeFilter(filterField);
    } else {
      p.setFilter(filterField, { [filterOp]: filterVal });
    }
    filterOpen = false;
  }
  function onSearch(value) {
    searchText = value;
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => p.applySearch(value.trim()), 300);
  }

  function sortable(col) {
    return col.field.binding === "column";
  }

  function toggle(row) {
    p.selected = p.selected.includes(row._id) ? p.selected.filter((id) => id !== row._id) : [...p.selected, row._id];
  }

  function toggleAll() {
    p.selected = allSelected ? [] : p.rows.map((r) => r._id);
  }

  function onRowKey(event, row, index) {
    if (event.target !== event.currentTarget) return;
    if (event.key === "Enter") {
      event.preventDefault();
      p.openRow(row);
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const next = p.rows[index + (event.key === "ArrowDown" ? 1 : -1)];
      if (next) {
        p.currentId = next._id;
        event.currentTarget.parentElement?.children[index + (event.key === "ArrowDown" ? 1 : -1)]?.focus();
      }
    } else if (event.key === " " && selectable) {
      event.preventDefault();
      toggle(row);
    } else if (event.key === "F8" && index > 0) {
      event.preventDefault();
      const prevRow = p.rows[index - 1];
      if (prevRow) {
        cols.forEach((col) => {
          if (p.editable(col, row)) {
            const val = p.valueOf(col.field, prevRow);
            if (val !== undefined && val !== null) {
              p.commit(col, val, row);
            }
          }
        });
      }
    }
  }

  function onTablePaste(event) {
    if (p.design || !p.meta.insert_allowed) return;
    const text = event.clipboardData?.getData("text/plain");
    if (!text) return;
    const lines = text.trim().split(/\r?\n/).map((l) => l.split("\t"));
    if (lines.length <= 1 && (lines[0]?.length ?? 0) <= 1) return;

    event.preventDefault();
    for (const line of lines) {
      if (line.length === 0 || (line.length === 1 && !line[0].trim())) continue;
      p.newRecord();
      const newRow = p.rows[p.rows.length - 1];
      cols.forEach((col, idx) => {
        if (line[idx] !== undefined && p.editable(col, newRow)) {
          p.commit(col, line[idx].trim(), newRow);
        }
      });
    }
  }

  function cellText(col, row) {
    return formatValue(col.field, p.valueOf(col.field, row));
  }

  // ----- board -----
  const lanes = $derived(laneCol ? laneCol.field.options : []);
  let dragId = $state(null);
  let dropLane = $state(null);

  function rowsOfLane(value) {
    return p.rows.filter((r) => String(p.valueOf(laneCol.field, r) ?? "") === String(value));
  }

  async function moveCard(row, value) {
    if (!row || String(p.valueOf(laneCol.field, row) ?? "") === String(value)) return;
    if (!p.editable(laneCol, row)) return;
    const key = laneCol.field.key;
    const hadEdit = Boolean(
      p.rowEdits[row._id] && Object.prototype.hasOwnProperty.call(p.rowEdits[row._id], key)
    );
    const prevValue = p.valueOf(laneCol.field, row);
    p.setValue(laneCol, value, row);
    const valid = await p.validate(laneCol, row);
    const saved = valid ? await p.saveRows() : false;
    if (!saved) {
      if (hadEdit) {
        p.setValue(laneCol, prevValue, row);
      } else if (p.rowEdits[row._id]) {
        const nextRowEdit = { ...p.rowEdits[row._id] };
        delete nextRowEdit[key];
        if (Object.keys(nextRowEdit).length === 0) {
          const { [row._id]: _gone, ...rest } = p.rowEdits;
          p.rowEdits = rest;
        } else {
          p.rowEdits = { ...p.rowEdits, [row._id]: nextRowEdit };
        }
      }
    }
  }

  // ----- timeline -----
  const days = $derived.by(() => {
    if (!dateCol) return [{ day: "", rows: p.rows }];
    const groups = [];
    for (const row of p.rows) {
      const v = String(p.valueOf(dateCol.field, row) ?? "");
      const day = v.slice(0, 10);
      const g = groups.at(-1);
      if (g && g.day === day) g.rows.push(row);
      else groups.push({ day, rows: [row] });
    }
    return groups;
  });
</script>

{#if shown}
  <section class={boxClass(p, c, "bos-repeater")} style={boxStyle(c)} {...nodeAttrs(p, c, isHidden(p, c, visible))}>
    {#if !p.isList}
      <div class="bos-notice" role="status">A repeater lists records on list pages only; use a part to show related lines here.</div>
    {:else if viewMode === "worksheet" && !p.design}
      <div class={p.embedded ? "h-80 min-h-[16rem]" : "h-[calc(100vh-14rem)] min-h-[24rem]"}>
        <Worksheet
          label={p.meta.caption || "Worksheet"}
          layoutKey={p.meta.name}
          columns={columns}
          rows={p.effectiveRows()}
          primaryKeys={p.meta?.primary_key ?? []}
          rowErrors={p.rowErrors}
          editable={p.meta.editable !== false}
          showNewRow={p.meta.insert_allowed !== false}
          freezeCount={p.meta.freeze_count ?? 0}
          showTotals={Boolean(
            c?.properties?.showTotals === "true" ||
            c?.properties?.show_totals === "true" ||
            c?.showTotals === true ||
            c?.show_totals === true ||
            p?.meta?.showTotals === true ||
            p?.meta?.show_totals === true ||
            p?.meta?.properties?.showTotals === "true" ||
            p?.meta?.properties?.show_totals === "true"
          )}
          workDate={themeStore.workDate}
          onCommitCell={async (record, key, value) => {
            const col = cols.find((x) => x.field?.key === key || x.field?.source === key);
            if (!col) return { ok: true };
            const ok = await p.commit(col, value, record);
            if (!ok) {
              const rowErrs = p.rowErrors?.[record._id] || {};
              const msg =
                rowErrs[col.field.key] ||
                p.fieldErrors?.[col.field.key] ||
                p.fieldErrors?.[col.name] ||
                "Validation failed";
              return { ok: false, message: msg };
            }
            if (p.embedded) {
              const merged = { ...record, ...(p.rowEdits?.[record._id] ?? {}), [col.field.key]: value };
              if (listRowReady(p.C, merged)) {
                const saved = await p.saveRows();
                if (!saved && p.error) return { ok: false, message: p.error };
              }
            }
            return { ok: true };
          }}
          onActiveRow={(record) => {
            if (record?._id) p.currentId = record._id;
          }}
          onSelectionChange={(keys) => {
            p.selected = Array.from(keys);
          }}
          onOpenCard={p.meta.card_page ? (record) => p.openRow(record) : null}
          onInsertRow={async (draftData) => {
            const id = `new-${crypto.randomUUID()}`;
            const defaultVals = newRecordValues(p.C || columns || [], p.filters);
            const newRow = { _id: id, _new: true, ...defaultVals, ...(draftData || {}) };
            p.rows = [...p.rows, newRow];
            if (!p.rowEdits[id]) p.rowEdits[id] = {};
            Object.assign(p.rowEdits[id], defaultVals);
            if (draftData && typeof draftData === "object") {
              Object.assign(p.rowEdits[id], draftData);
              for (const [k, v] of Object.entries(draftData)) {
                const col = cols.find((x) => x.field?.key === k || x.field?.source === k);
                if (col) await p.commit(col, v, newRow);
              }
            }
            p.currentId = id;
            // New-row entry never goes through onCommitCell. Persist as soon as required columns are filled.
            if (p.embedded && listRowReady(p.C, { ...newRow, ...(p.rowEdits[id] ?? {}) })) {
              const saved = await p.saveRows();
              if (!saved) throw new Error(p.error || "Failed to save changes");
              return p.rows.find((r) => r._id === p.currentId) ?? p.rows[0] ?? newRow;
            }
            return newRow;
          }}
          onDeleteRow={async (record) => {
            await p.deleteCurrent(record);
          }}
        />
      </div>
    {:else}
      {#if p.meta.show_filter && !p.design}
        <div class="bos-repeater-toolbar" data-bos-search>
          <SearchInput
            value={searchText}
            placeholder="Search…"
            size="sm"
            class="max-w-xs"
            onsearch={(val) => onSearch(val)}
            onclear={() => onSearch("")}
          />

          {#if p.searchFields.length > 1}
            <div class="flex items-center gap-1.5 text-xs text-[var(--bos-color-subordinate)]">
              <span>in</span>
              <Select
                value={p.searchField}
                options={p.searchFields.map((f) => ({ value: f.key, label: f.caption }))}
                searchable={false}
                class="w-36"
                onValueChange={(val) => { p.searchField = val; if (p.search) p.applySearch(p.search); }}
              />
            </div>
          {/if}
          {#if cols.length > 0}
            <button
              type="button"
              class="inline-flex items-center gap-1 rounded-md border border-[var(--bos-border-color)] bg-[var(--bos-surface-base)] px-2.5 py-1 text-xs font-medium text-[var(--bos-color-text)] hover:bg-[var(--bos-surface-hover)]"
              onclick={() => openFilterEditor()}
              data-bos-add-filter
            >
              <Filter class="h-3.5 w-3.5" />
              <span>Filter</span>
            </button>
          {/if}

          {#if p.loading}<Spinner size="sm" />{/if}
          <span class="ml-auto text-xs text-[var(--bos-color-subordinate)]">{p.total} record{p.total === 1 ? "" : "s"}</span>
        </div>
        {#if activeFilters.length > 0 || filterOpen}
          <div class="mt-2 flex flex-wrap items-center gap-1.5" data-bos-active-filters>
            {#each activeFilters as af (af.field)}
              <span class="inline-flex items-center gap-1 rounded-full border border-[var(--bos-border-color)] bg-[var(--bos-surface-raised)] px-2.5 py-0.5 text-xs text-[var(--bos-color-text)]">
                <button
                  type="button"
                  class="inline-flex items-center gap-1 hover:underline"
                  title="Click to edit filter"
                  onclick={() => openFilterEditor(af)}
                >
                  <span class="font-medium">{af.caption}</span>
                  <span class="text-[var(--bos-color-subordinate)]">{af.opLabel}</span>
                  <span class="max-w-[14rem] truncate font-mono">{af.displayValue}</span>
                </button>
                <button
                  type="button"
                  class="ml-0.5 rounded-full p-0.5 text-[var(--bos-color-subordinate)] hover:bg-[var(--bos-surface-hover)] hover:text-[var(--bos-color-text)]"
                  aria-label="Remove filter {af.caption}"
                  onclick={() => p.removeFilter(af.field)}
                >
                  <X class="h-3 w-3" />
                </button>
              </span>
            {/each}
            {#if activeFilters.length > 0 && !filterOpen}
              <button
                type="button"
                class="text-xs text-[var(--bos-color-subordinate)] hover:text-[var(--bos-color-text)] hover:underline px-1"
                onclick={() => p.clearFilters()}
              >
                Clear all
              </button>
            {/if}
            {#if filterOpen}
              <form class="inline-flex flex-wrap items-center gap-1.5 rounded-md border border-[var(--bos-border-color)] bg-[var(--bos-surface-base)] p-1.5" onsubmit={applyFilterForm}>
                <Select
                  value={filterField}
                  options={cols.map((col) => ({ value: col.field.key, label: col.caption ?? col.field.source }))}
                  searchable={false}
                  class="w-36"
                  onValueChange={(val) => { filterField = val; }}
                />
                <Select
                  value={filterOp}
                  options={OP_OPTIONS}
                  searchable={false}
                  class="w-24"
                  onValueChange={(val) => { filterOp = val; }}
                />
                {#if selectedFilterCol?.field?.options?.length}
                  <Select
                    value={filterVal}
                    options={selectedFilterCol.field.options.map((o) => ({ value: o.value ?? o, label: o.caption ?? o.label ?? o }))}
                    searchable={false}
                    class="w-36"
                    onValueChange={(val) => { filterVal = val; }}
                  />
                {:else}
                  <Input
                    value={filterVal}
                    placeholder="Value…"
                    size="sm"
                    class="w-40"
                    oninput={(e) => { filterVal = e.currentTarget?.value ?? e.target?.value ?? ""; }}
                  />
                {/if}
                <button
                  type="submit"
                  class="rounded-md bg-[var(--bos-color-primary)] px-2.5 py-1 text-xs font-medium text-white hover:opacity-90"
                >
                  Apply
                </button>
                <button
                  type="button"
                  class="rounded-md border border-[var(--bos-border-color)] px-2 py-1 text-xs text-[var(--bos-color-subordinate)] hover:bg-[var(--bos-surface-hover)]"
                  onclick={() => { filterOpen = false; }}
                >
                  Cancel
                </button>
              </form>
            {/if}
          </div>
        {/if}
      {/if}

      {#if p.design && layout !== "table"}
        <!-- Designer: board and timeline columns have no header row, so they are listed here to be selected. -->
        <div class="bos-design-columns" aria-label="Columns">
          {#each cols as col (col.i)}
            <span class="bos-design-column" {...nodeAttrs(p, col)}>{col.caption ?? col.name}</span>
          {/each}
        </div>
      {/if}
      {#if p.rows.length === 0 && !p.design}
        {#if p.loading}
          <PageSkeleton variant="table" rows={6} columns={Math.min(Math.max(cols.length, 3), 6)} label="Loading records" />
        {:else}
          <EmptyState title="Nothing to show" description={p.search ? "No record matches the search." : "There are no records yet."} />
        {/if}
      {:else if layout === "board" && laneCol && p.rows.length}
        <div class="bos-board" role="list">
          {#each lanes as lane (lane.value)}
            <div
              class={"bos-lane " + (dropLane === lane.value ? "is-drop" : "")}
              role="listitem"
              aria-label={lane.caption}
              ondragover={(e) => {
                if (dragId) {
                  e.preventDefault();
                  dropLane = lane.value;
                }
              }}
              ondragleave={() => (dropLane = null)}
              ondrop={(e) => {
                e.preventDefault();
                const row = p.rows.find((r) => r._id === dragId);
                dragId = null;
                dropLane = null;
                moveCard(row, lane.value);
              }}
            >
              <h4 class="bos-lane-title">{lane.caption}<span>{rowsOfLane(lane.value).length}</span></h4>
              {#each rowsOfLane(lane.value) as row (row._id)}
                <article
                  class={"bos-board-card " + (p.currentId === row._id ? "is-current" : "")}
                  draggable={p.editable(laneCol, row)}
                  ondragstart={(e) => {
                    dragId = row._id;
                    e.dataTransfer.effectAllowed = "move";
                  }}
                  ondragend={() => (dragId = null)}
                >
                  <button type="button" class="bos-board-card-title" onclick={() => p.openRow(row)}>{titleCol ? cellText(titleCol, row) : row._id}</button>
                  {#each cols.slice(1).filter((x) => x !== laneCol) as col (col.i)}
                    <div class="bos-kv"><span>{col.caption ?? col.name}</span><span class={col.field.control === "number" ? "bos-num" : ""}>{cellText(col, row)}</span></div>
                  {/each}
                  {#if p.editable(laneCol, row)}
                    <div class="bos-kv">
                      <span>{laneCol.caption ?? laneCol.name}</span>
                      <Select
                        value={p.valueOf(laneCol.field, row) ?? ""}
                        options={lanes.map((l) => ({ value: l.value, label: l.caption }))}
                        searchable={false}
                        density="sm"
                        onValueChange={(val) => moveCard(row, val)}
                      />
                    </div>
                  {/if}
                </article>
              {/each}
            </div>
          {/each}
        </div>
      {:else if layout === "timeline" && p.rows.length}
        <ol class="bos-timeline">
          {#each days as g (g.day)}
            <li>
              {#if g.day}<h4 class="bos-timeline-day">{formatDate(g.day)}</h4>{/if}
              <ul>
                {#each g.rows as row (row._id)}
                  <li class="bos-timeline-item">
                    <span class="bos-timeline-dot" aria-hidden="true"></span>
                    <button type="button" class="min-w-0 flex-1 text-left" onclick={() => p.openRow(row)}>
                      {#each cols.filter((x) => x !== dateCol) as col, i (col.i)}
                        {#if i === 0}
                          <span class="block font-medium">{cellText(col, row)}</span>
                        {:else}
                          <span class="mr-3 text-xs text-[var(--bos-color-subordinate)]">{col.caption ?? col.name}: {cellText(col, row)}</span>
                        {/if}
                      {/each}
                      {#if dateCol && dateCol.field.control === "dateTime"}
                        <span class="text-xs text-[var(--bos-color-subordinate)]">{cellText(dateCol, row)}</span>
                      {/if}
                    </button>
                  </li>
                {/each}
              </ul>
            </li>
          {/each}
        </ol>
      {:else}
        {@const colSpanCount = cols.length + (selectable ? 1 : 0) + (p.meta.delete_allowed && p.inlineEdit && !p.design ? 1 : 0)}
        <div
          class={"bos-table-wrap" + (isVirtualized ? " max-h-[70vh] overflow-y-auto" : "")}
          onscroll={(e) => {
            if (isVirtualized) {
              tableScrollTop = e.currentTarget.scrollTop;
              tableViewportHeight = e.currentTarget.clientHeight || 520;
            }
          }}
        >
          <table class="bos-table" onpaste={onTablePaste}>
            <thead>
              <tr>
                {#if selectable}
                  <th class="w-8"><Checkbox checked={allSelected} onCheckedChange={toggleAll} aria-label="Select all" /></th>
                {/if}
                {#each cols as col (col.i)}
                  <th class={col.field.control === "number" ? "text-right" : ""} data-bos-col={col.field.key} {...nodeAttrs(p, col)} aria-sort={sortKey === col.field.key ? (sortDir === "desc" ? "descending" : "ascending") : undefined}>
                    {#if sortable(col) && !p.design}
                      <button type="button" class="bos-th-sort" onclick={() => p.setSort(col.field.key)}>
                        {col.caption ?? col.name}
                        {#if sortKey === col.field.key}
                          {#if sortDir === "desc"}<ArrowDown class="size-3" />{:else}<ArrowUp class="size-3" />{/if}
                        {:else}
                          <ArrowUpDown class="size-3 opacity-40" />
                        {/if}
                      </button>
                    {:else}
                      {col.caption ?? col.name}
                    {/if}
                  </th>
                {/each}
                {#if p.meta.delete_allowed && p.inlineEdit && !p.design}<th class="w-8"><span class="sr-only">Actions</span></th>{/if}
              </tr>
            </thead>
            <tbody>
              {#if virtualSlice.topPad > 0}
                <tr aria-hidden="true">
                  <td colspan={Math.max(colSpanCount, 1)} style={`height:${virtualSlice.topPad}px;padding:0;border:0`}></td>
                </tr>
              {/if}
              {#each virtualSlice.items as { row, index } (row._id)}
                <tr
                  class={p.currentId === row._id ? "is-current" : ""}
                  data-bos-row-id={row._id}
                  data-bos-row-index={index}
                  tabindex="0"
                  aria-selected={p.currentId === row._id}
                  onclick={() => (p.currentId = row._id)}
                  ondblclick={() => p.openRow(row)}
                  onkeydown={(e) => onRowKey(e, row, index)}
                >
                  {#if selectable}
                    <td><Checkbox checked={p.selected.includes(row._id)} onCheckedChange={() => toggle(row)} aria-label="Select row" /></td>
                  {/if}
                  {#each cols as col, ci (col.i)}
                    <td class={col.field.control === "number" ? "text-right bos-num" : ""} data-bos-col={col.field.key} data-label={col.caption ?? col.name}>
                      {#if inlineEdit(row) && p.editable(col, row)}
                        <FieldInput {p} c={col} {row} compact label={col.caption ?? col.name} />
                      {:else if ci === 0 && p.meta.card_page && !row._new && !p.design}
                        <button type="button" class="bos-link font-medium" onclick={() => p.openRow(row)}>{cellText(col, row) || "—"}</button>
                      {:else}
                        <FieldInput {p} c={col} {row} compact readonly label={col.caption ?? col.name} />
                      {/if}
                    </td>
                  {/each}
                  {#if p.meta.delete_allowed && p.inlineEdit && !p.design}
                    <td>
                      <button type="button" class="bos-icon-btn" aria-label="Delete row" onclick={(e) => { e.stopPropagation(); row._new ? (p.rows = p.rows.filter((r) => r._id !== row._id)) : p.deleteCurrent(row); }}>
                        <Trash2 class="size-3.5" />
                      </button>
                    </td>
                  {/if}
                </tr>
              {/each}
              {#if virtualSlice.bottomPad > 0}
                <tr aria-hidden="true">
                  <td colspan={Math.max(colSpanCount, 1)} style={`height:${virtualSlice.bottomPad}px;padding:0;border:0`}></td>
                </tr>
              {/if}
              {#if p.design && p.rows.length === 0}
                <!-- Designer: an empty list still shows its columns so they can be selected and styled. -->
                <tr><td colspan={cols.length + (selectable ? 1 : 0) + 1} class="py-6 text-center text-xs text-[var(--bos-color-subordinate)]">No records yet: columns are shown for design.</td></tr>
              {/if}
            </tbody>
          </table>
        </div>
      {/if}

      {#if p.total > p.limit}
        <div class="flex items-center justify-between pt-2">
          <span class="text-xs text-[var(--bos-color-subordinate)]">{first}–{last} of {p.total}</span>
          <RecordNavigator
            current={p.pageNo}
            total={p.pageCount}
            onPrev={() => p.setPage(p.pageNo - 1)}
            onNext={() => p.setPage(p.pageNo + 1)}
            onFirst={() => p.setPage(1)}
            onLast={() => p.setPage(p.pageCount)}
            onJump={(page) => p.setPage(page)}
          />
        </div>
      {/if}
    {/if}
  </section>
{/if}
