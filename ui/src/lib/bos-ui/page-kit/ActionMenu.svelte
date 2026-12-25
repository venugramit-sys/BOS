<script>
  /** Disclosure menu of page actions (one per action area, plus the phone overflow menu). */
  import { ChevronDown, Plus } from "lucide-svelte";
  import Icon from "./Icon.svelte";
  import { CommandDropdownMenu, transformActionChildren } from "$lib/bos-ui/menu/index.js";

  /** @type {{ label: string, area?: string, icon?: string, sections: { caption?: string, items: any[] }[], onrun: (a: any) => void, enabled: (a: any) => boolean, isDesign?: boolean, onAddAction?: (area: string) => void, class?: string }} */
  let {
    label,
    area = "Processing",
    icon = "",
    sections = [],
    onrun,
    enabled,
    isDesign = false,
    onAddAction,
    class: className = ""
  } = $props();

  let open = $state(false);
  let triggerBtn = $state(null);
  let root = $state(null);

  $effect(() => {
    if (!open) return;
    const onDown = (e) => {
      if (root && !root.contains(e.target)) open = false;
    };
    document.addEventListener("pointerdown", onDown);
    return () => {
      document.removeEventListener("pointerdown", onDown);
    };
  });

  const menuItems = $derived.by(() => {
    const list = [];
    for (const section of sections) {
      if (!section.items || !section.items.length) continue;
      if (list.length > 0) {
        list.push({ type: "separator" });
      }
      if (section.caption || section.title) {
        list.push({ type: "header", caption: section.caption || section.title });
      }
      for (const a of section.items) {
        const hasChildren = (Array.isArray(a.items) && a.items.length > 0) ||
                            (Array.isArray(a.children) && a.children.length > 0);
        const childList = a.items || a.children;

        list.push({
          id: a.name || a.caption,
          name: a.name,
          caption: `${a.caption || a.name}${a.ellipsis ? "…" : ""}`,
          icon: a.icon,
          shortcut: a.shortcut,
          tooltip: a.tooltip,
          disabled: !isDesign && !enabled(a),
          run: () => {
            if (isDesign && typeof window !== "undefined") {
              window.dispatchEvent(
                new CustomEvent("bos:select-action", {
                  detail: { name: a.target ?? a.name }
                })
              );
            }
            onrun(a);
          },
          items: hasChildren ? transformActionChildren(childList, onrun, enabled) : undefined
        });
      }
    }

    if (isDesign) {
      if (list.length > 0) list.push({ type: "separator" });
      list.push({
        id: "__add_action",
        caption: `Add to ${label}`,
        icon: Plus,
        run: () => {
          if (onAddAction) onAddAction(area);
          else if (typeof window !== "undefined") {
            window.dispatchEvent(new CustomEvent("bos:open-action-builder", { detail: { area } }));
          }
        }
      });
    }

    return list;
  });
</script>

<div class={"relative " + className} bind:this={root}>
  <button
    type="button"
    bind:this={triggerBtn}
    class={"bos-action inline-flex items-center gap-1.5 cursor-pointer " + (open ? "bg-slate-100 dark:bg-slate-800 text-slate-900 dark:text-slate-100" : "")}
    aria-haspopup="menu"
    aria-expanded={open}
    onclick={() => (open = !open)}
    onkeydown={(e) => {
      if (e.key === "ArrowDown" || e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        open = true;
      }
    }}
  >
    {#if icon}<Icon name={icon} class="size-3.5 shrink-0 opacity-70" />{/if}
    <span>{label}</span>
    <ChevronDown class="size-3.5 shrink-0 opacity-60 transition-transform duration-150" style={open ? "transform: rotate(180deg);" : ""} />
  </button>

  {#if open}
    {#if menuItems.length > 0}
      <CommandDropdownMenu
        items={menuItems}
        depth={0}
        triggerEl={triggerBtn}
        onCloseAll={() => {
          open = false;
          triggerBtn?.focus();
        }}
        onClose={() => {
          open = false;
          triggerBtn?.focus();
        }}
      />
    {:else}
      <div class="absolute left-0 top-full mt-1.5 w-48 rounded-lg bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 shadow-xl p-3 text-center text-xs text-slate-400 z-50">
        <p class="text-[11px]">No {label.toLowerCase()} declared</p>
      </div>
    {/if}
  {/if}
</div>
