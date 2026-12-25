<script>
  import { cn } from "$lib/utils.js";

  let {
    label = "",
    caption = "",
    hint = "",
    instructionalText = "",
    error = "",
    errorMessage = "",
    required = false,
    htmlFor = "",
    id = "",
    labelPosition = "top",
    isInlineControl = false,
    class: className = "",
    children,
    ...restProps
  } = $props();

  const effectiveLabel = $derived(label || caption);
  const effectiveHint = $derived(hint || instructionalText);
  const effectiveError = $derived(error || errorMessage);
  const targetId = $derived(htmlFor || id);

  const isHorizontal = $derived(labelPosition === "left" || labelPosition === "right");
  const isLabelRight = $derived(labelPosition === "right");
</script>

<div
  class={cn(
    "flex min-w-0 transition-colors",
    isHorizontal ? "flex-row items-center justify-between gap-3" : "flex-col gap-1",
    isLabelRight && "flex-row-reverse justify-end gap-2.5",
    isInlineControl && "items-center",
    className
  )}
  {...restProps}
>
  {#if effectiveLabel && labelPosition !== "none"}
    <label
      for={targetId || undefined}
      class={cn(
        "flex items-center gap-1 text-xs font-semibold text-[var(--bos-color-subordinate,#64748b)] truncate select-none",
        isHorizontal && !isLabelRight && "shrink-0 min-w-[120px] mb-0"
      )}
    >
      <span class="truncate">{effectiveLabel}</span>
      {#if required}
        <span class="text-[var(--bos-color-unfavorable,#dc2626)] font-bold" aria-hidden="true">*</span>
      {/if}
    </label>
  {/if}

  <div class={cn("min-w-0", isHorizontal && "flex-1")}>
    {@render children?.()}
  </div>

  {#if effectiveError}
    <p id={targetId ? `${targetId}-error` : undefined} class="text-[11px] font-medium text-[var(--bos-color-unfavorable,#dc2626)] flex items-center gap-1 mt-0.5" role="alert">
      <span aria-hidden="true">⚠</span>
      <span>{effectiveError}</span>
    </p>
  {:else if effectiveHint}
    <p id={targetId ? `${targetId}-hint` : undefined} class="text-[11px] text-[var(--bos-color-subordinate,#64748b)] mt-0.5 leading-relaxed">{effectiveHint}</p>
  {/if}
</div>