<script>
  /**
   * AddDataItemModal.svelte
   * Enterprise modal to add a new DataItem to a Report dataset.
   * Browses registered database tables from studioStore.catalog.
   */
  import { Database, Link2, Search, X } from "lucide-svelte";
  import { Button, Input, Select, Badge, Dialog } from "$lib/bos-ui/index.js";
  import { studioStore } from "../../stores/studioStore.svelte.js";

  let {
    isOpen = false,
    existingDataItems = [],
    onClose = null,
    onAdd = null
  } = $props();

  let dataItemName = $state("");
  let selectedTable = $state("");
  let parentItem = $state("");
  let searchFilter = $state("");
  let dataItemLink = $state("");
  let sorting = $state("");
  let requestFilterFields = $state("");

  // Tables available from studio catalog
  let availableTables = $derived(() => {
    const list = (studioStore.catalog || [])
      .filter((o) => o.object_type === "table" || o.type === "table")
      .map((t) => t.name || t.object_name);
    return [...new Set(list)].sort();
  });

  let filteredTables = $derived(() => {
    const query = searchFilter.trim().toLowerCase();
    if (!query) return availableTables();
    return availableTables().filter((t) => t.toLowerCase().includes(query));
  });

  function handleSelectTable(tbl) {
    selectedTable = tbl;
    if (!dataItemName) {
      dataItemName = tbl;
    }
  }

  function handleSubmit() {
    if (!dataItemName || !selectedTable) return;
    const props = [];
    if (dataItemLink.trim()) {
      props.push(["dataItemLink", dataItemLink.trim()]);
    }
    if (sorting.trim()) {
      props.push(["sorting", `"${sorting.trim()}"`]);
    }
    if (requestFilterFields.trim()) {
      const arr = requestFilterFields
        .split(",")
        .map((s) => `"${s.trim()}"`)
        .filter((s) => s.length > 2);
      if (arr.length > 0) {
        props.push(["requestFilterFields", `[${arr.join(", ")}]`]);
      }
    }
    onAdd?.({
      name: dataItemName.trim(),
      source: selectedTable.trim(),
      parent_item: parentItem || null,
      props
    });
    reset();
  }

  function reset() {
    dataItemName = "";
    selectedTable = "";
    parentItem = "";
    searchFilter = "";
    dataItemLink = "";
    sorting = "";
    requestFilterFields = "";
    onClose?.();
  }
</script>

<Dialog
  bind:open={isOpen}
  size="md"
  title="Add Dataset DataItem"
  description="Select source table and configure hierarchical join boundary"
  onClose={reset}
>
  <div class="p-5 space-y-4 text-xs">
        <!-- DataItem Name -->
        <div>
          <label for="dataitem-name-input" class="text-xs font-medium text-slate-700 dark:text-slate-300 block mb-1">DataItem Identifier</label>
          <input
            id="dataitem-name-input"
            type="text"
            placeholder="e.g. Header, Line, CustomerLedger"
            bind:value={dataItemName}
            class="w-full px-3 py-1.5 bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100 focus:border-indigo-500 focus:outline-none"
          />
        </div>

        <!-- Table Selector from Catalog -->
        <div class="space-y-1.5">
          <label for="table-search-input" class="text-xs font-medium text-slate-700 dark:text-slate-300 block">Source Database Table</label>
          <div class="relative">
            <Search class="w-3.5 h-3.5 absolute left-2.5 top-2.5 text-slate-400" />
            <input
              id="table-search-input"
              type="text"
              placeholder="Search available tables..."
              bind:value={searchFilter}
              class="w-full pl-8 pr-3 py-1.5 bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-xs text-slate-900 dark:text-slate-100 placeholder-slate-400 focus:border-indigo-500 focus:outline-none"
            />
          </div>

          <div class="max-h-36 overflow-y-auto border border-slate-200 dark:border-slate-700 rounded-md bg-slate-50 dark:bg-slate-800/40 p-1 space-y-0.5">
            {#each filteredTables() as tbl}
              <button
                class="w-full px-2.5 py-1 text-xs text-left rounded transition flex items-center justify-between {selectedTable === tbl ? 'bg-indigo-600 text-white font-medium' : 'text-slate-700 dark:text-slate-300 hover:bg-slate-200/60 dark:hover:bg-slate-700/60'}"
                onclick={() => handleSelectTable(tbl)}
              >
                <span>{tbl}</span>
                {#if selectedTable === tbl}
                  <Badge variant="outline" class="text-[9px] bg-white/20 text-white border-white/30">selected</Badge>
                {/if}
              </button>
            {/each}
            {#if filteredTables().length === 0}
              <div class="py-3 text-center text-slate-400 text-xs">No tables found</div>
            {/if}
          </div>
        </div>

        <!-- Parent DataItem -->
        {#if existingDataItems.length > 0}
          <div class="space-y-1">
            <label for="parent-dataitem-select" class="text-xs font-medium text-slate-700 dark:text-slate-300 block">Parent DataItem (Hierarchy)</label>
            <select
              id="parent-dataitem-select"
              bind:value={parentItem}
              class="w-full px-3 py-1.5 bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100 focus:border-indigo-500 focus:outline-none"
            >
              <option value="">None (Top-Level DataItem)</option>
              {#each existingDataItems as di}
                <option value={di.name}>{di.name} ({di.source})</option>
              {/each}
            </select>
          </div>

          {#if parentItem}
            <div class="space-y-1">
              <label for="dataitem-link-input" class="text-xs font-medium text-slate-700 dark:text-slate-300 block flex items-center gap-1">
                <Link2 class="w-3.5 h-3.5 text-indigo-600 dark:text-indigo-400" />
                Join Condition (Link Expression)
              </label>
              <input
                id="dataitem-link-input"
                type="text"
                placeholder={`e.g. documentNo = field(${parentItem}.no)`}
                bind:value={dataItemLink}
                class="w-full px-3 py-1.5 bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100 font-mono text-xs focus:border-indigo-500 focus:outline-none"
              />
            </div>
          {/if}
        {/if}

        <!-- Sorting -->
        <div>
          <label for="dataitem-sorting-input" class="text-xs font-medium text-slate-700 dark:text-slate-300 block mb-1">Default Sorting Order (Optional)</label>
          <input
            id="dataitem-sorting-input"
            type="text"
            placeholder="e.g. postingDate desc, id asc"
            bind:value={sorting}
            class="w-full px-3 py-1.5 bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100 font-mono text-xs focus:border-indigo-500 focus:outline-none"
          />
        </div>

        <!-- Request Filter Fields -->
        <div>
          <label for="dataitem-filters-input" class="text-xs font-medium text-slate-700 dark:text-slate-300 block mb-1">Request Filter Fields (Comma-separated)</label>
          <input
            id="dataitem-filters-input"
            type="text"
            placeholder="e.g. status, postingDate, customerNo"
            bind:value={requestFilterFields}
            class="w-full px-3 py-1.5 bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100 font-mono text-xs focus:border-indigo-500 focus:outline-none"
          />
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
        disabled={!dataItemName || !selectedTable}
      >
        Add DataItem
      </Button>
    </div>
  {/snippet}
</Dialog>
