<script>
  /**
   * WYSIWYG canvas: the real compiled page (design build, real records) with an overlay for hover,
   * selection and drop indicators. Controls carry `data-bos-node` paths; dragging uses pointer events
   * (mouse, pen and touch), with auto-scroll near the edges and Alt+Arrow keys as the keyboard path.
   */
  import { untrack, onMount } from "svelte";
  import { ArrowUp, ArrowDown, Trash2, ArrowUpCircle, Copy, Edit3, ExternalLink, Plus, RotateCw, PanelLeft, Search, AppWindow, Layers, Workflow, Code2, X } from "lucide-svelte";
  import { Spinner } from "$lib/bos-ui/spinner/index.js";
  import { cn } from "$lib/utils.js";
  import Icon from "$lib/bos-ui/page-kit/Icon.svelte";
  import ActionMenu from "$lib/bos-ui/page-kit/ActionMenu.svelte";
  import { studioStore } from "../../stores/studioStore.svelte.js";
  import { CONTAINER_KINDS, isWithin, parentPath as parentOf } from "./design-values.js";

  /** @type {{ model: import('./designer-model.svelte.js').PageDesignerModel, simulatedPersona?: string }} */
  let { model, simulatedPersona = "admin" } = $props();

  const selectedPartSubPage = $derived(
    model.selectedNode?.kind === "part" || model.selectedCompiled?.kind === "part"
      ? model.selectedNode?.subPage ||
        model.selectedNode?.properties?.subPage ||
        model.selectedCompiled?.part?.page ||
        model.selectedCompiled?.subPage ||
        ""
      : ""
  );

  onMount(() => {
    const handleReorder = (e) => {
      const { source, target } = e.detail ?? {};
      if (source && target) model.reorderAction(source, target);
    };
    window.addEventListener("bos:reorder-action", handleReorder);
    return () => window.removeEventListener("bos:reorder-action", handleReorder);
  });

  const WIDTHS = { phone: 375, tablet: 768, desktop: 1280, full: null };
  const DRAG_THRESHOLD = 5;
  const EDGE = 48;

  let scroller = $state(null);
  let surface = $state(null);
  let tick = $state(0);
  let hoverPath = $state(null);
  let drag = $state(null); // { path?, item?, x, y, target, placement }
  let pending = null;
  let inlineEdit = $state(null); // { path, text, left, top, width, height }

  function focusInput(node) {
    node.focus();
    node.select();
  }

  function startInlineEdit(path) {
    if (!path || path === "page" || isPreview) return;
    const el = nodeEl(path);
    if (!el || !scroller) return;

    const textTarget = el.querySelector(".bos-field-label, .bos-caption, .bos-action, .bos-headline, h1, h2, h3, label") || el;
    const currentText = model.selectedNode?.caption || model.selectedCompiled?.caption || textTarget?.textContent?.trim() || "";

    const r = (textTarget || el).getBoundingClientRect();
    const o = scroller.getBoundingClientRect();
    inlineEdit = {
      path,
      text: currentText,
      left: r.left - o.left + scroller.scrollLeft,
      top: r.top - o.top + scroller.scrollTop,
      width: Math.max(r.width, 140),
      height: Math.max(r.height, 28)
    };
  }

  async function commitInlineEdit(newText) {
    if (!inlineEdit) return;
    const { path, text } = inlineEdit;
    inlineEdit = null;
    const trimmed = String(newText ?? "").trim();
    if (trimmed !== text) {
      await model.setProperty(path, "caption", JSON.stringify(trimmed));
    }
  }

  function onDoubleClick(e) {
    if (isPreview) return;
    const action = e.target.closest?.("[data-bos-node^='action:']");
    if (action) {
      const actName = action.getAttribute("data-bos-node").slice(7);
      if (!actName.startsWith("__")) {
        window.dispatchEvent(new CustomEvent("bos:open-action-builder", { detail: { actionName: actName } }));
        return;
      }
    }
    const hit = nodeAt(e.clientX, e.clientY);
    if (hit) {
      model.selected = hit.path;
      startInlineEdit(hit.path);
    }
  }

  let pageBridge = $state(null);

  const meta = $derived(pageBridge?.meta ?? model.compiled ?? {});
  const pController = $derived(pageBridge?.controller ?? null);
  const actions = $derived(pageBridge?.actions ?? model.actions ?? model.compiled?.actions ?? []);
  const byName = $derived(new Map(actions.map((a) => [a.name.toLowerCase(), a])));
  const targetOf = (a) => (a.target ? (byName.get(a.target.toLowerCase()) ?? a) : a);
  const groupCaption = (name) => meta?.action_groups?.find((g) => g.name === name)?.caption ?? name;

  // Canonical pageType classification
  const effectivePageType = $derived(
    meta?.page_type ||
    model.compiled?.page_type ||
    model.ir?.page_type ||
    "Card"
  );

  const isDialog = $derived(
    effectivePageType === "StandardDialog" ||
    effectivePageType === "ConfirmationDialog"
  );
  // Auth cards that draw their own title and buttons stay a compact floating card.
  const compactDialog = $derived(
    isDialog &&
    meta?.properties?.showHeader === "false" &&
    meta?.properties?.showFooter === "false"
  );
  const hasSplit = $derived(
    Boolean(
      meta?.controls?.some((c) => c.kind === "split" || c.kind === "grid" || c.children?.some((ch) => ch.kind === "split" || ch.kind === "grid")) ||
      model.compiled?.controls?.some((c) => c.kind === "split" || c.kind === "grid" || c.children?.some((ch) => ch.kind === "split" || ch.kind === "grid")) ||
      (meta?.controls?.filter((c) => c.kind === "card").length ?? 0) > 1 ||
      (model.compiled?.controls?.filter((c) => c.kind === "card").length ?? 0) > 1 ||
      meta?.style?.maxWidth ||
      model.compiled?.style?.maxWidth ||
      meta?.properties?.theme ||
      meta?.controls?.some((c) => c.style?.theme || c.properties?.theme)
    )
  );
  const isPart = $derived(
    effectivePageType === "CardPart" ||
    effectivePageType === "ListPart"
  );
  const isNavigate = $derived(effectivePageType === "NavigatePage");
  const isTrueWizard = $derived(
    isNavigate && (
      Boolean(meta?.controls?.some((c) => c.kind === "wizardstep" || c.kind === "step")) ||
      /wizard|setup|onboarding|stepper/i.test(pageTitle) ||
      /wizard|setup|onboarding|stepper/i.test(model.name || "")
    )
  );
  const isWizard = $derived(isNavigate && isTrueWizard);
  const isPortal = $derived(isNavigate && !isTrueWizard);
  const isRoleCenter = $derived(effectivePageType === "RoleCenter");
  const isList = $derived(
    effectivePageType === "List" ||
    effectivePageType === "Worksheet"
  );
  const isCard = $derived(
    effectivePageType === "Card" ||
    effectivePageType === "Document"
  );
  const isApi = $derived(effectivePageType === "Api");

  // Show Top Command Bar: only for pages that live in a workspace and support top command bar
  const showTopCommandBar = $derived(!isDialog && !isPart && !isNavigate && !isApi);
  // Show Tab Bar: only for workspace root pages (Cards, Lists, RoleCenters, Boards, Timelines)
  const showTabBar = $derived(!isDialog && !isPart && !isNavigate && !isApi);

  const isPreview = $derived(model.mode === "preview");
  const ctx = $derived({
    page: model.targetPage || model.name,
    design: !isPreview,
    mode: isPreview ? "edit" : "view",
    modal: false,
    embedded: isPart,
    onRegisterPage: (data) => {
      pageBridge = data;
    },
    onUnregisterPage: () => {
      pageBridge = null;
    },
    openPage: (_target, _opts) => {
      // Interactive preview handler for sub-page transition
    },
    navigate: (_path) => {
      // Interactive preview handler for route navigation
    }
  });

  const pageTitle = $derived(pController?.caption || meta?.caption || model.compiled?.caption || model.name || "Page");
  const pageIcon = $derived(
    meta?.style?.icon ||
      (isDialog
        ? "app-window"
        : isPart
        ? "layers"
        : isTrueWizard
        ? "workflow"
        : isPortal
        ? "app-window"
        : isList
        ? "table"
        : isCard
        ? "file-text"
        : isRoleCenter
        ? "layout-dashboard"
        : "layout")
  );

  const visibleActions = $derived(
    actions.filter((a) => !a.in_footer_bar && (!pController || pController.actionVisible(targetOf(a))))
  );

  const promotedActions = $derived(
    visibleActions.filter((a) => a.area === "Promoted" || a.primary || a.is_default || a.promoted_only)
  );

  const categorizedMenus = $derived.by(() => {
    const map = new Map();
    for (const a of visibleActions) {
      if (a.area === "Promoted" || a.primary || a.is_default || a.promoted_only) continue;
      const key = a.area || "Actions";
      if (!map.has(key)) map.set(key, []);
      map.get(key).push(a);
    }
    const list = [];
    for (const [area, areaActions] of map.entries()) {
      const label = area === "Reporting" ? "Reports" : area === "Navigation" ? "Navigate" : area;
      const groupMap = new Map();
      for (const a of areaActions) {
        const gName = a.group ? groupCaption(a.group) : "";
        if (!groupMap.has(gName)) groupMap.set(gName, []);
        groupMap.get(gName).push(a);
      }
      const sections = [];
      for (const [title, items] of groupMap.entries()) {
        sections.push({ title, items });
      }
      list.push({ label, area, sections });
    }
    if (!list.some((m) => m.label === "Actions" || m.area === "Processing")) {
      list.unshift({ label: "Actions", area: "Processing", sections: [] });
    }
    if (!list.some((m) => m.label === "Reports" || m.area === "Reporting")) {
      list.push({ label: "Reports", area: "Reporting", sections: [] });
    }
    return list;
  });

  const systemActions = $derived(
    [
      !isRoleCenter && meta?.insert_allowed !== false && { name: "__new", caption: "New", icon: "plus" },
      isCard && { name: "__save", caption: "Save", icon: "save" },
      !isRoleCenter && meta?.delete_allowed !== false && { name: "__delete", caption: "Delete", icon: "trash-2" },
      { name: "__refresh", caption: "Refresh", icon: "rotate-cw" }
    ].filter(Boolean)
  );

  function nodeEl(path) {
    if (!scroller && !surface) return null;
    if (path === "page") return surface?.querySelector('.bos-page[data-bos-node="page"]') || surface?.querySelector('.bos-page') || surface?.querySelector('[data-bos-node="page"]');
    if (path === "header") return surface?.querySelector('.bos-page-header');
    if (path === "header:title") return surface?.querySelector('.bos-page-title');
    if (path === "header:instruction") return surface?.querySelector('.bos-hint');
    const root = scroller || surface;
    return root.querySelector(`[data-bos-node="${CSS.escape(path)}"]`);
  }

  function rectOf(path) {
    tick;
    const el = nodeEl(path);
    if (!el || !scroller) return null;
    const r = el.getBoundingClientRect();
    const o = scroller.getBoundingClientRect();
    return { left: r.left - o.left + scroller.scrollLeft, top: r.top - o.top + scroller.scrollTop, width: r.width, height: r.height };
  }

  const hoverRect = $derived(drag ? null : rectOf(hoverPath));
  const selectedRect = $derived(rectOf(model.selected));
  const dropRect = $derived.by(() => {
    if (!drag?.target) return null;
    const r = rectOf(drag.target.path);
    if (!r) return null;
    if (drag.placement === "inside") return { ...r, inside: true };
    const horizontal = drag.axis === "x";
    if (horizontal) {
      const left = drag.placement === "before" ? r.left - 2 : r.left + r.width - 1;
      return { left, top: r.top, width: 3, height: r.height };
    }
    const top = drag.placement === "before" ? r.top - 2 : r.top + r.height - 1;
    return { left: r.left, top, width: r.width, height: 3 };
  });

  // Re-measure when the page renders, loads data or resizes.
  $effect(() => {
    if (!surface) return;
    const bump = () => (tick += 1);
    const ro = new ResizeObserver(bump);
    ro.observe(surface);
    const mo = new MutationObserver(bump);
    mo.observe(surface, { childList: true, subtree: true, attributes: true, attributeFilter: ["class", "style"] });
    return () => {
      ro.disconnect();
      mo.disconnect();
    };
  });

  function nodeAt(x, y, exclude = null) {
    let el = document.elementFromPoint(x, y);
    while (el && surface?.contains(el)) {
      const path = el.getAttribute?.("data-bos-node");
      if (path && path !== "page" && !path.startsWith("action:") && !(exclude && isWithin(path, exclude))) {
        return { path, kind: el.getAttribute("data-bos-kind") ?? "", el };
      }
      el = el.parentElement;
    }
    return null;
  }

  function placementFor(hit, x, y) {
    const r = hit.el.getBoundingClientRect();
    const parentRect = hit.el.parentElement?.getBoundingClientRect();
    const axis = parentRect && r.width < parentRect.width * 0.75 ? "x" : "y";
    const rel = axis === "x" ? (x - r.left) / r.width : (y - r.top) / r.height;
    if (CONTAINER_KINDS.has(hit.kind) && rel > 0.25 && rel < 0.75) return { placement: "inside", axis };
    return { placement: rel < 0.5 ? "before" : "after", axis };
  }

  function autoScroll(y) {
    if (!scroller) return;
    const r = scroller.getBoundingClientRect();
    if (y < r.top + EDGE) scroller.scrollTop -= 14;
    else if (y > r.bottom - EDGE) scroller.scrollTop += 14;
  }

  function updateDrag(x, y) {
    if (!drag) return;
    autoScroll(y);
    const hit = nodeAt(x, y, drag.path ?? null);
    if (!hit) {
      drag = { ...drag, x, y, target: null };
      return;
    }
    const { placement, axis } = placementFor(hit, x, y);
    drag = { ...drag, x, y, target: { path: hit.path, kind: hit.kind }, placement, axis };
  }

  async function finishDrag() {
    const d = drag;
    drag = null;
    if (!d) return;
    if (d.item && !d.target) {
      // Empty canvas fallback: drop item onto root page layout
      await model.insertAt(d.item, null, "inside");
      return;
    }
    if (!d.target) return;
    if (d.item) await model.insertAt(d.item, { path: d.target.path }, d.placement);
    else if (d.path && d.target.path !== d.path) await model.moveTo(d.path, { path: d.target.path }, d.placement);
  }

  // ----- pointer handling on the canvas (capture: the page underneath never reacts) -----
  function onPointerDown(e) {
    if (e.button !== 0) return;
    // Check if clicked the canvas + Action button trigger
    const actionTrigger = e.target.closest?.("[data-bos-action-trigger], .bos-action-designer-add");
    if (actionTrigger) {
      e.preventDefault();
      e.stopPropagation();
      window.dispatchEvent(new CustomEvent("bos:open-action-builder"));
      return;
    }
    const action = e.target.closest?.("[data-bos-node^='action:']");
    if (action) {
      e.preventDefault();
      scroller?.focus({ preventScroll: true });
      model.selected = action.getAttribute("data-bos-node");
      return;
    }
    const tabEl = e.target.closest?.("[data-bos-tab='page']");
    if (tabEl) {
      e.preventDefault();
      scroller?.focus({ preventScroll: true });
      model.selected = "page";
      return;
    }
    const hit = nodeAt(e.clientX, e.clientY);
    e.preventDefault();
    scroller?.focus({ preventScroll: true });
    if (!hit) {
      // Check if clicked in header regions or page background
      const titleEl = e.target.closest?.(".bos-page-title, [data-bos-node='header:title']");
      if (titleEl) {
        model.selected = "header:title";
        return;
      }
      const hintEl = e.target.closest?.(".bos-hint, [data-bos-node='header:instruction']");
      if (hintEl) {
        model.selected = "header:instruction";
        return;
      }
      const headerEl = e.target.closest?.(".bos-page-header, [data-bos-node='header']");
      if (headerEl) {
        model.selected = "header";
        return;
      }
      model.selected = "page";
      return;
    }
    model.selected = hit.path;
    pending = { path: hit.path, x: e.clientX, y: e.clientY, id: e.pointerId };
  }

  function onPointerMove(e) {
    if (pending && !drag) {
      if (Math.hypot(e.clientX - pending.x, e.clientY - pending.y) > DRAG_THRESHOLD) {
        drag = { path: pending.path, x: e.clientX, y: e.clientY, target: null, placement: "after", axis: "y" };
        scroller?.setPointerCapture?.(pending.id);
      }
      return;
    }
    if (drag) {
      updateDrag(e.clientX, e.clientY);
      return;
    }
    hoverPath = nodeAt(e.clientX, e.clientY)?.path ?? null;
  }

  function onPointerUp() {
    pending = null;
    if (drag && !drag.item) finishDrag();
  }

  function swallow(e) {
    e.preventDefault();
    e.stopPropagation();
  }

  // ----- toolbox drags (start in the toolbox, follow the pointer anywhere) -----
  $effect(() => {
    const item = model.dragItem;
    if (!item) return;
    untrack(() => (drag = { item, x: 0, y: 0, target: null, placement: "after", axis: "y" }));
    const move = (e) => updateDrag(e.clientX, e.clientY);
    const up = async () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      await finishDrag();
      model.dragItem = null;
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    return () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
  });

  function onKeyDown(e) {
    const path = model.selected;
    if (!path || path === "page") return;
    if (e.altKey && (e.key === "ArrowUp" || e.key === "ArrowLeft")) {
      e.preventDefault();
      model.nudge(path, -1);
    } else if (e.altKey && (e.key === "ArrowDown" || e.key === "ArrowRight")) {
      e.preventDefault();
      model.nudge(path, 1);
    } else if (e.key === "Delete") {
      e.preventDefault();
      model.remove(path);
    } else if (e.key === "Escape") {
      model.selected = null;
    }
  }

  const width = $derived(WIDTHS[model.viewport] ?? null);
