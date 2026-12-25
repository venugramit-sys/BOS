<script>
  /**
   * WYSIWYG page designer (Svelte 5 runes).
   * - Develop: drag fields and controls, edit every property; changes are span edits of the `.bos`
   *   source (comments and formatting kept), applied with "Apply".
   * - Customize: super-user layer for everyone on this database (caption, visibility, importance,
   *   order, style, icons, added table fields), published with "Publish".
   * The canvas is the real compiled page (design build) with real records.
   */
  import { onMount, untrack } from "svelte";
  import { Code2, Monitor, Smartphone, Tablet, Maximize2, Rocket, RotateCcw, Columns2, Sparkles, UserCheck, PanelLeft, PanelRight, PanelLeftClose, PanelRightClose, Sliders, X } from "lucide-svelte";
  import MonacoCodeStudio from "../code-editor/MonacoCodeStudio.svelte";
  import { Button, Banner, Spinner } from "$lib/bos-ui/index.js";
  import { pageManifest } from "$lib/bos-ui/page-kit/loader.svelte.js";
  import DesignerCanvas from "./page/DesignerCanvas.svelte";
  import LayersPanel from "./page/LayersPanel.svelte";
  import Outline from "./page/Outline.svelte";
  import Toolbox from "./page/Toolbox.svelte";
  import PropertyPanel from "./page/PropertyPanel.svelte";
  import BreadcrumbBar from "./page/BreadcrumbBar.svelte";
  import ActionBuilderModal from "./page/ActionBuilderModal.svelte";
  import PageTemplateModal from "./page/PageTemplateModal.svelte";
  import { PageDesignerModel } from "./page/designer-model.svelte.js";
  import { shell } from "$lib/bos-ui/shell/index.js";

  let {
    pageName = "",
    sourceCode = "",
    packageName = "bos.app",
    onSourceChange = null,
    onJumpToCode = null,
    mode = $bindable("design"),
    isDirty = $bindable(false),
    previewRole = "",
    theme = "dark"
  } = $props();

  const model = untrack(() => new PageDesignerModel({ name: pageName, packageName, onSourceChange: (src) => onSourceChange?.(src) }));
  let leftTab = $state("layers");
  let showLeftPanel = $state(typeof window === "undefined" || window.innerWidth >= 768);
  let showRightPanel = $state(typeof window === "undefined" || window.innerWidth >= 768);
  let root = $state(null);
  let viewMode = $state("design"); // "design" | "split"
  let isActionModalOpen = $state(false);
  let isTemplateModalOpen = $state(false);
  let modalDefaultArea = $state("Processing");
  let modalDefaultGroup = $state("");
  let modalActionToEdit = $state(null);
  let simulatedPersona = $state("");
  $effect(() => {
    simulatedPersona = previewRole || "";
  });
  $effect(() => {
    if (mode === "preview") model.setMode("preview");
    else if (mode === "design") model.setMode("develop");
  });
  let previewRoles = $state([]);
  let previewContext = $state("");

  $effect(() => {
    window.__bos_preview_role = simulatedPersona || "";
    return () => {
      window.__bos_preview_role = "";
    };
  });

  $effect(() => {
    fetch("/api/node/info")
      .then((res) => res.json())
      .then((info) => {
        previewContext = `${info.activeDatabase || ""} · ${shell.activeTenant?.code || shell.activeTenant?.name || ""} · ${shell.activeCompany || ""}`;
      })
      .catch(() => {});
    fetch("/api/entities/Role?limit=50")
      .then((res) => (res.ok ? res.json() : []))
      .then((data) => {
        const rows = Array.isArray(data) ? data : data.records || data.rows || data.data || [];
        previewRoles = rows.map((row) => row.code || row.name || row.role).filter(Boolean);
      })
      .catch(() => {
        previewRoles = [];
      });
  });

  // Ensure docked desktop property sheet is visible when an element is selected; never auto-open mobile modal backdrop
  $effect(() => {
    if (model.selected && (typeof window === "undefined" || window.innerWidth >= 768)) {
      showRightPanel = true;
    }
  });

  function openActionModal(area = "Processing", group = "", actionName = null) {
    modalDefaultArea = area || "Processing";
    modalDefaultGroup = group || "";
    if (actionName) {
      const act = model.compiled?.actions?.find((a) => a.name.toLowerCase() === actionName.toLowerCase());
      modalActionToEdit = act || { name: actionName };
    } else {
      modalActionToEdit = null;
    }
    isActionModalOpen = true;
  }

  // The Studio resolves the object's package after the tab opens; Apply must store the object there.
  $effect(() => {
    model.packageName = packageName || "bos.app";
  });

  // Unsaved designer work keeps the Studio tab marked (close / switch warnings).
  $effect(() => {
    isDirty = model.dirty;
  });

  onMount(() => {
    pageManifest.start();
    model.init(untrack(() => sourceCode));
    const undo = () => model.undo();
    const redo = () => model.redo();
    window.addEventListener("bos:studio-undo", undo);
    window.addEventListener("bos:studio-redo", redo);
    const handleOpenActionModal = (e) => {
      openActionModal(e.detail?.area, e.detail?.group, e.detail?.actionName);
    };
    const handleSelectAction = (e) => {
      if (e.detail?.name) {
        model.selected = `action:${e.detail.name}`;
        showRightPanel = true;
      }
    };
    window.addEventListener("bos:open-action-builder", handleOpenActionModal);
    window.addEventListener("bos:select-action", handleSelectAction);
    return () => {
      window.removeEventListener("bos:open-action-builder", handleOpenActionModal);
      window.removeEventListener("bos:select-action", handleSelectAction);
      window.removeEventListener("bos:studio-undo", undo);
      window.removeEventListener("bos:studio-redo", redo);
    };
  });

  // The Studio fetches the object source asynchronously; pick it up once it arrives.
  let mounted = false;
  $effect(() => {
    const src = sourceCode;
    if (!mounted) {
      mounted = true;
      return;
    }
    untrack(() => model.sourceLoaded(src));
  });

  const VIEWPORTS = [
    { id: "phone", label: "Phone (375px)", icon: Smartphone },
    { id: "tablet", label: "Tablet (768px)", icon: Tablet },
    { id: "desktop", label: "Desktop (1280px)", icon: Monitor },
    { id: "full", label: "Full width", icon: Maximize2 }
  ];

  function onKey(e) {
    const mod = e.ctrlKey || e.metaKey;
    if (!mod) return;
    // Only while this designer is the visible tab, and never inside text fields (their own undo / typing).
    if (!root || root.offsetParent === null) return;
    const t = e.target;
    if (t instanceof HTMLElement && (t.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(t.tagName))) return;
    if (t instanceof Node && t !== document.body && !root.contains(t)) return;
    const k = e.key.toLowerCase();
    if (k === "z" && !e.shiftKey) {
      e.preventDefault();
      model.undo();
    } else if (k === "y" || (k === "z" && e.shiftKey)) {
      e.preventDefault();
      model.redo();
    }
  }

  function shellTenant() {
    try {
      const env = JSON.parse(localStorage.getItem("bos_environment") || "null");
      return env?.tenantId || "";
    } catch {
      return "";
    }
  }

  function shellCompany() {
    try {
      const env = JSON.parse(localStorage.getItem("bos_environment") || "null");
      return env?.companyName || "";
    } catch {
      return "";
    }
  }

  function jumpToCode(line = null) {
    const node = model.selectedNode;
    onJumpToCode?.(model.source, line ?? node?.line ?? model.object?.line ?? 0);
    mode = "code";
  }
