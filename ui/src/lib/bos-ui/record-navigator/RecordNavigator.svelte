<script>
  import { cn } from "$lib/utils.js";
  import { Popover } from "bits-ui";
  import { ChevronsLeft, ChevronLeft, ChevronRight, ChevronsRight } from "lucide-svelte";

  let {
    current = 1,
    total = 0,
    disabled = false,
    onFirst = null,
    onPrev = null,
    onNext = null,
    onLast = null,
    onJump = null,
    class: className = ""
  } = $props();

  let jumpOpen = $state(false);
  let jumpInput = $state("");

  const hasPrev = $derived(current > 1 && !disabled);
  const hasNext = $derived(current < total && !disabled);

  function executeJump() {
    const target = parseInt(jumpInput, 10);
    if (!isNaN(target) && target >= 1 && target <= total) {
      onJump?.(target);
      jumpOpen = false;
      jumpInput = "";
    }
  }
</script>

<div
  class={cn(
    "inline-flex items-center rounded-lg border border-[var(--bos-color-border,#e2e8f0)] bg-[var(--bos-color-surface,#ffffff)] shadow-2xs text-xs font-medium select-none overflow-hidden",
    disabled && "opacity-50 pointer-events-none",
    className
  )}
  role="navigation"
  aria-label="Record pagination"
>
  {#if onFirst}
    <button
      type="button"
      disabled={!hasPrev}
      onclick={() => onFirst?.()}
      class="h-7 px-1.5 flex items-center justify-center text-[var(--bos-color-subordinate,#64748b)] hover:text-[var(--bos-color-text,#0f172a)] hover:bg-[var(--bos-color-surfaceMuted,#f8fafc)] disabled:opacity-30 disabled:pointer-events-none cursor-pointer transition-colors"
      title="First record"
      aria-label="First record"
    >
      <ChevronsLeft class="size-3.5" />
    </button>
  {/if}

  <button
    type="button"
    disabled={!hasPrev}
    onclick={() => onPrev?.()}
    class="h-7 px-1.5 flex items-center justify-center text-[var(--bos-color-subordinate,#64748b)] hover:text-[var(--bos-color-text,#0f172a)] hover:bg-[var(--bos-color-surfaceMuted,#f8fafc)] disabled:opacity-30 disabled:pointer-events-none cursor-pointer transition-colors"
    title="Previous record"
    aria-label="Previous record"
  >
    <ChevronLeft class="size-3.5" />
  </button>

  <Popover.Root bind:open={jumpOpen}>
    <Popover.Trigger
      type="button"
      disabled={disabled || total <= 1}
      class="h-7 px-2 font-mono text-[11px] font-semibold text-[var(--bos-color-text,#0f172a)] hover:bg-[var(--bos-color-surfaceMuted,#f8fafc)] border-x border-[var(--bos-color-border,#e2e8f0)] cursor-pointer transition-colors"
      title="Click to jump to record"
    >
      {current} of {total}
    </Popover.Trigger>

    <Popover.Portal>
      <Popover.Content
        side="bottom"
        align="center"
        sideOffset={4}
        class="z-50 w-44 p-2 bg-[var(--bos-color-surface,#ffffff)] border border-[var(--bos-color-border,#e2e8f0)] rounded-lg shadow-xl outline-hidden animate-in fade-in-0 zoom-in-95 duration-150"
      >
        <div class="flex flex-col gap-1.5">
          <span class="text-[10px] font-semibold text-[var(--bos-color-subordinate,#64748b)] uppercase">
            Jump to record (1-{total})
          </span>
          <div class="flex items-center gap-1">
            <input
              type="number"
              min="1"
              max={total}
              bind:value={jumpInput}
              onkeydown={(e) => e.key === "Enter" && executeJump()}
              placeholder="e.g. {current}"
              class="flex-1 h-7 px-2 text-xs font-mono rounded border border-[var(--bos-color-border,#e2e8f0)] bg-transparent outline-hidden focus:border-[var(--bos-color-primary,#4f46e5)]"
            />
            <button
              type="button"
              onclick={executeJump}
              class="h-7 px-2 rounded bg-[var(--bos-color-primary,#4f46e5)] text-white text-xs font-semibold hover:brightness-95 cursor-pointer"
            >
              Go
            </button>
          </div>
        </div>
      </Popover.Content>
    </Popover.Portal>
  </Popover.Root>

  <button
    type="button"
    disabled={!hasNext}
    onclick={() => onNext?.()}
    class="h-7 px-1.5 flex items-center justify-center text-[var(--bos-color-subordinate,#64748b)] hover:text-[var(--bos-color-text,#0f172a)] hover:bg-[var(--bos-color-surfaceMuted,#f8fafc)] disabled:opacity-30 disabled:pointer-events-none cursor-pointer transition-colors"
    title="Next record"
    aria-label="Next record"
  >
    <ChevronRight class="size-3.5" />
  </button>

  {#if onLast}
    <button
      type="button"
      disabled={!hasNext}
      onclick={() => onLast?.()}
      class="h-7 px-1.5 flex items-center justify-center text-[var(--bos-color-subordinate,#64748b)] hover:text-[var(--bos-color-text,#0f172a)] hover:bg-[var(--bos-color-surfaceMuted,#f8fafc)] disabled:opacity-30 disabled:pointer-events-none cursor-pointer transition-colors"
      title="Last record"
      aria-label="Last record"
    >
      <ChevronsRight class="size-3.5" />
    </button>
  {/if}
</div>