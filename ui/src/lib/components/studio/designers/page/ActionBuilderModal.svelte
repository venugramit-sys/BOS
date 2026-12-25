<script>
  /**
   * ActionBuilderModal.svelte
   * Enterprise Page Action & Menu Configurator for BOS Page Designer.
   * Gives developers full control to define, organize, and configure page actions:
   * - Hierarchical Area assignment (Processing, Navigation, Reporting, Creation, Promoted)
   * - Dropdown Menu Group assignment with nested menu groups
   * - Execution targets: Run Codeunit, Open Page, Standard, or Custom trigger onAction(rec, ctx)
   * - Enterprise behaviors: Promoted ribbon, primary styling, confirmation prompts, shortcuts, showWhen/enableWhen
   * - Full support for both creating new actions and editing existing page actions
   */
  import {
    Play,
    Link2,
    FileText,
    Plus,
    PlusCircle,
    Sparkles,
    FolderPlus,
    Zap,
    Check,
    AlertCircle,
    Code2,
    Layers,
    Sliders,
    Trash2,
    ArrowUp,
    ArrowDown,
    Copy,
    CornerDownRight,
    Terminal,
    PhoneCall,
    Share2,
    MessageSquare,
    ExternalLink
  } from "lucide-svelte";
  import { Dialog, Button, Input, Banner } from "$lib/bos-ui/index.js";
  import IconPicker from "./IconPicker.svelte";
  import Icon from "$lib/bos-ui/page-kit/Icon.svelte";
  import { pageManifest } from "$lib/bos-ui/page-kit/loader.svelte.js";

  let {
    open = $bindable(false),
    model,
    defaultArea = "Processing",
    defaultGroup = "",
    actionToEdit = null
  } = $props();

  let mode = $state("action"); // "action" | "group" | "overview"
  let isEditing = $state(false);
  let originalActionName = $state("");

  // Action properties
  let actionName = $state("");
  let caption = $state("");
  let area = $state("Processing");
  let group = $state("");
  let isNewGroup = $state(false);
  let newGroupName = $state("");
  let newGroupCaption = $state("");
  let executionType = $state("script"); // "script" | "codeunit" | "page" | "standard"
  let scriptContent = $state("");
  let runCodeunit = $state("");
  let openPage = $state("");
  let runPageMode = $state("view"); // "view" | "edit" | "create"
  let runPageLink = $state("");
  let standardAction = $state("save");
  let icon = $state("");
  let isPrimary = $state(false);
  let isPromoted = $state(true);
  let promotedOnly = $state(false);
  let isDefault = $state(false);
  let inFooterBar = $state(false);
  let ellipsis = $state(false);
  let confirmMessage = $state("");
  let shortcut = $state("");
  let tooltip = $state("");
  let showWhen = $state("");
  let enableWhen = $state("");
  let errorMessage = $state("");
  let activeTab = $state("general"); // "general" | "execution" | "behavior"

  const AREAS = [
    { id: "Processing", label: "Actions", icon: Play, desc: "Operational tasks, posting, workflow execution" },
    { id: "Navigation", label: "Related / Navigation", icon: Link2, desc: "Linked records, ledger entries, drilldown history" },
    { id: "Reporting", label: "Reports", icon: FileText, desc: "Statements, printouts, PDF/Excel data export" },
    { id: "Creation", label: "Creation", icon: PlusCircle, desc: "Create related document, line, or card" },
    { id: "Promoted", label: "Promoted Ribbon", icon: Sparkles, desc: "Direct prominent toolbar ribbon button / pill" }
  ];

  // Existing groups in the page outline
  const existingGroups = $derived.by(() => {
    const list = [];
    const walk = (nodes) => {
      for (const n of nodes ?? []) {
        if (n.kind === "group") {
          list.push({
            name: n.name,
            caption: n.props?.find((p) => p.name === "caption")?.value?.replace(/^"|"$/g, "") ?? n.name,
            path: n.path
          });
        }
        if (n.children) walk(n.children);
      }
    };
    walk(model?.actionNodes ?? []);
    return list;
  });

  const allActions = $derived(model?.compiled?.actions ?? []);

  const availablePages = $derived(
    Object.keys(pageManifest.manifest?.pages ?? {}).sort()
  );

  // Extract onAction script from AST or page source
  function extractScriptForAction(name) {
    if (!name || !model?.source) return "";
    const flat = [];
    const walk = (nodes) => {
      for (const n of nodes ?? []) {
        if (n.kind === "action" && n.name.toLowerCase() === name.toLowerCase()) flat.push(n);
        if (n.children) walk(n.children);
      }
    };
    walk(model?.actionNodes ?? []);
    const node = flat[0];
    if (node && node.start != null && node.end != null) {
      const snippet = model.source.slice(node.start, node.end);
      const m = /(?:trigger\s+)?onAction\s*\([^)]*\)\s*\{([\s\S]*)\}/.exec(snippet);
      if (m) {
        return m[1].replace(/^\n+|\n+$/g, "").split("\n").map(l => l.replace(/^ {8}/, "")).join("\n");
      }
    }
    return "";
  }

  $effect(() => {
    if (open) {
      errorMessage = "";
      if (actionToEdit && actionToEdit.name) {
        // Edit existing action
        isEditing = true;
        mode = "action";
        originalActionName = actionToEdit.name;
        actionName = actionToEdit.name;
        caption = actionToEdit.caption ?? actionToEdit.name;
        area = actionToEdit.area ?? defaultArea ?? "Processing";
        group = actionToEdit.group ?? "";
        icon = actionToEdit.icon ?? "";
        isPrimary = Boolean(actionToEdit.primary);
        isPromoted = Boolean(actionToEdit.promoted || actionToEdit.area === "Promoted");
        promotedOnly = Boolean(actionToEdit.promotedOnly || actionToEdit.promoted_only);
        isDefault = Boolean(actionToEdit.isDefault || actionToEdit.is_default);
        inFooterBar = Boolean(actionToEdit.inFooterBar || actionToEdit.in_footer_bar);
        ellipsis = Boolean(actionToEdit.ellipsis);
        confirmMessage = actionToEdit.confirm ?? "";
        shortcut = actionToEdit.shortcut ?? "";
        tooltip = actionToEdit.tooltip ?? "";
        showWhen = actionToEdit.showWhen ? (typeof actionToEdit.showWhen === "string" ? actionToEdit.showWhen : JSON.stringify(actionToEdit.showWhen)) : "";
        enableWhen = actionToEdit.enableWhen ? (typeof actionToEdit.enableWhen === "string" ? actionToEdit.enableWhen : JSON.stringify(actionToEdit.enableWhen)) : "";

        if (actionToEdit.runCodeunit || actionToEdit.run_codeunit) {
          executionType = "codeunit";
          runCodeunit = actionToEdit.runCodeunit ?? actionToEdit.run_codeunit;
        } else if (actionToEdit.openPage || actionToEdit.open_page) {
          executionType = "page";
          openPage = actionToEdit.openPage ?? actionToEdit.open_page;
          runPageMode = actionToEdit.runPageMode ?? actionToEdit.run_page_mode ?? "view";
          runPageLink = actionToEdit.runPageLink ?? actionToEdit.run_page_link ?? "";
        } else {
          executionType = "script";
          const extracted = extractScriptForAction(actionToEdit.name);
          scriptContent = extracted || 'ctx.ui.notify("success", "Action executed.");';
        }
      } else {
        // Add new action
        isEditing = false;
        originalActionName = "";
        resetForm();
        area = defaultArea || "Processing";
        group = defaultGroup || "";
      }
    }
  });

  function validateIdentifier(id) {
    if (!id.trim()) return "Identifier is required.";
    if (!/^[a-zA-Z][a-zA-Z0-9_]*$/.test(id.trim())) {
      return "Identifier must be alphanumeric without spaces (e.g. PostInvoice, ReleaseOrder, SendWhatsApp).";
    }
    return "";
  }

  // Pre-fill action with code snippet template
  function insertSnippet(type) {
    executionType = "script";
    switch (type) {
      case "notify":
        scriptContent = `ctx.ui.notify("success", "Operation completed successfully.");`;
        break;
      case "codeunit":
        scriptContent = `const res = ctx.call("SalesPostHandler", "PostRecord", { id: rec.id });\nctx.ui.notify("success", "Processed record.");`;
        break;
      case "whatsapp":
        scriptContent = `// Dispatch WhatsApp notification through core integration\nconst res = ctx.call("WhatsAppService", "SendMessage", {\n    to: rec.phone || rec.mobile,\n    template: "order_status",\n    params: { orderNo: rec.no, customerName: rec.name }\n});\nctx.ui.notify("success", "WhatsApp notification sent.");`;
        break;
      case "confirm":
        scriptContent = `const confirmed = ctx.ui.confirm("Are you sure you want to proceed?");\nif (!confirmed) return;\n\nctx.ui.notify("info", "Confirmed and processing...");`;
        break;
      case "workflow":
        scriptContent = `// Transition document state machine\nctx.call("WorkflowManager", "ApproveRecord", {\n    table: "${model.targetPage ?? "Record"}",\n    id: rec.id\n});\nctx.ui.notify("success", "Record approved and state transitioned.");`;
        break;
    }
  }

  async function handleSaveAction() {
    errorMessage = "";
    const nameErr = validateIdentifier(actionName);
    if (nameErr) {
      errorMessage = nameErr;
      return;
    }

    const finalGroup = isNewGroup ? newGroupName.trim() : group;

    const actionData = {
      name: actionName.trim(),
      caption: caption.trim() || actionName.trim(),
      area,
      group: finalGroup || null,
      groupCaption: isNewGroup && newGroupCaption.trim() ? newGroupCaption.trim() : null,
      icon: icon || null,
      primary: isPrimary,
      promoted: isPromoted,
      promotedCategory: isPromoted ? (area === "Reporting" ? "Report" : "Process") : null,
      promotedOnly,
      isDefault,
      inFooterBar,
      ellipsis,
      confirm: confirmMessage.trim() || null,
      shortcut: shortcut.trim() || null,
      tooltip: tooltip.trim() || null,
      showWhen: showWhen.trim() || null,
      enableWhen: enableWhen.trim() || null,
      runCodeunit: executionType === "codeunit" && runCodeunit.trim() ? runCodeunit.trim() : null,
      openPage: executionType === "page" && openPage.trim() ? openPage.trim() : null,
      runPageMode: executionType === "page" ? runPageMode : null,
      runPageLink: executionType === "page" && runPageLink.trim() ? runPageLink.trim() : null,
      script: executionType === "script" ? (scriptContent.trim() || 'ctx.ui.notify("success", "Action executed.");') : null
    };

    try {
      if (isEditing && originalActionName) {
        await model.updateAction(originalActionName, actionData);
      } else {
        await model.addAction(actionData);
      }
      open = false;
      resetForm();
    } catch (e) {
      errorMessage = e.message ?? String(e);
    }
  }

  async function handleCreateGroup() {
    errorMessage = "";
    const nameErr = validateIdentifier(newGroupName);
    if (nameErr) {
      errorMessage = nameErr;
      return;
    }

    try {
      await model.addActionGroup({
        name: newGroupName.trim(),
        caption: newGroupCaption.trim() || newGroupName.trim(),
        area
      });
      open = false;
      resetForm();
    } catch (e) {
      errorMessage = e.message ?? String(e);
    }
  }

  function resetForm() {
    actionName = "";
    caption = "";
    newGroupName = "";
    newGroupCaption = "";
    isNewGroup = false;
    runCodeunit = "";
    openPage = "";
    runPageLink = "";
    scriptContent = 'ctx.ui.notify("success", "Action completed.");';
    icon = "";
    isPrimary = false;
    isPromoted = true;
    promotedOnly = false;
    isDefault = false;
    inFooterBar = false;
    ellipsis = false;
    confirmMessage = "";
    shortcut = "";
    tooltip = "";
    showWhen = "";
    enableWhen = "";
    errorMessage = "";
    activeTab = "general";
  }

  // Breadcrumb path preview of where this action lives
  const breadcrumbPath = $derived.by(() => {
    const parts = ["Top Ribbon"];
    if (isPromoted) parts.push("Promoted Button");
    const areaLabel = AREAS.find((a) => a.id === area)?.label ?? area;
    parts.push(areaLabel + " Menu");
    const activeGroup = isNewGroup ? newGroupCaption || newGroupName : (existingGroups.find((g) => g.name === group)?.caption || group);
    if (activeGroup) parts.push(activeGroup);
    parts.push(caption || actionName || "Action");
    return parts.join(" > ");
  });
