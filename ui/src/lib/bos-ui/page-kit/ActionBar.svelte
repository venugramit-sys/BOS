<script>
  /**
   * NAV action bar: system actions (New / Save / Discard / Delete / Refresh), promoted actions as
   * buttons, every other action area as a menu. Matches TopCommandBar design language.
   */
  import { Spinner } from "$lib/bos-ui/spinner/index.js";
  import { Button } from "$lib/bos-ui/button/index.js";
  import Icon from "./Icon.svelte";
  import ActionMenu from "./ActionMenu.svelte";

  let { p, actions = [] } = $props();

  const byName = $derived(new Map(actions.map((a) => [a.name.toLowerCase(), a])));
  const targetOf = (a) => (a.target ? (byName.get(a.target.toLowerCase()) ?? a) : a);
  const groupCaption = (name) => p.meta.action_groups?.find((g) => g.name === name)?.caption ?? name;

  const visibleActions = $derived(actions.filter((a) => !a.in_footer_bar && p.actionVisible(targetOf(a))));
  const promoted = $derived([]);

  // Unified standard menus: "Actions" (Processing + Navigation + Creation) and "Reports" (Reporting)
  const menus = $derived.by(() => {
    const list = [];

    // 1. Actions menu
    const actionItems = visibleActions.filter(
      (a) => (a.area === "Processing" || a.area === "Navigation" || a.area === "Creation" || a.area === "Promoted" || a.primary || !a.area)
    );
    if (actionItems.length > 0 || p.design) {
      const groups = [];
      for (const a of actionItems) {
        const caption = a.group
          ? groupCaption(a.group)
          : a.area === "Navigation"
          ? "Navigation"
          : a.area === "Creation"
          ? "New Document"
          : "";
        let g = groups.find((x) => x.caption === caption);
        if (!g) groups.push((g = { caption, items: [] }));
        g.items.push(a);
      }
      list.push({ area: "Processing", label: "Actions", icon: "play", sections: groups });
    }

    // 2. Reports menu
    const reportItems = visibleActions.filter(
      (a) => a.area === "Reporting" && !a.promoted_only
    );
    if (reportItems.length > 0 || p.design) {
      const groups = [];
      for (const a of reportItems) {
        const caption = a.group ? groupCaption(a.group) : "";
        let g = groups.find((x) => x.caption === caption);
        if (!g) groups.push((g = { caption, items: [] }));
        g.items.push(a);
      }
      list.push({ area: "Reporting", label: "Reports", icon: "file-text", sections: groups });
    }

    return list;
  });

  const editing = $derived(!p.isList && p.mode !== "view");
  const hasRecord = $derived(p.isList ? Boolean(p.current && !p.current._new) : Boolean(p.original?._id));
  const isSetupOrLedger = $derived(
    Boolean(
      p.rec?.primary_key_code === "PRIMARY" ||
      p.rec?.id === "PRIMARY" ||
      p.rec?.code === "PRIMARY" ||
      p.original?.primary_key_code === "PRIMARY" ||
      String(p.table || "").toLowerCase().includes("setup") ||
      String(p.meta?.source_table || "").toLowerCase().includes("setup") ||
      String(p.table || "").toLowerCase().includes("ledger") ||
      String(p.meta?.source_table || "").toLowerCase().includes("ledger")
    )
  );
  const canDelete = $derived(p.meta.delete_allowed && hasRecord && !isSetupOrLedger);
  const system = $derived(
    [
      p.meta.insert_allowed && { name: "__new", caption: p.isList && p.inlineEdit && p.embedded ? "New line" : "New", icon: "plus", run: () => p.newRecord() },
      (editing || (p.isList && p.dirty)) && {
        name: "__save",
        caption: "Save",
        icon: "save",
        run: () => p.save(),
        enabled: () => (p.isNew ? !p.saving : p.dirty && !p.saving)
      },
      p.dirty && hasRecord && { name: "__discard", caption: "Discard", icon: "undo-2", run: () => p.reload() },
      canDelete && { name: "__delete", caption: "Delete", icon: "trash-2", run: () => p.deleteCurrent() },
      { name: "__refresh", caption: "Refresh", icon: "refresh-cw", run: () => p.reload(), enabled: () => !p.loading }
    ].filter(Boolean)
  );

  const isSystem = (a) => typeof a.run === "function";
  // Design builds: the canvas intercepts clicks (selection), so nothing here ever runs.
  const enabled = (a) => (p.design ? false : isSystem(a) ? (a.enabled ? a.enabled() : true) : p.actionEnabled(targetOf(a)));
  const run = (a) => (isSystem(a) ? a.run() : p.runAction(a, actions));
  const showSystem = $derived(!["StandardDialog", "ConfirmationDialog", "NavigatePage", "RoleCenter"].includes(p.meta.page_type));
</script>

<div class="flex flex-wrap items-center gap-1.5 min-w-0 select-none" role="toolbar" aria-label="Page actions">
  {#if showSystem}
    <!-- Common CRUD Group (Segmented Pill Style using bos-ui Button) -->
    <div class="flex items-center rounded-lg border border-[var(--bos-color-border,#e2e8f0)] bg-[var(--bos-color-surfaceMuted,#f8fafc)] p-0.5 shadow-2xs shrink-0" role="toolbar" aria-label="CRUD Operations">
      {#each system as a (a.name)}
        <Button
          variant={a.name === "__save" && p.dirty ? "primary" : a.name === "__delete" ? "destructive" : "ghost"}
          size="xs"
          data-bos-action={a.name.replace('__', '')}
          disabled={!enabled(a)}
          onclick={() => run(a)}
          class="h-7 px-2"
        >
          {#if a.name === "__save" && p.saving}
            <Spinner size="xs" />
          {:else}
            <Icon name={a.icon} class={"size-3.5 " + (a.name === "__new" ? "text-[var(--bos-color-primary,#4f46e5)]" : "")} />
          {/if}
          <span class={a.name === "__refresh" ? "sr-only sm:not-sr-only sm:hidden" : ""}>{a.caption}</span>
        </Button>
      {/each}
    </div>
    {#if promoted.length || menus.length}<div class="h-4 w-px bg-[var(--bos-color-border,#e2e8f0)] mx-0.5 shrink-0" aria-hidden="true"></div>{/if}
  {/if}

  <div class="flex items-center gap-0.5 sm:gap-1 shrink-0">
    {#each menus as m (m.area)}
      <ActionMenu label={m.label} area={m.area} icon={m.icon} sections={m.sections} onrun={run} {enabled} isDesign={p.design} />
    {/each}

    {#if p.design}
      <Button
        variant="ghost"
        size="xs"
        data-bos-action-trigger="true"
        class="h-7 px-2.5 border border-dashed border-[var(--bos-color-primary,#4f46e5)] text-[var(--bos-color-primary,#4f46e5)] bg-indigo-50/60 dark:bg-indigo-950/50"
        tooltip="Add new action or menu group to page"
        onclick={() => {
          if (typeof window !== "undefined") window.dispatchEvent(new CustomEvent("bos:open-action-builder"));
        }}
      >
        <Icon name="plus" class="size-3.5" />
        <span>Action</span>
      </Button>
    {/if}
  </div>
</div>
