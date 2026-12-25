<script>
  /**
   * Workspace tab → compiled page. Every BOS page in the app renders through `PageHost`
   * (`@bos/page-kit`); opening another page creates a tab `<Page>:<recordId|new>`.
   */
  import PageHost from "$lib/bos-ui/page-kit/PageHost.svelte";
  import { pageManifest } from "$lib/bos-ui/page-kit/index.js";
  import { shell } from "./shellStore.svelte.js";

  /** @type {{ tab: { id: string, title: string, page?: string, params?: any, pageType?: string } }} */
  let { tab } = $props();

  const page = $derived(tab.page ?? tab.id);
  const params = $derived(tab.params ?? {});

  function openPage(name, opts = {}) {
    const entry = pageManifest.entry(name);
    const suffix = opts.recordId ? opts.recordId : opts.mode === "create" ? "new" : "";
    const filterKey = opts.filters && Object.keys(opts.filters).length ? JSON.stringify(opts.filters) : "";
    const id = [name, suffix, filterKey].filter(Boolean).join(":");
    // Canonical Object Meta: prefer page meta caption as single source of truth
    const title = opts.title || entry?.caption || name;
    shell.openTab({
      id,
      title,
      type: "page",
      page: name,
      pageType: entry?.page_type,
      params: opts
    });
  }

  function closePage() {
    shell.closeTab(tab.id);
  }

  function onRecordChange(recordId) {
    // A new record got its id: keep the tab, re-key its params so a reload shows the saved record.
    shell.openTabs = shell.openTabs.map((t) => (t.id === tab.id ? { ...t, recordId, params: { ...(t.params ?? {}), recordId, mode: "edit" } } : t));
  }

  function onDirtyChange(isDirty) {
    if (Boolean(tab.isDirty) === Boolean(isDirty)) return;
    shell.openTabs = shell.openTabs.map((t) => (t.id === tab.id ? { ...t, isDirty: Boolean(isDirty) } : t));
  }
</script>

<svelte:boundary>
  <PageHost
    {page}
    params={{ ...params, tabId: tab.id }}
    {openPage}
    openReport={(name, opts) => shell.openReport(name, opts)}
    {closePage}
    {onRecordChange}
    {onDirtyChange}
    onRegisterPage={(data) => shell.registerPage(tab.id, data)}
    onUnregisterPage={() => {
      const bridge = shell.pageRegistry.get(tab.id);
      bridge?.controller?.destroy?.();
      shell.unregisterPage(tab.id);
    }}
    navigate={(url) => shell.navigate(url)}
  />
  {#snippet failed(error, reset)}
    <div class="flex flex-col items-center justify-center h-full p-8 text-center bg-gray-50 dark:bg-gray-900 border border-red-200 dark:border-red-900/50 rounded-lg m-4">
      <div class="w-12 h-12 text-red-500 mb-3 flex items-center justify-center rounded-full bg-red-100 dark:bg-red-950">
        <svg class="w-6 h-6" fill="none" viewBox="0 0 24 24" stroke="currentColor">
          <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M12 9v2m0 4h.01m-6.938 4h13.856c1.54 0 2.502-1.667 1.732-3L13.732 4c-.77-1.333-2.694-1.333-3.464 0L3.34 16c-.77 1.333.192 3 1.732 3z" />
        </svg>
      </div>
      <h3 class="text-base font-semibold text-gray-900 dark:text-gray-100 mb-1">Tab encountered an error</h3>
      <p class="text-xs text-gray-500 dark:text-gray-400 max-w-md mb-4">{error?.message || 'An unexpected rendering error occurred while displaying this page.'}</p>
      <div class="flex gap-2">
        <button
          type="button"
          onclick={reset}
          class="px-3 py-1.5 text-xs font-medium text-white bg-blue-600 hover:bg-blue-700 rounded shadow-sm transition"
        >
          Reload Tab
        </button>
        <button
          type="button"
          onclick={closePage}
          class="px-3 py-1.5 text-xs font-medium text-gray-700 dark:text-gray-300 bg-white dark:bg-gray-800 border border-gray-300 dark:border-gray-700 hover:bg-gray-100 rounded shadow-sm transition"
        >
          Close Tab
        </button>
      </div>
    </div>
  {/snippet}
</svelte:boundary>
