<script>
  /**
   * StudioWorkspace.svelte (Svelte 5 Runes)
   * Root Developer Studio. Chrome comes from bos-ui.
   */
  import { onMount } from "svelte";
  import {
    Table,
    Cpu,
    Workflow,
    Layout,
    ListFilter,
    GitBranch,
    FileCode,
    Plus,
    Network,
    Folder,
    Play,
    Database,
    Menu,
    Zap,
    Printer,
    Upload,
    Download,
    ArrowLeft,
    LayoutGrid,
    Trash2,
  } from "lucide-svelte";
  import { pageManifest } from "$lib/bos-ui/page-kit/loader.svelte.js";
  import { shell } from "$lib/bos-ui/shell/index.js";
  import {
    Menubar,
    MenuHelpers,
    Button,
    Tabs,
    Toolbar,
    EmptyState,
    CommandPalette,
    StatusBar,
    ToastViewport,
    AskDialog,
    Dialog,
    Input,
    Select,
  } from "$lib/bos-ui/index.js";
  import { toastStore } from "$lib/bos-ui/toast/toastStore.svelte.js";
  import { StudioApi } from "./stores/studioApi.js";
  import NavigationPane from "./NavigationPane.svelte";
  import { isTemplateObject } from "./designers/page/pageTemplateCatalog.js";
  import NewObjectModal from "./NewObjectModal.svelte";
  import ArchitectureModal from "./ArchitectureModal.svelte";
  import ArchitectureDetailCard from "./ArchitectureDetailCard.svelte";
  import ModuleTransferModal from "./ModuleTransferModal.svelte";
  import TableDesigner from "./designers/TableDesigner.svelte";
  import PageDesigner from "./designers/PageDesigner.svelte";
  import NavMenuDesigner from "./designers/NavMenuDesigner.svelte";
  import {
    QueryDesigner,
    ViewDesigner,
    StateMachineDesigner,
    PermissionSetDesigner
  } from "$lib/bos-ui/designers/index.js";
  import ReportDesigner from "./designers/ReportDesigner.svelte";
  import KindWorkspace from "./designers/KindWorkspace.svelte";
  import RelationshipsViewer from "./designers/RelationshipsViewer.svelte";
  import MonacoCodeStudio from "./code-editor/MonacoCodeStudio.svelte";
  import { studioStore, studioState, onStudioChange } from "./stores/studioStore.svelte.js";
  import { diffSummary, lineDiff } from "./studioLineDiff.js";
  import { whereUsed } from "./studioWhereUsed.js";

  let { theme = "dark" } = $props();

  let paletteOpen = $state(false);
  let pendingCloseId = $state("");
  let pendingExitStudio = $state(false);
  let deleteOpen = $state(false);
  let deleteName = $state("");
  let deletePreview = $state(null);
  let deleteError = $state("");
  let openTabs = $state([]);
  let activeTabId = $state("");
  let envBanner = $state("");
  let packageOpen = $state(false);
  let packageInfo = $state(null);
  let changeSetOpen = $state(false);
  let changeSetPreview = $state(null);
  let historyOpen = $state(false);
  let historyEntries = $state([]);
  let catalogDiff = $state("");
  let diffRows = $state([]);
  let runTrace = $state("");
  let envConfirm = $state(false);
  let destructiveConfirm = $state("");
  let dock = $state("");
  let problems = $state([]);
  let compiling = $state(false);
  let whereOpen = $state(false);
  let whereHits = $state([]);
  let runOpen = $state(false);
  let runMethod = $state("");
  let runParams = $state("{}");
  let previewRole = $state("");
  let previewRoles = $state([]);
  let sessionHistory = $state({});

  onMount(() => {
    studioStore.loadCatalog();
    fetch("/api/node/info")
      .then((res) => res.json())
      .then((info) => {
        const tenant = shell.activeTenant?.code || shell.activeTenant?.name || info.defaultTenant || "";
        envBanner = `${info.activeDatabase || "database"} · tenant ${tenant || "—"} · company ${shell.activeCompany || info.defaultCompany || "—"}`;
      })
      .catch(() => {
        envBanner = "";
      });
    return onStudioChange(() => {
      openTabs = studioState.openTabs.map((tab) => tab);
      activeTabId = studioState.activeTabId;
    });
  });

  function getTabIcon(type) {
    switch (type) {
      case "table":
      case "tableextension":
        return Table;
      case "query":
      case "view":
        return ListFilter;
      case "page":
      case "pageextension":
        return Layout;
      case "codeunit":
        return Cpu;
      case "statemachine":
        return Workflow;
      case "enum":
      case "enumextension":
        return GitBranch;
      case "report":
      case "reportextension":
        return Printer;
      default:
        return FileCode;
    }
  }

  let currentTab = $derived(openTabs.find((item) => item.id === activeTabId) ?? openTabs[0] ?? null);

  let documentTabs = $derived(
    openTabs.map((tab) => ({
      id: tab.id,
      label: tab.title,
      icon: getTabIcon(tab.type),
      dirty: tab.isDirty,
      closable: true,
    }))
  );

  let activePageActions = $derived.by(() => {
    if (currentTab?.type !== "page") return [];
    const pMeta = pageManifest.manifest?.pages?.[currentTab.title];
    return pMeta?.actions ?? [];
  });

  let commands = $derived([
    ...(activePageActions.length > 0 ? [{
      heading: `Page Actions (${currentTab.title})`,
      items: activePageActions.map((a) => ({
        id: `page-action-${a.name}`,
        label: `${a.caption || a.name} · ${a.area || "Processing"}`,
        keywords: [a.name, a.area || "", a.group || "", "action", "run", "page"],
        icon: Zap,
        action: () => {
          window.dispatchEvent(new CustomEvent("bos:execute-page-action", { detail: { name: a.name } }));
        }
      }))
    }] : []),
    {
      heading: "Commands",
      items: [
        {
          id: "new-object",
          label: "Add Architecture Component (Module, Feature, Object)...",
          shortcut: "Ctrl+N",
          icon: Plus,
          action: () => studioStore.openArchitectureModal("module"),
        },
        {
          id: "relationships",
          label: "View relationships",
          icon: Network,
          action: () => (studioStore.isRelationshipsOpen = true),
        },
        {
          id: "toggle-nav",
          label: studioStore.isNavCollapsed ? "Expand navigation" : "Collapse navigation",
          shortcut: "Ctrl+B",
          action: () => studioStore.toggleNav(),
        },
        {
          id: "exit-studio",
          label: "Close Developer Studio · back to app shell",
          shortcut: "Alt+Home",
          icon: ArrowLeft,
          action: () => requestExitStudio(),
        },
        {
          id: "showcase-ui",
          label: "Showcase UI Components",
          icon: LayoutGrid,
          action: () => openComponentShowcase(),
        },
      ],
    },
    {
      heading: "Objects",
      items: (studioStore.catalog || [])
        .filter((obj) => !isTemplateObject(obj))
        .map((obj) => ({
          id: `open-${obj.id || obj.name}`,
          label: `${obj.name} · ${obj.object_type}`,
          keywords: [obj.object_type, obj.package_name || "", obj.caption || "", obj.name],
          icon: getTabIcon(obj.object_type),
          action: () => studioStore.openObject(obj.name, "design", obj.object_type, obj.package_name),
        })),
    },
  ]);

  let menus = $derived([
    {
      id: "file",
      label: "File",
      items: [
        MenuHelpers.item("New Architecture Component...", () => studioStore.openArchitectureModal("module"), {
          icon: Plus,
          shortcut: "Ctrl+N",
        }),
        MenuHelpers.separator(),
        MenuHelpers.item("Import Module...", () => studioStore.openModuleTransfer("import"), {
          icon: Upload,
        }),
        MenuHelpers.item("Export Module...", () => studioStore.openModuleTransfer("export"), {
          icon: Download,
          disabled: !(studioStore.packages?.length > 0),
        }),
        MenuHelpers.separator(),
        MenuHelpers.item("Run", () => runActive(), {
          icon: Play,
          disabled: !studioStore.activeTabId,
        }),
        MenuHelpers.item("Delete Object...", () => openDelete(), {
          icon: Trash2,
          disabled: !studioStore.activeTabId,
        }),
        MenuHelpers.item("Close Tab", () => requestClose(studioStore.activeTabId), {
          shortcut: "Ctrl+W",
          disabled: !studioStore.activeTabId,
        }),
        MenuHelpers.separator(),
        MenuHelpers.item("Close Developer Studio", () => requestExitStudio(), {
          icon: ArrowLeft,
          shortcut: "Alt+Home",
        }),
      ],
    },
    {
      id: "view",
      label: "View",
      items: [
        MenuHelpers.item(
          studioStore.isNavCollapsed ? "Expand Navigation" : "Collapse Navigation",
          () => studioStore.toggleNav(),
          { shortcut: "Ctrl+B" }
        ),
        MenuHelpers.item("Command Palette...", () => (paletteOpen = true), { shortcut: "Ctrl+K" }),
        MenuHelpers.separator(),
        MenuHelpers.item("Relationships", () => (studioStore.isRelationshipsOpen = true), {
          icon: Network,
        }),
        MenuHelpers.item("Showcase UI Components", () => openComponentShowcase(), {
          icon: LayoutGrid,
        }),
      ],
    },
    {
      id: "database",
      label: "Database",
      items: [
        MenuHelpers.item("Database Manager...", () => shell.openDbManager(), {
          icon: Database,
        }),
        MenuHelpers.item("Environment & Context...", () => shell.openEnvironmentDialog(), {}),
        MenuHelpers.separator(),
        MenuHelpers.item("Refresh System Health", () => shell.refreshSystem(), {}),
      ],
    },
    {
      id: "build",
      label: "Build",
      items: [
        MenuHelpers.item("Apply (Compile & Sync)", () => applyActive(), {
          icon: Play,
          shortcut: "F5",
          disabled: !studioStore.activeTabId,
        }),
      ],
    },
  ]);

  function requestClose(tabId) {
    if (!tabId) return;
    const tab = studioStore.openTabs.find((item) => item.id === tabId);
    if (tab?.isDirty) {
      pendingCloseId = tabId;
      return;
    }
    studioStore.closeTab(tabId);
  }

  function activeStudioTab() {
    return (studioStore.openTabs || []).find((item) => item.id === studioStore.activeTabId) || null;
  }

  function historyKey(tab) {
    return `${tab.type}.${tab.name}`;
  }

  function rememberHistory(tab) {
    if (!tab?.name || !tab.sourceCode) return;
    const key = `bos.studio.history.${tab.type}.${tab.name}`;
    let entries = [];
    try {
      entries = JSON.parse(localStorage.getItem(key) || "[]");
    } catch {
      entries = [];
    }
    const previous = tab.details?.source_script || tab.details?.definition?.source_script || tab.sourceCode;
    entries.unshift({ at: new Date().toISOString(), source: previous });
    localStorage.setItem(key, JSON.stringify(entries.slice(0, 20)));
    const sessionKey = historyKey(tab);
    sessionHistory = {
      ...sessionHistory,
      [sessionKey]: [{ at: new Date().toISOString(), source: previous }, ...(sessionHistory[sessionKey] || [])].slice(0, 20),
    };
  }

  function openHistory() {
    const tab = activeStudioTab();
    if (!tab) return;
    let entries = [];
    try {
      entries = JSON.parse(localStorage.getItem(`bos.studio.history.${tab.type}.${tab.name}`) || "[]");
    } catch {
      entries = [];
    }
    const sessionEntries = sessionHistory[historyKey(tab)] || [];
    historyEntries = sessionEntries.length ? sessionEntries : entries;
    historyOpen = true;
  }

  function restoreHistory(entry) {
    const tab = activeStudioTab();
    if (!tab || !entry?.source) return;
    tab.sourceCode = entry.source;
    tab.isDirty = true;
    historyOpen = false;
  }

  function installedSource(tab) {
    return tab?.details?.source_script || tab?.details?.definition?.source_script || "";
  }

  function showCatalogDiff() {
    const tab = activeStudioTab();
    if (!tab) return;
    const installed = installedSource(tab);
    if (!installed) {
      catalogDiff = "The catalog has no stored source for this object.";
      diffRows = [];
    } else {
      diffRows = lineDiff(installed, tab.sourceCode || "");
      catalogDiff = diffSummary(diffRows);
    }
    dock = "diff";
  }

  function setTabMode(mode) {
    const tab = activeStudioTab();
    if (!tab) return;
    tab.mode = mode;
    studioStore.setActiveTabMode(mode);
  }

  function previewLabel(tab) {
    if (!tab) return "Preview";
    if (tab.type === "table" || tab.type === "tableextension") return "Preview";
    if (tab.type === "page" || tab.type === "pageextension") return "Preview";
    if (tab.type === "query" || tab.type === "view") return "Preview";
    if (tab.type === "report" || tab.type === "reportextension") return "Preview";
    return "Preview";
  }

  async function scaffoldMissingCodeunit(codeunitName) {
    const tab = activeStudioTab();
    if (!codeunitName || !tab) return;
    const pkg = tab.packageName || tab.details?.summary?.package_name || "bos.app";
    const cuSource = `codeunit ${codeunitName} {\n    procedure Run() {\n        Message("${codeunitName} executed successfully.");\n    }\n}\n`;
    try {
      const res = await StudioApi.applyScript(cuSource, pkg);
      if (res?.applied === false || res?.success === false) {
        throw new Error(res.message || "Failed to scaffold codeunit");
      }
      await studioStore.loadCatalog();
      toastStore.push({ tone: "success", title: "Codeunit created", description: `${codeunitName} in ${pkg}` });
      await compileActive();
    } catch (err) {
      toastStore.push({ tone: "danger", title: "Scaffold failed", description: err.message || String(err) });
    }
  }

  async function compileActive() {
    const tab = activeStudioTab();
    if (!tab?.sourceCode) {
      problems = [{ severity: "error", message: "This object has no source to compile." }];
      dock = "problems";
      return problems;
    }
    compiling = true;
    try {
      const preview = await StudioApi.compileScript(tab.sourceCode, tab.packageName || tab.details?.summary?.package_name || "bos.app");
      problems = preview.diagnostics || [];
      dock = "problems";
      return problems;
    } catch (err) {
      problems = [{ severity: "error", message: err.message || "Compile failed" }];
      dock = "problems";
      return problems;
    } finally {
      compiling = false;
    }
  }

  function openWhereUsed() {
    const tab = activeStudioTab();
    if (!tab) return;
    whereHits = whereUsed(studioStore.catalog || [], tab.name);
    whereOpen = true;
  }

  function proceduresOf(tab) {
    const methods = tab?.details?.definition?.methods;
    if (Array.isArray(methods) && methods.length) {
      return methods.map((method) => method.name || method).filter(Boolean);
    }
    const names = [];
    const regex = /(?:procedure|function)\s+([A-Za-z_][A-Za-z0-9_]*)\s*\(/g;
    let match;
    const source = tab?.sourceCode || "";
    while ((match = regex.exec(source)) !== null) names.push(match[1]);
    return names;
  }

  function previewActive() {
    const tab = activeStudioTab();
    if (!tab) return;
    if ((tab.type === "query" || tab.type === "view") && tab.isDirty) {
      toastStore.push({
        tone: "warning",
        title: "Apply first",
        description: "Preview runs the installed object. Apply the draft before previewing it.",
      });
      return;
    }
    if (tab.type === "codeunit" || tab.type === "job" || tab.type === "wasmplugin") {
      const procedures = proceduresOf(tab);
      runMethod = procedures[0] || "";
      runParams = "{}";
      runOpen = true;
      return;
    }
    setTabMode("preview");
  }

  async function openPackagePanel() {
    const tab = activeStudioTab();
    const pkg = tab?.packageName || "bos.app";
    try {
      const packages = await StudioApi.listPackages();
      const list = Array.isArray(packages) ? packages : packages.packages || [];
      packageInfo = list.find((item) => (item.package_id || item.id || item.name) === pkg) || { package_id: pkg };
      packageOpen = true;
    } catch (err) {
      toastStore.push({ tone: "danger", title: "Package", description: err.message });
    }
  }

  async function previewChangeSet() {
    const dirty = (studioStore.openTabs || []).filter((tab) => tab.isDirty && tab.sourceCode);
    if (!dirty.length) {
      toastStore.push({ tone: "warning", title: "Change set", description: "No dirty tabs." });
      return;
    }
    const pkg = dirty[0].packageName || "bos.app";
    try {
      changeSetPreview = await StudioApi.compileScript(dirty.map((tab) => tab.sourceCode).join("\n\n"), pkg);
      if ((changeSetPreview.diagnostics || []).some((d) => (d.severity || "error") === "error")) {
        changeSetOpen = true;
        return;
      }
      changeSetOpen = true;
    } catch (err) {
      toastStore.push({ tone: "danger", title: "Change set", description: err.message });
    }
  }

  async function applyChangeSet() {
    const dirty = (studioStore.openTabs || []).filter((tab) => tab.isDirty && tab.sourceCode);
    if (!dirty.length) return;
    const pkg = dirty[0].packageName || "bos.app";
    if ((changeSetPreview?.diagnostics || []).some((d) => (d.severity || "error") === "error")) {
      toastStore.push({ tone: "danger", title: "Change set blocked", description: "Fix the problems before applying." });
      return;
    }
    try {
      await StudioApi.applyScripts(dirty.map((tab) => tab.sourceCode), pkg);
      for (const tab of dirty) {
        rememberHistory(tab);
        tab.isDirty = false;
      }
      changeSetOpen = false;
      await studioStore.loadCatalog();
      toastStore.push({ tone: "success", title: "Change set applied", description: `${dirty.length} objects` });
    } catch (err) {
      toastStore.push({ tone: "danger", title: "Change set failed", description: err.message });
    }
  }

  async function shipActive() {
    const tab = activeStudioTab();
    if (!tab?.sourceCode) return;
    const pkg = tab.packageName || "bos.app";
    try {
      await StudioApi.applyScript(tab.sourceCode, pkg);
      await StudioApi.republishPackage(pkg);
      tab.isDirty = false;
      toastStore.push({ tone: "success", title: "Shipped", description: pkg });
    } catch (err) {
      toastStore.push({ tone: "danger", title: "Ship failed", description: err.message });
    }
  }

  async function runActive() {
    const tab = activeStudioTab();
    if (!tab) return;
    if (tab.type === "enum" || tab.type === "enumextension") {
      toastStore.push({
        tone: "info",
        title: "Enum",
        description: "An enum runs as the option list on a field that uses it.",
      });
      return;
    }
    if (tab.type === "codeunit") {
      previewActive();
      return;
    }
    try {
      const definition = { ...(tab.details?.definition || {}) };
      if (runMethod) definition.method = runMethod;
      if (runParams) {
        try {
          definition.params = JSON.parse(runParams);
        } catch {
          throw new Error("Run arguments must be JSON.");
        }
      }
      const result = await StudioApi.runObject(tab.type, tab.name, definition);
      runTrace = JSON.stringify(result, null, 2);
      dock = "trace";
      toastStore.push({ tone: "success", title: "Ran", description: `${tab.type} ${tab.name}` });
    } catch (err) {
      runTrace = err.message || "Run failed";
      dock = "trace";
      toastStore.push({ tone: "danger", title: "Run failed", description: err.message });
    }
  }

  async function confirmRun() {
    runOpen = false;
    await runActiveForDialog();
  }

  async function runActiveForDialog() {
    const tab = activeStudioTab();
    if (!tab) return;
    try {
      let params = {};
      try {
        params = JSON.parse(runParams || "{}");
      } catch {
        throw new Error("Run arguments must be JSON.");
      }
      const definition = { ...(tab.details?.definition || {}), method: runMethod, params };
      const result = await StudioApi.runObject(tab.type, tab.name, definition);
      runTrace = JSON.stringify(result, null, 2);
      dock = "trace";
      setTabMode("preview");
    } catch (err) {
      runTrace = err.message || "Run failed";
      dock = "trace";
    }
  }

  async function applyActive(allowDestructive = false) {
    const tab = activeStudioTab();
    if (!tab) return;
    const pkg = tab.packageName || tab.details?.summary?.package_name || "bos.app";
    const script = tab.sourceCode || "";
    if (!script.trim()) {
      toastStore.push({
        tone: "warning",
        title: "Nothing to apply",
        description: "Switch to Code or make a change in the designer before applying.",
      });
      return;
    }
    try {
      const preview = await StudioApi.compileScript(script, pkg);
      problems = preview.diagnostics || [];
      const errors = problems.filter((d) => (d.severity || "error") === "error");
      if (errors.length) {
        dock = "problems";
        toastStore.push({
          tone: "danger",
          title: "Apply blocked",
          description: errors[0].message || "Fix the problems before applying.",
        });
        return;
      }
      const db = shell.activeDatabase || "";
      if (db && !/dev/i.test(db) && !envConfirm) {
        envConfirm = true;
        toastStore.push({
          tone: "warning",
          title: "Confirm environment",
          description: `Apply again to write into ${db}.`,
        });
        return;
      }
      envConfirm = false;
      rememberHistory(tab);
      await StudioApi.applyScript(script, pkg, { allowDestructive });
      StudioApi.clearMetaObjectCache(tab.name);
      tab.isDirty = false;
      await studioStore.loadCatalog();
      toastStore.push({
        tone: "success",
        title: "Applied",
        description: `${tab.type} ${tab.name} compiled and synchronized with PostgreSQL.`,
      });
    } catch (err) {
      if (err.status === 409 && !allowDestructive) {
        destructiveConfirm = err.message || "This change deletes or converts existing data.";
        return;
      }
      toastStore.push({
        tone: "danger",
        title: "Apply failed",
        description: err.message || "Failed to apply changes.",
      });
    }
  }

  async function openDelete() {
    const tab = activeStudioTab();
    if (!tab) return;
    deleteName = "";
    deleteError = "";
    deletePreview = null;
    deleteOpen = true;
    try {
      deletePreview = await StudioApi.deleteMetaObject(tab.name, { dryRun: true, packageName: tab.packageName || "" });
    } catch (err) {
      deleteError = err.message || "This object is not in the catalog.";
    }
  }

  async function confirmDelete() {
    const tab = activeStudioTab();
    if (!tab || deleteName !== tab.name) return;
    try {
      const result = await StudioApi.deleteMetaObject(tab.name, { allowDestructive: true, packageName: tab.packageName || "" });
      if (result.dependents?.length) {
        deletePreview = result;
        deleteError = `Still used by ${result.dependents.join(", ")}`;
        return;
      }
      if (!result.deleted) {
        deletePreview = result;
        deleteError = "The delete did not complete.";
        return;
      }
      deleteOpen = false;
      studioStore.closeTab(tab.id);
      await studioStore.loadCatalog();
      toastStore.push({ tone: "success", title: "Deleted", description: tab.name });
    } catch (err) {
      deleteError = err.message;
    }
  }

  function exitToAppShell() {
    pendingExitStudio = false;
    shell.navigate("/");
  }

  function requestExitStudio() {
    const hasDirty = (studioStore.openTabs || []).some((tab) => tab.isDirty);
    if (hasDirty) {
      pendingExitStudio = true;
      return;
    }
    exitToAppShell();
  }

  function openComponentShowcase() {
    if (typeof window === "undefined") return;
    window.open("/showcase.html", "_blank", "noopener,noreferrer");
  }

  $effect(() => {
    const tabId = activeTabId;
    dock = "";
    catalogDiff = "";
    diffRows = [];
    runTrace = "";
    problems = [];
    previewRole = "";
    if (!tabId) return;
  });

  $effect(() => {
    if (currentTab?.mode !== "preview" || (currentTab.type !== "page" && currentTab.type !== "pageextension")) return;
    let cancelled = false;
    Promise.all([
      fetch("/api/entities/Role?limit=50").then((res) => (res.ok ? res.json() : [])),
      fetch("/api/entities/PermissionSet?limit=50").then((res) => (res.ok ? res.json() : [])).catch(() => []),
    ]).then(([roles, sets]) => {
      if (cancelled) return;
      const roleRows = Array.isArray(roles) ? roles : roles.records || roles.rows || roles.data || [];
      const setRows = Array.isArray(sets) ? sets : sets.records || sets.rows || sets.data || [];
      previewRoles = [
        ...roleRows.map((row) => row.code || row.name || row.role),
        ...setRows.map((row) => row.code || row.name || row.permission_set),
      ].filter(Boolean);
    }).catch(() => {
      if (!cancelled) previewRoles = [];
    });
    return () => {
      cancelled = true;
    };
  });

  $effect(() => {
    const onKey = (event) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "b") {
        event.preventDefault();
        studioStore.toggleNav();
      }
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "n") {
        event.preventDefault();
        studioStore.isNewObjectModalOpen = true;
      }
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s") {
        event.preventDefault();
        applyActive();
      }
      if ((event.ctrlKey || event.metaKey) && event.key === "Tab") {
        event.preventDefault();
        const tabs = studioStore.openTabs || [];
        if (tabs.length > 1) {
          const index = tabs.findIndex((item) => item.id === studioStore.activeTabId);
          const next = tabs[(index + 1) % tabs.length];
          studioStore.activeTabId = next.id;
        }
      }
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "w") {
        event.preventDefault();
        requestClose(studioStore.activeTabId);
      }
      if (event.altKey && (event.key === "Home" || event.code === "Home")) {
        event.preventDefault();
        requestExitStudio();
      }
      if (event.key === "F5") {
        const activeTab = activeStudioTab();
        if (activeTab) {
          event.preventDefault();
          applyActive();
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });
</script>