</script>

<!-- role=application: the canvas owns its keyboard and pointer handling -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div
  class="relative h-full overflow-auto bg-slate-100 outline-none dark:bg-slate-950"
  bind:this={scroller}
  tabindex="0"
  role="application"
  aria-label="Page design canvas"
  onkeydown={isPreview ? undefined : onKeyDown}
  onpointermove={isPreview ? undefined : onPointerMove}
  onpointerup={isPreview ? undefined : onPointerUp}
  onpointercancel={isPreview ? undefined : () => { pending = null; drag = null; }}
  onpointerleave={isPreview ? undefined : () => (hoverPath = null)}
>
  <div class="mx-auto my-4 min-h-[calc(100%-2rem)] px-2 transition-[max-width]" style:max-width={width ? `${width}px` : "100%"}>
    <!-- Simulated Enterprise Workspace Command Bar & Tab Ribbon (shown ONLY for root workspace pages) -->
    {#if showTopCommandBar || showTabBar}
      <div class="mb-3 space-y-2 select-none">
        {#if showTopCommandBar}
          <!-- Modern Top Command Bar Ribbon -->
          <header
            class="h-10 sm:h-11 border border-slate-200/90 dark:border-slate-800/90 bg-white/95 dark:bg-slate-900/95 backdrop-blur-xs px-2.5 sm:px-3 rounded-xl flex items-center justify-between gap-2 shadow-xs transition-colors"
            role="toolbar"
            aria-label="Workspace Command Ribbon"
          >
            <!-- Left: Command Controls -->
            <div class="flex items-center gap-1.5 sm:gap-2 min-w-0 flex-1 overflow-x-auto scrollbar-none py-1">
              <!-- Sidebar Toggle Preview Icon -->
              <button
                type="button"
                class="p-1.5 -ml-1 rounded-lg text-slate-400 dark:text-slate-500 hover:text-slate-600 dark:hover:text-slate-300 transition-colors shrink-0"
                title="App Sidebar Toggle"
                disabled
              >
                <PanelLeft class="size-4" />
              </button>

              <div class="h-4 w-px bg-slate-200 dark:bg-slate-800 mx-0.5 shrink-0"></div>

              <!-- CRUD Segmented Pill Group -->
              {#if systemActions.length}
                <div class="flex items-center rounded-lg border border-slate-200/80 dark:border-slate-700/80 bg-slate-50/80 dark:bg-slate-800/60 p-0.5 shadow-2xs shrink-0" role="toolbar" aria-label="CRUD Operations">
                  {#each systemActions as a (a.name)}
                    <button
                      type="button"
                      data-bos-node={"action:" + a.name}
                      onclick={() => {
                        if (isPreview && pController) {
                          if (a.name === "__new") pController.newRecord?.();
                          else if (a.name === "__save") pController.save?.();
                          else if (a.name === "__delete") pController.deleteCurrent?.();
                          else if (a.name === "__refresh") pController.reload?.();
                        } else {
                          model.selected = "action:" + a.name;
                        }
                      }}
                      class={"h-6.5 sm:h-7 px-2 sm:px-2.5 rounded-md text-xs font-medium transition-all inline-flex items-center gap-1 cursor-pointer " +
                        (a.name === "__new"
                          ? "text-slate-700 dark:text-slate-200 hover:bg-white dark:hover:bg-slate-700 hover:text-slate-900 dark:hover:text-white"
                          : a.name === "__delete"
                          ? "text-slate-500 hover:text-red-600 dark:text-slate-400 dark:hover:text-red-400 hover:bg-white dark:hover:bg-slate-700"
                          : "text-slate-500 hover:text-slate-800 dark:text-slate-400 dark:hover:text-slate-200 hover:bg-white dark:hover:bg-slate-700")}
                    >
                      <Icon name={a.icon} class={"size-3.5 " + (a.name === "__new" ? "text-indigo-600 dark:text-indigo-400" : "")} />
                      <span>{a.caption}</span>
                    </button>
                  {/each}
                </div>
                <div class="h-4 w-px bg-slate-200 dark:bg-slate-800 mx-0.5 shrink-0"></div>
              {/if}

              <!-- Dropdown Menus: Actions, Reports -->
              {#each categorizedMenus as m (m.label)}
                <ActionMenu
                  label={m.label}
                  area={m.area}
                  icon={m.icon}
                  sections={m.sections}
                  onrun={(a) => {
                    if (isPreview && pController) pController.runAction?.(a, actions);
                    else model.selected = "action:" + a.name;
                  }}
                  enabled={() => true}
                  isDesign={!isPreview}
                />
              {/each}

              <!-- Custom Promoted Actions -->
              {#if promotedActions.length}
                <div class="h-4 w-px bg-slate-200 dark:bg-slate-800 mx-0.5 shrink-0"></div>
                {#each promotedActions as a (a.name)}
                  <button
                    type="button"
                    data-bos-node={"action:" + a.name}
                    onclick={() => {
                      if (isPreview && pController) pController.runAction?.(a, actions);
                      else model.selected = "action:" + a.name;
                    }}
                    class="h-7 px-2.5 rounded-md text-xs font-medium border border-slate-200 dark:border-slate-700 hover:bg-slate-100 dark:hover:bg-slate-800 text-slate-700 dark:text-slate-200 transition-all inline-flex items-center gap-1.5 cursor-pointer shadow-2xs"
                  >
                    {#if a.icon}<Icon name={a.icon} class="size-3.5 text-slate-500 dark:text-slate-400" />{/if}
                    <span>{a.caption || a.name}</span>
                  </button>
                {/each}
              {/if}

              <!-- Design Mode "+ Action" Quick-Add Button -->
              {#if !isPreview}
                <button
                  type="button"
                  class="bos-action-designer-add inline-flex items-center gap-1 h-7 px-2.5 rounded-md text-xs font-semibold border border-dashed border-indigo-300 dark:border-indigo-700 text-indigo-600 dark:text-indigo-400 bg-indigo-50/70 hover:bg-indigo-100/90 dark:bg-indigo-950/30 dark:hover:bg-indigo-950/60 transition-all cursor-pointer shadow-2xs shrink-0"
                  onclick={() => window.dispatchEvent(new CustomEvent("bos:open-action-builder"))}
                  title="Add a new action or menu dropdown"
                >
                  <Plus class="size-3.5" />
                  <span>Action</span>
                </button>
              {/if}
            </div>

            <!-- Right: Search Preview & Stepper -->
            <div class="flex items-center gap-2 shrink-0">
              {#if isCard}
                <div class="hidden sm:inline-flex items-center rounded-md border border-slate-200 dark:border-slate-800 px-2 py-0.5 text-[11px] text-slate-500 font-mono">
                  1 of 2
                </div>
              {/if}
              <div class="hidden md:flex items-center gap-1.5 text-xs text-slate-400 bg-slate-50 dark:bg-slate-800/60 border border-slate-200 dark:border-slate-700 rounded-md px-2 py-1">
                <Search class="size-3 text-slate-400" />
                <span>Search</span>
                <kbd class="text-[10px] bg-slate-200 dark:bg-slate-700 px-1 rounded text-slate-500">⌘K</kbd>
              </div>
            </div>
          </header>
        {/if}

        {#if showTabBar}
          <!-- Tab Bar Simulation -->
          <div class="flex items-center gap-1 border-b border-slate-200 dark:border-slate-800 px-1 pt-1">
            <button
              type="button"
              data-bos-tab="page"
              class={"group inline-flex items-center gap-2 px-3.5 py-1.5 text-xs font-semibold rounded-t-lg border-t-2 border-x transition-all select-none cursor-pointer " +
                (model.selected === "page"
                  ? "bg-white dark:bg-slate-900 border-x-slate-200 dark:border-x-slate-800 border-t-indigo-600 dark:border-t-indigo-500 text-slate-900 dark:text-white shadow-2xs"
                  : "bg-slate-50 dark:bg-slate-950/60 border-x-transparent border-t-transparent hover:bg-white/80 dark:hover:bg-slate-900/80 text-slate-600 dark:text-slate-300")}
              onclick={() => (model.selected = "page")}
              title="Click to select Page Root & Properties"
            >
              <Icon name={pageIcon} class="size-3.5 text-indigo-500 dark:text-indigo-400" />
              <span>{pageTitle}</span>
              <span class="text-[10px] text-slate-400 group-hover:text-slate-600 dark:group-hover:text-slate-200 ml-1">×</span>
            </button>
          </div>
        {/if}
      </div>
    {/if}

    <!-- Page Content Surface Container (Adapts per pageType) -->
    {#if isDialog}
      <!-- 1. STANDARD DIALOG / CONFIRMATION DIALOG VIEWPORT -->
      <div class="my-4 space-y-2">
        <!-- Top Dialog Mode Pill -->
        <div class="flex items-center justify-between px-1 select-none">
          <div class="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md bg-purple-50 dark:bg-purple-950/50 border border-purple-200 dark:border-purple-800 text-purple-700 dark:text-purple-300 text-xs font-medium shadow-2xs">
            <AppWindow class="size-3.5" />
            <span>Modal Dialog Preview &bull; {effectivePageType}</span>
            <span class="text-[10px] text-purple-500/80 font-normal">(No workspace ribbon or tabs)</span>
          </div>
          <button
            type="button"
            class="text-xs text-slate-400 hover:text-indigo-600 dark:hover:text-indigo-400 transition-colors"
            onclick={() => (model.selected = "page")}
          >
            Page Properties &rarr;
          </button>
        </div>

        <!-- Centered Floating Modal Frame with Backdrop Vignette -->
        <div class={cn("mx-auto py-3 relative", hasSplit ? "max-w-4xl lg:max-w-5xl" : (compactDialog ? "max-w-sm" : "max-w-md sm:max-w-xl"))}>
          {#if compactDialog}
            <div class="absolute inset-0 rounded-2xl bg-gradient-to-tr from-indigo-500/15 via-purple-500/20 to-pink-500/15 blur-sm pointer-events-none"></div>
          {/if}
          <div
            class={cn(
              "relative transition-all duration-200",
              compactDialog
                ? "rounded-xl border border-white/60 dark:border-slate-700/80 bg-white/85 dark:bg-slate-900/85 backdrop-blur-md shadow-md p-4 sm:p-5"
                : "rounded-2xl border border-slate-200/90 bg-white shadow-2xl ring-1 ring-slate-900/10 dark:border-slate-800/90 dark:bg-slate-900 dark:ring-white/10 p-5 sm:p-6",
              isPreview && model.viewport === "phone" && "max-w-xs",
              isPreview && model.viewport === "tablet" && "max-w-md"
            )}
            bind:this={surface}
            onpointerdowncapture={isPreview ? undefined : onPointerDown}
            onclickcapture={isPreview ? undefined : swallow}
            ondblclickcapture={isPreview ? undefined : onDoubleClick}
            onsubmitcapture={isPreview ? undefined : swallow}
            onkeydowncapture={isPreview ? undefined : (e) => {
              if (e.key === "Enter" || e.key === " ") swallow(e);
            }}
            role="presentation"
          >
            {#if model.Component}
              {#key model.previewVersion}
                {@const Page = model.Component}
                <Page {ctx} />
              {/key}
            {:else if model.busy}
              <div class="flex justify-center py-16"><Spinner label="Compiling dialog..." /></div>
            {:else}
              <p class="py-16 text-center text-xs text-slate-400">The dialog preview appears here once compiled.</p>
            {/if}
          </div>
        </div>
      </div>
    {:else if isPart}
      <!-- 2. EMBEDDED PART PREVIEW (CardPart / ListPart) -->
      <div class="my-4 space-y-2">
        <!-- Top Part Mode Pill -->
        <div class="flex items-center justify-between px-1 select-none">
          <div class="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md bg-blue-50 dark:bg-blue-950/50 border border-blue-200 dark:border-blue-800 text-blue-700 dark:text-blue-300 text-xs font-medium shadow-2xs">
            <Layers class="size-3.5" />
            <span>Embedded Part Preview &bull; {effectivePageType === "CardPart" ? "FactBox Panel" : "Subform Lines"}</span>
            <span class="text-[10px] text-blue-500/80 font-normal">(Embedded inside parent page)</span>
          </div>
          <button
            type="button"
            class="text-xs text-slate-400 hover:text-indigo-600 dark:hover:text-indigo-400 transition-colors"
            onclick={() => (model.selected = "page")}
          >
            Part Properties &rarr;
          </button>
        </div>

        <div class={cn("mx-auto py-2", effectivePageType === "CardPart" ? "max-w-sm sm:max-w-md" : "w-full")}>
          <div
            class="relative rounded-xl border border-dashed border-blue-300 dark:border-blue-700 bg-white dark:bg-slate-900 p-4 shadow-sm transition-all duration-200"
            bind:this={surface}
            onpointerdowncapture={isPreview ? undefined : onPointerDown}
            onclickcapture={isPreview ? undefined : swallow}
            ondblclickcapture={isPreview ? undefined : onDoubleClick}
            onsubmitcapture={isPreview ? undefined : swallow}
            onkeydowncapture={isPreview ? undefined : (e) => {
              if (e.key === "Enter" || e.key === " ") swallow(e);
            }}
            role="presentation"
          >
            {#if model.Component}
              {#key model.previewVersion}
                {@const Page = model.Component}
                <Page {ctx} />
              {/key}
            {:else if model.busy}
              <div class="flex justify-center py-12"><Spinner label="Compiling part..." /></div>
            {:else}
              <p class="py-12 text-center text-xs text-slate-400">The part preview appears here once compiled.</p>
            {/if}
          </div>
        </div>
      </div>
    {:else if isTrueWizard}
      <!-- 3A. ASSISTED SETUP / WIZARD (NavigatePage) -->
      <div class="my-4 space-y-2">
        <div class="flex items-center justify-between px-1 select-none">
          <div class="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md bg-emerald-50 dark:bg-emerald-950/50 border border-emerald-200 dark:border-emerald-800 text-emerald-700 dark:text-emerald-300 text-xs font-medium shadow-2xs">
            <Workflow class="size-3.5" />
            <span>Assisted Setup Wizard &bull; NavigatePage</span>
            <span class="text-[10px] text-emerald-500/80 font-normal">(Multi-step onboarding flow)</span>
          </div>
          <button
            type="button"
            class="text-xs text-slate-400 hover:text-indigo-600 dark:hover:text-indigo-400 transition-colors"
            onclick={() => (model.selected = "page")}
          >
            Wizard Properties &rarr;
          </button>
        </div>

        <div class="max-w-2xl mx-auto py-2">
          <div
            class="relative rounded-2xl border border-slate-200 bg-white p-6 shadow-xl dark:border-slate-800 dark:bg-slate-900 transition-all duration-200"
            bind:this={surface}
            onpointerdowncapture={isPreview ? undefined : onPointerDown}
            onclickcapture={isPreview ? undefined : swallow}
            ondblclickcapture={isPreview ? undefined : onDoubleClick}
            onsubmitcapture={isPreview ? undefined : swallow}
            onkeydowncapture={isPreview ? undefined : (e) => {
              if (e.key === "Enter" || e.key === " ") swallow(e);
            }}
            role="presentation"
          >
            {#if model.Component}
              {#key model.previewVersion}
                {@const Page = model.Component}
                <Page {ctx} />
              {/key}
            {:else if model.busy}
              <div class="flex justify-center py-16"><Spinner label="Compiling wizard..." /></div>
            {:else}
              <p class="py-16 text-center text-xs text-slate-400">The wizard preview appears here once compiled.</p>
            {/if}
          </div>
        </div>
      </div>
    {:else if isPortal}
      <!-- 3B. FULL-SCREEN PORTAL / AUTHENTICATION (NavigatePage) -->
      <div class="my-4 space-y-2">
        <div class="flex items-center justify-between px-1 select-none">
          <div class="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md bg-indigo-50 dark:bg-indigo-950/50 border border-indigo-200 dark:border-indigo-800 text-indigo-700 dark:text-indigo-300 text-xs font-medium shadow-2xs">
            <AppWindow class="size-3.5" />
            <span>Portal &amp; Navigation &bull; NavigatePage</span>
            <span class="text-[10px] text-indigo-500/80 font-normal">(Full-screen portal flow)</span>
          </div>
          <button
            type="button"
            class="text-xs text-slate-400 hover:text-indigo-600 dark:hover:text-indigo-400 transition-colors"
            onclick={() => (model.selected = "page")}
          >
            Portal Properties &rarr;
          </button>
        </div>

        <div class="max-w-4xl sm:max-w-5xl mx-auto py-2">
          <div
            class="relative rounded-2xl border border-slate-200/90 bg-white p-6 sm:p-8 shadow-2xl ring-1 ring-slate-900/10 dark:border-slate-800/90 dark:bg-slate-900 dark:ring-white/10 transition-all duration-200"
            bind:this={surface}
            onpointerdowncapture={isPreview ? undefined : onPointerDown}
            onclickcapture={isPreview ? undefined : swallow}
            ondblclickcapture={isPreview ? undefined : onDoubleClick}
            onsubmitcapture={isPreview ? undefined : swallow}
            onkeydowncapture={isPreview ? undefined : (e) => {
              if (e.key === "Enter" || e.key === " ") swallow(e);
            }}
            role="presentation"
          >
            {#if model.Component}
              {#key model.previewVersion}
                {@const Page = model.Component}
                <Page {ctx} />
              {/key}
            {:else if model.busy}
              <div class="flex justify-center py-16"><Spinner label="Compiling portal..." /></div>
            {:else}
              <p class="py-16 text-center text-xs text-slate-400">The portal preview appears here once compiled.</p>
            {/if}
          </div>
        </div>
      </div>
    {:else if isApi}
      <!-- 4. HEADLESS API CONTRACT -->
      <div class="max-w-xl mx-auto my-12 p-8 rounded-2xl border border-slate-200 dark:border-slate-800 bg-slate-50 dark:bg-slate-900/60 text-center space-y-3">
        <div class="size-12 rounded-xl bg-indigo-50 dark:bg-indigo-950 text-indigo-600 dark:text-indigo-400 flex items-center justify-center mx-auto shadow-xs">
          <Code2 class="size-6" />
        </div>
        <h3 class="font-bold text-base text-slate-900 dark:text-slate-100">API Entity Contract ({model.name})</h3>
        <p class="text-xs text-slate-500 max-w-md mx-auto leading-relaxed">
          API pages are headless contracts for REST and OData web services. They publish data schema without generating a user interface.
        </p>
      </div>
    {:else}
      <!-- 5. STANDARD WORKSPACE SURFACE (Card, Document, List, Worksheet, RoleCenter, Board, Timeline, Custom) -->
      <div
        class={cn(
          "relative transition-all duration-200",
          isPreview && model.viewport === "phone"
            ? "rounded-[2.5rem] border-[10px] border-slate-800 bg-white p-6 shadow-2xl ring-1 ring-slate-900/10 dark:border-slate-700 dark:bg-slate-900"
            : isPreview && model.viewport === "tablet"
            ? "rounded-[2rem] border-[12px] border-slate-800 bg-white p-6 shadow-2xl ring-1 ring-slate-900/10 dark:border-slate-700 dark:bg-slate-900"
            : isRoleCenter
            ? "rounded-xl border border-slate-200/80 bg-slate-50/50 p-4 dark:border-slate-800/80 dark:bg-slate-950/40 sm:p-6"
            : "rounded-xl border border-slate-200 bg-white p-4 shadow-sm dark:border-slate-800 dark:bg-slate-900 sm:p-6"
        )}
        bind:this={surface}
        onpointerdowncapture={isPreview ? undefined : onPointerDown}
        onclickcapture={isPreview ? undefined : swallow}
        ondblclickcapture={isPreview ? undefined : onDoubleClick}
        onsubmitcapture={isPreview ? undefined : swallow}
        onkeydowncapture={isPreview ? undefined : (e) => {
          if (e.key === "Enter" || e.key === " ") swallow(e);
        }}
        role="presentation"
      >
        {#if model.Component}
          {#key model.previewVersion}
            {@const Page = model.Component}
            <Page {ctx} />
          {/key}
        {:else if model.busy}
          <div class="flex justify-center py-20"><Spinner label="Compiling page" /></div>
        {:else}
          <p class="py-20 text-center text-xs text-slate-400">{model.apiPage ? "API pages have no visual layout." : "The page preview appears here once the page compiles."}</p>
        {/if}
      </div>
    {/if}
  </div>

  {#if !isPreview}
    <!-- overlay -->
    <div class="pointer-events-none absolute inset-0" aria-hidden="true">
      {#if hoverRect && hoverPath !== model.selected}
        <div class="absolute rounded border border-dashed border-indigo-400" style:left="{hoverRect.left}px" style:top="{hoverRect.top}px" style:width="{hoverRect.width}px" style:height="{hoverRect.height}px"></div>
      {/if}
      {#if selectedRect}
        <div class="absolute rounded border-2 border-indigo-600 shadow-xs" style:left="{selectedRect.left - 1}px" style:top="{selectedRect.top - 1}px" style:width="{selectedRect.width + 2}px" style:height="{selectedRect.height + 2}px">
          <!-- Element Tag Pill on Top-Left -->
          <span class="absolute -top-6 left-0 rounded-t bg-indigo-600 px-2 py-0.5 font-mono text-[10px] font-semibold text-white whitespace-nowrap shadow-xs">
            {#if model.selected === "header:title"}
              h1.bos-page-title
            {:else if model.selected === "header:instruction"}
              p.bos-hint
            {:else if model.selected === "header"}
              header.bos-page-header
            {:else if model.selected === "page"}
              page.{model.compiled?.page_type ?? "form"}
            {:else}
              {model.selected?.split("/").at(-1)}
            {/if}
          </span>

          <!-- Floating Action Toolbar on Top-Right -->
          <div class="pointer-events-auto absolute -top-8 right-0 flex items-center gap-0.5 rounded-lg border border-indigo-200 dark:border-indigo-800 bg-white dark:bg-slate-900 p-0.5 shadow-md z-20">
            {#if model.selected && model.selected !== "page"}
              {@const pPath = parentOf(model.selected)}
              {#if pPath && pPath !== "layout"}
                <button
                  type="button"
                  class="p-1 rounded hover:bg-slate-100 dark:hover:bg-slate-800 text-slate-600 dark:text-slate-300 hover:text-indigo-600 transition-colors cursor-pointer"
                  title="Select Parent Container"
                  onclick={(e) => {
                    e.stopPropagation();
                    model.selected = pPath;
                  }}
                  aria-label="Select Parent"
                >
                  <ArrowUpCircle class="size-3.5" />
                </button>
                <span class="w-px h-3 bg-slate-200 dark:bg-slate-700 my-auto"></span>
              {/if}
            {/if}
            <button
              type="button"
              class="p-1 rounded hover:bg-slate-100 dark:hover:bg-slate-800 text-slate-600 dark:text-slate-300 hover:text-indigo-600 transition-colors cursor-pointer"
              title="Move Up (Alt+Up)"
              onclick={(e) => {
                e.stopPropagation();
                model.nudge(model.selected, -1);
              }}
              aria-label="Move Up"
            >
              <ArrowUp class="size-3.5" />
            </button>
            <button
              type="button"
              class="p-1 rounded hover:bg-slate-100 dark:hover:bg-slate-800 text-slate-600 dark:text-slate-300 hover:text-indigo-600 transition-colors cursor-pointer"
              title="Move Down (Alt+Down)"
              onclick={(e) => {
                e.stopPropagation();
                model.nudge(model.selected, 1);
              }}
              aria-label="Move Down"
            >
              <ArrowDown class="size-3.5" />
            </button>
            {#if selectedPartSubPage}
              <span class="w-px h-3 bg-slate-200 dark:bg-slate-700 my-auto"></span>
              <button
                type="button"
                class="p-1 rounded hover:bg-sky-50 dark:hover:bg-sky-950 text-sky-600 dark:text-sky-400 hover:text-sky-700 transition-colors cursor-pointer"
                title={`Open ${selectedPartSubPage} in new tab`}
                onclick={(e) => {
                  e.stopPropagation();
                  studioStore.openObject(selectedPartSubPage, "design", "page");
                }}
                aria-label={`Open ${selectedPartSubPage} in new tab`}
              >
                <ExternalLink class="size-3.5" />
              </button>
            {/if}
            <span class="w-px h-3 bg-slate-200 dark:bg-slate-700 my-auto"></span>
            <button
              type="button"
              class="p-1 rounded hover:bg-slate-100 dark:hover:bg-slate-800 text-slate-600 dark:text-slate-300 hover:text-indigo-600 transition-colors cursor-pointer"
              title="Edit text in place (or double-click element)"
              onclick={(e) => {
                e.stopPropagation();
                startInlineEdit(model.selected);
              }}
              aria-label="Edit text"
            >
              <Edit3 class="size-3.5" />
            </button>
            <button
              type="button"
              class="p-1 rounded hover:bg-slate-100 dark:hover:bg-slate-800 text-slate-600 dark:text-slate-300 hover:text-indigo-600 transition-colors cursor-pointer"
              title="Duplicate element"
              onclick={(e) => {
                e.stopPropagation();
                model.duplicate(model.selected);
              }}
              aria-label="Duplicate element"
            >
              <Copy class="size-3.5" />
            </button>
            <span class="w-px h-3 bg-slate-200 dark:bg-slate-700 my-auto"></span>
            <button
              type="button"
              class="p-1 rounded hover:bg-rose-50 dark:hover:bg-rose-950 text-slate-400 hover:text-rose-600 dark:hover:text-rose-400 transition-colors cursor-pointer"
              title="Remove from layout (Delete)"
              onclick={(e) => {
                e.stopPropagation();
                model.remove(model.selected);
              }}
              aria-label="Remove element"
            >
              <Trash2 class="size-3.5" />
            </button>
          </div>
        </div>
      {/if}

      <!-- Inline Text Edit Overlay -->
      {#if inlineEdit}
        <div
          class="pointer-events-auto absolute z-30 flex items-center rounded-md border-2 border-indigo-600 bg-white p-0.5 shadow-xl ring-2 ring-indigo-400/40 dark:bg-slate-900"
          style:left="{inlineEdit.left}px"
          style:top="{inlineEdit.top}px"
          style:min-width="{inlineEdit.width}px"
          style:min-height="{inlineEdit.height}px"
        >
          <input
            class="size-full rounded px-2 py-1 text-sm font-semibold bg-transparent text-slate-900 dark:text-slate-100 outline-none"
            value={inlineEdit.text}
            use:focusInput
            onkeydown={(e) => {
              if (e.key === "Enter") {
                commitInlineEdit(e.currentTarget.value);
              } else if (e.key === "Escape") {
                inlineEdit = null;
              }
            }}
            onblur={(e) => commitInlineEdit(e.currentTarget.value)}
          />
        </div>
      {/if}
      {#if dropRect}
        {#if dropRect.inside}
          <div class="absolute rounded bg-indigo-500/10 ring-2 ring-indigo-500" style:left="{dropRect.left}px" style:top="{dropRect.top}px" style:width="{dropRect.width}px" style:height="{dropRect.height}px"></div>
        {:else}
          <div class="absolute rounded bg-indigo-600" style:left="{dropRect.left}px" style:top="{dropRect.top}px" style:width="{dropRect.width}px" style:height="{dropRect.height}px"></div>
        {/if}
      {/if}
    </div>
    {#if drag}
      <div class="pointer-events-none fixed z-50 rounded-md bg-indigo-600 px-2 py-1 text-xs font-medium text-white shadow-lg" style:left="{drag.x + 12}px" style:top="{drag.y + 12}px">
        {drag.item ? drag.item.label : drag.path?.split("/").at(-1)}
      </div>
    {/if}
  {/if}
</div>
