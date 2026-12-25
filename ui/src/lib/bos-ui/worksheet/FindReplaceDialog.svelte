<script>
  import { cn } from "$lib/utils.js";
  import {
    Search,
    Replace,
    ChevronUp,
    ChevronDown,
    X,
    CaseSensitive,
    WholeWord
  } from "lucide-svelte";

  let {
    open = $bindable(false),
    mode = $bindable("find"), // 'find' | 'replace'
    columns = [],
    rows = [],
    activeKey = "",
    activeCol = 0,
    onNavigate = null,
    onReplace = null,
    onReplaceAll = null,
    onClose = null
  } = $props();

  let findText = $state("");
  let replaceText = $state("");
  let matchCase = $state(false);
  let matchWhole = $state(false);
  let scopeCol = $state(""); // '' for all columns

  // Compute all matching cell coordinates
  let matches = $derived.by(() => {
    if (!findText.trim()) return [];
    const list = [];
    const targetCols = scopeCol ? columns.filter((c) => c.key === scopeCol) : columns;
    const searchNeedle = matchCase ? findText : findText.toLowerCase();

    for (let r = 0; r < rows.length; r++) {
      const entry = rows[r];
      if (entry.isNew || !entry.record) continue;
      const rec = entry.record;

      for (let c = 0; c < targetCols.length; c++) {
        const col = targetCols[c];
        const rawVal = rec[col.key] ?? (col.fieldName ? rec[col.fieldName] : undefined);
        if (rawVal == null) continue;
        const strVal = String(rawVal);
        const compVal = matchCase ? strVal : strVal.toLowerCase();

        let isMatch = false;
        if (matchWhole) {
          isMatch = compVal === searchNeedle;
        } else {
          isMatch = compVal.includes(searchNeedle);
        }

        if (isMatch) {
          const colIndex = columns.findIndex((x) => x.key === col.key);
          list.push({
            entryKey: entry.key,
            record: rec,
            colKey: col.key,
            colIndex,
            value: strVal
          });
        }
      }
    }
    return list;
  });

  let currentMatchIdx = $state(0);

  // Sync current match index with current active cell
  $effect(() => {
    if (!matches.length) {
      currentMatchIdx = 0;
      return;
    }
    const idx = matches.findIndex((m) => m.entryKey === activeKey && m.colIndex === activeCol);
    if (idx >= 0) currentMatchIdx = idx;
    else if (currentMatchIdx >= matches.length) currentMatchIdx = 0;
  });

  function nextMatch() {
    if (!matches.length) return;
    const next = (currentMatchIdx + 1) % matches.length;
    currentMatchIdx = next;
    onNavigate?.(matches[next]);
  }

  function prevMatch() {
    if (!matches.length) return;
    const prev = (currentMatchIdx - 1 + matches.length) % matches.length;
    currentMatchIdx = prev;
    onNavigate?.(matches[prev]);
  }

  function handleReplace() {
    if (!matches.length) return;
    const match = matches[currentMatchIdx];
    if (match) {
      onReplace?.(match, replaceText);
      // Advance to next after replace
      nextMatch();
    }
  }

  function handleReplaceAll() {
    if (!matches.length) return;
    onReplaceAll?.(matches, replaceText);
  }

  function handleKeydown(e) {
    if (e.key === "Escape") {
      e.preventDefault();
      open = false;
      onClose?.();
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (e.shiftKey) prevMatch();
      else nextMatch();
    }
  }
</script>

