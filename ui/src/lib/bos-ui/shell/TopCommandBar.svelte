<script>
  import { cn } from "$lib/utils.js";
  import { shell } from "./shellStore.svelte.js";
  import { notificationStore } from "$lib/services/notificationStore.svelte.js";
  import { RecordNavigator } from "$lib/bos-ui/record-navigator/index.js";
  import Icon from "$lib/bos-ui/page-kit/Icon.svelte";
  import { Spinner } from "$lib/bos-ui/spinner/index.js";
  import { CommandDropdownMenu, buildActionMenuTree } from "$lib/bos-ui/menu/index.js";
  import { eventMatchesShortcut } from "$lib/bos-ui/hotkey.js";
  import {
    PanelLeft,
    Search,
    Bell,
    ChevronDown,
    Plus,
    Save,
    Trash2,
    RotateCw,
    Undo2,
    Copy,
    Download,
    FileSpreadsheet,
    Printer,
    Link,
    Info,
    Shield,
    Activity,
    Lock,
    X,
    Columns,
    CheckSquare,
    Square,
    ExternalLink,
    ArrowUpRight
  } from "lucide-svelte";

  let {
    onOpenSearch,
    user = null,
    class: className = ""
  } = $props();

  // Reactive active page bridge
  let bridge = $derived(shell.activePageBridge);
  let p = $derived(bridge?.controller ?? null);
  let actions = $derived(bridge?.actions ?? []);
  let meta = $derived(bridge?.meta ?? p?.meta ?? null);

  // Inspector state
  let isInspectorOpen = $state(false);
  let copiedToast = $state(false);

  // Active action menu disclosure ('actions' | 'related' | 'reports' | 'page' | null)
  let openMenu = $state(null);

  const byName = $derived(new Map(actions.map((a) => [a.name.toLowerCase(), a])));
  const targetOf = (a) => (a.target ? (byName.get(a.target.toLowerCase()) ?? a) : a);
  const groupCaption = (name) => meta?.action_groups?.find((g) => g.name === name)?.caption ?? name;

  const visibleActions = $derived(
    p ? actions.filter((a) => !a.in_footer_bar && p.actionVisible(targetOf(a))) : []
  );

  const promoted = $derived([]);

  const declaredProcessingActions = $derived(
    visibleActions.filter(
      (a) =>
        (a.area === "Processing" || a.area === "Promoted" || a.primary || (!a.area && a.area !== "Reporting" && a.area !== "Navigation" && a.area !== "Creation"))
    )
  );
  const declaredNavigationActions = $derived(
    visibleActions.filter((a) => a.area === "Navigation" && !a.promoted_only)
  );
  const declaredReportingActions = $derived(
    visibleActions.filter((a) => a.area === "Reporting" && !a.promoted_only)
  );
  // Creation area (NAV "New Document" / related). Must be declared — the Actions
  // menu references it and crashed with ReferenceError when missing (BM-008 P0).
  const declaredCreationActions = $derived(
    visibleActions.filter(
      (a) =>
        (a.area === "Creation" || a.area === "Create" || a.area === "NewRelated") &&
        !a.promoted_only
    )
  );

  let topPanelEl = $state(null);
  let actionsButtonEl = $state(null);
  let reportsButtonEl = $state(null);
  let menuInitialFocus = $state("first");

  const actionsMenuTree = $derived.by(() => {
    if (!p) return [];
    const areaSections = [];
    if (declaredProcessingActions.length > 0) {
      areaSections.push({ heading: "Page Processing", actions: declaredProcessingActions });
    }
    if (declaredNavigationActions.length > 0) {
      areaSections.push({ heading: "Navigation & Links", actions: declaredNavigationActions });
    }
    if (declaredCreationActions.length > 0) {
      areaSections.push({ heading: "New Related", actions: declaredCreationActions });
    }

    const builtInSections = [
      {
        heading: "Operations",
        items: [
          {
            id: "op-duplicate",
            caption: "Duplicate / Clone Record",
            icon: Copy,
            run: duplicateRecord
          },
          {
            id: "op-validate",
            caption: "Validate Record Fields",
            icon: Shield,
            run: validateRecord
          },
          ...(isDirty ? [
            {
              id: "op-revert",
              caption: "Revert Unsaved Edits",
              icon: Undo2,
              run: () => {
                openMenu = null;
                p.reload();
              }
            }
          ] : [])
        ]
      }
    ];

    return buildActionMenuTree({
      areaSections,
      actionGroups: meta?.action_groups ?? [],
      builtInSections,
      runAction,
      isEnabled: (target) => p.actionEnabled(target),
      targetOf
    });
  });

  const reportsMenuTree = $derived.by(() => {
    if (!p) return [];

    const areaSections = [];
    if (declaredReportingActions.length > 0) {
      areaSections.push({ heading: "Custom Reports", actions: declaredReportingActions });
    }

    const builtInSections = [
      {
        heading: "Exports & Output",
        items: [
          {
            id: "export-csv",
            caption: "Export to Excel (CSV)",
            icon: FileSpreadsheet,
            run: exportDataAsCsv
          },
          {
            id: "export-json",
            caption: "Export JSON Payload",
            icon: Download,
            run: exportDataAsJson
          },
          {
            id: "export-print",
            caption: "Print Record View",
            icon: Printer,
            run: printCurrentRecord
          }
        ]
      }
    ];

    return buildActionMenuTree({
      areaSections,
      actionGroups: meta?.action_groups ?? [],
      builtInSections,
      runAction,
      isEnabled: (target) => p.actionEnabled(target),
      targetOf
    });
  });

  function getTopNavItems() {
    if (!topPanelEl) return [];
    return Array.from(topPanelEl.querySelectorAll('button[data-top-nav="true"]:not([disabled])'));
  }

  function getNextNavButton(currentEl) {
    const items = getTopNavItems();
    const idx = items.indexOf(currentEl);
    if (idx === -1) return items[0];
    return items[(idx + 1) % items.length];
  }

  function getPreviousNavButton(currentEl) {
    const items = getTopNavItems();
    const idx = items.indexOf(currentEl);
    if (idx === -1) return items[items.length - 1];
    return items[(idx - 1 + items.length) % items.length];
  }

  function handleTopPanelKeyDown(e) {
    if (openMenu) return;

    const navItems = getTopNavItems();
    const activeEl = document.activeElement;
    const currentIndex = navItems.indexOf(activeEl);
    if (currentIndex === -1) return;

    if (e.key === "ArrowRight") {
      e.preventDefault();
      const nextIndex = (currentIndex + 1) % navItems.length;
      navItems[nextIndex]?.focus();
      return;
    }

    if (e.key === "ArrowLeft") {
      e.preventDefault();
      const prevIndex = (currentIndex - 1 + navItems.length) % navItems.length;
      navItems[prevIndex]?.focus();
      return;
    }

    if (e.key === "Home") {
      e.preventDefault();
      navItems[0]?.focus();
      return;
    }

    if (e.key === "End") {
      e.preventDefault();
      navItems[navItems.length - 1]?.focus();
      return;
    }

    if (e.key === "ArrowDown" || (e.key === "Enter" && activeEl?.dataset?.menuId) || (e.key === " " && activeEl?.dataset?.menuId)) {
      if (activeEl?.dataset?.menuId) {
        e.preventDefault();
        menuInitialFocus = "first";
        openMenu = activeEl.dataset.menuId;
        return;
      }
    }

    if (e.key === "ArrowUp") {
      if (activeEl?.dataset?.menuId) {
        e.preventDefault();
        menuInitialFocus = "last";
        openMenu = activeEl.dataset.menuId;
        return;
      }
    }
  }

  const editing = $derived(p ? (!p.isList && p.mode !== "view") : false);
  const hasRecord = $derived(p ? (p.isList ? Boolean(p.current && !p.current._new) : Boolean(p.original?._id)) : false);
  const isSetupOrLedger = $derived(
    Boolean(
      p?.rec?.primary_key_code === "PRIMARY" ||
      p?.rec?.id === "PRIMARY" ||
      p?.rec?.code === "PRIMARY" ||
      p?.original?.primary_key_code === "PRIMARY" ||
      meta?.table_type === "Setup" ||
      meta?.table_type === "Ledger" ||
      String(p?.table || "").toLowerCase().includes("setup") ||
      String(meta?.source_table || "").toLowerCase().includes("setup") ||
      String(meta?.name || "").toLowerCase().includes("setup") ||
      String(shell.activeTab?.id || "").toLowerCase().includes("setup") ||
      String(p?.table || "").toLowerCase().includes("ledger") ||
      String(meta?.source_table || "").toLowerCase().includes("ledger") ||
      ["auth_configuration", "security_audit_log", "user_session"].includes(String(p?.table || "").toLowerCase()) ||
      ["AuthConfigurationCard", "SecurityAuditLogList", "SessionList"].includes(String(meta?.name || ""))
    )
  );
  const canDelete = $derived(meta?.delete_allowed && hasRecord && !isSetupOrLedger);
  const isDirty = $derived(Boolean(p?.dirty));
  const isSaving = $derived(Boolean(p?.saving));
  const isLoading = $derived(Boolean(p?.loading));

  // Resolved dynamic page title
  let pageTitle = $derived(p?.caption || meta?.caption || shell.activeTab?.title || "");

  function handleDocumentClick(e) {
    if (!e.target.closest("[data-command-menu]")) {
      openMenu = null;
    }
  }

  function handleGlobalKeyDown(e) {
    // Escape closes Page Meta Inspector modal or open command menus
    if (e.key === "Escape") {
      if (isInspectorOpen) {
        e.preventDefault();
        e.stopPropagation();
        isInspectorOpen = false;
        return;
      }
      if (openMenu) {
        e.preventDefault();
        e.stopPropagation();
        openMenu = null;
        return;
      }
    }

    if (!p) return;

    // Ctrl+Alt+F1 -> Page Meta Inspector
    if ((e.ctrlKey || e.metaKey) && e.altKey && e.key === "F1") {
      e.preventDefault();
      e.stopPropagation();
      isInspectorOpen = !isInspectorOpen;
      return;
    }

    // Ctrl+S / Cmd+S -> Save
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
      e.preventDefault();
      e.stopPropagation();
      if ((p.isNew || isDirty) && !isSaving) {
        p.save();
      }
      return;
    }

    // Ctrl+P / Cmd+P -> Print Record View
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "p") {
      e.preventDefault();
      e.stopPropagation();
      if (!p.design) printCurrentRecord();
      return;
    }

    // Ctrl+N / Cmd+N -> New Record (always prevent Chrome New Window when page is active)
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "n") {
      e.preventDefault();
      e.stopPropagation();
      if (meta?.insert_allowed && !p.design) {
        p.newRecord();
      }
      return;
    }

    // F5 -> Refresh
    if (e.key === "F5") {
      e.preventDefault();
      e.stopPropagation();
      if (!isLoading) {
        p.reload();
      }
      return;
    }

    // Ctrl+PageUp -> Prev Record
    if ((e.ctrlKey || e.metaKey) && e.key === "PageUp") {
      e.preventDefault();
      e.stopPropagation();
      if (p.canNavigateRecords && p.hasPrevRecord && !p.stepping) {
        p.prevRecord();
      }
      return;
    }

    // Ctrl+PageDown -> Next Record
    if ((e.ctrlKey || e.metaKey) && e.key === "PageDown") {
      e.preventDefault();
      e.stopPropagation();
      if (p.canNavigateRecords && p.hasNextRecord && !p.stepping) {
        p.nextRecord();
      }
      return;
    }

    // Ctrl+Home -> First Record
    if ((e.ctrlKey || e.metaKey) && e.key === "Home") {
      if (p.canNavigateRecords && p.jumpToIndex) {
        e.preventDefault();
        e.stopPropagation();
        p.jumpToIndex(0);
      }
      return;
    }

    // Ctrl+End -> Last Record
    if ((e.ctrlKey || e.metaKey) && e.key === "End") {
      if (p.canNavigateRecords && p.jumpToIndex && p.siblingIds?.length) {
        e.preventDefault();
        e.stopPropagation();
        p.jumpToIndex(p.siblingIds.length - 1);
      }
      return;
    }

    // Custom .bos Page Action shortcuts
    if (!p.design && Array.isArray(actions) && actions.length > 0) {
      const target = e.target;
      const inInput = target instanceof HTMLElement && (target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName));
      for (const a of actions) {
        if (!a?.shortcut) continue;
        // Single-key non-function shortcuts without modifiers shouldn't hijack typing in inputs
        const hasMod = e.ctrlKey || e.metaKey || e.altKey || /^F\d{1,2}$/i.test(e.key);
        if (inInput && !hasMod) continue;
        if (eventMatchesShortcut(e, a.shortcut) && p.actionEnabled(a)) {
          e.preventDefault();
          e.stopPropagation();
          runAction(a);
          return;
        }
      }
    }
  }

  function runAction(a) {
    openMenu = null;
    p?.runAction(a, actions);
  }

  function exportDataAsJson() {
    openMenu = null;
    if (!p) return;
    try {
      const data = p.isList ? p.rows : p.rec;
      const jsonStr = JSON.stringify(data, null, 2);
      const blob = new Blob([jsonStr], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = `${meta?.name || "record"}_${Date.now()}.json`;
      document.body.appendChild(a);
      a.click();
      document.body.removeChild(a);
      URL.revokeObjectURL(url);
      shell.addNotification({
        title: "Export Complete",
        message: `Exported ${meta?.name || "data"} to JSON file.`,
        severity: "success"
      });
    } catch (err) {
      console.error("Export failed", err);
    }
  }

  function exportDataAsCsv() {
    openMenu = null;
    if (!p) return;
    try {
      const records = p.isList ? p.rows : [p.rec];
      if (!records.length) return;
      const headers = Object.keys(records[0]).filter((k) => !k.startsWith("_"));
      const csvLines = [
        headers.join(","),
        ...records.map((r) =>
          headers
            .map((h) => {
              const val = r[h] ?? "";
              const str = String(val).replace(/"/g, '""');
              return `"${str}"`;
            })
            .join(",")
        )
      ];
      const blob = new Blob([csvLines.join("\n")], { type: "text/csv;charset=utf-8;" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = `${meta?.name || "export"}_${Date.now()}.csv`;
      document.body.appendChild(a);
      a.click();
      document.body.removeChild(a);
      URL.revokeObjectURL(url);
      shell.addNotification({
        title: "CSV Exported",
        message: `Exported ${records.length} records to CSV.`,
        severity: "success"
      });
    } catch (err) {
      console.error("CSV Export failed", err);
    }
  }

  function printCurrentRecord() {
    openMenu = null;
    if (typeof window !== "undefined") {
      window.print();
    }
  }

  async function copyDocumentLink() {
    openMenu = null;
    try {
      const url = window.location.href;
      await navigator.clipboard.writeText(url);
      copiedToast = true;
      setTimeout(() => (copiedToast = false), 2500);
      shell.addNotification({
        title: "Link Copied",
        message: "Direct record URL copied to clipboard.",
        severity: "success"
      });
    } catch {
      copiedToast = false;
    }
  }

  function duplicateRecord() {
    openMenu = null;
    if (!p) return;
    const currentData = { ...(p.rec || {}) };
    delete currentData._id;
    delete currentData._rev;
    delete currentData.id;
    p.newRecord();
    p.rec = { ...p.rec, ...currentData };
    shell.addNotification({
      title: "Record Cloned",
      message: "Duplicated current record into a new draft.",
      severity: "info"
    });
  }

  async function validateRecord() {
    openMenu = null;
    if (!p) return;
    const res = p.validateAll ? await p.validateAll() : {
      valid: Object.keys(p.fieldErrors || {}).length === 0,
      errorCount: Object.keys(p.fieldErrors || {}).length
    };
    if (!res.valid || res.errorCount > 0) {
      shell.addNotification({
        title: "Validation Issues",
        message: `Found ${Math.max(1, res.errorCount)} invalid field(s) on this record.`,
        severity: "warning"
      });
    } else {
      shell.addNotification({
        title: "Validation Passed",
        message: "All fields meet enterprise constraints and integrity rules.",
        severity: "success"
      });
    }
  }
</script>

<svelte:window onkeydown={handleGlobalKeyDown} onclick={handleDocumentClick} />

<header
  class={cn(
    "min-h-10 sm:min-h-11 py-0.5 relative z-30 border-b border-slate-200/90 dark:border-slate-800/90 bg-white/95 dark:bg-slate-900/95 backdrop-blur-xs px-2.5 sm:px-3.5 flex flex-wrap items-center justify-between gap-2 shrink-0 select-none transition-colors",
    className
  )}
>
  <!-- 1. LEFT: Sidebar Toggle + Dynamic Page Action Ribbon (NO RED BREADCRUMBS) -->
  <div class="flex items-center gap-1.5 sm:gap-2 min-w-0 flex-1 py-1">
    <!-- Sidebar Toggle -->
    <button
      type="button"
      onclick={() => shell.toggleSidebar()}
      class="p-1.5 -ml-1 rounded-lg text-slate-500 hover:text-slate-900 dark:text-slate-400 dark:hover:text-slate-100 hover:bg-slate-100 dark:hover:bg-slate-800 transition-colors cursor-pointer shrink-0"
      title="Toggle Sidebar (Ctrl+B)"
      aria-label="Toggle Sidebar"
    >
      <PanelLeft class="size-4" />
    </button>

    <div class="h-4 w-px bg-slate-200 dark:bg-slate-800 mx-0.5 shrink-0"></div>

    <!-- Page Actions & Menus Ribbon -->
    {#if p}
      <!-- Yellow Marked Area: Page Actions & Menus Ribbon with Full Keyboard Navigation -->
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <div
        bind:this={topPanelEl}
        class="flex items-center gap-1 sm:gap-1.5 min-w-0 flex-1 select-none outline-hidden"
        role="toolbar"
        aria-label="Active Page Command Panel"
        tabindex="-1"
        onkeydown={handleTopPanelKeyDown}
      >
        <!-- Common CRUD Group (Segmented Pill Style) -->
        <div class="flex items-center rounded-lg border border-slate-200/80 dark:border-slate-700/80 bg-slate-50/80 dark:bg-slate-800/60 p-0.5 shadow-2xs shrink-0" role="group" aria-label="CRUD Operations">
          <!-- New Record -->
          {#if meta?.insert_allowed && !isSetupOrLedger}
            <button
              type="button"
              data-top-nav="true"
              onclick={() => p.newRecord()}
              class="h-6.5 sm:h-7 px-1.5 sm:px-2 xl:px-2.5 rounded-md text-xs font-medium text-slate-700 dark:text-slate-200 hover:bg-white dark:hover:bg-slate-700 hover:text-slate-900 dark:hover:text-white focus:bg-white dark:focus:bg-slate-700 focus-visible:ring-1 focus-visible:ring-indigo-500 focus:outline-hidden transition-all cursor-pointer inline-flex items-center gap-1"
              title="Create New (Ctrl+N)"
              aria-label="New Record"
            >
              <Plus class="size-3.5 text-indigo-600 dark:text-indigo-400" />
              <span class="hidden lg:inline">{p.isList && p.inlineEdit && p.embedded ? "New line" : "New"}</span>
            </button>
          {/if}

          <!-- Card View (For List pages with card_page) -->
          {#if p.isList && meta?.card_page && hasRecord}
            <button
              type="button"
              data-top-nav="true"
              onclick={() => p.openRow(p.current || p.rows[0])}
              class="h-6.5 sm:h-7 px-1.5 sm:px-2 xl:px-2.5 rounded-md text-xs font-medium text-slate-700 dark:text-slate-200 hover:bg-white dark:hover:bg-slate-700 hover:text-slate-900 dark:hover:text-white focus:bg-white dark:focus:bg-slate-700 focus-visible:ring-1 focus-visible:ring-indigo-500 focus:outline-hidden transition-all cursor-pointer inline-flex items-center gap-1"
              title="Open Card View (Enter)"
              aria-label="Open Card"
            >
              <ExternalLink class="size-3.5 text-indigo-600 dark:text-indigo-400" />
              <span class="hidden lg:inline">Card</span>
            </button>
          {/if}

          <!-- Save Record -->
          {#if editing || (p.isList && p.dirty)}
            <button
              type="button"
              data-top-nav="true"
              onclick={() => p.save()}
              disabled={p.isNew ? isSaving : !isDirty || isSaving}
              class={cn(
                "h-6.5 sm:h-7 px-2 xl:px-3 rounded-md text-xs font-medium transition-all inline-flex items-center gap-1.5 cursor-pointer focus-visible:ring-1 focus-visible:ring-indigo-500 focus:outline-hidden",
                isDirty
                  ? "bg-[var(--bos-color-primary,#4f46e5)] hover:opacity-90 focus:opacity-90 text-white font-semibold shadow-xs"
                  : "text-slate-400 dark:text-slate-500 hover:bg-white/60 dark:hover:bg-slate-700/60 opacity-60 cursor-not-allowed"
              )}
              title="Save Record (Ctrl+S)"
              aria-label="Save Record"
            >
              {#if isSaving}
                <Spinner size="xs" />
              {:else}
                <Save class="size-3.5" />
              {/if}
              <span class="hidden md:inline">Save</span>
            </button>
          {/if}

          <!-- Discard Changes (Active when dirty) -->
          {#if isDirty && hasRecord}
            <button
              type="button"
              data-top-nav="true"
              onclick={() => p.reload()}
              class="h-6.5 sm:h-7 px-1.5 sm:px-2 rounded-md text-xs font-medium text-amber-700 dark:text-amber-300 hover:bg-white dark:hover:bg-slate-700 focus:bg-white dark:focus:bg-slate-700 focus-visible:ring-1 focus-visible:ring-amber-500 focus:outline-hidden transition-all cursor-pointer inline-flex items-center gap-1"
              title="Discard Unsaved Changes (Esc)"
              aria-label="Discard Changes"
            >
              <Undo2 class="size-3.5" />
              <span class="hidden xl:inline">Discard</span>
            </button>
          {/if}

          <!-- Delete Record -->
          {#if canDelete}
            <button
              type="button"
              data-top-nav="true"
              onclick={() => p.deleteCurrent()}
              class="h-6.5 sm:h-7 px-1.5 sm:px-2 rounded-md text-xs font-medium text-slate-500 hover:text-red-600 dark:text-slate-400 dark:hover:text-red-400 hover:bg-white dark:hover:bg-slate-700 focus:bg-white dark:focus:bg-slate-700 focus-visible:ring-1 focus-visible:ring-red-500 focus:outline-hidden transition-all cursor-pointer inline-flex items-center gap-1"
              title="Delete Record (Ctrl+Delete)"
              aria-label="Delete Record"
            >
              <Trash2 class="size-3.5" />
              <span class="hidden xl:inline">Delete</span>
            </button>
          {/if}

          <!-- Refresh Record -->
          <button
            type="button"
            data-top-nav="true"
            onclick={() => p.reload()}
            disabled={isLoading}
            class="h-6.5 sm:h-7 w-6.5 sm:w-7 rounded-md text-slate-500 hover:text-slate-800 dark:text-slate-400 dark:hover:text-slate-200 hover:bg-white dark:hover:bg-slate-700 focus:bg-white dark:focus:bg-slate-700 focus-visible:ring-1 focus-visible:ring-indigo-500 focus:outline-hidden flex items-center justify-center transition-all cursor-pointer disabled:opacity-40"
            title="Refresh Data (F5)"
            aria-label="Refresh Data"
          >
            <RotateCw class={cn("size-3.5", isLoading && "animate-spin")} />
          </button>
        </div>

        <div class="h-4 w-px bg-slate-200 dark:bg-slate-800 mx-0.5 shrink-0"></div>

        <!-- High-Productivity Standard Enterprise Menus (Actions, Reports) -->
        <div class="flex items-center gap-0.5 sm:gap-1 shrink-0" data-command-menu="true">
          <!-- 1. Actions Menu -->
          <div class="relative">
            <button
              type="button"
              bind:this={actionsButtonEl}
              data-top-nav="true"
              data-menu-id="actions"
              onclick={(e) => {
                e.stopPropagation();
                menuInitialFocus = "first";
                openMenu = openMenu === "actions" ? null : "actions";
              }}
              class={cn(
                "h-7 px-2.5 rounded-md text-xs font-medium text-slate-700 dark:text-slate-200 hover:bg-slate-100 dark:hover:bg-slate-800 hover:text-slate-900 dark:hover:text-white focus:bg-slate-100 dark:focus:bg-slate-800 focus-visible:ring-1 focus-visible:ring-indigo-500 focus:outline-hidden transition-all cursor-pointer inline-flex items-center gap-1 border border-transparent hover:border-slate-200 dark:hover:border-slate-700",
                openMenu === "actions" && "bg-slate-100 dark:bg-slate-800 text-slate-900 dark:text-white border-slate-200 dark:border-slate-700 shadow-2xs"
              )}
              aria-haspopup="menu"
              aria-expanded={openMenu === "actions"}
            >
              <span>Actions</span>
              <ChevronDown class="size-3 opacity-60" />
            </button>

            {#if openMenu === "actions"}
              <CommandDropdownMenu
                items={actionsMenuTree}
                depth={0}
                triggerEl={actionsButtonEl}
                initialFocus={menuInitialFocus}
                onCloseAll={() => {
                  openMenu = null;
                  actionsButtonEl?.focus();
                }}
                onClose={() => {
                  openMenu = null;
                  actionsButtonEl?.focus();
                }}
                onNavigateAdjacent={(dir) => {
                  if (dir === "right") {
                    openMenu = "reports";
                    menuInitialFocus = "first";
                  } else {
                    openMenu = null;
                    const prevBtn = getPreviousNavButton(actionsButtonEl);
                    prevBtn?.focus();
                  }
                }}
              />
            {/if}
          </div>

          <!-- 2. Reports Menu -->
          <div class="relative">
            <button
              type="button"
              bind:this={reportsButtonEl}
              data-top-nav="true"
              data-menu-id="reports"
              onclick={(e) => {
                e.stopPropagation();
                menuInitialFocus = "first";
                openMenu = openMenu === "reports" ? null : "reports";
              }}
              class={cn(
                "h-7 px-2.5 rounded-md text-xs font-medium text-slate-700 dark:text-slate-200 hover:bg-slate-100 dark:hover:bg-slate-800 hover:text-slate-900 dark:hover:text-white focus:bg-slate-100 dark:focus:bg-slate-800 focus-visible:ring-1 focus-visible:ring-indigo-500 focus:outline-hidden transition-all cursor-pointer inline-flex items-center gap-1 border border-transparent hover:border-slate-200 dark:hover:border-slate-700",
                openMenu === "reports" && "bg-slate-100 dark:bg-slate-800 text-slate-900 dark:text-white border-slate-200 dark:border-slate-700 shadow-2xs"
              )}
              aria-haspopup="menu"
              aria-expanded={openMenu === "reports"}
            >
              <span>Reports</span>
              <ChevronDown class="size-3 opacity-60" />
            </button>

            {#if openMenu === "reports"}
              <CommandDropdownMenu
                items={reportsMenuTree}
                depth={0}
                triggerEl={reportsButtonEl}
                initialFocus={menuInitialFocus}
                onCloseAll={() => {
                  openMenu = null;
                  reportsButtonEl?.focus();
                }}
                onClose={() => {
                  openMenu = null;
                  reportsButtonEl?.focus();
                }}
                onNavigateAdjacent={(dir) => {
                  if (dir === "left") {
                    openMenu = "actions";
                    menuInitialFocus = "first";
                  } else {
                    openMenu = null;
                    const nextBtn = getNextNavButton(reportsButtonEl);
                    nextBtn?.focus();
                  }
                }}
              />
            {/if}
          </div>
        </div>
      </div>
    {/if}
  </div>

  <!-- 2. RIGHT: Interactive Record Navigator + Search + Notifications + User Profile -->
  <div class="flex items-center gap-1.5 sm:gap-2 shrink-0 pl-2 border-l border-slate-200/70 dark:border-slate-800/70 bg-white/95 dark:bg-slate-900/95">
    <!-- PROPER PLACEMENT: Interactive Record Navigation Option -->
    {#if p?.canNavigateRecords}
      {@const curIdx = (p.siblingIndex ?? 0) + 1}
      {@const totCount = p.siblingIds?.length || 1}
      <RecordNavigator
        current={curIdx}
        total={totCount}
        disabled={p.stepping}
        onFirst={() => p.jumpToIndex?.(0)}
        onPrev={() => p.prevRecord?.()}
        onNext={() => p.nextRecord?.()}
        onLast={() => p.jumpToIndex?.(totCount - 1)}
        onJump={(idx) => p.jumpToIndex?.(idx - 1)}
      />
    {/if}

    <!-- Live Dirty / Saving Status Indicator -->
    {#if isSaving}
      <span class="hidden sm:inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[10px] font-medium bg-indigo-50 dark:bg-indigo-950/70 text-indigo-700 dark:text-indigo-300 border border-indigo-200 dark:border-indigo-800 shrink-0">
        <Spinner size="xs" />
        Saving...
      </span>
    {:else if isDirty}
      <span class="inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[10px] font-medium bg-amber-50 dark:bg-amber-950/70 text-amber-800 dark:text-amber-200 border border-amber-200 dark:border-amber-800 shrink-0 animate-pulse">
        <span class="size-1.5 rounded-full bg-amber-500"></span>
        Unsaved
      </span>
    {/if}

    <!-- ⌘K Quick Search Button -->
    <button
      type="button"
      onclick={() => (onOpenSearch ? onOpenSearch() : (shell.isSearchOpen = true))}
      class="flex items-center gap-1.5 h-7 px-2 rounded-lg text-xs bg-slate-100 dark:bg-slate-800/80 hover:bg-slate-200/70 dark:hover:bg-slate-800 border border-slate-200/80 dark:border-slate-700/80 text-slate-500 dark:text-slate-400 hover:text-slate-900 dark:hover:text-slate-200 transition-all cursor-pointer shadow-2xs shrink-0"
      title="Search Actions & Records (⌘K)"
    >
      <Search class="size-3.5" />
      <span class="hidden 2xl:inline">Search</span>
      <kbd class="hidden xl:inline-flex text-[10px] font-mono px-1 py-0.2 rounded bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-700">⌘K</kbd>
    </button>

    <!-- Notifications Bell Button -->
    <button
      type="button"
      onclick={() => {
        shell.isNotificationsOpen = !shell.isNotificationsOpen;
        if (shell.isNotificationsOpen) notificationStore.markAllRead();
      }}
      class="relative p-1.5 rounded-lg text-slate-500 hover:text-slate-900 dark:text-slate-400 dark:hover:text-slate-100 hover:bg-slate-100 dark:hover:bg-slate-800 transition-colors cursor-pointer shrink-0"
      title="Notifications"
      aria-label="Notifications"
    >
      <Bell class="size-4" />
      {#if notificationStore.unreadCount > 0}
        <span class="absolute -top-0.5 -right-0.5 min-w-4 h-4 px-1 rounded-full bg-[var(--bos-color-primary,#4f46e5)] text-[10px] font-bold text-white flex items-center justify-center shadow-xs">
          {notificationStore.unreadCount > 9 ? "9+" : notificationStore.unreadCount}
        </span>
      {/if}
    </button>
  </div>
</header>

<!-- Enterprise Page Meta Inspector Modal (Ctrl+Alt+F1) -->
{#if isInspectorOpen}
  <div
    role="presentation"
    class="fixed inset-0 bg-slate-950/60 backdrop-blur-xs z-50 flex items-center justify-center p-4 animate-in fade-in-50"
    onclick={() => (isInspectorOpen = false)}
  >
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby="inspector-title"
      class="bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 rounded-xl shadow-2xl max-w-2xl w-full max-h-[85vh] flex flex-col overflow-hidden text-slate-900 dark:text-slate-100"
      onclick={(e) => e.stopPropagation()}
    >
      <!-- Modal Header -->
      <div class="px-5 py-4 border-b border-slate-200 dark:border-slate-800 flex items-center justify-between">
        <div class="flex items-center gap-2">
          <Info class="size-4 text-indigo-600 dark:text-indigo-400" />
          <h2 id="inspector-title" class="text-sm font-semibold">
            Page Diagnostics & Metadata: {meta?.name || pageTitle}
          </h2>
        </div>
        <button
          type="button"
          onclick={() => (isInspectorOpen = false)}
          class="p-1 rounded-md text-slate-400 hover:text-slate-600 dark:hover:text-slate-200 cursor-pointer"
          title="Close Inspector"
        >
          <X class="size-4" />
        </button>
      </div>

      <!-- Modal Body -->
      <div class="p-5 overflow-y-auto space-y-4 text-xs">
        <div class="grid grid-cols-2 sm:grid-cols-3 gap-3">
          <div class="p-3 rounded-lg bg-slate-50 dark:bg-slate-800/60 border border-slate-200 dark:border-slate-800">
            <span class="text-slate-400 text-[10px] uppercase font-mono">Page Name</span>
            <div class="font-medium mt-0.5 font-mono">{meta?.name || "N/A"}</div>
          </div>
          <div class="p-3 rounded-lg bg-slate-50 dark:bg-slate-800/60 border border-slate-200 dark:border-slate-800">
            <span class="text-slate-400 text-[10px] uppercase font-mono">Page Type</span>
            <div class="font-medium mt-0.5">{meta?.page_type || "Card"}</div>
          </div>
          <div class="p-3 rounded-lg bg-slate-50 dark:bg-slate-800/60 border border-slate-200 dark:border-slate-800">
            <span class="text-slate-400 text-[10px] uppercase font-mono">Source Table</span>
            <div class="font-medium mt-0.5 font-mono">{meta?.source_table || meta?.table || "AuthSetup"}</div>
          </div>
          <div class="p-3 rounded-lg bg-slate-50 dark:bg-slate-800/60 border border-slate-200 dark:border-slate-800">
            <span class="text-slate-400 text-[10px] uppercase font-mono">Insert Allowed</span>
            <div class="font-medium mt-0.5">{meta?.insert_allowed ? "Yes" : "No"}</div>
          </div>
          <div class="p-3 rounded-lg bg-slate-50 dark:bg-slate-800/60 border border-slate-200 dark:border-slate-800">
            <span class="text-slate-400 text-[10px] uppercase font-mono">Delete Allowed</span>
            <div class="font-medium mt-0.5">{meta?.delete_allowed ? "Yes" : "No"}</div>
          </div>
          <div class="p-3 rounded-lg bg-slate-50 dark:bg-slate-800/60 border border-slate-200 dark:border-slate-800">
            <span class="text-slate-400 text-[10px] uppercase font-mono">Total Actions</span>
            <div class="font-medium mt-0.5">{actions.length} declared</div>
          </div>
        </div>

        <div>
          <span class="font-semibold text-slate-700 dark:text-slate-300 block mb-1">Declared Page Actions</span>
          <div class="rounded-lg border border-slate-200 dark:border-slate-800 divide-y divide-slate-100 dark:divide-slate-800 max-h-40 overflow-y-auto">
            {#each actions as a}
              <div class="px-3 py-1.5 flex items-center justify-between text-[11px]">
                <div class="font-medium font-mono">{a.name} ({a.caption})</div>
                <div class="text-slate-400">{a.area || "Processing"}</div>
              </div>
            {/each}
          </div>
        </div>

        {#if p}
          <div>
            <span class="font-semibold text-slate-700 dark:text-slate-300 block mb-1">Active Record Payload</span>
            <pre class="p-3 rounded-lg bg-slate-900 text-slate-100 font-mono text-[11px] overflow-x-auto max-h-48 scrollbar-thin">
              {JSON.stringify(p.isList ? p.rows.slice(0, 5) : p.rec, null, 2)}
            </pre>
          </div>
        {/if}
      </div>

      <!-- Modal Footer -->
      <div class="px-5 py-3 border-t border-slate-200 dark:border-slate-800 flex justify-end">
        <button
          type="button"
          onclick={() => (isInspectorOpen = false)}
          class="px-3 py-1.5 rounded-lg text-xs font-medium bg-slate-100 dark:bg-slate-800 hover:bg-slate-200 dark:hover:bg-slate-700 transition-colors cursor-pointer"
        >
          Close
        </button>
      </div>
    </div>
  </div>
{/if}
