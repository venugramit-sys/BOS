<script>
  /**
   * PageTemplateModal.svelte (Svelte 5 Runes)
   *
   * Interactive, crisp template picker & archetype catalog for Page Designer.
   * Displays visual wireframe thumbnails for all ready-made templates
   * (Split-Hero, Glassmorphism, OIDC SSO visual presets, MFA, Biometrics, Cockpits, Wizards, Documents),
   * eliminating verbose text blocks while providing instant 1-click apply.
   */
  import {
    Sparkles,
    Search,
    Check,
    X,
    Code2,
    Eye,
    Filter,
    Building2,
    ShieldCheck,
    Lock,
    Fingerprint,
    Globe,
    Compass,
    SplitSquareVertical,
    Kanban,
    ReceiptText,
    History,
    SlidersHorizontal,
    TableProperties,
    CreditCard,
    HelpCircle,
    Rows3,
    FileSpreadsheet,
    AlertTriangle,
    Download,
    Upload,
    Save,
    Trash2,
    RotateCcw,
    Layout
  } from "lucide-svelte";
  import { Dialog, Button, SearchInput, FilterPills } from "$lib/bos-ui/index.js";
  import { toastStore } from "$lib/bos-ui/toast/index.js";
  import TemplateThumbnail from "./TemplateThumbnail.svelte";
  import TemplateApplyPreview from "./TemplateApplyPreview.svelte";
  import {
    PAGE_CATEGORIES,
    listPageTemplates,
    generatePageSource,
    extractTemplatePreview,
    matchesPageType
  } from "./pageTemplateCatalog.js";
  import {
    downloadTemplatePack,
    parseTemplatePack,
    upsertUserTemplate,
    removeUserTemplate,
    templateFromPageSource
  } from "./userPageTemplates.js";

  let {
    isOpen = $bindable(false),
    currentPageType = "Card",
    pageName = "",
    currentSource = "",
    isDirty = false,
    hasAppliedTemplate = false,
    onRestore = null,
    onApply = null
  } = $props();

  let searchQuery = $state("");
  let selectedCategory = $state("all");
  let selectedTemplateId = $state("");
  let previewTab = $state("preview"); // "preview" | "code"
  let isApplying = $state(false);
  let catalogEpoch = $state(0);
  let importInputEl = $state(null);
  let saveAsOpen = $state(false);
  let saveAsTitle = $state("");
  let saveAsCategory = $state("entity");

  // Icon map for archetypes
  const iconMap = {
    Building2,
    Sparkles,
    Globe,
    ShieldCheck,
    Lock,
    Fingerprint,
    LayoutDashboard: Building2,
    Compass,
    SplitSquareVertical,
    Kanban,
    ReceiptText,
    History,
    SlidersHorizontal,
    TableProperties,
    CreditCard,
    HelpCircle,
    Rows3,
    FileSpreadsheet
  };

  // Color mapping by PageType
  const pageTypeColors = {
    standarddialog: "bg-purple-100 text-purple-700 dark:bg-purple-900/40 dark:text-purple-300 border-purple-200 dark:border-purple-800",
    confirmationdialog: "bg-amber-100 text-amber-700 dark:bg-amber-900/40 dark:text-amber-300 border-amber-200 dark:border-amber-800",
    navigatepage: "bg-blue-100 text-blue-700 dark:bg-blue-900/40 dark:text-blue-300 border-blue-200 dark:border-blue-800",
    rolecenter: "bg-emerald-100 text-emerald-700 dark:bg-emerald-900/40 dark:text-emerald-300 border-emerald-200 dark:border-emerald-800",
    card: "bg-indigo-100 text-indigo-700 dark:bg-indigo-900/40 dark:text-indigo-300 border-indigo-200 dark:border-indigo-800",
    list: "bg-cyan-100 text-cyan-700 dark:bg-cyan-900/40 dark:text-cyan-300 border-cyan-200 dark:border-cyan-800",
    document: "bg-rose-100 text-rose-700 dark:bg-rose-900/40 dark:text-rose-300 border-rose-200 dark:border-rose-800",
    cardpart: "bg-teal-100 text-teal-700 dark:bg-teal-900/40 dark:text-teal-300 border-teal-200 dark:border-teal-800",
    listpart: "bg-sky-100 text-sky-700 dark:bg-sky-900/40 dark:text-sky-300 border-sky-200 dark:border-sky-800",
    api: "bg-slate-100 text-slate-700 dark:bg-slate-800 dark:text-slate-300 border-slate-300 dark:border-slate-700"
  };

  let allTemplates = $derived.by(() => {
    catalogEpoch;
    return listPageTemplates();
  });

  // Strictly filter to ONLY templates matching the opened page type. All other templates are hidden.
  let filteredTemplates = $derived.by(() => {
    let list = allTemplates.filter((t) => matchesPageType(t.pageType, currentPageType, t));

    if (selectedCategory !== "all") {
      list = list.filter((t) => t.category === selectedCategory);
    }

    const q = searchQuery.trim().toLowerCase();
    if (q) {
      list = list.filter(
        (t) =>
          t.title.toLowerCase().includes(q) ||
          t.description.toLowerCase().includes(q) ||
          t.archetype.toLowerCase().includes(q) ||
          t.pageType.toLowerCase().includes(q) ||
          t.highlights.some((h) => h.toLowerCase().includes(q))
      );
    }

    return list;
  });

  let selectedTemplate = $derived(
    filteredTemplates.find((t) => t.id === selectedTemplateId) ||
      filteredTemplates[0] ||
      null
  );

  // Auto-select when list changes and selected is not present
  $effect(() => {
    if (filteredTemplates.length > 0 && !filteredTemplates.some((t) => t.id === selectedTemplateId)) {
      selectedTemplateId = filteredTemplates[0].id;
    }
  });

  // Generated source preview (same string Apply writes into the designer)
  let activeGeneratedSource = $derived(
    selectedTemplate ? generatePageSource(selectedTemplate, pageName, currentPageType) : ""
  );
  let applyPreview = $derived(
    activeGeneratedSource ? extractTemplatePreview(activeGeneratedSource) : null
  );

  async function handleRestore() {
    try {
      await onRestore?.();
      isOpen = false;
      toastStore.add({
        kind: "success",
        title: "Original Design Restored",
        message: "Applied template has been removed and original page design restored."
      });
    } catch (err) {
      toastStore.add({
        kind: "error",
        title: "Failed to Restore Design",
        message: err?.message || String(err)
      });
    }
  }

  async function handleApply() {
    if (!selectedTemplate || !activeGeneratedSource) return;
    isApplying = true;
    try {
      await onApply?.(activeGeneratedSource, selectedTemplate);
      isOpen = false;
      toastStore.add({
        kind: "success",
        title: "Template Applied",
        message: `Applied "${selectedTemplate.title}". Click Apply to save, or Ctrl+Z to restore the previous design.`
      });
    } catch (err) {
      toastStore.add({
        kind: "error",
        title: "Failed to Apply Template",
        message: err?.message || String(err)
      });
    } finally {
      isApplying = false;
    }
  }

  function refreshCatalog(selectId) {
    catalogEpoch += 1;
    if (selectId) selectedTemplateId = selectId;
  }

  function handleExportSelected() {
    if (!selectedTemplate) return;
    downloadTemplatePack(
      [selectedTemplate],
      `${selectedTemplate.id}.bos-page-template.json`
    );
    toastStore.add({
      kind: "success",
      title: "Template Exported",
      message: `Downloaded "${selectedTemplate.title}" as a reusable pack.`
    });
  }

  function handleExportFiltered() {
    if (!filteredTemplates.length) return;
    downloadTemplatePack(
      filteredTemplates,
      `bos-page-templates-${filteredTemplates.length}.json`
    );
    toastStore.add({
      kind: "success",
      title: "Templates Exported",
      message: `Downloaded ${filteredTemplates.length} template(s) from the current filter.`
    });
  }

  async function handleImportFile(e) {
    const file = e.target?.files?.[0];
    e.target.value = "";
    if (!file) return;
    try {
      const text = await file.text();
      const imported = parseTemplatePack(text);
      let lastId = null;
      for (const t of imported) {
        upsertUserTemplate(t);
        lastId = t.id;
      }
      refreshCatalog(lastId);
      toastStore.add({
        kind: "success",
        title: "Templates Imported",
        message: `Imported ${imported.length} template(s) into your local library.`
      });
    } catch (err) {
      toastStore.add({
        kind: "error",
        title: "Import Failed",
        message: err?.message || String(err)
      });
    }
  }

  function openSaveAs() {
    if (!String(currentSource || "").trim()) {
      toastStore.add({
        kind: "warning",
        title: "Nothing to Save",
        message: "Open a page with source before saving it as a template."
      });
      return;
    }
    saveAsTitle = pageName || "My Page Template";
    saveAsCategory = selectedCategory !== "all" ? selectedCategory : "entity";
    saveAsOpen = true;
  }

  function confirmSaveAs() {
    try {
      const saved = upsertUserTemplate(
        templateFromPageSource(currentSource, {
          title: saveAsTitle.trim() || pageName || "My Page Template",
          category: saveAsCategory || "entity",
          pageType: currentPageType
        })
      );
      saveAsOpen = false;
      refreshCatalog(saved.id);
      toastStore.add({
        kind: "success",
        title: "Template Saved",
        message: `"${saved.title}" is now in your local template library. Export it to share.`
      });
    } catch (err) {
      toastStore.add({
        kind: "error",
        title: "Save Failed",
        message: err?.message || String(err)
      });
    }
  }

  function handleDeleteUserTemplate() {
    if (!selectedTemplate?.userOwned) return;
    const id = selectedTemplate.id;
    const title = selectedTemplate.title;
    removeUserTemplate(id);
    refreshCatalog(null);
    toastStore.add({
      kind: "success",
      title: "Template Removed",
      message: `Removed custom template "${title}".`
    });
  }

  function getIcon(iconName) {
    return iconMap[iconName] || Sparkles;
  }
