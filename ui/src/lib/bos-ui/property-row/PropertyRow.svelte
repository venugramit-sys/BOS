<script>
  import { cn } from "$lib/utils.js";

  /**
   * @typedef {Object} PropertyRowProps
   * @property {string} label
   * @property {string} [description]
   * @property {boolean} [required=false]
   * @property {boolean} [disabled=false]
   * @property {string} [labelWidth="7.25rem"]
   * @property {string} [class]
   * @property {string} [labelClass]
   * @property {import('svelte').Snippet} [children]
   * @property {import('svelte').Snippet} [actions]
   */

  let {
    label,
    description = "",
    required = false,
    disabled = false,
    labelWidth = "7.25rem",
    class: className = "",
    labelClass = "",
    children,
    actions
  } = $props();
</script>

<div
  class={cn(
    "grid items-center gap-x-2 border-b border-slate-100 dark:border-slate-800/60 px-3 py-1.5 hover:bg-slate-50/50 dark:hover:bg-slate-900/30 transition-colors text-xs",
    disabled && "opacity-60 pointer-events-none",
    className
  )}
  style="grid-template-columns: {labelWidth} minmax(0, 1fr) auto;"
>
  <div class="flex items-center gap-1 min-w-0">
    <span
      class={cn(
        "text-[11px] text-slate-500 dark:text-slate-400 truncate select-none",
        labelClass
      )}
      title={description || label}
    >
      {label}
    </span>
    {#if required}
      <span class="text-rose-500 text-[10px] font-bold" title="Required">*</span>
    {/if}
  </div>
  <div class="min-w-0">
    {@render children?.()}
  </div>
  {#if actions}
    <div class="shrink-0 flex items-center gap-1">
      {@render actions()}
    </div>
  {/if}
</div>
