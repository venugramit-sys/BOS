<script>
  /**
   * TableScaffoldModal.svelte
   * 1-Click Companion Page Scaffolding for BOS Tables
   * Generates standard [Table]List and [Table]Card pages hooked to lookupPage & drillDownPage.
   */
  import { AppWindow, LayoutGrid, FileText, Check, Copy, Code2 } from "lucide-svelte";
  import { Dialog, Button, Checkbox, Banner } from "$lib/bos-ui/index.js";
  import { toastStore } from "$lib/bos-ui/toast/index.js";
  import { StudioApi } from "../stores/studioApi.js";
  import { studioStore } from "../stores/studioStore.svelte.js";
  import { generateCompanionPages } from "./tableModel.js";

  let {
    isOpen = $bindable(false),
    model = null,
    packageName = "bos.app",
    onGenerated = null,
  } = $props();

  let includeList = $state(true);
  let includeCard = $state(true);
  let autoLinkPages = $state(true);
  let showPreview = $state(false);
  let isGenerating = $state(false);
  let errorMessage = $state("");

  let pageNames = $derived.by(() => {
    const name = model?.name || "Table";
    return {
      list: `${name}List`,
      card: `${name}Card`,
    };
  });

  let scaffold = $derived.by(() => {
    if (!model) return null;
    return generateCompanionPages(model);
  });

  let selectedCode = $derived.by(() => {
    if (!scaffold) return "";
    let code = "";
    if (includeList) code += scaffold.listPageCode + "\n\n";
    if (includeCard) code += scaffold.cardPageCode + "\n\n";
    return code.trim();
  });

  async function handleGenerate() {
    if (!includeList && !includeCard) return;
    isGenerating = true;
    errorMessage = "";

    try {
      if (!scaffold) throw new Error("Table model is not ready");
      let combinedScript = "";
      if (includeList) combinedScript += scaffold.listPageCode + "\n\n";
      if (includeCard) combinedScript += scaffold.cardPageCode + "\n\n";

      const targetPkg = model?.packageName || packageName || "bos.app";
      await StudioApi.applyScript(combinedScript, targetPkg);

      if (autoLinkPages && model) {
        if (includeList) model.lookupPage = scaffold.listPageName;
        if (includeCard) model.drillDownPage = scaffold.cardPageName;
      }

      await studioStore.loadCatalog();
      // Workspace Ctrl+K reads shell.metaObjects — force a fresh catalog so scaffolded pages appear.
      if (typeof window !== "undefined" && window.__bos_shell?.invalidateMetaCache) {
        window.__bos_shell.invalidateMetaCache();
        void window.__bos_shell.refreshMetaObjects?.();
      } else if (typeof window !== "undefined") {
        try {
          localStorage.removeItem("bos_cached_meta_objects");
        } catch {
          /* ignore */
        }
      }
      isOpen = false;
      toastStore.push({
        tone: "success",
        title: "Companion pages scaffolded",
        description: `Generated ${includeList ? scaffold.listPageName : ""} ${includeCard ? scaffold.cardPageName : ""}`,
      });

      onGenerated?.({
        script: combinedScript,
        listName: includeList ? scaffold.listPageName : null,
        cardName: includeCard ? scaffold.cardPageName : null,
      });
    } catch (err) {
      errorMessage = err.message || "Failed to generate companion pages";
    } finally {
      isGenerating = false;
    }
  }

  async function copyPreviewCode() {
    try {
      await navigator.clipboard.writeText(selectedCode);
      toastStore.push({ tone: "success", title: "Page source copied to clipboard" });
    } catch (err) {
      toastStore.push({ tone: "danger", title: "Copy failed", description: err.message });
    }
  }
</script>

<Dialog
  bind:open={isOpen}
  title="Scaffold Companion Pages"
  size="md"
>
  {#snippet children()}
    <div class="space-y-2.5 text-xs">
      {#if errorMessage}
        <Banner tone="danger" title="Scaffold failed">{errorMessage}</Banner>
      {/if}

      <!-- Page Options Selection -->
      <div class="space-y-2">
        <label
          class="flex items-center gap-2.5 p-2.5 rounded-lg border transition-colors cursor-pointer select-none {includeList ? 'border-indigo-300 dark:border-indigo-800 bg-indigo-50/40 dark:bg-indigo-950/20' : 'border-slate-200 dark:border-slate-800'}"
        >
          <Checkbox bind:checked={includeList} />
          <div class="min-w-0 flex-1 flex items-center gap-2">
            <LayoutGrid class="size-4 text-indigo-500 shrink-0" />
            <span class="font-semibold text-slate-900 dark:text-slate-100 font-mono text-xs truncate">
              {pageNames.list}
            </span>
            <span class="px-1.5 py-0.2 rounded text-[10px] bg-indigo-100 dark:bg-indigo-900/60 text-indigo-700 dark:text-indigo-300 font-medium">
              List Page
            </span>
          </div>
        </label>

        <label
          class="flex items-center gap-2.5 p-2.5 rounded-lg border transition-colors cursor-pointer select-none {includeCard ? 'border-indigo-300 dark:border-indigo-800 bg-indigo-50/40 dark:bg-indigo-950/20' : 'border-slate-200 dark:border-slate-800'}"
        >
          <Checkbox bind:checked={includeCard} />
          <div class="min-w-0 flex-1 flex items-center gap-2">
            <FileText class="size-4 text-indigo-500 shrink-0" />
            <span class="font-semibold text-slate-900 dark:text-slate-100 font-mono text-xs truncate">
              {pageNames.card}
            </span>
            <span class="px-1.5 py-0.2 rounded text-[10px] bg-indigo-100 dark:bg-indigo-900/60 text-indigo-700 dark:text-indigo-300 font-medium">
              Card Page
            </span>
          </div>
        </label>
      </div>

      <!-- Auto-Link Option -->
      <label class="flex items-center gap-2.5 px-1 py-1 cursor-pointer select-none text-slate-700 dark:text-slate-300">
        <Checkbox bind:checked={autoLinkPages} />
        <span>Auto-link table lookup & drill-down (<code class="font-mono text-indigo-600 dark:text-indigo-400">lookupPage</code> / <code class="font-mono text-indigo-600 dark:text-indigo-400">drillDownPage</code>)</span>
      </label>

      <!-- Preview Toggle -->
      <div class="border-t border-slate-100 dark:border-slate-800 pt-2 flex items-center justify-between">
        <button
          type="button"
          class="flex items-center gap-1.5 text-xs text-indigo-600 dark:text-indigo-400 hover:underline cursor-pointer"
          onclick={() => (showPreview = !showPreview)}
        >
          <Code2 class="size-3.5" />
          <span>{showPreview ? "Hide preview code" : "Preview generated BOS-Script"}</span>
        </button>

        {#if showPreview}
          <Button size="xs" variant="ghost" icon={Copy} onclick={copyPreviewCode}>
            Copy code
          </Button>
        {/if}
      </div>

      {#if showPreview && selectedCode}
        <pre class="p-3 rounded-lg bg-slate-950 text-slate-200 font-mono text-[11px] max-h-52 overflow-y-auto leading-relaxed border border-slate-800 select-text"><code>{selectedCode}</code></pre>
      {/if}
    </div>
  {/snippet}

  {#snippet footer()}
    <Button variant="ghost" onclick={() => (isOpen = false)}>Cancel</Button>
    <Button
      icon={AppWindow}
      loading={isGenerating}
      disabled={!includeList && !includeCard}
      onclick={handleGenerate}
    >
      Scaffold Pages
    </Button>
  {/snippet}
</Dialog>
