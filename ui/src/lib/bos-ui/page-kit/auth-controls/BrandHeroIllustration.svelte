<script>
  let { c = null } = $props();
  let subtitle = $derived(c?.properties?.subtitle || "Zero-trust session & cryptographic identity boundary");
</script>

<div class="w-full rounded-xl bg-gradient-to-br from-indigo-600/10 via-violet-500/10 to-sky-500/10 dark:from-indigo-500/20 dark:via-violet-500/15 dark:to-sky-500/10 border border-indigo-200/60 dark:border-indigo-800/50 p-4 flex items-center gap-3">
  <svg viewBox="0 0 48 48" class="size-10 shrink-0 text-indigo-600 dark:text-indigo-400" fill="none" aria-hidden="true">
    <rect x="6" y="10" width="36" height="28" rx="8" stroke="currentColor" stroke-width="2.2" />
    <path d="M16 24l5 5 11-11" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" />
  </svg>
  <div class="min-w-0">
    <div class="text-xs font-semibold text-slate-900 dark:text-slate-100 truncate">
      {c?.caption || "Enterprise Workspace"}
    </div>
    <div class="text-[11px] text-slate-600 dark:text-slate-400 truncate">
      {subtitle}
    </div>
  </div>
</div>
