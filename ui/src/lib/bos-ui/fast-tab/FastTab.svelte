<script>
  import { cn } from "$lib/utils.js";
  import { ChevronDown } from "lucide-svelte";
  import Icon from "../page-kit/Icon.svelte";

  let {
    caption = "",
    icon = null,
    iconSize = null,
    iconColor = null,
    iconBackground = null,
    iconRadius = null,
    open = $bindable(true),
    summary = "",
    instructionalText = "",
    hasAdditional = false,
    showMore = $bindable(false),
    id = "",
    class: className = "",
    style = "",
    children,
    ...restProps
  } = $props();

  const bodyId = $derived(id ? `${id}-body` : `fasttab-${Math.random().toString(36).slice(2, 9)}`);
</script>

<section
  class={cn(
    "border border-[var(--bos-color-border,#e2e8f0)] rounded-[var(--bos-radius,0.5rem)] bg-[var(--bos-bg,var(--bos-color-surface,#ffffff))] overflow-hidden transition-shadow shadow-2xs",
    className
  )}
  {style}
  {...restProps}
>
  <!-- FastTab Header Button -->
  <button
    type="button"
    class="flex w-full items-center gap-2 px-3.5 py-2.5 text-sm font-semibold text-left text-[var(--bos-color-text,#0f172a)] bg-[var(--bos-color-surface,#ffffff)] hover:bg-[var(--bos-color-surfaceMuted,#f8fafc)] transition-colors cursor-pointer select-none"
    aria-expanded={open}
    aria-controls={bodyId}
    onclick={() => (open = !open)}
  >
    <ChevronDown
      class={cn(
        "size-4 shrink-0 text-[var(--bos-color-subordinate,#64748b)] transition-transform duration-200",
        !open && "-rotate-90"
      )}
    />

    {#if icon}
      <Icon
        name={icon}
        class="shrink-0"
        size={iconSize}
        color={iconColor}
        background={iconBackground}
        radius={iconRadius}
      />
    {/if}

    <span class="truncate">{caption}</span>

    {#if !open && summary}
      <span class="ml-auto truncate text-xs font-normal text-[var(--bos-color-subordinate,#64748b)] pl-2">
        {summary}
      </span>
    {/if}
  </button>

  <!-- Collapsible Body Content -->
  {#if open}
    <div id={bodyId} class="px-3.5 pb-3.5 pt-1 border-t border-[var(--bos-color-border,#e2e8f0)]/60">
      {#if instructionalText}
        <p class="text-xs text-[var(--bos-color-subordinate,#64748b)] mb-3 leading-relaxed">
          {instructionalText}
        </p>
      {/if}

      {@render children?.()}

      {#if hasAdditional}
        <div class="pt-2">
          <button
            type="button"
            class="text-xs font-medium text-[var(--bos-color-primary,#4f46e5)] hover:underline cursor-pointer"
            onclick={() => (showMore = !showMore)}
          >
            {showMore ? "Show less" : "Show more"}
          </button>
        </div>
      {/if}
    </div>
  {/if}
</section>