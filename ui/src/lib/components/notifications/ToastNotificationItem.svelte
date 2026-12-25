<script>
  import { notificationStore } from "$lib/services/notificationStore.svelte.js";
  import { X } from "lucide-svelte";
  import { cn } from "$lib/utils.js";

  let { toast, conf } = $props();

  let isPaused = $state(false);

  function handlePointerEnter() {
    isPaused = true;
    notificationStore.pauseToast(toast.id);
  }

  function handlePointerLeave() {
    isPaused = false;
    notificationStore.resumeToast(toast.id);
  }

  const Icon = $derived(conf.icon);
</script>

<div
  role="alert"
  class={cn(
    "pointer-events-auto relative overflow-hidden rounded-xl border shadow-xl transition-all duration-200 p-3.5 flex gap-3 items-start",
    conf.bg,
    conf.border
  )}
  onpointerenter={handlePointerEnter}
  onpointerleave={handlePointerLeave}
>
  <!-- Severity Icon -->
  <div class="mt-0.5 shrink-0">
    <Icon class={cn("size-4", conf.iconColor)} />
  </div>

  <!-- Message Content -->
  <div class="flex-1 min-w-0 pr-4">
    {#if toast.title}
      <div class={cn("font-bold text-xs uppercase tracking-wider mb-0.5", conf.titleColor)}>
        {toast.title}
      </div>
    {/if}
    <div class="text-xs text-slate-700 dark:text-slate-300 font-medium leading-relaxed break-words">
      {toast.message}
    </div>
    {#if toast.code}
      <div class="mt-1 font-mono text-[10px] text-slate-400 dark:text-slate-500">
        Code: {toast.code}
      </div>
    {/if}
  </div>

  <!-- Dismiss Button -->
  <button
    type="button"
    onclick={() => notificationStore.dismissToast(toast.id)}
    aria-label="Dismiss notification"
    class="absolute top-2.5 right-2.5 p-1 rounded-md text-slate-400 hover:text-slate-600 dark:hover:text-slate-200 hover:bg-slate-100 dark:hover:bg-slate-800 transition-colors cursor-pointer"
  >
    <X class="size-3.5" />
  </button>

  <!-- Reverse Timer Loader with background track -->
  {#if toast.duration_ms && toast.duration_ms > 0}
    <div
      class="toast-progress-track absolute bottom-0 left-0 right-0 h-1 bg-slate-100 dark:bg-slate-800/80 overflow-hidden"
      aria-hidden="true"
    >
      <div
        class={cn("toast-progress-fill h-full", conf.barColor)}
        style="--toast-duration: {toast.duration_ms}ms; --toast-play-state: {isPaused ? 'paused' : 'running'};"
      ></div>
    </div>
  {/if}
</div>

<style>
  .toast-progress-fill {
    width: 100%;
    transform-origin: left center;
    animation: toastProgressReverse var(--toast-duration, 5000ms) linear forwards;
    animation-play-state: var(--toast-play-state, running);
  }

  @keyframes toastProgressReverse {
    from {
      width: 100%;
    }
    to {
      width: 0%;
    }
  }

  @keyframes -global-toastProgressReverse {
    from {
      width: 100%;
    }
    to {
      width: 0%;
    }
  }
</style>
