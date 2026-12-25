<script>
  /**
   * TableRelationModal.svelte
   * Microsoft Dynamics NAV / Business Central Conditional TableRelation Editor.
   * Features real-time sequential rule simulation, live target lookup preview,
   * contextual field/operator insertion, drag-and-drop reordering, and syntax-highlighted BOS-Script preview.
   */
  import { untrack } from "svelte";
  import {
    Plus,
    Trash2,
    ArrowUp,
    ArrowDown,
    Split,
    Check,
    Code,
    Copy,
    Play,
    Sparkles,
    AlertTriangle,
    AlertCircle,
    GripVertical,
    RefreshCw,
    Database,
    Loader2,
    CheckCircle2
  } from "lucide-svelte";
  import { Button, Dialog, Input, Combobox } from "$lib/bos-ui/index.js";
  import { StudioApi } from "../stores/studioApi.js";
  import {
    extractIdentifiers,
    evaluateExpression,
    evaluateBranches
  } from "./relationExpression.js";

  let {
    isOpen = $bindable(false),
    field = null,
    model = null,
    availableTables = [],
    onSave = null,
    onClose = null
  } = $props();

  let branches = $state([]);
  let tableColumnsMap = $state({});
  let tableLoadingMap = $state({});
  let tablePreviewMap = $state({}); // { [tableName]: { loading, records, total, latencyMs, error } }
  let loadedTables = new Set();
  let wasOpen = false;

  // Interactive simulator & builder state
  let simulatorOpen = $state(true);
  let simValues = $state({});
  let extraSimFields = $state([]);
  let activeEditor = $state(null); // { index, type: "condition" | "filter" }
  let copiedScript = $state(false);
  let dragIndex = $state(null);
  let dragOverIndex = $state(null);

  // Source model fields for quick-insert & simulator
  let sourceFields = $derived.by(() => {
    const raw = model?.fields || [];
    return raw
      .map((f) => ({
        name: f.name || f.field_name || f.column_name || "",
        type: f.dataType || f.field_type || f.data_type || ""
      }))
      .filter((f) => f.name);
  });

  // Collect all identifiers referenced in rule conditions + user-added simulator fields
  let simulatorFields = $derived.by(() => {
    const seen = new Set();
    const list = [];
    for (const b of branches) {
      for (const id of extractIdentifiers(b.condition)) {
        if (!seen.has(id)) {
          seen.add(id);
          list.push(id);
        }
      }
    }
    for (const id of extraSimFields) {
      if (!seen.has(id)) {
        seen.add(id);
        list.push(id);
      }
    }
    return list;
  });

  // Real-time sequential rule evaluation & diagnostics
  let evaluation = $derived.by(() => evaluateBranches(branches, simValues));

  let errorCount = $derived(evaluation.diagnostics.filter((d) => d.level === "error").length);
  let warningCount = $derived(evaluation.diagnostics.filter((d) => d.level === "warning").length);
  let activeRuleCount = $derived(branches.filter((b) => b.table?.trim()).length);

  // Live filtered record counts per branch (evaluated against real fetched records)
  let branchLiveStats = $derived.by(() => {
    return branches.map((b) => {
      const tbl = b.table?.trim();
      if (!tbl) return null;
      const preview = tablePreviewMap[tbl];
      if (!preview) return null;
      if (preview.loading) return { loading: true };
      if (preview.error) return { error: preview.error };

      const records = preview.records || [];
      const filterExpr = b.filter?.trim() || "";
      if (!filterExpr) {
        return {
          loading: false,
          matchedRecords: records,
          matchCount: records.length,
          total: preview.total,
          latencyMs: preview.latencyMs,
          filtered: false
        };
      }

      const matched = [];
      let filterError = null;
      for (const rec of records) {
        const res = evaluateExpression(filterExpr, rec);
        if (!res.ok) {
          filterError = res.error;
          break;
        }
        if (res.result) matched.push(rec);
      }

      return {
        loading: false,
        matchedRecords: matched,
        matchCount: matched.length,
        sampleSize: records.length,
        total: preview.total,
        latencyMs: preview.latencyMs,
        filtered: true,
        filterError
      };
    });
  });

  // Winning branch for the Live Target Lookup Preview panel
  let previewTargetIndex = $derived.by(() => {
    if (evaluation.matchedIndex !== -1) return evaluation.matchedIndex;
    return branches.findIndex((b) => b.table?.trim());
  });

  let previewTargetBranch = $derived(
    previewTargetIndex !== -1 ? branches[previewTargetIndex] : null
  );
  let previewTargetStats = $derived(
    previewTargetIndex !== -1 ? branchLiveStats[previewTargetIndex] : null
  );

  // Initialize branches cleanly without re-triggering effect loops
  $effect(() => {
    const currentlyOpen = isOpen;
    if (currentlyOpen && !wasOpen) {
      wasOpen = true;
      untrack(() => {
        initBranches();
      });
    } else if (!currentlyOpen && wasOpen) {
      wasOpen = false;
      activeEditor = null;
    }
  });

  function initBranches() {
    if (Array.isArray(field?.relationBranches) && field.relationBranches.length > 0) {
      branches = field.relationBranches.map((b) => ({
        condition: b.condition || "",
        table: b.table || "",
        field: b.field || "id",
        filter: b.filter || ""
      }));
    } else if (field?.foreignTable) {
      branches = [
        {
          condition: "",
          table: field.foreignTable,
          field: field.foreignColumn || "id",
          filter: ""
        }
      ];
    } else {
      branches = [
        {
          condition: "",
          table: "",
          field: "id",
          filter: ""
        }
      ];
    }

    for (const b of branches) {
      if (b.table) {
        loadTableMetadataAndPreview(b.table);
      }
    }
  }

  async function loadTableMetadataAndPreview(tableName, forceRefresh = false) {
    if (!tableName) return;
    if (!loadedTables.has(tableName) || forceRefresh) {
      loadedTables.add(tableName);
      loadColumnsForTable(tableName, forceRefresh);
      loadPreviewForTable(tableName);
    }
  }

  async function loadColumnsForTable(tableName, forceRefresh = false) {
    if (!tableName) return;
    if (tableColumnsMap[tableName]?.length && !forceRefresh) return;
    tableLoadingMap = { ...tableLoadingMap, [tableName]: true };
    try {
      const schema = await StudioApi.getTableSchema(tableName);
      const rawCols = schema?.fields || schema?.columns || [];
      if (rawCols.length) {
        tableColumnsMap = {
          ...tableColumnsMap,
          [tableName]: rawCols.map((c) => ({
            id: c.name,
            name: c.name,
            description: c.data_type || c.sql_type || "",
            isPrimaryKey: Boolean(c.is_primary_key)
          }))
        };
      } else {
        tableColumnsMap = { ...tableColumnsMap, [tableName]: [] };
      }
    } catch {
      tableColumnsMap = { ...tableColumnsMap, [tableName]: [] };
    } finally {
      tableLoadingMap = { ...tableLoadingMap, [tableName]: false };
    }
  }

  async function loadPreviewForTable(tableName) {
    if (!tableName) return;
    tablePreviewMap = {
      ...tablePreviewMap,
      [tableName]: { ...(tablePreviewMap[tableName] || {}), loading: true, error: null }
    };
    const start = performance.now();
    try {
      const res = await StudioApi.getEntities(tableName, { limit: 25 });
      const latencyMs = Math.round(performance.now() - start);
      tablePreviewMap = {
        ...tablePreviewMap,
        [tableName]: {
          loading: false,
          records: res.records || [],
          total: res.total ?? (res.records?.length || 0),
          latencyMs,
          error: null
        }
      };
    } catch (err) {
      tablePreviewMap = {
        ...tablePreviewMap,
        [tableName]: {
          loading: false,
          records: [],
          total: 0,
          latencyMs: Math.round(performance.now() - start),
          error: err?.message || "Failed to fetch live records"
        }
      };
    }
  }

  function addRule() {
    branches = [...branches, { condition: "", table: "", field: "id", filter: "" }];
  }

  function duplicateRule(index) {
    const src = branches[index];
    if (!src) return;
    const copy = [...branches];
    copy.splice(index + 1, 0, { ...src });
    branches = copy;
  }

  function removeRule(index) {
    if (branches.length <= 1) {
      branches = [{ condition: "", table: "", field: "id", filter: "" }];
      return;
    }
    branches = branches.filter((_, idx) => idx !== index);
    if (activeEditor?.index === index) activeEditor = null;
  }

  function moveRule(index, direction) {
    const target = index + direction;
    if (target < 0 || target >= branches.length) return;
    const copy = [...branches];
    const [moved] = copy.splice(index, 1);
    copy.splice(target, 0, moved);
    branches = copy;
  }

  function handleDragStart(index) {
    dragIndex = index;
  }

  function handleDragOver(e, index) {
    e.preventDefault();
    if (dragIndex !== null && dragIndex !== index) {
      dragOverIndex = index;
    }
  }

  function handleDrop(e, index) {
    e.preventDefault();
    if (dragIndex !== null && dragIndex !== index) {
      const copy = [...branches];
      const [moved] = copy.splice(dragIndex, 1);
      copy.splice(index, 0, moved);
      branches = copy;
    }
    dragIndex = null;
    dragOverIndex = null;
  }

  function handleDragEnd() {
    dragIndex = null;
    dragOverIndex = null;
  }

  async function handleTableSelect(index, tableItem) {
    const tableName = tableItem?.id || (typeof tableItem === "string" ? tableItem : "");
    if (!branches[index]) return;
    branches[index].table = tableName;
    if (tableName) {
      await loadTableMetadataAndPreview(tableName);
      const cols = tableColumnsMap[tableName] || [];
      if (cols.length > 0 && (!branches[index].field || branches[index].field === "id")) {
        const hasId = cols.some((c) => c.id === "id");
        if (!hasId) {
          const pk = cols.find((c) => c.isPrimaryKey) || cols[0];
          if (pk) branches[index].field = pk.id;
        }
      }
    }
  }

  function handleFieldSelect(index, colItem) {
    const colName = colItem?.id || (typeof colItem === "string" ? colItem : "");
    if (branches[index]) {
      branches[index].field = colName;
    }
  }

  function insertToken(token) {
    if (!activeEditor) return;
    const { index, type } = activeEditor;
    const branch = branches[index];
    if (!branch) return;
    const current = type === "condition" ? branch.condition : branch.filter;
    const sep = current && !current.endsWith(" ") ? " " : "";
    const next = `${current}${sep}${token}`;
    if (type === "condition") {
      branch.condition = next;
    } else {
      branch.filter = next;
    }
  }

  function addSimField(fieldName) {
    if (!fieldName) return;
    if (!simulatorFields.includes(fieldName)) {
      extraSimFields = [...extraSimFields, fieldName];
    }
    if (simValues[fieldName] === undefined) {
      simValues = { ...simValues, [fieldName]: "" };
    }
  }

  // Structured lines for syntax-highlighted BOS-Script preview
  let previewLines = $derived.by(() => {
    const validWithIdx = branches
      .map((b, originalIdx) => ({ b, originalIdx }))
      .filter(({ b }) => b.table?.trim());

    if (!validWithIdx.length) return [];
    return validWithIdx.map(({ b, originalIdx }, idx) => {
      const isLast = idx + 1 === validWithIdx.length;
      return {
        originalIdx,
        isMatched: evaluation.matchedIndex === originalIdx,
        isDefault: !b.condition?.trim(),
        condition: b.condition?.trim() || "",
        table: b.table.trim(),
        field: b.field?.trim() || "id",
        filter: b.filter?.trim() || "",
        comma: isLast ? "" : ","
      };
    });
  });

  let previewScript = $derived.by(() => {
    if (!previewLines.length) return "// No relation rules defined";
    const lines = previewLines.map((l) => {
      const filterPart = l.filter ? ` where (${l.filter})` : "";
      if (l.isDefault) {
        return `    default => ${l.table}.${l.field}${filterPart}${l.comma}`;
      }
      return `    when (${l.condition}) => ${l.table}.${l.field}${filterPart}${l.comma}`;
    });
    return `relation = [\n${lines.join("\n")}\n];`;
  });

  async function copyPreviewScript() {
    try {
      await navigator.clipboard.writeText(previewScript);
      copiedScript = true;
      setTimeout(() => {
        copiedScript = false;
      }, 1800);
    } catch {
      // ignore clipboard error
    }
  }

  function formatRecordLabel(rec, targetField) {
    const primary = rec?.[targetField];
    const secondaryKey = ["name", "title", "description", "username", "code", "email"].find(
      (k) => k !== targetField && rec?.[k] !== undefined && rec?.[k] !== null && rec?.[k] !== ""
    );
    const primaryText = primary !== undefined && primary !== null ? String(primary) : "—";
    if (secondaryKey) {
      return `${primaryText} · ${rec[secondaryKey]}`;
    }
    return primaryText;
  }

  function applyMatrix() {
    if (!field) return;
    const valid = branches.filter((b) => b.table?.trim());
    field.relationMode = "conditional";
    field.relationBranches = valid.map((b) => ({
      condition: b.condition?.trim() || "",
      table: b.table.trim(),
      field: b.field?.trim() || "id",
      filter: b.filter?.trim() || ""
    }));

    if (valid.length > 0) {
      const defaultBranch = valid.find((b) => !b.condition) || valid[0];
      field.foreignTable = defaultBranch.table;
      field.foreignColumn = defaultBranch.field;
    }

    onSave?.();
    isOpen = false;
  }

  function close() {
    isOpen = false;
    onClose?.();
  }
