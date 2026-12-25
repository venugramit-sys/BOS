<script>
  /**
   * Dimension-matched loading skeletons so pages, repeaters, and embedded parts
   * reserve layout geometry and eliminate cumulative layout shift (CLS).
   */
  let { variant = "card", rows = 6, columns = 4, label = "Loading..." } = $props();

  const rowIndexes = $derived(Array.from({ length: Math.max(1, rows) }, (_, i) => i));
  const colIndexes = $derived(Array.from({ length: Math.max(1, columns) }, (_, i) => i));
</script>

<div
  class="w-full animate-pulse select-none"
  role="status"
  aria-busy="true"
  aria-label={label}
>
  {#if variant === "table"}
    <div class="space-y-3 min-h-[240px]">
      <div class="flex items-center justify-between gap-3">
        <div class="h-9 w-56 rounded-md bg-slate-200/80 dark:bg-slate-800/80"></div>
        <div class="h-8 w-24 rounded-md bg-slate-200/70 dark:bg-slate-800/70"></div>
      </div>
      <div class="rounded-xl border border-slate-200 dark:border-slate-800 overflow-hidden bg-[var(--bos-color-surface,#ffffff)]">
        <div class="grid gap-3 px-3 py-2.5 bg-slate-50 dark:bg-slate-900/70 border-b border-slate-200 dark:border-slate-800" style={`grid-template-columns: repeat(${colIndexes.length}, minmax(0, 1fr))`}>
          {#each colIndexes as ci (ci)}
            <div class="h-3.5 w-3/4 rounded bg-slate-200 dark:bg-slate-700"></div>
          {/each}
        </div>
        {#each rowIndexes as ri (ri)}
          <div class="grid gap-3 px-3 h-9 items-center border-b border-slate-100 dark:border-slate-800/70 last:border-b-0" style={`grid-template-columns: repeat(${colIndexes.length}, minmax(0, 1fr))`}>
            {#each colIndexes as ci (ci)}
              <div class={`h-3 rounded bg-slate-200/75 dark:bg-slate-800 ${ci === 0 ? "w-5/6" : "w-2/3"}`}></div>
            {/each}
          </div>
        {/each}
      </div>
    </div>
  {:else if variant === "part"}
    <div class="space-y-2 py-2 min-h-[120px]">
      {#each rowIndexes as ri (ri)}
        <div class="h-9 w-full rounded-lg bg-slate-200/75 dark:bg-slate-800/75"></div>
      {/each}
    </div>
  {:else}
    <div class="space-y-5 p-4 min-h-[260px]">
      <div class="flex flex-wrap items-center justify-between gap-3 pb-3 border-b border-slate-200/70 dark:border-slate-800/70">
        <div class="space-y-2">
          <div class="h-6 w-48 rounded-md bg-slate-200 dark:bg-slate-800"></div>
          <div class="h-3.5 w-32 rounded bg-slate-200/70 dark:bg-slate-800/70"></div>
        </div>
        <div class="flex gap-2">
          <div class="h-8 w-20 rounded-md bg-slate-200 dark:bg-slate-800"></div>
          <div class="h-8 w-24 rounded-md bg-slate-200/80 dark:bg-slate-800/80"></div>
        </div>
      </div>
      <div class="grid grid-cols-1 sm:grid-cols-2 gap-4">
        {#each rowIndexes as ri (ri)}
          <div class="space-y-1.5">
            <div class="h-3 w-24 rounded bg-slate-200/80 dark:bg-slate-800/80"></div>
            <div class="h-9 w-full rounded-md bg-slate-200/70 dark:bg-slate-800/70"></div>
          </div>
        {/each}
      </div>
    </div>
  {/if}
  <span class="sr-only">{label}</span>
</div>