</script>

<Dialog
  bind:open={isOpen}
  title="Page Templates & Archetypes"
  description="Select a template. Apply Preview shows the page structure that Apply will write."
  size="xl"
  class="max-w-6xl max-h-[92vh] overflow-hidden flex flex-col p-0"
>
  {#snippet children()}
    <div class="flex flex-col h-[75vh] min-h-[560px] -mx-5 -my-4">
      <input
        bind:this={importInputEl}
        type="file"
        accept=".json,.bos,application/json,text/plain"
        class="hidden"
        onchange={handleImportFile}
      />

      <!-- Top Filter & Search Header -->
      <div class="px-5 py-3 border-b border-slate-200 dark:border-slate-800 bg-slate-50/70 dark:bg-slate-900/60 flex flex-wrap items-center justify-between gap-3 shrink-0">
        <!-- Search Bar -->
        <div class="w-64 max-w-full">
          <SearchInput
            bind:value={searchQuery}
            placeholder="Search templates..."
            size="sm"
          />
        </div>

        <!-- Scope & Category Pills -->
        <div class="flex items-center gap-2 flex-wrap">
          <!-- Strict Page Type Scope Pill -->
          <div class="inline-flex items-center gap-1.5 px-3 py-1.5 text-xs font-semibold rounded-lg bg-indigo-50 dark:bg-indigo-950/60 text-indigo-700 dark:text-indigo-300 border border-indigo-200/80 dark:border-indigo-800/80 shadow-2xs">
            <Layout class="size-3 text-indigo-600 dark:text-indigo-400" />
            <span>Type: {currentPageType}</span>
            <span class="text-[10px] px-1.5 py-0.2 rounded-full font-bold bg-indigo-200/60 dark:bg-indigo-900/80 text-indigo-800 dark:text-indigo-200">
              {filteredTemplates.length}
            </span>
          </div>

          <span class="text-xs text-slate-400">|</span>

          <!-- Category Filter Pills -->
          <FilterPills
            items={PAGE_CATEGORIES}
            bind:value={selectedCategory}
            size="sm"
            class="max-w-md"
          />

          <span class="text-xs text-slate-400">|</span>

          <button
            type="button"
            class="inline-flex items-center gap-1 px-2.5 py-1.5 text-xs font-medium rounded-lg border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-800 text-slate-700 dark:text-slate-200 hover:border-indigo-300"
            onclick={() => importInputEl?.click()}
            title="Import .json pack or .bos page"
          >
            <Upload class="size-3" />
            <span>Import</span>
          </button>
          <button
            type="button"
            class="inline-flex items-center gap-1 px-2.5 py-1.5 text-xs font-medium rounded-lg border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-800 text-slate-700 dark:text-slate-200 hover:border-indigo-300 disabled:opacity-40"
            onclick={handleExportFiltered}
            disabled={!filteredTemplates.length}
            title="Export all templates in the current filter"
          >
            <Download class="size-3" />
            <span>Export</span>
          </button>
          <button
            type="button"
            class="inline-flex items-center gap-1 px-2.5 py-1.5 text-xs font-medium rounded-lg border border-indigo-200 dark:border-indigo-800 bg-indigo-50 dark:bg-indigo-950/40 text-indigo-700 dark:text-indigo-300 hover:border-indigo-400 disabled:opacity-40"
            onclick={openSaveAs}
            disabled={!String(currentSource || "").trim()}
            title="Save the current page source as a reusable template"
          >
            <Save class="size-3" />
            <span>Save Page as Template</span>
          </button>
        </div>
      </div>

      {#if hasAppliedTemplate}
        <div class="px-5 py-2.5 bg-amber-50/90 dark:bg-amber-950/50 border-b border-amber-200 dark:border-amber-800 flex items-center justify-between gap-3 shrink-0">
          <div class="flex items-center gap-2 min-w-0">
            <RotateCcw class="size-4 text-amber-600 dark:text-amber-400 shrink-0" />
            <p class="text-xs text-amber-900 dark:text-amber-200 font-medium truncate">
              A template is currently applied to this page. You can restore your original page design at any time.
            </p>
          </div>
          <Button
            size="xs"
            variant="outline"
            class="border-amber-300 dark:border-amber-700 bg-white dark:bg-slate-900 text-amber-800 dark:text-amber-200 hover:bg-amber-100 dark:hover:bg-amber-900/60 shrink-0 font-medium gap-1"
            icon={RotateCcw}
            onclick={handleRestore}
          >
            Restore Original Design
          </Button>
        </div>
      {/if}

      {#if saveAsOpen}
        <div class="px-5 py-2.5 border-b border-indigo-100 dark:border-indigo-900/50 bg-indigo-50/60 dark:bg-indigo-950/30 flex flex-wrap items-end gap-2 shrink-0">
          <div class="space-y-1 min-w-[12rem] flex-1">
            <label class="text-[10px] font-semibold uppercase tracking-wider text-indigo-700 dark:text-indigo-300" for="tpl-save-title">Template title</label>
            <input
              id="tpl-save-title"
              type="text"
              bind:value={saveAsTitle}
              class="w-full px-2.5 py-1.5 text-xs rounded-md border border-indigo-200 dark:border-indigo-800 bg-white dark:bg-slate-900"
            />
          </div>
          <div class="space-y-1">
            <label class="text-[10px] font-semibold uppercase tracking-wider text-indigo-700 dark:text-indigo-300" for="tpl-save-cat">Category</label>
            <select
              id="tpl-save-cat"
              bind:value={saveAsCategory}
              class="px-2.5 py-1.5 text-xs rounded-md border border-indigo-200 dark:border-indigo-800 bg-white dark:bg-slate-900"
            >
              {#each PAGE_CATEGORIES.filter((c) => c.id !== "all") as cat}
                <option value={cat.id}>{cat.label}</option>
              {/each}
            </select>
          </div>
          <Button size="sm" onclick={confirmSaveAs}>Save</Button>
          <Button size="sm" variant="ghost" onclick={() => (saveAsOpen = false)}>Cancel</Button>
        </div>
      {/if}

      <!-- Main Dual-Pane Catalog View -->
      <div class="flex-1 min-h-0 flex overflow-hidden">
        <!-- Left Pane: Visual Thumbnail Card Catalog -->
        <div class="w-5/12 lg:w-4/12 border-r border-slate-200 dark:border-slate-800 overflow-y-auto p-3 space-y-2.5 bg-slate-50/40 dark:bg-slate-950/30">
          <div class="flex items-center justify-between px-1 text-xs text-slate-500 font-medium">
            <span>{filteredTemplates.length} Templates</span>
            <span class="text-[11px] text-indigo-600 dark:text-indigo-400 font-semibold">Strictly Scoped to {currentPageType}</span>
          </div>

          {#if filteredTemplates.length === 0}
            <div class="p-8 text-center border border-dashed border-slate-200 dark:border-slate-800 rounded-xl my-4">
              <Sparkles class="size-6 text-slate-400 mx-auto mb-2" />
              <p class="text-xs font-semibold text-slate-700 dark:text-slate-300">No {currentPageType} templates found</p>
              <button
                type="button"
                class="mt-3 text-xs text-indigo-600 hover:underline font-medium"
                onclick={() => {
                  searchQuery = "";
                  selectedCategory = "all";
                }}
              >
                Reset search & category filters
              </button>
            </div>
          {:else}
            {#each filteredTemplates as t (t.id)}
              {@const isSelected = selectedTemplate?.id === t.id}
              {@const colorClass = pageTypeColors[String(t.pageType).toLowerCase()] || pageTypeColors.card}

              <button
                type="button"
                class={"w-full text-left p-2 rounded-xl border transition-all cursor-pointer group " +
                  (isSelected
                    ? "bg-white dark:bg-slate-900 border-indigo-500 shadow-sm ring-2 ring-indigo-500/20 dark:border-indigo-400"
                    : "bg-white dark:bg-slate-900/80 border-slate-200 dark:border-slate-800 hover:border-slate-300 dark:hover:border-slate-700 hover:shadow-2xs")}
                onclick={() => (selectedTemplateId = t.id)}
              >
                <!-- Visual Wireframe Thumbnail -->
                <div class="mb-2">
                  <TemplateThumbnail id={t.id} template={t} size="sm" />
                </div>

                <!-- Clean Title & PageType Badge -->
                <div class="flex items-start justify-between gap-1.5 px-0.5">
                  <div class="min-w-0 flex-1">
                    <h4 class={"text-xs font-bold truncate " + (isSelected ? "text-indigo-600 dark:text-indigo-400" : "text-slate-900 dark:text-slate-100 group-hover:text-indigo-600")}>
                      {t.title}
                    </h4>
                    <p class="text-[10px] text-slate-500 dark:text-slate-400 truncate mt-0.5">
                      {t.archetype}
                    </p>
                  </div>
                  <div class="flex flex-col items-end gap-0.5 shrink-0">
                    <span class={"text-[9px] font-bold px-1.5 py-0.5 rounded border uppercase tracking-wider " + colorClass}>
                      {t.pageType}
                    </span>
                    {#if t.userOwned}
                      <span class="text-[9px] font-semibold px-1.5 py-0.5 rounded bg-emerald-50 text-emerald-700 border border-emerald-200 dark:bg-emerald-950/40 dark:text-emerald-300 dark:border-emerald-800">
                        Local
                      </span>
                    {/if}
                  </div>
                </div>
              </button>
            {/each}
          {/if}
        </div>

        <!-- Right Pane: Large Inspection & Visual Preview -->
        <div class="flex-1 min-h-0 flex flex-col bg-white dark:bg-slate-900 overflow-hidden">
          {#if selectedTemplate}
            {@const IconComp = getIcon(selectedTemplate.icon)}
            {@const colorClass = pageTypeColors[String(selectedTemplate.pageType).toLowerCase()] || pageTypeColors.card}

            <!-- Inspection Header -->
            <div class="px-5 py-3 border-b border-slate-200 dark:border-slate-800 flex items-center justify-between gap-4 shrink-0 bg-slate-50/50 dark:bg-slate-900/40">
              <div class="flex items-center gap-2.5 min-w-0">
                <div class="p-2 rounded-lg bg-indigo-50 dark:bg-indigo-950/60 text-indigo-600 dark:text-indigo-400 border border-indigo-200 dark:border-indigo-800 shrink-0">
                  <IconComp class="size-4" />
                </div>
                <div class="min-w-0">
                  <div class="flex items-center gap-2">
                    <h3 class="text-xs sm:text-sm font-bold text-slate-900 dark:text-slate-100 truncate">
                      {selectedTemplate.title}
                    </h3>
                    <span class={"text-[9px] font-bold px-1.5 py-0.5 rounded border uppercase tracking-wider shrink-0 " + colorClass}>
                      {selectedTemplate.pageType}
                    </span>
                    {#if selectedTemplate.badge}
                      <span class="text-[9px] font-semibold px-1.5 py-0.5 rounded bg-amber-50 text-amber-700 border border-amber-200 dark:bg-amber-950/40 dark:text-amber-300 dark:border-amber-800 shrink-0">
                        {selectedTemplate.badge}
                      </span>
                    {/if}
                    {#if selectedTemplate.userOwned}
                      <span class="text-[9px] font-semibold px-1.5 py-0.5 rounded bg-emerald-50 text-emerald-700 border border-emerald-200 dark:bg-emerald-950/40 dark:text-emerald-300 dark:border-emerald-800 shrink-0">
                        Local
                      </span>
                    {/if}
                  </div>
                  <p class="text-[11px] text-slate-500 dark:text-slate-400 truncate mt-0.5">
                    {selectedTemplate.archetype}
                  </p>
                </div>
              </div>

              <!-- Tab Switcher: Visual Preview vs BOS Source -->
              <div class="flex items-center rounded-lg border border-slate-200 dark:border-slate-700 p-0.5 bg-slate-100 dark:bg-slate-800 shrink-0">
                <button
                  type="button"
                  class={"px-3 py-1 text-xs font-semibold rounded-md transition-colors inline-flex items-center gap-1.5 " +
                    (previewTab === "preview"
                      ? "bg-white text-indigo-600 shadow-xs dark:bg-slate-900 dark:text-indigo-300"
                      : "text-slate-600 dark:text-slate-400 hover:text-slate-900")}
                  onclick={() => (previewTab = "preview")}
                >
                  <Eye class="size-3" />
                  <span>Apply Preview</span>
                </button>
                <button
                  type="button"
                  class={"px-3 py-1 text-xs font-semibold rounded-md transition-colors inline-flex items-center gap-1.5 " +
                    (previewTab === "code"
                      ? "bg-white text-indigo-600 shadow-xs dark:bg-slate-900 dark:text-indigo-300"
                      : "text-slate-600 dark:text-slate-400 hover:text-slate-900")}
                  onclick={() => (previewTab = "code")}
                >
                  <Code2 class="size-3" />
                  <span>BOS Source</span>
                </button>
              </div>
            </div>

            <!-- Inspection Body -->
            <div class="flex-1 min-h-0 overflow-y-auto p-4 sm:p-5 flex flex-col">
              {#if previewTab === "preview"}
                <div class="h-full flex flex-col justify-between space-y-4">
                  <!-- Source-bound apply preview (exact structure Apply will deliver) -->
                  <div class="flex-1 min-h-0 overflow-y-auto flex items-start justify-center p-3 rounded-xl border border-slate-200/80 dark:border-slate-800 bg-slate-50/70 dark:bg-slate-950/40">
                    <TemplateApplyPreview preview={applyPreview} />
                  </div>

                  <!-- Crisp Context & Capabilities Footer -->
                  <div class="shrink-0 space-y-2.5">
                    <p class="text-xs text-slate-600 dark:text-slate-300 leading-relaxed font-medium">
                      {selectedTemplate.description}
                    </p>

                    <div class="flex flex-wrap items-center gap-1.5">
                      {#each selectedTemplate.highlights as h}
                        <span class="inline-flex items-center gap-1 text-[11px] px-2.5 py-0.5 rounded-full bg-slate-100 dark:bg-slate-800 text-slate-700 dark:text-slate-300 border border-slate-200 dark:border-slate-700/80 font-medium">
                          <Check class="size-3 text-emerald-600 dark:text-emerald-400" />
                          <span>{h}</span>
                        </span>
                      {/each}
                    </div>

                    {#if isDirty}
                      <div class="flex items-center gap-2 p-2 rounded-lg border border-amber-200 bg-amber-50/70 dark:border-amber-800 dark:bg-amber-950/30 text-amber-800 dark:text-amber-200 text-xs">
                        <AlertTriangle class="size-3.5 shrink-0 text-amber-600 dark:text-amber-400" />
                        <span>Unsaved edits will be replaced. After Apply Template, use Ctrl+Z or Undo to restore the previous design.</span>
                      </div>
                    {/if}
                  </div>
                </div>
              {:else}
                <!-- Source Code View -->
                <div class="h-full flex flex-col">
                  <div class="flex items-center justify-between pb-2 text-xs text-slate-500 font-mono">
                    <span>// page {pageName || selectedTemplate.defaultPageName}.bos</span>
                    <span>{activeGeneratedSource.split('\n').length} lines</span>
                  </div>
                  <pre class="flex-1 p-3.5 rounded-lg border border-slate-200 dark:border-slate-800 bg-slate-950 text-slate-100 text-xs font-mono overflow-auto leading-relaxed selection:bg-indigo-800"><code>{activeGeneratedSource}</code></pre>
                </div>
              {/if}
            </div>
          {:else}
            <div class="flex-1 flex items-center justify-center p-8 text-slate-400">
              Select a template to inspect details.
            </div>
          {/if}
        </div>
      </div>
    </div>
  {/snippet}

  {#snippet footer()}
    <div class="flex items-center justify-between w-full gap-3 flex-wrap">
      <div class="text-xs text-slate-500">
        {#if selectedTemplate}
          Archetype: <span class="font-semibold text-slate-700 dark:text-slate-300">{selectedTemplate.title}</span>
        {/if}
      </div>
      <div class="flex items-center gap-2 flex-wrap">
        <Button
          variant="ghost"
          size="sm"
          icon={Download}
          disabled={!selectedTemplate}
          onclick={handleExportSelected}
          title="Export selected template"
        >
          Export Selected
        </Button>
        {#if selectedTemplate?.userOwned}
          <Button
            variant="ghost"
            size="sm"
            icon={Trash2}
            onclick={handleDeleteUserTemplate}
            title="Remove this local template"
          >
            Delete Local
          </Button>
        {/if}
        <Button
          variant="ghost"
          size="sm"
          onclick={() => (isOpen = false)}
        >
          Cancel
        </Button>
        <Button
          size="sm"
          icon={Sparkles}
          loading={isApplying}
          disabled={!selectedTemplate}
          onclick={handleApply}
          class="bg-indigo-600 hover:bg-indigo-700 text-white shadow-xs"
        >
          Apply Template
        </Button>
      </div>
    </div>
  {/snippet}
</Dialog>