<div class="w-full h-full flex flex-col bg-slate-100/70 dark:bg-slate-950 text-slate-900 dark:text-slate-100 overflow-hidden font-sans">
  {#if envBanner}
    <div class="px-3 py-1 text-[11px] border-b border-slate-200 dark:border-slate-800 bg-amber-50 dark:bg-amber-950/40 text-amber-900 dark:text-amber-100">
      Environment: {envBanner}
    </div>
  {/if}
  <div class="flex items-center border-b border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900">
    <Button
      variant="ghost"
      size="xs"
      iconOnly
      icon={Menu}
      class="md:hidden shrink-0 ml-1.5"
      aria-label="Toggle objects navigation"
      onclick={() => studioStore.toggleNav()}
    />
    <div class="flex-1 min-w-0">
      <Menubar menus={menus} />
    </div>
  </div>

  <div class="flex-1 flex min-h-0">
    <NavigationPane />
    <main class="flex-1 flex flex-col min-w-0 min-h-0 bg-white dark:bg-slate-950">
      {#if openTabs.length > 0}
        {@const tab = openTabs.find((item) => item.id === activeTabId) ?? openTabs[0]}
        <div class="flex items-end justify-between gap-2 border-b border-slate-200 dark:border-slate-800 bg-slate-50 dark:bg-slate-900 px-1 pt-0.5">
          <Tabs
            class="flex-1 min-w-0"
            value={tab.id}
            variant="document"
            items={documentTabs}
            onValueChange={(id) => {
              if (id) studioStore.activeTabId = id;
            }}
            onClose={requestClose}
          />
        </div>
        <Toolbar label="Studio command bar" class="h-auto min-h-10 flex-wrap gap-y-1 py-1">
          <span class="px-1 text-[11px] font-semibold truncate max-w-[14rem]">
            {tab.type} · {tab.name}{tab.packageName ? ` · ${tab.packageName}` : ""}{tab.isDirty ? " · dirty" : ""}
          </span>
          <Button size="xs" variant={tab.mode === "design" || tab.mode === "datasheet" ? "secondary" : "ghost"} disabled={!currentTab} onclick={() => setTabMode("design")}>Design</Button>
          <Button size="xs" variant={tab.mode === "code" ? "secondary" : "ghost"} disabled={!currentTab} onclick={() => setTabMode("code")}>Code</Button>
          <Button size="xs" variant={tab.mode === "preview" ? "secondary" : "ghost"} disabled={!currentTab} onclick={previewActive}>{previewLabel(tab)}</Button>
          {#if tab.mode === "preview" && (tab.type === "page" || tab.type === "pageextension")}
            <Select
              bind:value={previewRole}
              options={[{ value: "", label: "Current session" }, ...previewRoles.map((role) => ({ value: role, label: role }))]}
            />
          {/if}
          <Button size="xs" variant="ghost" disabled={!currentTab} onclick={() => window.dispatchEvent(new CustomEvent("bos:studio-undo"))}>Undo</Button>
          <Button size="xs" variant="ghost" disabled={!currentTab} onclick={() => window.dispatchEvent(new CustomEvent("bos:studio-redo"))}>Redo</Button>
          <span class="flex-1"></span>
          <Button size="xs" variant="secondary" loading={compiling} disabled={!currentTab} onclick={compileActive}>Compile</Button>
          <Button size="xs" disabled={!currentTab} onclick={() => applyActive()}>Apply</Button>
          <Button size="xs" variant="secondary" disabled={!currentTab} onclick={shipActive}>Ship</Button>
          <Button size="xs" variant="ghost" disabled={!currentTab} onclick={compileActive}>
            Problems{problems.length ? ` (${problems.filter((item) => (item.severity || "error") === "error").length})` : ""}
          </Button>
          <Button size="xs" variant="ghost" disabled={!currentTab} onclick={openHistory}>History</Button>
          <Button size="xs" variant="ghost" disabled={!currentTab} onclick={showCatalogDiff}>Diff</Button>
          <Button size="xs" variant="ghost" disabled={!currentTab} onclick={openWhereUsed}>Where used</Button>
          <Button size="xs" variant="ghost" onclick={previewChangeSet}>Change set</Button>
          <Button size="xs" variant="ghost" onclick={openPackagePanel}>Package</Button>
        </Toolbar>

        <div class="flex-1 min-h-0 overflow-hidden bg-white dark:bg-slate-950">
          {#each openTabs as tab (tab.id)}
            {#if tab.id === activeTabId}
                {#if tab.type === "table" || tab.type === "tableextension"}
                  {#if tab.mode === "code"}
                    <MonacoCodeStudio
                      objectName={tab.name}
                      objectType={tab.type}
                      packageName={tab.packageName || tab.details?.summary?.package_name || "bos.app"}
                      bind:content={tab.sourceCode}
                      focusLine={tab.focusLine || 0}
                      detailsLoaded={Boolean(tab.detailsLoaded)}
                      {theme}
                      onDesign={() => {
                        tab.mode = "design";
                        studioStore.setActiveTabMode("design");
                      }}
                      onChange={() => (tab.isDirty = true)}
                      onApplySuccess={() => (tab.isDirty = false)}
                    />
                  {:else}
                    <TableDesigner
                      tableName={tab.name}
                      sourceCode={tab.sourceCode}
                      objectDetails={tab.details}
                      detailsLoaded={Boolean(tab.detailsLoaded)}
                      packageName={tab.packageName || tab.details?.summary?.package_name || "bos.app"}
                      bind:mode={tab.mode}
                      bind:isDirty={tab.isDirty}
                      onSourceChange={(script) => {
                        tab.sourceCode = script;
                      }}
                      onJumpToCode={(_script, line) => {
                        tab.focusLine = line || 0;
                        tab.mode = "code";
                        studioStore.setActiveTabMode("code");
                      }}
                    />
                  {/if}
              {:else if tab.type === "query"}
                {#if tab.mode === "code"}
                  <MonacoCodeStudio
                    objectName={tab.name}
                    objectType={tab.type}
                    packageName={tab.packageName || tab.details?.summary?.package_name || "bos.app"}
                    bind:content={tab.sourceCode}
                    focusLine={tab.focusLine || 0}
                    detailsLoaded={Boolean(tab.detailsLoaded)}
                    {theme}
                    onDesign={() => (tab.mode = "design")}
                    onChange={() => (tab.isDirty = true)}
                    onApplySuccess={() => (tab.isDirty = false)}
                  />
                {:else}
                  <QueryDesigner
                    queryName={tab.name}
                    sourceCode={tab.sourceCode}
                    packageName={tab.packageName || tab.details?.summary?.package_name || "bos.app"}
                    bind:isDirty={tab.isDirty}
                    bind:mode={tab.mode}
                    onSourceChange={(script) => {
                      tab.sourceCode = script;
                    }}
                    onJumpToCode={(_script, line) => {
                      tab.focusLine = line || 0;
                      tab.mode = "code";
                    }}
                  />
                {/if}
              {:else if tab.type === "view"}
                {#if tab.mode === "code"}
                  <MonacoCodeStudio
                    objectName={tab.name}
                    objectType={tab.type}
                    packageName={tab.packageName || tab.details?.summary?.package_name || "bos.app"}
                    bind:content={tab.sourceCode}
                    focusLine={tab.focusLine || 0}
                    detailsLoaded={Boolean(tab.detailsLoaded)}
                    {theme}
                    onDesign={() => (tab.mode = "design")}
                    onChange={() => (tab.isDirty = true)}
                    onApplySuccess={() => (tab.isDirty = false)}
                  />
                {:else}
                  <ViewDesigner
                    viewName={tab.name}
                    sourceCode={tab.sourceCode}
                    packageName={tab.packageName || tab.details?.summary?.package_name || "bos.app"}
                    bind:isDirty={tab.isDirty}
                    bind:mode={tab.mode}
                    onSourceChange={(script) => {
                      tab.sourceCode = script;
                    }}
                    onJumpToCode={(_script, line) => {
                      tab.focusLine = line || 0;
                      tab.mode = "code";
                    }}
                  />
                {/if}
              {:else if tab.type === "page" || tab.type === "pageextension"}
                {#if tab.mode === "code"}
                  <MonacoCodeStudio
                    objectName={tab.name}
                    objectType={tab.type}
                    packageName={tab.packageName || tab.details?.summary?.package_name || "bos.app"}
                    bind:content={tab.sourceCode}
                    focusLine={tab.focusLine || 0}
                    detailsLoaded={Boolean(tab.detailsLoaded)}
                    {theme}
                    onDesign={() => (tab.mode = "design")}
                    onChange={() => (tab.isDirty = true)}
                    onApplySuccess={() => (tab.isDirty = false)}
                  />
                {:else}
                  <PageDesigner
                    pageName={tab.name}
                    sourceCode={tab.sourceCode}
                    packageName={tab.packageName || tab.details?.summary?.package_name || "bos.app"}
                    previewRole={previewRole}
                    bind:mode={tab.mode}
                    bind:isDirty={tab.isDirty}
                    onSourceChange={(script) => {
                      tab.sourceCode = script;
                    }}
                    onJumpToCode={(_script, line) => {
                      tab.focusLine = line || 0;
                      tab.mode = "code";
                    }}
                  />
                {/if}
              {:else if tab.type === "statemachine" || tab.type === "statemachineextension"}
                {#if tab.mode === "code"}
                  <MonacoCodeStudio
                    objectName={tab.name}
                    objectType={tab.type}
                    packageName={tab.packageName || tab.details?.summary?.package_name || "bos.app"}
                    bind:content={tab.sourceCode}
                    focusLine={tab.focusLine || 0}
                    detailsLoaded={Boolean(tab.detailsLoaded)}
                    {theme}
                    onDesign={() => (tab.mode = "design")}
                    onChange={() => (tab.isDirty = true)}
                    onApplySuccess={() => (tab.isDirty = false)}
                  />
                {:else}
                  <StateMachineDesigner
                    stateMachineName={tab.name}
                    sourceCode={tab.sourceCode}
                    packageName={tab.packageName || tab.details?.summary?.package_name || "bos.app"}
                    bind:mode={tab.mode}
                    bind:isDirty={tab.isDirty}
                    onSourceChange={(script) => {
                      tab.sourceCode = script;
                    }}
                    onJumpToCode={(_script, line) => {
                      tab.focusLine = line || 0;
                      tab.mode = "code";
                    }}
                  />
                {/if}
              {:else if tab.type === "permissionset"}
                {#if tab.mode === "code"}
                  <MonacoCodeStudio
                    objectName={tab.name}
                    objectType={tab.type}
                    packageName={tab.packageName || tab.details?.summary?.package_name || "bos.app"}
                    bind:content={tab.sourceCode}
                    focusLine={tab.focusLine || 0}
                    detailsLoaded={Boolean(tab.detailsLoaded)}
                    {theme}
                    onDesign={() => (tab.mode = "design")}
                    onChange={() => (tab.isDirty = true)}
                    onApplySuccess={() => (tab.isDirty = false)}
                  />
                {:else}
                  <PermissionSetDesigner
                    permissionSetName={tab.name}
                    sourceCode={tab.sourceCode}
                    packageName={tab.packageName || tab.details?.summary?.package_name || "bos.app"}
                    bind:mode={tab.mode}
                    bind:isDirty={tab.isDirty}
                    onSourceChange={(script) => {
                      tab.sourceCode = script;
                    }}
                    onJumpToCode={(_script, line) => {
                      tab.focusLine = line || 0;
                      tab.mode = "code";
                    }}
                  />
                {/if}
              {:else if tab.type === "navmenu" || tab.type === "menu"}
                {#if tab.mode === "code"}
                  <MonacoCodeStudio
                    objectName={tab.name}
                    objectType={tab.type}
                    packageName={tab.packageName || tab.details?.summary?.package_name || "bos.app"}
                    bind:content={tab.sourceCode}
                    focusLine={tab.focusLine || 0}
                    detailsLoaded={Boolean(tab.detailsLoaded)}
                    {theme}
                    onDesign={() => (tab.mode = "design")}
                    onChange={() => (tab.isDirty = true)}
                    onApplySuccess={() => (tab.isDirty = false)}
                  />
                {:else}
                  <NavMenuDesigner
                    menuName={tab.name}
                    sourceCode={tab.sourceCode}
                    packageName={tab.packageName || tab.details?.summary?.package_name || "bos.app"}
                    bind:mode={tab.mode}
                    bind:isDirty={tab.isDirty}
                    onSourceChange={(script) => {
                      tab.sourceCode = script;
                    }}
                    onJumpToCode={(_script, line) => {
                      tab.focusLine = line || 0;
                      tab.mode = "code";
                    }}
                  />
                {/if}
              {:else if tab.type === "report" || tab.type === "reportextension"}
                {#if tab.mode === "code"}
                  <MonacoCodeStudio
                    objectName={tab.name}
                    objectType={tab.type}
                    packageName={tab.packageName || tab.details?.summary?.package_name || "bos.app"}
                    bind:content={tab.sourceCode}
                    focusLine={tab.focusLine || 0}
                    detailsLoaded={Boolean(tab.detailsLoaded)}
                    {theme}
                    onDesign={() => (tab.mode = "design")}
                    onChange={() => (tab.isDirty = true)}
                    onApplySuccess={() => (tab.isDirty = false)}
                  />
                {:else}
                  <ReportDesigner
                    reportName={tab.name}
                    sourceCode={tab.sourceCode}
                    packageName={tab.packageName || tab.details?.summary?.package_name || "bos.app"}
                    details={tab.details}
                    {theme}
                    bind:mode={tab.mode}
                    bind:isDirty={tab.isDirty}
                    onSourceChange={(script) => {
                      tab.sourceCode = script;
                    }}
                    onJumpToCode={(_script, line) => {
                      tab.focusLine = line || 0;
                      tab.mode = "code";
                    }}
                  />
                {/if}
              {:else if tab.mode === "code"}
                <MonacoCodeStudio
                  objectName={tab.name}
                  objectType={tab.type}
                  packageName={tab.packageName || tab.details?.summary?.package_name || "bos.app"}
                  bind:content={tab.sourceCode}
                  focusLine={tab.focusLine || 0}
                  detailsLoaded={Boolean(tab.detailsLoaded)}
                  {theme}
                  onDesign={() => (tab.mode = "design")}
                  onChange={() => (tab.isDirty = true)}
                  onApplySuccess={() => (tab.isDirty = false)}
                />
              {:else}
                <KindWorkspace
                  objectName={tab.name}
                  objectType={tab.type}
                  sourceCode={tab.sourceCode}
                  detailsLoaded={Boolean(tab.detailsLoaded)}
                  mode={tab.mode}
                  packageName={tab.packageName || tab.details?.summary?.package_name || "bos.app"}
                  bind:isDirty={tab.isDirty}
                  onSourceChange={(script) => {
                    tab.sourceCode = script;
                  }}
                  onJumpToCode={(_script, line) => {
                    tab.focusLine = line || 0;
                    tab.mode = "code";
                  }}
                />
              {/if}
            {/if}
          {/each}
        </div>
      {:else}
        <div class="flex-1 min-h-0 overflow-hidden bg-slate-50/50 dark:bg-slate-900/30 p-3">
          <EmptyState
            class="h-full"
            icon={Folder}
            title="BOS Developer Studio"
            description="Pick an object from the navigation tree, or create one. Ctrl+K jumps to any object."
          >
            <Button icon={Plus} onclick={() => (studioStore.isNewObjectModalOpen = true)}>
              Create Meta-Object
            </Button>
            <Button variant="secondary" icon={Network} onclick={() => (studioStore.isRelationshipsOpen = true)}>
              View Relationships
            </Button>
          </EmptyState>
        </div>
      {/if}

      <StatusBar
        leading={[
          { id: "objects", label: `${studioStore.objectCounts.total} objects`, tone: studioStore.catalogError ? "danger" : "success" },
          { id: "error", label: studioStore.catalogError || "Catalog synced" },
        ]}
        trailing={[
          {
            id: "tab",
            label: currentTab
              ? ((currentTab.type === "table" || currentTab.type === "tableextension") && currentTab.mode === "preview"
                ? `table · preview${currentTab.isDirty ? " · dirty" : ""} · live rows`
                : `${currentTab.type} · ${currentTab.mode || "design"}${currentTab.isDirty ? " · dirty" : ""}`)
              : "No document",
          },
          {
            id: "problems",
            label: `${problems.filter((item) => (item.severity || "error") === "error").length} errors`,
            tone: problems.some((item) => (item.severity || "error") === "error") ? "danger" : "success",
          },
          {
            id: "company",
            label: `${shell.activeTenant?.code || shell.activeTenant?.name || "tenant"} · ${shell.activeCompany || "company"}`,
          },
          { id: "palette", label: "Ctrl+K", onClick: () => (paletteOpen = true) },
        ]}
      />
    </main>
  </div>
</div>

<ToastViewport />
<CommandPalette bind:open={paletteOpen} groups={commands} recentKey="bos.studio.recent" />
<ArchitectureModal />
<ArchitectureDetailCard />
<ModuleTransferModal />
<NewObjectModal />
<RelationshipsViewer bind:isOpen={studioStore.isRelationshipsOpen} />

<Dialog bind:open={deleteOpen} title="Delete this object?" size="lg">
  <div class="space-y-3 text-sm">
    <p>Type <span class="font-mono">{activeStudioTab()?.name}</span> to delete it from the catalog and drop its database object.</p>
    {#if deleteError}
      <p class="text-rose-600">{deleteError}</p>
    {/if}
    {#if deletePreview?.matches?.length}
      <p class="text-rose-600">This name is in more than one package: {deletePreview.matches.join(", ")}. Choose the package on the object tab and delete again.</p>
    {/if}
    {#if deletePreview?.dependents?.length}
      <ul class="text-xs text-rose-700">
        {#each deletePreview.dependents as item}
          <li>Used by {item}</li>
        {/each}
      </ul>
    {/if}
    {#each deletePreview?.schema_sync?.blocked || deletePreview?.schema_sync?.steps || [] as step}
      <p class="font-mono text-[11px]">{step.risk} {step.action}: {step.sql}</p>
    {/each}
    <Input bind:value={deleteName} placeholder="Object name" />
    <div class="flex justify-end gap-2">
      <Button variant="secondary" onclick={() => (deleteOpen = false)}>Cancel</Button>
      <Button
        variant="destructive"
        disabled={deleteName !== activeStudioTab()?.name || Boolean(deletePreview?.dependents?.length) || Boolean(deletePreview?.matches?.length)}
        onclick={confirmDelete}
      >Delete</Button>
    </div>
  </div>
</Dialog>

{#if dock === "problems"}
  <div class="max-h-40 overflow-auto border-t px-3 py-2 text-xs">
    <div class="mb-1 font-semibold">Problems</div>
    {#each problems as problem}
      {@const missingCu = (problem.code === "BOS3004" || String(problem.message || "").includes("Codeunit '")) ? String(problem.message || "").match(/Codeunit '([^']+)'/)?.[1] : ""}
      <div class="flex items-center justify-between gap-2">
        <button type="button" class="block text-left" onclick={() => currentTab && (currentTab.focusLine = problem.line || 1) && setTabMode("code")}>
          {problem.severity || "error"}: {problem.message}
        </button>
        {#if missingCu}
          <Button size="xs" variant="secondary" onclick={() => scaffoldMissingCodeunit(missingCu)}>Scaffold {missingCu}</Button>
        {/if}
      </div>
    {:else}
      <div>No problems. Compile checks the open source without saving it.</div>
    {/each}
  </div>
{:else if dock === "diff"}
  <div class="max-h-40 overflow-auto border-t px-3 py-2 text-xs font-mono">
    <div class="mb-1 font-sans font-semibold">{catalogDiff}</div>
    {#each diffRows.filter((row) => row.kind !== "same").slice(0, 80) as row}
      <div class={row.kind === "added" ? "text-emerald-700" : "text-rose-700"}>{row.kind === "added" ? "+" : "-"} {row.text}</div>
    {/each}
  </div>
{:else if dock === "trace" && runTrace}
  <pre class="max-h-40 overflow-auto border-t px-3 py-2 text-[11px] font-mono bg-slate-950 text-slate-100">{runTrace}</pre>
{/if}

<Dialog bind:open={packageOpen} title="Package" size="md">
  <div class="space-y-2 text-xs">
    <div>Id: {packageInfo?.package_id || packageInfo?.id || packageInfo?.name || "—"}</div>
    <div>Version: {packageInfo?.version || packageInfo?.manifest?.version || "—"}</div>
    <div>Dependencies: {(packageInfo?.dependencies || packageInfo?.manifest?.dependencies || []).join(", ") || "none"}</div>
    <div class="flex gap-2">
      <Button size="xs" variant="secondary" onclick={async () => { const id = packageInfo?.package_id || packageInfo?.id; if (id) await StudioApi.exportPackage(id); }}>Export</Button>
      <Button size="xs" variant="secondary" onclick={async () => { const id = packageInfo?.package_id || packageInfo?.id; if (id) packageInfo = { ...packageInfo, preview: await StudioApi.republishPackage(id, { dryRun: true }) }; }}>Install dry-run</Button>
      <Button size="xs" onclick={shipActive}>Ship</Button>
    </div>
    {#if packageInfo?.preview}
      <pre class="max-h-40 overflow-auto">{JSON.stringify(packageInfo.preview, null, 2)}</pre>
    {/if}
  </div>
</Dialog>

<Dialog bind:open={changeSetOpen} title="Change set" size="lg">
  <div class="space-y-2 text-xs">
    <div>{(changeSetPreview?.schema_sync?.steps || []).length} schema steps</div>
    {#each changeSetPreview?.schema_sync?.blocked || [] as step}
      <div class="text-rose-600">{step.description || step.kind || JSON.stringify(step)}</div>
    {/each}
    {#each changeSetPreview?.diagnostics || [] as diag}
      <div>{diag.severity}: {diag.message}</div>
    {/each}
    <Button size="xs" onclick={applyChangeSet}>Apply change set</Button>
  </div>
</Dialog>

<Dialog bind:open={historyOpen} title={currentTab ? `History · ${currentTab.name}` : "Object history"} size="md">
  <div class="space-y-2 text-xs">
    <div>Previous source for this object in this session and this browser. Restore does not Apply.</div>
    {#each historyEntries as entry}
      <div class="flex items-center justify-between gap-2">
        <span>{entry.at}</span>
        <Button size="xs" variant="secondary" onclick={() => restoreHistory(entry)}>Restore</Button>
      </div>
    {:else}
      <div>No saved versions yet. Apply stores the previous source here.</div>
    {/each}
  </div>
</Dialog>

<Dialog bind:open={whereOpen} title={currentTab ? `Where used · ${currentTab.name}` : "Where used"} size="md">
  <div class="space-y-2 text-xs">
    {#each whereHits as hit}
      <button type="button" class="block text-left underline" onclick={() => { studioStore.openObject(hit.name, "design", hit.object_type, hit.package_name); whereOpen = false; }}>
        {hit.object_type} {hit.name}
      </button>
    {:else}
      <div>No catalog object mentions this name.</div>
    {/each}
  </div>
</Dialog>

<Dialog bind:open={runOpen} title="Run" size="md">
  <div class="space-y-2 text-xs">
    <Select
      label="Procedure"
      bind:value={runMethod}
      options={(proceduresOf(currentTab) || []).map((name) => ({ value: name, label: name }))}
    />
    <Input label="Arguments (JSON)" bind:value={runParams} />
    <div class="flex justify-end gap-2">
      <Button size="xs" variant="secondary" onclick={() => (runOpen = false)}>Cancel</Button>
      <Button size="xs" onclick={confirmRun}>Run</Button>
    </div>
  </div>
</Dialog>

<AskDialog
  bind:open={() => Boolean(destructiveConfirm), (next) => { if (!next) destructiveConfirm = ""; }}
  tone="danger"
  title="Apply a destructive schema change?"
  description={destructiveConfirm}
  confirmLabel="Apply anyway"
  onConfirm={() => {
    destructiveConfirm = "";
    applyActive(true);
  }}
  onCancel={() => (destructiveConfirm = "")}
/>

<AskDialog
  bind:open={() => Boolean(pendingCloseId), (next) => { if (!next) pendingCloseId = ""; }}
  tone="danger"
  title="Close without saving?"
  description="This document has unsaved changes. Closing it drops the draft."
  confirmLabel="Close"
  onConfirm={() => {
    studioStore.closeTab(pendingCloseId);
    pendingCloseId = "";
  }}
  onCancel={() => (pendingCloseId = "")}
/>

<AskDialog
  bind:open={pendingExitStudio}
  tone="danger"
  title="Leave Developer Studio?"
  description="You have unsaved studio documents. Leaving returns to the app shell and drops those drafts."
  confirmLabel="Back to App Shell"
  onConfirm={exitToAppShell}
  onCancel={() => (pendingExitStudio = false)}
/>