</script>

<svelte:window onkeydown={onKey} />

<div class="flex h-full min-h-0 flex-col bg-white text-slate-800 dark:bg-slate-900 dark:text-slate-100" bind:this={root}>
  <!-- toolbar -->
  <div class="flex flex-wrap items-center gap-2 border-b border-slate-200 px-3 py-2 dark:border-slate-800">
    <div class="mr-2 min-w-0">
      <div class="truncate text-sm font-semibold">{model.compiled?.caption ?? pageName}</div>
      <div class="font-mono text-[10px] text-slate-400">{model.objectKind} {pageName}{model.objectKind === "pageextension" ? ` → ${model.targetPage}` : ""}</div>
    </div>

    <div class="inline-flex rounded-md border border-slate-200 dark:border-slate-700" role="radiogroup" aria-label="Preview width">
      {#each VIEWPORTS as v (v.id)}
        <button type="button" role="radio" aria-checked={model.viewport === v.id} title={v.label} aria-label={v.label} class={"p-1.5 " + (model.viewport === v.id ? "bg-indigo-50 text-indigo-600 dark:bg-indigo-950 dark:text-indigo-300" : "text-slate-500")} onclick={() => (model.viewport = v.id)}>
          <v.icon class="size-3.5" />
        </button>
      {/each}
    </div>

    {#if model.busy}<Spinner size="sm" label="Updating" />{/if}

    <div class="inline-flex rounded-md bg-slate-100 p-0.5 dark:bg-slate-800" role="radiogroup" aria-label="Layout view">
      <button
        type="button"
        class={"rounded px-2.5 py-1 text-xs font-semibold " + (viewMode === "design" ? "bg-white text-indigo-600 shadow-xs dark:bg-slate-950 dark:text-indigo-300" : "text-slate-600 dark:text-slate-300")}
        onclick={() => (viewMode = "design")}
        title="Visual Designer Only"
      >
        Canvas
      </button>
      <button
        type="button"
        class={"inline-flex items-center gap-1 rounded px-2.5 py-1 text-xs font-semibold " + (viewMode === "split" ? "bg-white text-indigo-600 shadow-xs dark:bg-slate-950 dark:text-indigo-300" : "text-slate-600 dark:text-slate-300")}
        onclick={() => (viewMode = "split")}
        title="Side-by-Side Dual View (Monaco + Canvas)"
      >
        <Columns2 class="size-3" /> Split
      </button>
    </div>

    <div class="ml-auto flex items-center gap-1.5">
      {#if model.hasAppliedTemplate}
        <Button
          size="xs"
          variant="outline"
          class="border-amber-300 dark:border-amber-700 bg-amber-50/70 dark:bg-amber-950/40 text-amber-700 dark:text-amber-300 hover:bg-amber-100 dark:hover:bg-amber-900/60 font-medium gap-1"
          icon={RotateCcw}
          title="Restore Original Design (Revert applied template)"
          onclick={() => model.restoreOriginalDesign()}
        >
          <span class="hidden sm:inline">Restore Design</span>
        </Button>
      {/if}
      <Button
        size="xs"
        variant="ghost"
        icon={Sparkles}
        title="Page Templates & Ready-Made Archetypes"
        onclick={() => (isTemplateModalOpen = true)}
      >
        <span class="hidden sm:inline">Templates</span>
      </Button>
      <Button
        size="xs"
        variant={showLeftPanel ? "secondary" : "ghost"}
        icon={PanelLeft}
        title="Toggle Layers & Elements Panel"
        onclick={() => (showLeftPanel = !showLeftPanel)}
      >
        <span class="hidden md:inline">Layers</span>
      </Button>
      <Button
        size="xs"
        variant={showRightPanel ? "secondary" : "ghost"}
        icon={Sliders}
        title="Toggle Properties Panel"
        onclick={() => (showRightPanel = !showRightPanel)}
      >
        <span class="hidden md:inline">Properties</span>
      </Button>
    </div>
  </div>

  <!-- Hierarchical DOM / Control Ancestry Bar -->
  <BreadcrumbBar {model} />

  {#if model.apiPage}
    <div class="px-3 pt-2">
      <Banner tone="info" title="API page">
        <p class="text-xs">API pages publish data to integrations and have no user interface, so there is nothing to lay out visually. Their fields and actions are edited in code.</p>
        <div class="mt-2"><Button size="xs" variant="secondary" icon={Code2} onclick={() => jumpToCode()}>Open in code</Button></div>
      </Banner>
    </div>
  {/if}
  {#if model.parseError}
    <div class="px-3 pt-2">
      <Banner tone="warning" title="The page source has a syntax error">
        <p class="font-mono text-xs">{model.parseError.message}</p>
        <p class="mt-1 text-xs">
          {model.showingPublished ? "The canvas shows the published page (read-only) until the source parses again." : "Visual editing is paused until the source parses."}
        </p>
        <div class="mt-2"><Button size="xs" variant="secondary" icon={Code2} onclick={() => jumpToCode(model.parseError.line || null)}>Fix in code{model.parseError.line ? ` (line ${model.parseError.line})` : ""}</Button></div>
      </Banner>
    </div>
  {/if}
  {#if model.error}
    <div class="px-3 pt-2"><Banner tone="danger" title="Designer" dismissible onDismiss={() => (model.error = "")}><p class="text-xs">{model.error}</p></Banner></div>
  {/if}
  {#if model.notice}
    <div class="px-3 pt-2"><Banner tone="info" dismissible onDismiss={() => (model.notice = "")}><p class="text-xs">{model.notice}</p></Banner></div>
  {/if}

  <!-- body -->
  {#if viewMode === "split"}
    <div class="grid min-h-0 flex-1 grid-cols-1 lg:grid-cols-2 divide-y lg:divide-y-0 lg:divide-x divide-slate-200 dark:divide-slate-800">
      <div class="min-h-[20rem] flex flex-col min-h-0 overflow-hidden">
        <MonacoCodeStudio
          objectName={pageName}
          objectType={model.objectKind || "page"}
          packageName={packageName}
          bind:content={model.source}
          focusLine={model.selectedNode?.line || 0}
          {theme}
          onChange={(newSrc) => {
            if (newSrc !== undefined) model.sourceLoaded(newSrc);
          }}
          onApplySuccess={() => {
            model.dirty = false;
          }}
        />
      </div>
      <div class="min-h-[20rem] flex flex-col min-h-0 overflow-hidden bg-slate-100/50 dark:bg-slate-950">
        <main class="min-h-0 flex-1 overflow-auto">
          <DesignerCanvas {model} />
        </main>
      </div>
    </div>
  {:else if model.mode === "preview"}
    <div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-slate-100/70 dark:bg-slate-950">
      <div class="flex items-center justify-between border-b border-slate-200 bg-white px-4 py-2 text-xs dark:border-slate-800 dark:bg-slate-900">
        <span class="inline-flex items-center gap-2 font-medium text-emerald-600 dark:text-emerald-400">
          <span class="relative flex size-2">
            <span class="absolute inline-flex size-full animate-ping rounded-full bg-emerald-400 opacity-75"></span>
            <span class="relative inline-flex size-2 rounded-full bg-emerald-500"></span>
          </span>
          Interactive Multi-Device Preview &middot; Live Draft{previewContext ? ` · ${previewContext}` : ""}
        </span>
        <div class="flex items-center gap-2">
          <span class="text-[11px] font-semibold text-slate-500 flex items-center gap-1">
            <UserCheck class="size-3 text-indigo-500" />
            <span>Simulate Persona:</span>
          </span>
          <span class="text-xs font-semibold text-slate-700 dark:text-slate-300">{simulatedPersona || "Current session"}</span>
        </div>
      </div>
      <main class="min-h-0 flex-1">
        <DesignerCanvas {model} {simulatedPersona} />
      </main>
    </div>
  {:else}
    <div class="relative flex min-h-0 flex-1 overflow-hidden">
      <!-- Left Sidebar: Layers & Elements (Collapsible & Responsive) -->
      {#if showLeftPanel}
        <aside class="flex w-56 xl:w-64 shrink-0 flex-col border-r border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 z-10 transition-all duration-150">
          <div class="flex items-center justify-between border-b border-slate-200 px-2 pt-1.5 dark:border-slate-800" role="tablist">
            <div class="flex gap-1">
              {#each [["layers", "Layers"], ["toolbox", "Elements"]] as [id, label] (id)}
                <button
                  type="button"
                  role="tab"
                  aria-selected={leftTab === id}
                  class={"-mb-px border-b-2 px-2.5 py-1 text-xs font-semibold transition-colors " +
                    (leftTab === id
                      ? "border-indigo-600 text-indigo-600 dark:text-indigo-400"
                      : "border-transparent text-slate-500 hover:text-slate-800 dark:hover:text-slate-200")}
                  onclick={() => (leftTab = id)}
                >
                  {label}
                </button>
              {/each}
            </div>
            <button
              type="button"
              class="p-1 text-slate-400 hover:text-slate-600 dark:hover:text-slate-200 rounded"
              title="Collapse left panel"
              onclick={() => (showLeftPanel = false)}
            >
              <PanelLeftClose class="size-3.5" />
            </button>
          </div>
          <div class="min-h-0 flex-1 overflow-y-auto p-1.5">
            {#if leftTab === "layers"}
              <LayersPanel {model} {openActionModal} />
            {:else}
              <Toolbox {model} {openActionModal} />
            {/if}
          </div>
        </aside>
      {/if}

      <!-- Center Main: Designer Canvas -->
      <main class="min-h-0 flex-1 flex flex-col overflow-hidden bg-slate-100/50 dark:bg-slate-950">
        <DesignerCanvas {model} />
      </main>

      <!-- Right Panel: Properties Inspector (Docked on md+, Overlay Drawer on <md) -->
      {#if showRightPanel}
        <!-- Desktop Docked Aside (visible on md+) -->
        <aside class="hidden md:flex w-64 xl:w-72 shrink-0 flex-col border-l border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 overflow-hidden z-10 transition-all duration-150">
          <div class="flex items-center justify-between border-b border-slate-200 px-3 py-1.5 dark:border-slate-800 bg-slate-50/70 dark:bg-slate-900/60">
            <span class="text-xs font-bold uppercase tracking-wider text-slate-600 dark:text-slate-300">Properties</span>
            <button
              type="button"
              class="p-1 text-slate-400 hover:text-slate-600 dark:hover:text-slate-200 rounded"
              title="Close properties panel"
              onclick={() => (showRightPanel = false)}
            >
              <PanelRightClose class="size-3.5" />
            </button>
          </div>
          <div class="min-h-0 flex-1 overflow-y-auto p-2.5">
            <PropertyPanel {model} />
          </div>
        </aside>

        <!-- Phone Slide-over Drawer (visible on <md) -->
        <div class="md:hidden fixed inset-0 z-50 flex justify-end bg-slate-900/25" role="dialog" aria-modal="true">
          <button
            type="button"
            class="absolute inset-0 size-full cursor-default bg-transparent"
            aria-label="Close properties drawer"
            onclick={() => (showRightPanel = false)}
          ></button>
          <div class="relative w-full max-w-sm sm:max-w-md h-full bg-white dark:bg-slate-900 shadow-2xl flex flex-col z-10 border-l border-slate-200 dark:border-slate-800 animate-in slide-in-from-right duration-150">
            <div class="flex items-center justify-between border-b border-slate-200 px-3.5 py-2.5 dark:border-slate-800 bg-slate-50 dark:bg-slate-900">
              <span class="text-xs font-bold uppercase tracking-wider text-slate-700 dark:text-slate-200">Properties Inspector</span>
              <button
                type="button"
                class="p-1 text-slate-400 hover:text-slate-600 dark:hover:text-slate-200 rounded-lg hover:bg-slate-200/60 dark:hover:bg-slate-800 transition-colors"
                onclick={() => (showRightPanel = false)}
              >
                <X class="size-4" />
              </button>
            </div>
            <div class="min-h-0 flex-1 overflow-y-auto p-3">
              <PropertyPanel {model} />
            </div>
          </div>
        </div>
      {/if}
    </div>
  {/if}

  <ActionBuilderModal
    bind:open={isActionModalOpen}
    {model}
    defaultArea={modalDefaultArea}
    defaultGroup={modalDefaultGroup}
    actionToEdit={modalActionToEdit}
  />

  <PageTemplateModal
    bind:isOpen={isTemplateModalOpen}
    currentPageType={model.ir?.page_type ?? "Card"}
    pageName={pageName}
    currentSource={model.source}
    isDirty={model.dirty}
    hasAppliedTemplate={model.hasAppliedTemplate}
    onRestore={() => model.restoreOriginalDesign()}
    onApply={(newSource, templateInfo) => model.applyTemplate(newSource, templateInfo)}
  />
</div>
