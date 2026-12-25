<script>
  /**
   * AddColumnModal.svelte
   * Enterprise modal to add an exported column to a Report DataItem.
   */
  import { Plus, X, Tag } from "lucide-svelte";
  import { Button, Input, Select, Badge, Dialog } from "$lib/bos-ui/index.js";

  let {
    isOpen = false,
    dataItem = null,
    tableFields = [],
    onClose = null,
    onAdd = null
  } = $props();

  let columnName = $state("");
  let columnExpr = $state("");
  let columnCaption = $state("");
  let aggregate = $state("");
  let includeCaption = $state(true);

  // Presets based on standard conventions
  const commonPresets = [
    { label: "Document No", name: "No", expr: "no", caption: "No." },
    { label: "Posting Date", name: "PostingDate", expr: "postingDate", caption: "Posting Date" },
    { label: "Description", name: "Description", expr: "description", caption: "Description" },
    { label: "Quantity", name: "Quantity", expr: "quantity", caption: "Quantity" },
    { label: "Unit Price", name: "UnitPrice", expr: "unitPrice", caption: "Unit Price" },
    { label: "Amount", name: "Amount", expr: "amount", caption: "Amount" },
    { label: "Line No", name: "LineNo", expr: "lineNo", caption: "Line No." }
  ];

  let activePresets = $derived.by(() => {
    if (Array.isArray(tableFields) && tableFields.length > 0) {
      return tableFields.map(f => ({
        label: f.caption || f.name,
        name: f.name.replace(/([a-z])([A-Z])/g, "$1_$2").toLowerCase(),
        expr: f.name,
        caption: f.caption || f.name,
        type: f.data_type || f.sql_type || ""
      }));
    }
    return commonPresets;
  });

  function handleSelectPreset(p) {
    columnName = p.name;
    columnExpr = p.expr;
    columnCaption = p.caption;
  }

  function handleSubmit() {
    if (!columnName || !columnExpr) return;
    const props = [];
    if (columnCaption.trim()) {
      props.push(["caption", columnCaption.trim()]);
    }
    props.push(["includeCaption", includeCaption ? "true" : "false"]);
    if (aggregate) {
      props.push(["aggregate", aggregate]);
    }

    onAdd?.({
      name: columnName.trim(),
      expr: columnExpr.trim(),
      props
    });
    reset();
  }

  function reset() {
    columnName = "";
    columnExpr = "";
    columnCaption = "";
    aggregate = "";
    includeCaption = true;
    onClose?.();
  }
</script>

<Dialog
  bind:open={isOpen}
  size="md"
  title={`Add Column to ${dataItem?.name || 'DataItem'}`}
  description="Map database column or computed formula expression"
  onClose={reset}
>
  <div class="p-5 space-y-4 text-xs">
        <!-- Quick Presets / Schema Fields -->
        <div class="space-y-1.5">
          <span class="text-[11px] text-slate-500 dark:text-slate-400 font-semibold uppercase tracking-wider block">
            {tableFields?.length > 0 ? `Schema Fields (${dataItem?.source || dataItem?.source_name})` : "Common Field Presets"}
          </span>
          <div class="flex flex-wrap gap-1 max-h-28 overflow-y-auto p-1 bg-slate-50 dark:bg-slate-800/40 rounded-lg border border-slate-200/70 dark:border-slate-800">
            {#each activePresets as p}
              <button
                class="px-2 py-0.5 rounded bg-white dark:bg-slate-800 hover:bg-indigo-50 dark:hover:bg-indigo-950/50 border border-slate-200 dark:border-slate-700 hover:border-indigo-300 text-[11px] text-slate-700 dark:text-slate-300 transition flex items-center gap-1 cursor-pointer"
                onclick={() => handleSelectPreset(p)}
              >
                <span class="font-medium">{p.label}</span>
                <span class="text-[9px] font-mono text-slate-400">({p.expr})</span>
              </button>
            {/each}
          </div>
        </div>

        <!-- Column Identifier Name -->
        <div>
          <label for="col-name-input" class="text-xs font-medium text-slate-700 dark:text-slate-300 block mb-1">Column Identifier Name</label>
          <input
            id="col-name-input"
            type="text"
            placeholder="e.g. LineAmount, DocumentDate, CustomerName"
            bind:value={columnName}
            class="w-full px-3 py-1.5 bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100 focus:border-indigo-500 focus:outline-none"
          />
        </div>

        <!-- Field Source Expression -->
        <div>
          <label for="col-expr-input" class="text-xs font-medium text-slate-700 dark:text-slate-300 block mb-1">Field / Source Expression</label>
          <input
            id="col-expr-input"
            type="text"
            placeholder="e.g. line_amount or item.description"
            bind:value={columnExpr}
            class="w-full px-3 py-1.5 bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-indigo-700 dark:text-indigo-300 font-mono focus:border-indigo-500 focus:outline-none"
          />
        </div>

        <!-- Caption -->
        <div>
          <label for="col-caption-input" class="text-xs font-medium text-slate-700 dark:text-slate-300 block mb-1">Display Caption (Optional)</label>
          <input
            id="col-caption-input"
            type="text"
            placeholder="e.g. Total Line Amount"
            bind:value={columnCaption}
            class="w-full px-3 py-1.5 bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100 focus:border-indigo-500 focus:outline-none"
          />
        </div>

        <!-- Aggregate Function & Include Caption -->
        <div class="grid grid-cols-2 gap-3 pt-1">
          <div>
            <label for="col-aggregate-select" class="text-xs font-medium text-slate-700 dark:text-slate-300 block mb-1">Aggregate</label>
            <select
              id="col-aggregate-select"
              bind:value={aggregate}
              class="w-full px-2.5 py-1.5 bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-xs text-slate-900 dark:text-slate-100 focus:border-indigo-500 focus:outline-none"
            >
              <option value="">None</option>
              <option value="Sum">Sum</option>
              <option value="Count">Count</option>
              <option value="CountDistinct">Count Distinct</option>
              <option value="Avg">Average</option>
              <option value="Min">Minimum</option>
              <option value="Max">Maximum</option>
              <option value="RunningSum">Running Sum</option>
            </select>
          </div>
          <div class="flex items-center pt-5">
            <label class="flex items-center gap-2 cursor-pointer select-none">
              <input
                type="checkbox"
                bind:checked={includeCaption}
                class="rounded border-slate-300 dark:border-slate-600 text-indigo-600 focus:ring-indigo-500"
              />
              <span class="text-xs text-slate-700 dark:text-slate-300 font-medium">Include Caption</span>
            </label>
          </div>
        </div>
  </div>

  {#snippet footer()}
    <div class="flex items-center justify-end gap-2 w-full">
      <Button variant="ghost" size="sm" onclick={reset}>
        Cancel
      </Button>
      <Button
        variant="primary"
        size="sm"
        onclick={handleSubmit}
        disabled={!columnName || !columnExpr}
      >
        Add Column
      </Button>
    </div>
  {/snippet}
</Dialog>