{#if open}
  <div
    class="absolute right-4 top-12 z-50 w-80 rounded-lg border border-slate-200 bg-white/95 p-3 shadow-xl backdrop-blur-md dark:border-slate-800 dark:bg-slate-900/95 text-xs text-slate-800 dark:text-slate-100"
    role="dialog"
    tabindex="-1"
    aria-label="Find and Replace"
    onkeydown={handleKeydown}
  >
    <!-- Header -->
    <div class="mb-2.5 flex items-center justify-between">
      <div class="flex items-center gap-1.5">
        <button
          type="button"
          class={cn(
            "rounded px-2 py-0.5 font-medium transition cursor-pointer",
            mode === "find"
              ? "bg-indigo-100 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300 font-semibold"
              : "text-slate-500 hover:text-slate-900 dark:hover:text-slate-200"
          )}
          onclick={() => (mode = "find")}
        >
          Find
        </button>
        <button
          type="button"
          class={cn(
            "rounded px-2 py-0.5 font-medium transition cursor-pointer",
            mode === "replace"
              ? "bg-indigo-100 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300 font-semibold"
              : "text-slate-500 hover:text-slate-900 dark:hover:text-slate-200"
          )}
          onclick={() => (mode = "replace")}
        >
          Replace
        </button>
      </div>

      <div class="flex items-center gap-1">
        {#if matches.length > 0}
          <span class="font-mono text-[10px] text-slate-400">
            {currentMatchIdx + 1} of {matches.length}
          </span>
        {:else if findText.trim()}
          <span class="text-[10px] text-rose-500 font-medium">No results</span>
        {/if}
        <button
          type="button"
          class="rounded p-1 text-slate-400 hover:text-slate-600 dark:hover:text-slate-200 cursor-pointer"
          onclick={() => { open = false; onClose?.(); }}
          aria-label="Close find"
        >
          <X class="size-3.5" />
        </button>
      </div>
    </div>

    <!-- Find Input -->
    <div class="relative mb-2 flex items-center">
      <Search class="absolute left-2.5 size-3.5 text-slate-400 pointer-events-none" />
      <input
        type="text"
        placeholder="Find in worksheet..."
        bind:value={findText}
        class="h-7 w-full rounded border border-slate-200 bg-white pl-8 pr-16 text-xs outline-none focus:border-indigo-500 focus:ring-1 focus:ring-indigo-500/20 dark:border-slate-700 dark:bg-slate-950"
      />
      <div class="absolute right-1 flex items-center gap-0.5">
        <button
          type="button"
          class={cn(
            "rounded p-0.5 transition cursor-pointer",
            matchCase ? "bg-indigo-100 text-indigo-600 dark:bg-indigo-950 dark:text-indigo-400" : "text-slate-400 hover:text-slate-600"
          )}
          title="Match Case (Alt+C)"
          onclick={() => (matchCase = !matchCase)}
        >
          <CaseSensitive class="size-3" />
        </button>
        <button
          type="button"
          class={cn(
            "rounded p-0.5 transition cursor-pointer",
            matchWhole ? "bg-indigo-100 text-indigo-600 dark:bg-indigo-950 dark:text-indigo-400" : "text-slate-400 hover:text-slate-600"
          )}
          title="Match Entire Cell (Alt+W)"
          onclick={() => (matchWhole = !matchWhole)}
        >
          <WholeWord class="size-3" />
        </button>
      </div>
    </div>

    <!-- Replace Input (if mode === 'replace') -->
    {#if mode === "replace"}
      <div class="relative mb-2 flex items-center">
        <Replace class="absolute left-2.5 size-3.5 text-slate-400 pointer-events-none" />
        <input
          type="text"
          placeholder="Replace with..."
          bind:value={replaceText}
          class="h-7 w-full rounded border border-slate-200 bg-white pl-8 pr-2 text-xs outline-none focus:border-indigo-500 focus:ring-1 focus:ring-indigo-500/20 dark:border-slate-700 dark:bg-slate-950"
        />
      </div>
    {/if}

    <!-- Controls Row -->
    <div class="flex items-center justify-between gap-2 pt-1 border-t border-slate-100 dark:border-slate-800">
      <div class="flex items-center gap-1">
        <button
          type="button"
          class="flex size-6 items-center justify-center rounded border border-slate-200 hover:bg-slate-100 dark:border-slate-700 dark:hover:bg-slate-800 cursor-pointer disabled:opacity-40"
          disabled={!matches.length}
          onclick={prevMatch}
          title="Previous match (Shift+Enter)"
        >
          <ChevronUp class="size-3.5 text-slate-500" />
        </button>
        <button
          type="button"
          class="flex size-6 items-center justify-center rounded border border-slate-200 hover:bg-slate-100 dark:border-slate-700 dark:hover:bg-slate-800 cursor-pointer disabled:opacity-40"
          disabled={!matches.length}
          onclick={nextMatch}
          title="Next match (Enter)"
        >
          <ChevronDown class="size-3.5 text-slate-500" />
        </button>
      </div>

      {#if mode === "replace"}
        <div class="flex items-center gap-1.5">
          <button
            type="button"
            class="rounded bg-slate-100 px-2 py-1 text-slate-700 hover:bg-slate-200 dark:bg-slate-800 dark:text-slate-200 dark:hover:bg-slate-700 cursor-pointer disabled:opacity-40 font-medium"
            disabled={!matches.length}
            onclick={handleReplace}
          >
            Replace
          </button>
          <button
            type="button"
            class="rounded bg-indigo-600 px-2 py-1 text-white hover:bg-indigo-700 cursor-pointer disabled:opacity-40 font-medium"
            disabled={!matches.length}
            onclick={handleReplaceAll}
          >
            Replace All
          </button>
        </div>
      {/if}
    </div>
  </div>
{/if}
