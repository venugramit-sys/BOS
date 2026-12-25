<script>
  import { shell } from "./shellStore.svelte.js";
  import { X, LayoutDashboard, FileText, Table, CreditCard, ScrollText } from "lucide-svelte";
  import { cn } from "$lib/utils.js";
  import { ask } from "../alert-dialog/index.js";
</script>

{#if shell.openTabs.length > 0}
  <div role="tablist" aria-label="Open workspace documents" class="h-9 bg-slate-100/90 dark:bg-slate-950/70 border-b border-slate-200 dark:border-slate-800 flex items-center px-2 gap-1 overflow-x-auto no-scrollbar shrink-0 select-none">
    {#each shell.openTabs as tab, tabIdx (tab.id)}
      <div
        role="tab"
        aria-selected={shell.activeTabId === tab.id}
        tabindex={shell.activeTabId === tab.id ? 0 : -1}
        onclick={() => (shell.activeTabId = tab.id)}
        onkeydown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            shell.activeTabId = tab.id;
          } else if (e.key === "ArrowRight") {
            e.preventDefault();
            const next = shell.openTabs[(tabIdx + 1) % shell.openTabs.length];
            if (next) shell.activeTabId = next.id;
          } else if (e.key === "ArrowLeft") {
            e.preventDefault();
            const prev = shell.openTabs[(tabIdx - 1 + shell.openTabs.length) % shell.openTabs.length];
            if (prev) shell.activeTabId = prev.id;
          }
        }}
        class={cn(
          "group h-7 px-2.5 rounded-t-md text-xs font-medium flex items-center gap-1.5 cursor-pointer border-t-2 border-transparent transition-all max-w-[200px] shrink-0",
          shell.activeTabId === tab.id
            ? "bg-white dark:bg-slate-900 text-slate-900 dark:text-slate-100 border-[var(--bos-color-primary,#4f46e5)] shadow-xs font-semibold"
            : "text-slate-500 hover:text-slate-700 dark:text-slate-400 dark:hover:text-slate-200 hover:bg-slate-200/50 dark:hover:bg-slate-900/40"
        )}
      >
        <!-- Tab Icon / Type -->
        {#if tab.type === "dashboard"}
          <LayoutDashboard class="size-3.5 opacity-70 shrink-0" />
        {:else if tab.pageType === "List" || tab.pageType === "Worksheet"}
          <Table class="size-3.5 opacity-70 shrink-0" />
        {:else if tab.pageType === "Card" || tab.pageType === "Document"}
          <CreditCard class="size-3.5 opacity-70 shrink-0" />
        {:else if tab.pageType === "Report"}
          <ScrollText class="size-3.5 opacity-70 shrink-0" />
        {:else}
          <FileText class="size-3.5 opacity-70 shrink-0" />
        {/if}

        <span class="truncate">{tab.title}</span>

        <!-- Unsaved Changes Dirty State Indicator -->
        {#if tab.isDirty}
          <span class="size-1.5 rounded-full bg-amber-500 shrink-0" title="Unsaved changes"></span>
        {/if}

        <!-- Close Button -->
        {#if tab.closable !== false}
          <button
            onclick={async (e) => {
              e.stopPropagation();
              if (tab.isDirty) {
                const proceed = await ask({
                  title: "Discard unsaved changes?",
                  description: `"${tab.title}" has unsaved changes. Discard changes and close tab?`,
                  tone: "warning",
                  confirmLabel: "Discard & Close",
                  cancelLabel: "Keep Editing"
                });
                if (!proceed) return;
              }
              shell.closeTab(tab.id);
            }}
            class="p-0.5 rounded hover:bg-slate-200 dark:hover:bg-slate-800 text-slate-400 hover:text-slate-700 dark:hover:text-slate-200 opacity-60 group-hover:opacity-100 transition-opacity ml-0.5 cursor-pointer"
            title="Close tab"
            aria-label="Close Tab"
          >
            <X class="size-3" />
          </button>
        {/if}
      </div>
    {/each}
  </div>
{/if}