</script>

<Dialog
  bind:open
  title={isEditing ? `Configure Action: ${originalActionName}` : mode === "action" ? "Add Page Action / Menu Item" : mode === "group" ? "Create Action Menu Group" : "Page Action Manager"}
  description="Configure enterprise page actions, menus, execution targets, scripts, and ribbons."
  size="xl"
>
  {#snippet children()}
    <div class="space-y-3.5 text-xs">
      <!-- Mode Tabs -->
      <div class="flex items-center justify-between border-b border-slate-200 pb-2.5 dark:border-slate-800">
        <div class="flex items-center gap-1.5">
          <button
            type="button"
            class={"flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-semibold transition-colors " +
              (mode === "action"
                ? "bg-indigo-50 text-indigo-700 dark:bg-indigo-950/80 dark:text-indigo-300 ring-1 ring-indigo-500"
                : "text-slate-600 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800")}
            onclick={() => { mode = "action"; errorMessage = ""; }}
          >
            <Zap class="size-3.5 text-indigo-500" />
            <span>{isEditing ? "Edit Action" : "Action Button / Item"}</span>
          </button>
          <button
            type="button"
            class={"flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-semibold transition-colors " +
              (mode === "group"
                ? "bg-indigo-50 text-indigo-700 dark:bg-indigo-950/80 dark:text-indigo-300 ring-1 ring-indigo-500"
                : "text-slate-600 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800")}
            onclick={() => { mode = "group"; errorMessage = ""; }}
          >
            <FolderPlus class="size-3.5 text-amber-500" />
            <span>Dropdown Menu Group</span>
          </button>
          <button
            type="button"
            class={"flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-semibold transition-colors " +
              (mode === "overview"
                ? "bg-indigo-50 text-indigo-700 dark:bg-indigo-950/80 dark:text-indigo-300 ring-1 ring-indigo-500"
                : "text-slate-600 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800")}
            onclick={() => { mode = "overview"; errorMessage = ""; }}
          >
            <Layers class="size-3.5 text-emerald-500" />
            <span>Action Hierarchy ({allActions.length})</span>
          </button>
        </div>

        <!-- Live Visual Preview of Button -->
        {#if mode === "action"}
          <div class="hidden sm:flex items-center gap-2 px-3 py-1 rounded-lg bg-slate-50 dark:bg-slate-900 border border-slate-200 dark:border-slate-800">
            <span class="text-[10px] uppercase font-bold text-slate-400">Preview:</span>
            <div
              class={"inline-flex items-center gap-1.5 px-2.5 py-1 rounded text-xs font-semibold shadow-2xs " +
                (isPrimary
                  ? "bg-indigo-600 text-white"
                  : "bg-white dark:bg-slate-800 text-slate-800 dark:text-slate-200 border border-slate-200 dark:border-slate-700")}
            >
              {#if icon}<Icon name={icon} class="size-3.5 shrink-0" />{/if}
              <span>{caption || actionName || "Action Button"}{ellipsis ? "…" : ""}</span>
              {#if shortcut}
                <span class="text-[9px] opacity-60 font-mono ml-1">{shortcut}</span>
              {/if}
            </div>
          </div>
        {/if}
      </div>

      {#if errorMessage}
        <Banner variant="danger" title="Validation Error">
          {errorMessage}
        </Banner>
      {/if}

      {#if mode === "action"}
        <!-- Sub-Tabs for clean categorization -->
        <div class="flex items-center gap-2 border-b border-slate-100 dark:border-slate-800/80 pb-1 text-xs">
          {#each [
            ["general", "Identity & Menus", Sliders],
            ["execution", "Target & Script Trigger", Code2],
            ["behavior", "Visuals & Conditions", Sparkles]
          ] as [id, lbl, TIcon]}
            <button
              type="button"
              class={"flex items-center gap-1 px-2.5 py-1 rounded-md text-[11px] font-medium transition-colors " +
                (activeTab === id
                  ? "bg-slate-200/80 dark:bg-slate-800 font-bold text-slate-900 dark:text-slate-100"
                  : "text-slate-500 hover:text-slate-800 dark:hover:text-slate-200")}
              onclick={() => (activeTab = id)}
            >
              <TIcon class="size-3" />
              <span>{lbl}</span>
            </button>
          {/each}

          <div class="ml-auto text-[10px] text-slate-400 font-mono truncate max-w-72" title={breadcrumbPath}>
            {breadcrumbPath}
          </div>
        </div>

        {#if activeTab === "general"}
          <!-- 1. Identity & Naming -->
          <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <div>
              <label class="block text-[11px] font-semibold text-slate-700 dark:text-slate-300 mb-1">
                Action Identifier (ID) <span class="text-rose-500">*</span>
              </label>
              <input
                type="text"
                class="w-full rounded border border-slate-300 bg-white px-2.5 py-1.5 text-xs dark:border-slate-700 dark:bg-slate-800 focus:outline-none focus:ring-1 focus:ring-indigo-500 font-mono"
                placeholder="PostInvoice, ApproveOrder, SendWhatsApp"
                bind:value={actionName}
              />
            </div>
            <div>
              <label class="block text-[11px] font-semibold text-slate-700 dark:text-slate-300 mb-1">
                Display Caption
              </label>
              <input
                type="text"
                class="w-full rounded border border-slate-300 bg-white px-2.5 py-1.5 text-xs dark:border-slate-700 dark:bg-slate-800 focus:outline-none focus:ring-1 focus:ring-indigo-500"
                placeholder='e.g. "Post Invoice", "Send WhatsApp"'
                bind:value={caption}
              />
            </div>
          </div>

          <!-- 2. Menu Area Selector -->
          <div>
            <label class="block text-[11px] font-semibold text-slate-700 dark:text-slate-300 mb-1.5">
              Functional Menu Area
            </label>
            <div class="grid grid-cols-2 sm:grid-cols-5 gap-2">
              {#each AREAS as a}
                {@const IconComp = a.icon}
                <button
                  type="button"
                  class={"flex flex-col items-start gap-1 rounded-lg border p-2 text-left transition-colors " +
                    (area === a.id
                      ? "border-indigo-600 bg-indigo-50/70 text-indigo-900 dark:border-indigo-500 dark:bg-indigo-950/50 dark:text-indigo-200 ring-1 ring-indigo-500"
                      : "border-slate-200 hover:bg-slate-50 dark:border-slate-700 dark:hover:bg-slate-800/60 text-slate-700 dark:text-slate-300")}
                  onclick={() => (area = a.id)}
                >
                  <div class="flex items-center gap-1.5 font-semibold text-xs">
                    <IconComp class="size-3.5 text-indigo-500" />
                    <span>{a.label}</span>
                    {#if area === a.id}<Check class="size-3 ml-auto text-indigo-600" />{/if}
                  </div>
                  <span class="text-[10px] text-slate-500 dark:text-slate-400 line-clamp-1">{a.desc}</span>
                </button>
              {/each}
            </div>
          </div>

          <!-- 3. Nesting: Dropdown Menu Grouping -->
          <div class="rounded-lg border border-slate-200 bg-slate-50/60 p-2.5 dark:border-slate-800 dark:bg-slate-900/50 space-y-2">
            <div class="flex items-center justify-between">
              <span class="font-semibold text-slate-700 dark:text-slate-300 text-[11px] flex items-center gap-1">
                <CornerDownRight class="size-3 text-slate-400" />
                <span>Nesting / Parent Dropdown Group</span>
              </span>
              <label class="inline-flex items-center gap-1.5 text-[11px] text-slate-600 dark:text-slate-400 cursor-pointer">
                <input type="checkbox" bind:checked={isNewGroup} class="rounded border-slate-300 text-indigo-600" />
                <span>Create new group on the fly</span>
              </label>
            </div>

            {#if isNewGroup}
              <div class="grid grid-cols-1 sm:grid-cols-2 gap-2 pt-1">
                <div>
                  <label class="block text-[10px] text-slate-500 mb-0.5">New Group Identifier (ID)</label>
                  <input
                    type="text"
                    placeholder="PostingGroup, ApprovalMenu"
                    class="w-full rounded border border-slate-300 bg-white px-2 py-1 text-xs dark:border-slate-700 dark:bg-slate-800 font-mono"
                    bind:value={newGroupName}
                  />
                </div>
                <div>
                  <label class="block text-[10px] text-slate-500 mb-0.5">Group Caption</label>
                  <input
                    type="text"
                    placeholder='e.g. "Posting", "Approvals"'
                    class="w-full rounded border border-slate-300 bg-white px-2 py-1 text-xs dark:border-slate-700 dark:bg-slate-800"
                    bind:value={newGroupCaption}
                  />
                </div>
              </div>
            {:else}
              <select
                class="w-full rounded border border-slate-300 bg-white px-2.5 py-1.5 text-xs dark:border-slate-700 dark:bg-slate-800"
                bind:value={group}
              >
                <option value="">(None - Top-level in {area} menu)</option>
                {#each existingGroups as g}
                  <option value={g.name}>{g.caption} ({g.name})</option>
                {/each}
              </select>
            {/if}
          </div>

          <!-- Icon & Shortcut -->
          <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <div>
              <label class="block text-[11px] font-semibold text-slate-700 dark:text-slate-300 mb-1">
                Button Icon
              </label>
              <IconPicker value={icon} onChange={(i) => (icon = i)} />
            </div>
            <div>
              <label class="block text-[11px] font-semibold text-slate-700 dark:text-slate-300 mb-1">
                Keyboard Shortcut
              </label>
              <input
                type="text"
                placeholder="Ctrl+F9, F9, Ctrl+Shift+P"
                class="w-full rounded border border-slate-300 bg-white px-2.5 py-1.5 text-xs dark:border-slate-700 dark:bg-slate-800 font-mono"
                bind:value={shortcut}
              />
            </div>
          </div>

        {:else if activeTab === "execution"}
          <!-- Execution Target Selector -->
          <div class="space-y-3">
            <div>
              <label class="block text-[11px] font-semibold text-slate-700 dark:text-slate-300 mb-1">
                Action Target / Execution Engine
              </label>
              <div class="grid grid-cols-4 gap-1.5 p-1 bg-slate-100 rounded-lg dark:bg-slate-800">
                {#each [
                  ["script", "onAction Script"],
                  ["codeunit", "Run Codeunit"],
                  ["page", "Open Page"],
                  ["standard", "Standard Action"]
                ] as [val, lbl]}
                  <button
                    type="button"
                    class={"py-1.5 text-center rounded-md text-[11px] font-medium transition-colors " +
                      (executionType === val
                        ? "bg-white text-indigo-600 shadow-xs dark:bg-slate-900 dark:text-indigo-300 font-bold"
                        : "text-slate-600 dark:text-slate-400 hover:text-slate-800")}
                    onclick={() => (executionType = val)}
                  >
                    {lbl}
                  </button>
                {/each}
              </div>
            </div>

            {#if executionType === "script"}
              <!-- onAction Script Editor -->
              <div class="space-y-2">
                <div class="flex items-center justify-between">
                  <label class="block text-[11px] font-semibold text-slate-700 dark:text-slate-300">
                    trigger onAction(rec, ctx) Script Logic
                  </label>
                  <div class="flex items-center gap-1">
                    <span class="text-[10px] text-slate-400 mr-1">Snippets:</span>
                    <button
                      type="button"
                      class="px-2 py-0.5 rounded bg-indigo-50 dark:bg-indigo-950 text-indigo-600 dark:text-indigo-300 text-[10px] font-semibold hover:bg-indigo-100"
                      onclick={() => insertSnippet("notify")}
                    >
                      Notify
                    </button>
                    <button
                      type="button"
                      class="px-2 py-0.5 rounded bg-indigo-50 dark:bg-indigo-950 text-indigo-600 dark:text-indigo-300 text-[10px] font-semibold hover:bg-indigo-100"
                      onclick={() => insertSnippet("codeunit")}
                    >
                      Call Codeunit
                    </button>
                    <button
                      type="button"
                      class="px-2 py-0.5 rounded bg-emerald-50 dark:bg-emerald-950 text-emerald-600 dark:text-emerald-300 text-[10px] font-semibold hover:bg-emerald-100 flex items-center gap-0.5"
                      onclick={() => insertSnippet("whatsapp")}
                    >
                      <MessageSquare class="size-2.5" /> WhatsApp
                    </button>
                    <button
                      type="button"
                      class="px-2 py-0.5 rounded bg-amber-50 dark:bg-amber-950 text-amber-600 dark:text-amber-300 text-[10px] font-semibold hover:bg-amber-100"
                      onclick={() => insertSnippet("workflow")}
                    >
                      Workflow
                    </button>
                  </div>
                </div>

                <div class="relative rounded-lg border border-slate-300 bg-slate-900 p-2.5 text-slate-100 font-mono text-xs dark:border-slate-700 shadow-inner">
                  <div class="text-[10px] text-slate-400 pb-1 border-b border-slate-800 mb-1 flex items-center justify-between">
                    <span>trigger onAction(rec, ctx) &#123;</span>
                    <span class="text-slate-500">BOS TypeScript / QuickJS Runtime</span>
                  </div>
                  <textarea
                    rows="6"
                    class="w-full bg-transparent text-emerald-400 focus:outline-none resize-y font-mono leading-relaxed text-xs"
                    placeholder={'ctx.ui.notify("success", "Done!");'}
                    bind:value={scriptContent}
                  ></textarea>
                  <div class="text-[10px] text-slate-400 pt-1 border-t border-slate-800 mt-1">
                    &#125;
                  </div>
                </div>
              </div>

            {:else if executionType === "codeunit"}
              <div class="space-y-2">
                <div>
                  <label class="block text-[11px] font-semibold text-slate-700 dark:text-slate-300 mb-0.5">
                    Target Codeunit Identifier
                  </label>
                  <div class="flex items-center gap-2">
                    <input
                      type="text"
                      placeholder="SalesPostHandler, ApproveOrderWorkflow"
                      class="w-full rounded border border-slate-300 bg-white px-2.5 py-1.5 text-xs dark:border-slate-700 dark:bg-slate-800 font-mono"
                      bind:value={runCodeunit}
                    />
                    {#if runCodeunit.trim()}
                      <Button
                        size="xs"
                        variant="outline"
                        class="shrink-0 text-indigo-600 border-indigo-300 gap-1"
                        onclick={() => model.scaffoldCodeunit(runCodeunit.trim())}
                      >
                        <Sparkles class="size-3" /> Scaffold
                      </Button>
                    {/if}
                  </div>
                </div>
              </div>

            {:else if executionType === "page"}
              <div class="grid grid-cols-1 sm:grid-cols-3 gap-2">
                <div>
                  <label class="block text-[10px] text-slate-500 mb-0.5">Target Page</label>
                  <select
                    class="w-full rounded border border-slate-300 bg-white px-2.5 py-1.5 text-xs dark:border-slate-700 dark:bg-slate-800"
                    bind:value={openPage}
                  >
                    <option value="">(Select target page)</option>
                    {#each availablePages as p}
                      <option value={p}>{p}</option>
                    {/each}
                  </select>
                </div>
                <div>
                  <label class="block text-[10px] text-slate-500 mb-0.5">Page Mode</label>
                  <select
                    class="w-full rounded border border-slate-300 bg-white px-2.5 py-1.5 text-xs dark:border-slate-700 dark:bg-slate-800"
                    bind:value={runPageMode}
                  >
                    <option value="view">View</option>
                    <option value="edit">Edit</option>
                    <option value="create">Create</option>
                  </select>
                </div>
                <div>
                  <label class="block text-[10px] text-slate-500 mb-0.5">Run Page Link Filters</label>
                  <input
                    type="text"
                    placeholder='customerNo = field(no)'
                    class="w-full rounded border border-slate-300 bg-white px-2.5 py-1.5 text-xs dark:border-slate-700 dark:bg-slate-800 font-mono"
                    bind:value={runPageLink}
                  />
                </div>
              </div>

            {:else if executionType === "standard"}
              <div>
                <label class="block text-[11px] font-semibold text-slate-700 dark:text-slate-300 mb-1">
                  Preset System Action
                </label>
                <div class="grid grid-cols-2 sm:grid-cols-4 gap-2">
                  {#each [
                    ["save", "Save Record"],
                    ["delete", "Delete Record"],
                    ["refresh", "Refresh Data"],
                    ["exportJson", "Export JSON"],
                    ["exportCsv", "Export CSV"],
                    ["print", "Print Record"]
                  ] as [std, stdLbl]}
                    <button
                      type="button"
                      class={"p-2 rounded-lg border text-left text-xs transition-colors " +
                        (standardAction === std
                          ? "border-indigo-600 bg-indigo-50 text-indigo-800 dark:bg-indigo-950/60 dark:text-indigo-200 font-semibold"
                          : "border-slate-200 dark:border-slate-700 hover:bg-slate-50 dark:hover:bg-slate-800")}
                      onclick={() => {
                        standardAction = std;
                        caption = stdLbl;
                      }}
                    >
                      {stdLbl}
                    </button>
                  {/each}
                </div>
              </div>
            {/if}
          </div>

        {:else if activeTab === "behavior"}
          <!-- Visuals, Confirmation & Expressions -->
          <div class="space-y-3">
            <div>
              <label class="block text-[11px] font-semibold text-slate-700 dark:text-slate-300 mb-0.5">
                Confirmation Prompt Message
              </label>
              <input
                type="text"
                placeholder='e.g. "Are you sure you want to post this invoice?"'
                class="w-full rounded border border-slate-300 bg-white px-2.5 py-1.5 text-xs dark:border-slate-700 dark:bg-slate-800"
                bind:value={confirmMessage}
              />
            </div>

            <div>
              <label class="block text-[11px] font-semibold text-slate-700 dark:text-slate-300 mb-0.5">
                Tooltip Description
              </label>
              <input
                type="text"
                placeholder='Help text displayed on hover'
                class="w-full rounded border border-slate-300 bg-white px-2.5 py-1.5 text-xs dark:border-slate-700 dark:bg-slate-800"
                bind:value={tooltip}
              />
            </div>

            <!-- Dynamic Expressions -->
            <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <div>
                <label class="block text-[10px] font-semibold text-slate-700 dark:text-slate-300 mb-0.5">
                  Dynamic Visibility Expression (showWhen)
                </label>
                <input
                  type="text"
                  placeholder="status == 'Pending' || total > 0"
                  class="w-full rounded border border-slate-300 bg-white px-2.5 py-1.5 text-xs dark:border-slate-700 dark:bg-slate-800 font-mono"
                  bind:value={showWhen}
                />
              </div>
              <div>
                <label class="block text-[10px] font-semibold text-slate-700 dark:text-slate-300 mb-0.5">
                  Dynamic Enablement Expression (enableWhen)
                </label>
                <input
                  type="text"
                  placeholder="!p.saving && rec.status == 'Open'"
                  class="w-full rounded border border-slate-300 bg-white px-2.5 py-1.5 text-xs dark:border-slate-700 dark:bg-slate-800 font-mono"
                  bind:value={enableWhen}
                />
              </div>
            </div>

            <!-- Enterprise Checkbox Toggles -->
            <div class="grid grid-cols-2 sm:grid-cols-3 gap-2.5 pt-2 border-t border-slate-100 dark:border-slate-800">
              <label class="inline-flex items-center gap-1.5 text-xs text-slate-700 dark:text-slate-300 cursor-pointer">
                <input type="checkbox" bind:checked={isPromoted} class="rounded border-slate-300 text-indigo-600" />
                <span class="font-medium">Promoted (Top Ribbon)</span>
              </label>
              <label class="inline-flex items-center gap-1.5 text-xs text-slate-700 dark:text-slate-300 cursor-pointer">
                <input type="checkbox" bind:checked={isPrimary} class="rounded border-slate-300 text-indigo-600" />
                <span class="font-medium">Primary Accent Style</span>
              </label>
              <label class="inline-flex items-center gap-1.5 text-xs text-slate-700 dark:text-slate-300 cursor-pointer">
                <input type="checkbox" bind:checked={promotedOnly} class="rounded border-slate-300 text-indigo-600" />
                <span class="font-medium">Promoted Only</span>
              </label>
              <label class="inline-flex items-center gap-1.5 text-xs text-slate-700 dark:text-slate-300 cursor-pointer">
                <input type="checkbox" bind:checked={ellipsis} class="rounded border-slate-300 text-indigo-600" />
                <span class="font-medium">Ellipsis (...)</span>
              </label>
              <label class="inline-flex items-center gap-1.5 text-xs text-slate-700 dark:text-slate-300 cursor-pointer">
                <input type="checkbox" bind:checked={inFooterBar} class="rounded border-slate-300 text-indigo-600" />
                <span class="font-medium">In Modal Footer Bar</span>
              </label>
              <label class="inline-flex items-center gap-1.5 text-xs text-slate-700 dark:text-slate-300 cursor-pointer">
                <input type="checkbox" bind:checked={isDefault} class="rounded border-slate-300 text-indigo-600" />
                <span class="font-medium">Default Action (Enter)</span>
              </label>
            </div>
          </div>
        {/if}

      {:else if mode === "group"}
        <!-- New Menu Group Mode -->
        <div class="space-y-3">
          <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <div>
              <label class="block text-[11px] font-semibold text-slate-700 dark:text-slate-300 mb-1">
                Group Identifier (ID) <span class="text-rose-500">*</span>
              </label>
              <input
                type="text"
                class="w-full rounded border border-slate-300 bg-white px-2.5 py-1.5 text-xs dark:border-slate-700 dark:bg-slate-800 font-mono"
                placeholder="PostingGroup, ApprovalMenu"
                bind:value={newGroupName}
              />
            </div>
            <div>
              <label class="block text-[11px] font-semibold text-slate-700 dark:text-slate-300 mb-1">
                Menu Caption
              </label>
              <input
                type="text"
                class="w-full rounded border border-slate-300 bg-white px-2.5 py-1.5 text-xs dark:border-slate-700 dark:bg-slate-800"
                placeholder='e.g. "Posting", "Approvals"'
                bind:value={newGroupCaption}
              />
            </div>
          </div>

          <div>
            <label class="block text-[11px] font-semibold text-slate-700 dark:text-slate-300 mb-1.5">
              Host Menu Area
            </label>
            <div class="grid grid-cols-2 sm:grid-cols-4 gap-2">
              {#each AREAS.filter(a => a.id !== "Promoted") as a}
                {@const IconComp = a.icon}
                <button
                  type="button"
                  class={"flex items-center gap-1.5 rounded-lg border p-2 text-left transition-colors " +
                    (area === a.id
                      ? "border-indigo-600 bg-indigo-50 text-indigo-900 dark:border-indigo-500 dark:bg-indigo-950 dark:text-indigo-200 ring-1 ring-indigo-500 font-semibold"
                      : "border-slate-200 hover:bg-slate-50 dark:border-slate-700 dark:hover:bg-slate-800 text-slate-700 dark:text-slate-300")}
                  onclick={() => (area = a.id)}
                >
                  <IconComp class="size-3.5 text-indigo-500 shrink-0" />
                  <span class="truncate">{a.label}</span>
                </button>
              {/each}
            </div>
          </div>
        </div>

      {:else}
        <!-- Action Hierarchy Overview -->
        <div class="space-y-2 max-h-96 overflow-y-auto pr-1">
          {#if allActions.length === 0}
            <div class="p-8 text-center text-slate-400">
              <p>No actions defined on this page yet.</p>
              <Button
                variant="outline"
                size="sm"
                class="mt-2 text-indigo-600 border-indigo-300"
                onclick={() => { mode = "action"; isEditing = false; resetForm(); }}
              >
                <Plus class="size-3 mr-1" /> Add First Action
              </Button>
            </div>
          {:else}
            {#each allActions as act (act.name)}
              <div class="flex items-center justify-between p-2 rounded-lg border border-slate-200 dark:border-slate-800 hover:bg-slate-50 dark:hover:bg-slate-800/50 transition-colors">
                <div class="flex items-center gap-2 truncate">
                  {#if act.icon}<Icon name={act.icon} class="size-4 text-slate-500 shrink-0" />{:else}<Zap class="size-4 text-slate-400 shrink-0" />{/if}
                  <div class="truncate">
                    <span class="font-semibold text-slate-800 dark:text-slate-200">{act.caption ?? act.name}</span>
                    <span class="text-[10px] text-slate-400 font-mono ml-1.5">({act.name})</span>
                  </div>
                  {#if act.primary}
                    <span class="px-1.5 py-0.5 rounded text-[9px] bg-indigo-100 text-indigo-700 dark:bg-indigo-900/60 dark:text-indigo-300 font-mono">Primary</span>
                  {/if}
                  {#if act.area === "Promoted" || act.promoted}
                    <span class="px-1.5 py-0.5 rounded text-[9px] bg-amber-100 text-amber-800 dark:bg-amber-900/60 dark:text-amber-300 font-mono">Ribbon</span>
                  {/if}
                  <span class="text-[10px] text-slate-400 bg-slate-100 dark:bg-slate-800 px-1.5 py-0.5 rounded">{act.area ?? "Processing"}</span>
                </div>

                <div class="flex items-center gap-1 shrink-0">
                  <Button
                    size="xs"
                    variant="ghost"
                    onclick={() => {
                      actionToEdit = act;
                      isEditing = true;
                      mode = "action";
                    }}
                  >
                    Edit
                  </Button>
                  <Button
                    size="xs"
                    variant="ghost"
                    onclick={() => model.duplicateAction(act.name)}
                  >
                    <Copy class="size-3 text-slate-400" />
                  </Button>
                  <Button
                    size="xs"
                    variant="ghost"
                    class="text-rose-600 hover:bg-rose-50"
                    onclick={() => model.removeAction(act.name)}
                  >
                    <Trash2 class="size-3" />
                  </Button>
                </div>
              </div>
            {/each}
          {/if}
        </div>
      {/if}

      <!-- Footer Buttons -->
      <div class="flex items-center justify-between pt-3 border-t border-slate-200 dark:border-slate-800">
        <div>
          {#if isEditing && mode === "action"}
            <button
              type="button"
              class="text-rose-600 hover:text-rose-700 text-xs font-semibold inline-flex items-center gap-1 cursor-pointer"
              onclick={async () => {
                if (originalActionName) {
                  await model.removeAction(originalActionName);
                  open = false;
                }
              }}
            >
              <Trash2 class="size-3" />
              <span>Delete Action</span>
            </button>
          {/if}
        </div>
        <div class="flex items-center gap-2">
          <Button variant="ghost" onclick={() => (open = false)}>
            Cancel
          </Button>
          {#if mode === "action"}
            <Button variant="primary" onclick={handleSaveAction}>
              {isEditing ? "Update Action" : "Add Action"}
            </Button>
          {:else if mode === "group"}
            <Button variant="primary" onclick={handleCreateGroup}>
              Create Menu Group
            </Button>
          {:else}
            <Button variant="primary" onclick={() => { mode = "action"; isEditing = false; resetForm(); }}>
              New Action
            </Button>
          {/if}
        </div>
      </div>
    </div>
  {/snippet}
</Dialog>
