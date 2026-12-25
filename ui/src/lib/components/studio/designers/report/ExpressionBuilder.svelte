<script>
  /**
   * SSRS-subset ExpressionBuilder for report sourceExpr / group / visibility.
   * Inserts Fields!, Parameters!, Globals!, aggregates, IIF — no free-form VB.
   */
  let {
    open = $bindable(false),
    value = $bindable(""),
    fields = [],
    parameters = [],
    onApply = null,
  } = $props();

  let draft = $state("");
  $effect(() => {
    if (open) draft = value || "";
  });

  function insert(snippet) {
    draft = `${draft || ""}${snippet}`;
  }

  function apply() {
    value = draft;
    onApply?.(draft);
    open = false;
  }
</script>

{#if open}
  <div class="fixed inset-0 z-[80] flex items-center justify-center bg-slate-950/50 p-4" role="dialog" aria-modal="true">
    <div class="w-full max-w-xl rounded-lg border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 shadow-xl">
      <div class="flex items-center justify-between px-4 py-3 border-b border-slate-200 dark:border-slate-800">
        <h3 class="text-sm font-semibold text-slate-900 dark:text-slate-100">Expression Builder</h3>
        <button type="button" class="text-xs text-slate-500 hover:text-slate-800 dark:hover:text-white" onclick={() => (open = false)}>Close</button>
      </div>
      <div class="p-4 space-y-3">
        <textarea
          bind:value={draft}
          rows="4"
          class="w-full px-3 py-2 text-xs font-mono rounded border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 text-indigo-700 dark:text-indigo-300"
          placeholder='=Fields!amount.Value'
        ></textarea>
        <div class="grid grid-cols-2 gap-3 text-[11px]">
          <div>
            <div class="font-semibold uppercase tracking-wider text-slate-500 mb-1">Fields</div>
            <div class="flex flex-wrap gap-1 max-h-28 overflow-y-auto">
              {#each fields as f}
                <button type="button" class="px-1.5 py-0.5 rounded border border-slate-200 dark:border-slate-700 hover:bg-slate-50 dark:hover:bg-slate-800" onclick={() => insert(`Fields!${f}.Value`)}>{f}</button>
              {:else}
                <span class="text-slate-400">No dataset fields</span>
              {/each}
            </div>
          </div>
          <div>
            <div class="font-semibold uppercase tracking-wider text-slate-500 mb-1">Parameters / Globals</div>
            <div class="flex flex-wrap gap-1">
              {#each parameters as p}
                <button type="button" class="px-1.5 py-0.5 rounded border border-slate-200 dark:border-slate-700" onclick={() => insert(`Parameters!${p}.Value`)}>{p}</button>
              {/each}
              <button type="button" class="px-1.5 py-0.5 rounded border border-slate-200 dark:border-slate-700" onclick={() => insert("Globals!PageNumber")}>PageNumber</button>
              <button type="button" class="px-1.5 py-0.5 rounded border border-slate-200 dark:border-slate-700" onclick={() => insert("Globals!TotalPages")}>TotalPages</button>
            </div>
            <div class="font-semibold uppercase tracking-wider text-slate-500 mt-2 mb-1">Aggregates / Logic</div>
            <div class="flex flex-wrap gap-1">
              <button type="button" class="px-1.5 py-0.5 rounded border" onclick={() => insert("Sum(Fields!amount.Value)")}>Sum</button>
              <button type="button" class="px-1.5 py-0.5 rounded border" onclick={() => insert('Sum(Fields!amount.Value, "region")')}>Sum(scope)</button>
              <button type="button" class="px-1.5 py-0.5 rounded border" onclick={() => insert("Count(Fields!amount.Value)")}>Count</button>
              <button type="button" class="px-1.5 py-0.5 rounded border" onclick={() => insert("Avg(Fields!amount.Value)")}>Avg</button>
              <button type="button" class="px-1.5 py-0.5 rounded border" onclick={() => insert("First(Fields!name.Value)")}>First</button>
              <button type="button" class="px-1.5 py-0.5 rounded border" onclick={() => insert("Lookup(Fields!sku.Value, Fields!sku.Value, Fields!name.Value)")}>Lookup</button>
              <button type="button" class="px-1.5 py-0.5 rounded border" onclick={() => insert('IIF(IsNothing(Fields!x.Value), \"\", Fields!x.Value)')}>IIF</button>
            </div>
          </div>
        </div>
      </div>
      <div class="flex justify-end gap-2 px-4 py-3 border-t border-slate-200 dark:border-slate-800">
        <button type="button" class="text-xs px-3 py-1.5 rounded border" onclick={() => (open = false)}>Cancel</button>
        <button type="button" class="text-xs px-3 py-1.5 rounded bg-indigo-600 text-white" onclick={apply}>Apply</button>
      </div>
    </div>
  </div>
{/if}
