<script>
  import { cn } from "$lib/utils.js";

  let {
    text = "",
    href = "",
    emphasis = "",
    disabled = false,
    id = "",
    class: className = "",
    onclick = null,
    target = undefined,
    rel = undefined,
    children
  } = $props();

  const emphasisClasses = {
    Strong: "font-bold text-[var(--bos-color-strong,#0f172a)]",
    StrongAccent: "font-bold text-[var(--bos-color-primary,#4f46e5)]",
    StandardAccent: "text-[var(--bos-color-primary,#4f46e5)]",
    Attention: "text-[var(--bos-color-unfavorable,#dc2626)] italic",
    AttentionAccent: "text-[var(--bos-color-attention,#b45309)]",
    Favorable: "text-[var(--bos-color-favorable,#15803d)] font-bold",
    Unfavorable: "text-[var(--bos-color-unfavorable,#dc2626)] font-bold italic",
    Ambiguous: "text-[var(--bos-color-ambiguous,#a16207)]",
    Subordinate: "text-[var(--bos-color-subordinate,#64748b)]"
  };

  const resolvedEmphasis = $derived(
    emphasisClasses[emphasis] || "text-[var(--bos-color-primary,#4f46e5)] font-medium"
  );
</script>

{#if href}
  <a
    {href}
    {id}
    {target}
    rel={rel || (target === "_blank" ? "noopener noreferrer" : undefined)}
    class={cn(
      "inline-flex items-center text-sm hover:underline cursor-pointer transition-colors outline-hidden focus-visible:ring-2 focus-visible:ring-indigo-500/40 rounded",
      resolvedEmphasis,
      disabled && "opacity-50 pointer-events-none cursor-default",
      className
    )}
  >
    {#if children}{@render children()}{:else}{text}{/if}
  </a>
{:else}
  <button
    type="button"
    {id}
    {disabled}
    {onclick}
    class={cn(
      "inline-flex items-center text-sm hover:underline cursor-pointer text-left transition-colors outline-hidden focus-visible:ring-2 focus-visible:ring-indigo-500/40 rounded",
      resolvedEmphasis,
      disabled && "opacity-50 pointer-events-none cursor-default",
      className
    )}
  >
    {#if children}{@render children()}{:else}{text}{/if}
  </button>
{/if}