</script>

<Dialog
  bind:open={isOpen}
  size="2xl"
  title={`Conditional Table Relation • ${model?.name || ""}.${field?.name || ""}`}
  bodyClass="p-3.5 space-y-3"
  onClose={close}
>
  <div class="space-y-3 text-xs">
    <!-- Header Banner & Quick Controls -->
    <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-indigo-200/80 bg-indigo-50/50 px-3 py-2 text-indigo-900 dark:border-indigo-900/60 dark:bg-indigo-950/25 dark:text-indigo-200">
      <div class="flex items-center gap-2.5">
        <div class="flex size-7 items-center justify-center rounded-md bg-indigo-600/10 text-indigo-600 dark:bg-indigo-400/10 dark:text-indigo-400">
          <Split class="size-4 shrink-0" />
        </div>
        <div>
          <div class="flex items-center gap-2">
            <span class="font-semibold">Microsoft Dynamics NAV / BC Style Relation Matrix</span>
            {#if errorCount > 0}
              <span class="inline-flex items-center gap-1 rounded-full bg-rose-100 px-2 py-0.5 text-[10px] font-medium text-rose-700 dark:bg-rose-950/60 dark:text-rose-300">
                <AlertCircle class="size-3" /> {errorCount} error{errorCount > 1 ? "s" : ""}
              </span>
            {:else if warningCount > 0}
              <span class="inline-flex items-center gap-1 rounded-full bg-amber-100 px-2 py-0.5 text-[10px] font-medium text-amber-700 dark:bg-amber-950/60 dark:text-amber-300">
                <AlertTriangle class="size-3" /> {warningCount} warning{warningCount > 1 ? "s" : ""}
              </span>
            {:else if activeRuleCount > 0}
              <span class="inline-flex items-center gap-1 rounded-full bg-emerald-100 px-2 py-0.5 text-[10px] font-medium text-emerald-700 dark:bg-emerald-950/60 dark:text-emerald-300">
                <CheckCircle2 class="size-3" /> Valid
              </span>
            {/if}
          </div>
          <p class="text-[11px] text-slate-500 dark:text-slate-400">
            Rules evaluate sequentially top-to-bottom. First matching condition resolves the target lookup &amp; filter in real time.
          </p>
        </div>
      </div>

      <div class="flex items-center gap-1.5 shrink-0">
        <Button
          size="xs"
          variant={simulatorOpen ? "secondary" : "ghost"}
          icon={Play}
          onclick={() => (simulatorOpen = !simulatorOpen)}
        >
          Live Simulator
        </Button>
        <Button size="xs" variant="primary" icon={Plus} onclick={addRule}>
          Add Rule
        </Button>
      </div>
    </div>

    <!-- Real-Time Condition Simulator -->
    {#if simulatorOpen}
      <div class="rounded-lg border border-slate-200 bg-slate-50/70 p-2.5 dark:border-slate-800 dark:bg-slate-900/50 space-y-2">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-1.5 text-[11px] font-semibold text-slate-700 dark:text-slate-200">
            <Sparkles class="size-3.5 text-indigo-500" />
            <span>Real-Time Rule Simulator</span>
            <span class="font-normal text-slate-400">• Type sample record values to trace evaluation</span>
          </div>

          <!-- Live Resolution Result Pill -->
          <div class="flex items-center gap-1.5">
            {#if evaluation.matchedIndex !== -1}
              {@const matched = branches[evaluation.matchedIndex]}
              <span class="inline-flex items-center gap-1.5 rounded-full border border-emerald-300 bg-emerald-50 px-2.5 py-0.5 text-[11px] font-medium text-emerald-800 dark:border-emerald-800 dark:bg-emerald-950/60 dark:text-emerald-300">
                <span class="size-1.5 rounded-full bg-emerald-500 animate-pulse"></span>
                Resolves to Rule #{evaluation.matchedIndex + 1}:
                <code class="font-mono font-semibold">{matched.table}.{matched.field || "id"}</code>
              </span>
            {:else}
              <span class="inline-flex items-center gap-1.5 rounded-full border border-slate-200 bg-white px-2.5 py-0.5 text-[11px] text-slate-500 dark:border-slate-700 dark:bg-slate-950 dark:text-slate-400">
                No rule matched
              </span>
            {/if}
          </div>
        </div>

        <div class="flex flex-wrap items-center gap-2">
          {#if simulatorFields.length === 0}
            <span class="text-[11px] text-slate-400 italic">
              Add a condition (e.g. <code class="font-mono text-slate-500 dark:text-slate-300">Type == "Item"</code>) or pick a source field to simulate:
            </span>
          {/if}

          {#each simulatorFields as simField}
            <div class="flex items-center gap-1 rounded-md border border-slate-200 bg-white px-2 py-1 dark:border-slate-700 dark:bg-slate-950">
              <span class="font-mono text-[11px] font-medium text-indigo-600 dark:text-indigo-400">{simField}</span>
              <span class="text-slate-400">=</span>
              <input
                type="text"
                class="w-24 bg-transparent font-mono text-[11px] text-slate-800 outline-none placeholder:text-slate-400 dark:text-slate-100"
                placeholder="value..."
                value={simValues[simField] ?? ""}
                oninput={(e) => {
                  simValues = { ...simValues, [simField]: e.currentTarget.value };
                }}
              />
            </div>
          {/each}

          <!-- Quick-add any field from source model -->
          {#if sourceFields.length > 0}
            <div class="flex flex-wrap items-center gap-1">
              {#each sourceFields.filter((sf) => !simulatorFields.includes(sf.name)).slice(0, 5) as sf}
                <button
                  type="button"
                  class="rounded border border-dashed border-slate-300 px-1.5 py-0.5 font-mono text-[10px] text-slate-500 hover:border-indigo-400 hover:text-indigo-600 dark:border-slate-700 dark:text-slate-400 dark:hover:border-indigo-500 dark:hover:text-indigo-300 transition-colors"
                  onclick={() => addSimField(sf.name)}
                  title={`Simulate ${sf.name} (${sf.type || "field"})`}
                >
                  + {sf.name}
                </button>
              {/each}
            </div>
          {/if}
        </div>
      </div>
    {/if}

    <!-- Matrix Table -->
    <div class="overflow-x-auto rounded-lg border border-slate-200 bg-white dark:border-slate-800 dark:bg-slate-950">
      <table class="w-full text-left border-collapse text-xs">
        <thead>
          <tr class="border-b border-slate-200 bg-slate-50/75 dark:border-slate-800 dark:bg-slate-900/60 text-slate-600 dark:text-slate-400 font-medium">
            <th class="w-16 px-2 py-1.5 text-center">#</th>
            <th class="w-[28%] px-2.5 py-1.5">Condition</th>
            <th class="w-[22%] px-2.5 py-1.5">Target Table</th>
            <th class="w-[16%] px-2.5 py-1.5">Target Field</th>
            <th class="px-2.5 py-1.5">Table Filter &amp; Live Match</th>
            <th class="w-20 px-2 py-1.5 text-center">Actions</th>
          </tr>
        </thead>
        <tbody class="divide-y divide-slate-100 dark:divide-slate-800/80">
          {#each branches as branch, idx}
            {@const cols = tableColumnsMap[branch.table] || []}
            {@const isLoadingCols = Boolean(tableLoadingMap[branch.table])}
            {@const rowEval = evaluation.statuses[idx] || { status: "incomplete" }}
            {@const rowDiags = evaluation.diagnostics.filter((d) => d.index === idx)}
            {@const liveStat = branchLiveStats[idx]}
            {@const isMatched = simulatorOpen && rowEval.status === "matched"}
            {@const isShortCircuited = simulatorOpen && rowEval.status === "short-circuited"}
            <tr
              draggable={true}
              ondragstart={() => handleDragStart(idx)}
              ondragover={(e) => handleDragOver(e, idx)}
              ondrop={(e) => handleDrop(e, idx)}
              ondragend={handleDragEnd}
              class="transition-all {isMatched
                ? 'bg-emerald-50/60 dark:bg-emerald-950/25 ring-1 ring-inset ring-emerald-500/30'
                : isShortCircuited
                  ? 'opacity-60 hover:opacity-100'
                  : 'hover:bg-slate-50/50 dark:hover:bg-slate-900/40'} {dragOverIndex === idx
                ? 'border-t-2 border-t-indigo-500'
                : ''}"
            >
              <!-- Row Index, Drag Handle & Reorder -->
              <td class="px-1.5 py-1.5 text-center align-top pt-2">
                <div class="flex items-center justify-center gap-0.5">
                  <span
                    class="cursor-grab text-slate-300 hover:text-slate-500 dark:text-slate-600 dark:hover:text-slate-400"
                    title="Drag to reorder"
                  >
                    <GripVertical class="size-3.5" />
                  </span>
                  <span class="text-[11px] font-mono w-3.5 {isMatched ? 'font-bold text-emerald-600 dark:text-emerald-400' : 'text-slate-400'}">
                    {idx + 1}
                  </span>
                  <div class="flex flex-col">
                    <button
                      type="button"
                      class="text-slate-400 hover:text-slate-700 dark:hover:text-slate-200 disabled:opacity-20"
                      disabled={idx === 0}
                      onclick={() => moveRule(idx, -1)}
                      aria-label={`Move rule ${idx + 1} up`}
                      title="Move Up"
                    >
                      <ArrowUp class="size-2.5" />
                    </button>
                    <button
                      type="button"
                      class="text-slate-400 hover:text-slate-700 dark:hover:text-slate-200 disabled:opacity-20"
                      disabled={idx === branches.length - 1}
                      onclick={() => moveRule(idx, 1)}
                      aria-label={`Move rule ${idx + 1} down`}
                      title="Move Down"
                    >
                      <ArrowDown class="size-2.5" />
                    </button>
                  </div>
                </div>
              </td>

              <!-- Condition -->
              <td class="px-2 py-1.5 align-top">
                <div class="space-y-1">
                  <Input
                    size="sm"
                    type="mono"
                    bind:value={branch.condition}
                    placeholder='e.g. Type == "Item" (blank = default)'
                    onfocus={() => (activeEditor = { index: idx, type: "condition" })}
                  />
                  <div class="flex flex-wrap items-center gap-1.5">
                    {#if !branch.condition?.trim()}
                      <span class="text-[10px] font-mono text-amber-600 dark:text-amber-400 font-medium">
                        ★ Default Fallback
                      </span>
                    {/if}
                    {#if simulatorOpen && branch.table?.trim()}
                      {#if rowEval.status === "matched"}
                        <span class="inline-flex items-center gap-1 rounded bg-emerald-100 px-1.5 py-0.5 text-[10px] font-semibold text-emerald-700 dark:bg-emerald-900/50 dark:text-emerald-300">
                          MATCHED
                        </span>
                      {:else if rowEval.status === "false"}
                        <span class="inline-flex items-center rounded bg-slate-100 px-1.5 py-0.5 text-[10px] text-slate-500 dark:bg-slate-800 dark:text-slate-400">
                          false
                        </span>
                      {:else if rowEval.status === "short-circuited"}
                        <span class="inline-flex items-center rounded bg-slate-100 px-1.5 py-0.5 text-[10px] text-slate-400 dark:bg-slate-800 dark:text-slate-500">
                          skipped
                        </span>
                      {:else if rowEval.status === "invalid-expr"}
                        <span class="inline-flex items-center rounded bg-rose-100 px-1.5 py-0.5 text-[10px] text-rose-700 dark:bg-rose-950/60 dark:text-rose-300">
                          {rowEval.error}
                        </span>
                      {/if}
                    {/if}
                  </div>
                  {#each rowDiags as diag}
                    <div class="flex items-center gap-1 text-[10px] {diag.level === 'error' ? 'text-rose-600 dark:text-rose-400' : 'text-amber-600 dark:text-amber-400'}">
                      {#if diag.level === "error"}
                        <AlertCircle class="size-3 shrink-0" />
                      {:else}
                        <AlertTriangle class="size-3 shrink-0" />
                      {/if}
                      <span>{diag.message}</span>
                    </div>
                  {/each}
                </div>
              </td>

              <!-- Target Table -->
              <td class="px-2 py-1.5 align-top">
                <div class="space-y-1">
                  <Combobox
                    density="sm"
                    clearable={true}
                    showFactBox={false}
                    showRecordCount={false}
                    sortable={false}
                    placeholder="Select table..."
                    searchPlaceholder="Search tables..."
                    dropdownClass="w-64 max-w-72"
                    items={availableTables}
                    bind:value={branch.table}
                    onSelect={(item) => handleTableSelect(idx, item)}
                  />
                  {#if isLoadingCols}
                    <div class="flex items-center gap-1 text-[10px] text-slate-400">
                      <Loader2 class="size-2.5 animate-spin" />
                      <span>Loading schema...</span>
                    </div>
                  {/if}
                </div>
              </td>

              <!-- Target Field -->
              <td class="px-2 py-1.5 align-top">
                {#if cols.length > 0}
                  <Combobox
                    density="sm"
                    clearable={true}
                    showFactBox={false}
                    showRecordCount={false}
                    sortable={false}
                    placeholder="Field"
                    searchPlaceholder="Search columns..."
                    dropdownClass="w-56"
                    items={cols}
                    bind:value={branch.field}
                    onSelect={(item) => handleFieldSelect(idx, item)}
                  />
                {:else}
                  <Input
                    size="sm"
                    type="mono"
                    bind:value={branch.field}
                    placeholder="id or code"
                  />
                {/if}
              </td>

              <!-- Table Filter & Live Count -->
              <td class="px-2 py-1.5 align-top">
                <div class="space-y-1">
                  <Input
                    size="sm"
                    type="mono"
                    bind:value={branch.filter}
                    placeholder="e.g. blocked == false"
                    onfocus={() => (activeEditor = { index: idx, type: "filter" })}
                  />
                  {#if liveStat}
                    {#if liveStat.loading}
                      <span class="inline-flex items-center gap-1 text-[10px] text-slate-400">
                        <Loader2 class="size-2.5 animate-spin" /> querying...
                      </span>
                    {:else if liveStat.error}
                      <span class="text-[10px] text-rose-500">{liveStat.error}</span>
                    {:else if liveStat.filterError}
                      <span class="text-[10px] text-rose-500">Filter: {liveStat.filterError}</span>
                    {:else if liveStat.filtered}
                      <span class="inline-flex items-center gap-1 text-[10px] font-mono {liveStat.matchCount > 0 ? 'text-emerald-600 dark:text-emerald-400' : 'text-amber-600 dark:text-amber-400'}">
                        {liveStat.matchCount} / {liveStat.sampleSize} sample match ({liveStat.total} total)
                      </span>
                    {:else}
                      <span class="inline-flex items-center gap-1 text-[10px] font-mono text-slate-400">
                        {liveStat.total} record{liveStat.total === 1 ? "" : "s"}
                      </span>
                    {/if}
                  {/if}
                </div>
              </td>

              <!-- Actions -->
              <td class="px-1.5 py-1.5 text-center align-top pt-2">
                <div class="flex items-center justify-center gap-0.5">
                  <button
                    type="button"
                    class="p-1 rounded text-slate-400 hover:text-indigo-600 hover:bg-indigo-50 dark:hover:bg-indigo-950/40 transition-colors"
                    onclick={() => duplicateRule(idx)}
                    aria-label={`Duplicate rule ${idx + 1}`}
                    title="Duplicate Rule"
                  >
                    <Copy class="size-3.5" />
                  </button>
                  <button
                    type="button"
                    class="p-1 rounded text-slate-400 hover:text-rose-600 hover:bg-rose-50 dark:hover:bg-rose-950/40 transition-colors"
                    onclick={() => removeRule(idx)}
                    aria-label={`Delete rule ${idx + 1}`}
                    title="Delete Rule"
                  >
                    <Trash2 class="size-3.5" />
                  </button>
                </div>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>

    <!-- Contextual Field & Operator Quick-Insert Bar -->
    {#if activeEditor && branches[activeEditor.index]}
      {@const targetTable = branches[activeEditor.index].table}
      {@const targetCols = tableColumnsMap[targetTable] || []}
      {@const insertFields = activeEditor.type === "condition"
        ? sourceFields.map((f) => f.name)
        : targetCols.map((c) => c.id)}
      <div class="flex flex-wrap items-center gap-1.5 rounded-lg border border-indigo-200/70 bg-indigo-50/40 px-2.5 py-1.5 dark:border-indigo-900/50 dark:bg-indigo-950/20">
        <span class="text-[10px] font-semibold uppercase tracking-wider text-indigo-700 dark:text-indigo-300 mr-1">
          Insert into Rule #{activeEditor.index + 1} {activeEditor.type === "condition" ? "Condition" : "Filter"}:
        </span>

        {#each insertFields.slice(0, 8) as fname}
          <button
            type="button"
            class="rounded border border-indigo-200 bg-white px-1.5 py-0.5 font-mono text-[10px] text-indigo-700 hover:bg-indigo-600 hover:text-white dark:border-indigo-800 dark:bg-slate-900 dark:text-indigo-300 dark:hover:bg-indigo-600 dark:hover:text-white transition-colors"
            onclick={() => insertToken(fname)}
          >
            {fname}
          </button>
        {/each}

        <span class="h-3.5 w-px bg-indigo-200 dark:bg-indigo-800 mx-0.5"></span>

        {#each ["==", "!=", "&&", "||", "in []", '""'] as op}
          <button
            type="button"
            class="rounded border border-slate-200 bg-white px-1.5 py-0.5 font-mono text-[10px] text-slate-700 hover:bg-slate-800 hover:text-white dark:border-slate-700 dark:bg-slate-900 dark:text-slate-300 dark:hover:bg-slate-700 transition-colors"
            onclick={() => insertToken(op)}
          >
            {op}
          </button>
        {/each}
      </div>
    {/if}

    <!-- Real-Time Target Lookup Preview -->
    {#if previewTargetBranch?.table?.trim() && previewTargetStats}
      <div class="rounded-lg border border-slate-200 bg-slate-50/60 px-3 py-2 dark:border-slate-800 dark:bg-slate-900/40 space-y-1.5">
        <div class="flex items-center justify-between gap-2">
          <div class="flex items-center gap-1.5 text-[11px] font-medium text-slate-700 dark:text-slate-200">
            <Database class="size-3.5 text-emerald-600 dark:text-emerald-400" />
            <span>Live Lookup Preview:</span>
            <code class="font-mono text-indigo-600 dark:text-indigo-400">
              {previewTargetBranch.table}.{previewTargetBranch.field || "id"}
            </code>
            {#if previewTargetBranch.filter?.trim()}
              <span class="text-slate-400">where</span>
              <code class="font-mono text-amber-600 dark:text-amber-400">{previewTargetBranch.filter.trim()}</code>
            {/if}
          </div>

          <div class="flex items-center gap-2">
            {#if previewTargetStats.latencyMs !== undefined && !previewTargetStats.loading}
              <span class="text-[10px] font-mono text-slate-400">{previewTargetStats.latencyMs}ms</span>
            {/if}
            <button
              type="button"
              class="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[10px] text-slate-500 hover:bg-slate-200/70 hover:text-slate-800 dark:text-slate-400 dark:hover:bg-slate-800 dark:hover:text-slate-200 transition-colors"
              onclick={() => loadPreviewForTable(previewTargetBranch.table)}
              title="Refresh live records"
            >
              <RefreshCw class="size-3 {previewTargetStats.loading ? 'animate-spin' : ''}" />
              Refresh
            </button>
          </div>
        </div>

        {#if previewTargetStats.loading}
          <div class="flex items-center gap-1.5 text-[11px] text-slate-400 py-0.5">
            <Loader2 class="size-3 animate-spin" />
            <span>Fetching live records from {previewTargetBranch.table}...</span>
          </div>
        {:else if previewTargetStats.error}
          <div class="text-[11px] text-rose-600 dark:text-rose-400">
            {previewTargetStats.error}
          </div>
        {:else if previewTargetStats.matchedRecords?.length > 0}
          <div class="flex flex-wrap items-center gap-1.5">
            {#each previewTargetStats.matchedRecords.slice(0, 6) as rec}
              <span class="inline-flex items-center rounded-md border border-slate-200 bg-white px-2 py-0.5 font-mono text-[10px] text-slate-700 dark:border-slate-700 dark:bg-slate-950 dark:text-slate-300">
                {formatRecordLabel(rec, previewTargetBranch.field || "id")}
              </span>
            {/each}
            {#if previewTargetStats.matchedRecords.length > 6}
              <span class="text-[10px] text-slate-400">
                +{previewTargetStats.matchedRecords.length - 6} more in sample
              </span>
            {/if}
          </div>
        {:else}
          <div class="text-[11px] text-slate-400 italic">
            No matching records found in {previewTargetBranch.table}.
          </div>
        {/if}
      </div>
    {/if}

    <!-- Live BOS-Script Preview -->
    <div class="rounded-lg border border-slate-200 dark:border-slate-800 bg-slate-950 p-2.5 text-slate-200">
      <div class="flex items-center justify-between pb-1.5 border-b border-slate-800 text-[11px] text-slate-400 font-mono">
        <span class="flex items-center gap-1.5">
          <Code class="size-3.5 text-indigo-400" />
          Live BOS-Script Syntax Preview
        </span>
        <div class="flex items-center gap-2">
          <span class="text-[10px] text-slate-500">Auto-generated</span>
          <button
            type="button"
            class="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[10px] text-slate-300 hover:bg-slate-800 transition-colors"
            onclick={copyPreviewScript}
          >
            {#if copiedScript}
              <Check class="size-3 text-emerald-400" />
              <span class="text-emerald-400">Copied</span>
            {:else}
              <Copy class="size-3" />
              <span>Copy</span>
            {/if}
          </button>
        </div>
      </div>
      {#if previewLines.length === 0}
        <pre class="mt-2 text-[11px] font-mono leading-relaxed text-slate-500"><code>// No relation rules defined</code></pre>
      {:else}
        <div class="mt-2 font-mono text-[11px] leading-relaxed overflow-x-auto space-y-0.5">
          <div><span class="text-indigo-400">relation</span> <span class="text-slate-400">= [</span></div>
          {#each previewLines as line}
            <div class="px-2 rounded {simulatorOpen && line.isMatched ? 'bg-emerald-500/15 border-l-2 border-emerald-400' : ''}">
              {#if line.isDefault}
                <span class="text-amber-400 pl-3">default</span>
              {:else}
                <span class="text-purple-400 pl-3">when</span>
                <span class="text-slate-400">(</span><span class="text-amber-200">{line.condition}</span><span class="text-slate-400">)</span>
              {/if}
              <span class="text-slate-400"> =&gt; </span>
              <span class="text-sky-300">{line.table}</span><span class="text-slate-400">.</span><span class="text-emerald-300">{line.field}</span>
              {#if line.filter}
                <span class="text-purple-400"> where </span><span class="text-slate-400">(</span><span class="text-amber-200">{line.filter}</span><span class="text-slate-400">)</span>
              {/if}
              <span class="text-slate-400">{line.comma}</span>
            </div>
          {/each}
          <div><span class="text-slate-400">];</span></div>
        </div>
      {/if}
    </div>
  </div>

  <!-- Modal Footer -->
  {#snippet footer()}
    <div class="flex items-center justify-between w-full">
      <div class="flex items-center gap-3 text-[11px] text-slate-500">
        <span>{activeRuleCount} active rule(s)</span>
        {#if warningCount > 0}
          <span class="text-amber-600 dark:text-amber-400">{warningCount} warning(s)</span>
        {/if}
      </div>
      <div class="flex items-center gap-2">
        <Button size="sm" variant="ghost" onclick={close}>
          Cancel
        </Button>
        <Button size="sm" variant="primary" icon={Check} disabled={errorCount > 0} onclick={applyMatrix}>
          Apply Relation Matrix
        </Button>
      </div>
    </div>
  {/snippet}
</Dialog>
