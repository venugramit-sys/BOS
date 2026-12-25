<script>
  import { onMount } from "svelte";
  import { ChevronRight } from "lucide-svelte";
  import Icon from "$lib/bos-ui/page-kit/Icon.svelte";
  import { cn } from "$lib/utils.js";
  import CommandDropdownMenu from "./CommandDropdownMenu.svelte";

  let {
    items = [],
    depth = 0,
    triggerEl = null,
    onCloseAll = () => {},
    onClose = () => {},
    onNavigateAdjacent = () => {},
    initialFocus = "first"
  } = $props();

  let menuEl = $state(null);
  let activeSubmenuIndex = $state(null);
  let placement = $state({ flipX: false, flipY: false });
  let hoverTimer = null;

  // Track button element references for child submenus
  let itemButtons = $state([]);

  onMount(() => {
    // Edge collision check
    if (menuEl && typeof window !== "undefined") {
      const rect = menuEl.getBoundingClientRect();
      const flipX = rect.right > window.innerWidth - 8;
      const flipY = rect.bottom > window.innerHeight - 8;
      placement = { flipX, flipY };
    }

    // Set initial focus
    queueMicrotask(() => {
      if (!menuEl) return;
      const navButtons = getNavigableButtons();
      if (!navButtons.length) return;
      if (initialFocus === "last") {
        navButtons[navButtons.length - 1]?.focus();
      } else if (initialFocus === "first") {
        navButtons[0]?.focus();
      }
    });

    return () => {
      if (hoverTimer) clearTimeout(hoverTimer);
    };
  });

  function getNavigableButtons() {
    if (!menuEl) return [];
    // Only select direct child items at this menu level, not inside child submenus
    return Array.from(menuEl.children)
      .map((child) => {
        if (child.matches('button[data-menu-item="true"]:not([disabled])')) {
          return child;
        }
        return child.querySelector(':scope > button[data-menu-item="true"]:not([disabled])');
      })
      .filter(Boolean);
  }

  function handleKeyDown(e) {
    const navButtons = getNavigableButtons();
    const activeEl = document.activeElement;
    const currentIndex = navButtons.indexOf(activeEl);

    // If focus is inside a child submenu, let the child submenu handle it
    if (currentIndex === -1 && menuEl.contains(activeEl) && activeEl !== menuEl) {
      return;
    }

    if (e.key === "ArrowDown") {
      e.preventDefault();
      e.stopPropagation();
      if (!navButtons.length) return;
      const nextIndex = currentIndex === -1 ? 0 : (currentIndex + 1) % navButtons.length;
      navButtons[nextIndex]?.focus();
      return;
    }

    if (e.key === "ArrowUp") {
      e.preventDefault();
      e.stopPropagation();
      if (!navButtons.length) return;
      const prevIndex = currentIndex === -1 ? navButtons.length - 1 : (currentIndex - 1 + navButtons.length) % navButtons.length;
      navButtons[prevIndex]?.focus();
      return;
    }

    if (e.key === "Home") {
      e.preventDefault();
      e.stopPropagation();
      navButtons[0]?.focus();
      return;
    }

    if (e.key === "End") {
      e.preventDefault();
      e.stopPropagation();
      navButtons[navButtons.length - 1]?.focus();
      return;
    }

    if (e.key === "ArrowRight") {
      e.preventDefault();
      e.stopPropagation();
      const rawIndex = activeEl?.dataset?.itemIndex ? Number(activeEl.dataset.itemIndex) : -1;
      const currentItem = rawIndex >= 0 ? items[rawIndex] : null;

      if (currentItem && currentItem.items && currentItem.items.length > 0 && !currentItem.disabled) {
        // Open submenu and focus its first item
        activeSubmenuIndex = rawIndex;
      } else if (depth === 0) {
        // At root level, move to next adjacent menu (Actions -> Reports)
        onNavigateAdjacent("right");
      }
      return;
    }

    if (e.key === "ArrowLeft") {
      e.preventDefault();
      e.stopPropagation();
      if (depth > 0) {
        // Close this submenu and restore focus to trigger button
        onClose();
        triggerEl?.focus();
      } else {
        // At root level, move to previous adjacent menu (Reports -> Actions)
        onNavigateAdjacent("left");
      }
      return;
    }

    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      if (activeSubmenuIndex !== null) {
        activeSubmenuIndex = null;
        activeEl?.focus();
      } else if (depth > 0) {
        onClose();
        triggerEl?.focus();
      } else {
        onCloseAll();
      }
      return;
    }

    if (e.key === "Enter" || e.key === " ") {
      const rawIndex = activeEl?.dataset?.itemIndex ? Number(activeEl.dataset.itemIndex) : -1;
      const currentItem = rawIndex >= 0 ? items[rawIndex] : null;
      if (!currentItem) return;

      e.preventDefault();
      e.stopPropagation();

      if (currentItem.items && currentItem.items.length > 0) {
        activeSubmenuIndex = rawIndex;
      } else if (!currentItem.disabled) {
        currentItem.run?.();
        onCloseAll();
      }
    }
  }

  function handleItemMouseEnter(index, item) {
    if (hoverTimer) clearTimeout(hoverTimer);
    if (item.items && item.items.length > 0 && !item.disabled) {
      hoverTimer = setTimeout(() => {
        activeSubmenuIndex = index;
      }, 70);
    } else {
      hoverTimer = setTimeout(() => {
        activeSubmenuIndex = null;
      }, 100);
    }
  }

  function handleItemClick(index, item) {
    if (item.disabled) return;
    if (item.items && item.items.length > 0) {
      activeSubmenuIndex = activeSubmenuIndex === index ? null : index;
    } else {
      item.run?.();
      onCloseAll();
    }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  bind:this={menuEl}
  role="menu"
  tabindex="-1"
  class={cn(
    "absolute rounded-lg bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 shadow-xl p-1 z-50 text-xs min-w-56 max-w-xs animate-in fade-in-50 zoom-in-95 duration-100 select-none outline-hidden",
    depth === 0
      ? (placement.flipX ? "right-0 top-full mt-1.5" : "left-0 top-full mt-1.5")
      : (placement.flipX ? "right-full top-0 mr-1" : "left-full top-0 ml-1"),
    depth > 0 && placement.flipY && "bottom-0 top-auto"
  )}
  onkeydown={handleKeyDown}
>
  {#each items as item, index (item.id || item.caption || index)}
    {#if item.type === "separator"}
      <div role="separator" class="h-px bg-slate-100 dark:bg-slate-800 my-1"></div>
    {:else if item.type === "header"}
      <div
        role="presentation"
        class="px-2 py-1 text-[10px] font-semibold tracking-wider uppercase text-slate-400 dark:text-slate-500 select-none"
      >
        {item.caption}
      </div>
    {:else}
      {@const hasSubmenu = item.items && item.items.length > 0}
      {@const isSubmenuOpen = activeSubmenuIndex === index}
      <div class="relative">
        <button
          type="button"
          role="menuitem"
          bind:this={itemButtons[index]}
          data-menu-item="true"
          data-item-index={index}
          disabled={item.disabled}
          aria-haspopup={hasSubmenu ? "menu" : undefined}
          aria-expanded={hasSubmenu ? isSubmenuOpen : undefined}
          title={item.tooltip || undefined}
          onmouseenter={() => handleItemMouseEnter(index, item)}
          onclick={() => handleItemClick(index, item)}
          class={cn(
            "w-full text-left px-2.5 py-1.5 rounded-md flex items-center justify-between text-slate-700 dark:text-slate-200 transition-colors cursor-pointer text-xs outline-hidden",
            "hover:bg-slate-100 dark:hover:bg-slate-800 hover:text-slate-900 dark:hover:text-white",
            "focus:bg-slate-100 dark:focus:bg-slate-800 focus:text-slate-900 dark:focus:text-white",
            "disabled:opacity-40 disabled:pointer-events-none",
            isSubmenuOpen && "bg-slate-100 dark:bg-slate-800 text-slate-900 dark:text-white font-medium shadow-2xs"
          )}
        >
          <div class="inline-flex items-center gap-2 truncate">
            {#if item.icon}
              {#if typeof item.icon === "string"}
                <Icon name={item.icon} class="size-3.5 opacity-70 shrink-0" />
              {:else}
                {@const IconComp = item.icon}
                <IconComp class="size-3.5 opacity-70 shrink-0" />
              {/if}
            {/if}
            <span class="truncate">{item.caption}</span>
          </div>

          <div class="inline-flex items-center gap-1.5 ml-auto shrink-0">
            {#if item.shortcut}
              <kbd class="text-[10px] font-mono text-slate-400 dark:text-slate-500">
                {item.shortcut}
              </kbd>
            {/if}
            {#if hasSubmenu}
              <ChevronRight class="size-3.5 opacity-60 text-slate-400 dark:text-slate-500" />
            {/if}
          </div>
        </button>

        <!-- Recursive Submenu at arbitrary depth -->
        {#if hasSubmenu && isSubmenuOpen}
          <CommandDropdownMenu
            items={item.items}
            depth={depth + 1}
            triggerEl={itemButtons[index]}
            {onCloseAll}
            onClose={() => {
              activeSubmenuIndex = null;
              itemButtons[index]?.focus();
            }}
            initialFocus="first"
          />
        {/if}
      </div>
    {/if}
  {/each}
</div>
