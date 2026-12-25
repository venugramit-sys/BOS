<script>
  import { cn } from "$lib/utils.js";

  /**
   * @typedef {{ id: string, label: string, count?: number, icon?: any }} PillItem
   */

  let {
    items = [],
    value = $bindable(""),
    size = "sm",
    class: className = "",
    pillClass = "",
    activeClass = "",
    inactiveClass = "",
    onchange
  } = $props();

  function selectPill(id) {
    value = id;
    onchange?.(id);
  }

  function handleKeyDown(e, idx) {
    if (e.key === "ArrowRight") {
      e.preventDefault();
      const nextIdx = (idx + 1) % items.length;
      selectPill(items[nextIdx].id);
    } else if (e.key === "ArrowLeft") {
      e.preventDefault();
      const prevIdx = (idx - 1 + items.length) % items.length;
      selectPill(items[prevIdx].id);
    }
  }

  const sizeClasses = {
    xs: "text-[10px] px-2 py-0.5 gap-1",
    sm: "text-xs px-2.5 py-1 gap-1.5",
    md: "text-xs px-3 py-1.5 gap-2"
  };

  const countSizeClasses = {
    xs: "text-[9px] px-1 py-0.1",
    sm: "text-[10px] px-1.5 py-0.2",
    md: "text-[11px] px-2 py-0.5"
  };
</script>

<div
  class={cn(
    "flex items-center gap-1.5 overflow-x-auto pb-1 scrollbar-none select-none",
    className
  )}
  role="tablist"
  aria-orientation="horizontal"
>
  {#each items as item, idx (item.id)}
    {@const active = value === item.id}
    <button
      type="button"
      role="tab"
      aria-selected={active}
      tabindex={active ? 0 : -1}
      onclick={() => selectPill(item.id)}
      onkeydown={(e) => handleKeyDown(e, idx)}
      class={cn(
        "rounded-full font-medium transition-all shrink-0 flex items-center cursor-pointer whitespace-nowrap focus:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500",
        sizeClasses[size] || sizeClasses.sm,
        active
          ? cn("bg-indigo-600 text-white shadow-2xs font-semibold", activeClass)
          : cn(
              "bg-slate-100 dark:bg-slate-800 text-slate-600 dark:text-slate-400 hover:bg-slate-200 dark:hover:bg-slate-700 hover:text-slate-900 dark:hover:text-slate-200",
              inactiveClass
            ),
        pillClass
      )}
    >
      {#if item.icon}
        <item.icon class="size-3 shrink-0" />
      {/if}
      <span>{item.label}</span>
      {#if item.count !== undefined}
        <span
          class={cn(
            "font-mono rounded-full font-bold leading-tight",
            countSizeClasses[size] || countSizeClasses.sm,
            active
              ? "bg-indigo-700 text-white"
              : "bg-slate-200/80 dark:bg-slate-700/80 text-slate-600 dark:text-slate-300"
          )}
        >
          {item.count}
        </span>
      {/if}
    </button>
  {/each}
</div>
