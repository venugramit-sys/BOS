<script>
  import { X } from "lucide-svelte";
  import { cn } from "$lib/utils.js";
  import { toastStore } from "./toastStore.svelte.js";

  let { item } = $props();

  const tones = {
    info: "border-sky-200 dark:border-sky-900",
    success: "border-emerald-200 dark:border-emerald-900",
    warning: "border-amber-200 dark:border-amber-900",
    danger: "border-rose-200 dark:border-rose-900"
  };

  const barTones = {
    info: "bg-sky-500 dark:bg-sky-400",
    success: "bg-emerald-500 dark:bg-emerald-400",
    warning: "bg-amber-500 dark:bg-amber-400",
    danger: "bg-rose-500 dark:bg-rose-400"
  };

  const trackTones = {
    info: "bg-sky-100 dark:bg-sky-950/60",
    success: "bg-emerald-100 dark:bg-emerald-950/60",
    warning: "bg-amber-100 dark:bg-amber-950/60",
    danger: "bg-rose-100 dark:bg-rose-950/60"
  };

  let remainingTime = $state(null);
  let startTime = $state(Date.now());
  let paused = $state(false);

  let initialTimeout = $derived(item.timeout ?? 4000);

  function handlePointerEnter() {
    paused = true;
    const current = remainingTime !== null ? remainingTime : initialTimeout;
    const elapsed = Date.now() - startTime;
    remainingTime = Math.max(0, current - elapsed);
  }

  function handlePointerLeave() {
    startTime = Date.now();
    paused = false;
  }

  $effect(() => {
    if (paused || !item.timeout || item.timeout <= 0) return;
    const delay = remainingTime !== null ? remainingTime : item.timeout;
    if (delay <= 0) {
      toastStore.dismiss(item.id);
      return;
    }
    const timer = setTimeout(() => toastStore.dismiss(item.id), delay);
    return () => clearTimeout(timer);
  });
</script>

<article
  role={item.tone === "danger" || item.tone === "warning" ? "alert" : "status"}
  class={cn(
    "relative overflow-hidden rounded-lg border bg-white px-3 py-2.5 shadow-lg dark:bg-slate-900",
    tones[item.tone] || tones.info
  )}
  onpointerenter={handlePointerEnter}
  onpointerleave={handlePointerLeave}
>
  <div class="flex items-start gap-2">
    <div class="min-w-0 flex-1">
      {#if item.title}
        <p class="text-xs font-semibold text-slate-900 dark:text-slate-100">{item.title}</p>
      {/if}
      {#if item.description}
        <p class="text-[11px] text-slate-500 dark:text-slate-400 mt-0.5">{item.description}</p>
      {/if}
    </div>
    <button
      type="button"
      class="p-0.5 text-slate-400 hover:text-slate-700 cursor-pointer"
      aria-label="Dismiss notification"
      onclick={() => toastStore.dismiss(item.id)}
    >
      <X class="size-3.5" />
    </button>
  </div>

  <!-- Reverse Timer Loader -->
  {#if item.timeout && item.timeout > 0}
    <div
      class={cn("toast-progress-track absolute bottom-0 left-0 right-0 h-1 overflow-hidden", trackTones[item.tone] || trackTones.info)}
      aria-hidden="true"
    >
      <div
        class={cn("toast-reverse-timer-fill h-full", barTones[item.tone] || barTones.info)}
        style="--toast-timeout: {item.timeout}ms; --toast-play-state: {paused ? 'paused' : 'running'};"
      ></div>
    </div>
  {/if}
</article>

<style>
  .toast-reverse-timer-fill {
    width: 100%;
    transform-origin: left center;
    animation: toastReverseTimer var(--toast-timeout, 4000ms) linear forwards;
    animation-play-state: var(--toast-play-state, running);
  }

  @keyframes toastReverseTimer {
    from {
      width: 100%;
    }
    to {
      width: 0%;
    }
  }

  @keyframes -global-toastReverseTimer {
    from {
      width: 100%;
    }
    to {
      width: 0%;
    }
  }
</style>
