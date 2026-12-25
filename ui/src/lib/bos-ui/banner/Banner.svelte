<script>
  import { cn } from "$lib/utils.js";
  import { X, AlertCircle, AlertTriangle, CheckCircle2, Info } from "lucide-svelte";

  let {
    tone = "info",
    title = "",
    dismissible = false,
    onDismiss = null,
    icon = null,
    class: className = "",
    children
  } = $props();

  const toneConfig = {
    info: {
      defaultIcon: Info,
      container: "border-sky-200/80 bg-sky-50/80 text-sky-900 dark:border-sky-800/60 dark:bg-sky-950/40 dark:text-sky-200",
      iconColor: "text-sky-600 dark:text-sky-400"
    },
    success: {
      defaultIcon: CheckCircle2,
      container: "border-emerald-200/80 bg-emerald-50/80 text-emerald-900 dark:border-emerald-800/60 dark:bg-emerald-950/40 dark:text-emerald-200",
      iconColor: "text-emerald-600 dark:text-emerald-400"
    },
    warning: {
      defaultIcon: AlertTriangle,
      container: "border-amber-200/80 bg-amber-50/80 text-amber-900 dark:border-amber-800/60 dark:bg-amber-950/40 dark:text-amber-200",
      iconColor: "text-amber-600 dark:text-amber-400"
    },
    danger: {
      defaultIcon: AlertCircle,
      container: "border-rose-200/90 bg-rose-50/80 text-rose-900 dark:border-rose-900/60 dark:bg-rose-950/40 dark:text-rose-200",
      iconColor: "text-rose-600 dark:text-rose-400"
    }
  };

  const cfg = $derived(toneConfig[tone] || toneConfig.info);
  const ResolvedIcon = $derived(icon || cfg.defaultIcon);
</script>

<div
  role={tone === "danger" || tone === "warning" ? "alert" : "status"}
  class={cn(
    "relative flex items-center gap-2 rounded-lg border px-2.5 py-1.5 text-xs transition-all animate-in fade-in duration-150",
    cfg.container,
    className
  )}
>
  <ResolvedIcon class={cn("size-3.5 shrink-0 stroke-[2]", cfg.iconColor)} />

  <div class="min-w-0 flex-1 font-medium leading-tight">
    {#if title}
      <span class="font-semibold mr-1.5">{title}</span>
    {/if}
    {#if children}
      {@render children()}
    {/if}
  </div>

  {#if dismissible}
    <button
      type="button"
      class="shrink-0 p-0.5 rounded text-current/60 hover:text-current hover:bg-black/5 dark:hover:bg-white/10 transition-colors cursor-pointer"
      aria-label="Dismiss"
      onclick={() => onDismiss?.()}
    >
      <X class="size-3.5" />
    </button>
  {/if}
</div>
