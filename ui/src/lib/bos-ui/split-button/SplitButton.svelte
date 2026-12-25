<script>
  import { ChevronDown } from "lucide-svelte";
  import { cn } from "$lib/utils.js";
  import Button from "../button/Button.svelte";

  /**
   * @typedef {{ id: string, label: string, icon?: any, shortcut?: string, disabled?: boolean, onclick?: () => void }} SplitMenuItem
   */

  let {
    label = "",
    icon = null,
    variant = "primary",
    size = "sm",
    disabled = false,
    loading = false,
    items = [],
    onclick = null,
    onselect = null,
    class: className = "",
    menuClass = ""
  } = $props();

  let isOpen = $state(false);
  let triggerRef = $state(null);
  let menuRef = $state(null);

  function handlePrimaryClick(e) {
    if (disabled || loading) return;
    onclick?.(e);
  }

  function toggleMenu(e) {
    e.stopPropagation();
    if (disabled || loading) return;
    isOpen = !isOpen;
  }

  function handleSelect(item) {
    if (item.disabled) return;
    isOpen = false;
    item.onclick?.();
    onselect?.(item);
  }

  function handleKeyDown(e) {
    if (e.key === "Escape" && isOpen) {
      isOpen = false;
      triggerRef?.focus();
    } else if (e.key === "ArrowDown" && !isOpen) {
      isOpen = true;
    }
  }

  function handleWindowClick(e) {
    if (isOpen && menuRef && !menuRef.contains(e.target) && !triggerRef?.contains(e.target)) {
      isOpen = false;
    }
  }
</script>

<svelte:window onclick={handleWindowClick} onkeydown={handleKeyDown} />

<div class={cn("inline-flex items-center rounded-lg shadow-2xs isolate", className)}>
  <Button
    {variant}
    {size}
    {disabled}
    {loading}
    {icon}
    onclick={handlePrimaryClick}
    class="rounded-r-none border-r border-white/20 focus:z-10"
  >
    {label}
  </Button>
  <div class="relative">
    <Button
      bind:ref={triggerRef}
      {variant}
      {size}
      {disabled}
      iconOnly
      icon={ChevronDown}
      onclick={toggleMenu}
      aria-haspopup="menu"
      aria-expanded={isOpen}
      aria-label="More options"
      class="rounded-l-none px-1.5 focus:z-10"
    />

    {#if isOpen && items.length > 0}
      <div
        bind:this={menuRef}
        role="menu"
        class={cn(
          "absolute right-0 mt-1 min-w-44 z-50 rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 py-1 shadow-xl animate-in fade-in-50 zoom-in-95 duration-100",
          menuClass
        )}
      >
        {#each items as item (item.id)}
          <button
            type="button"
            role="menuitem"
            disabled={item.disabled}
            onclick={() => handleSelect(item)}
            class={cn(
              "w-full px-3 py-1.5 flex items-center justify-between text-xs text-left transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed",
              item.disabled
                ? "text-slate-400 dark:text-slate-600"
                : "text-slate-700 dark:text-slate-200 hover:bg-slate-100 dark:hover:bg-slate-800 hover:text-slate-900 dark:hover:text-white"
            )}
          >
            <div class="flex items-center gap-2 min-w-0">
              {#if item.icon}
                <item.icon class="size-3.5 shrink-0 text-slate-400" />
              {/if}
              <span class="truncate">{item.label}</span>
            </div>
            {#if item.shortcut}
              <span class="text-[10px] font-mono text-slate-400 dark:text-slate-500 ml-3">
                {item.shortcut}
              </span>
            {/if}
          </button>
        {/each}
      </div>
    {/if}
  </div>
</div>
