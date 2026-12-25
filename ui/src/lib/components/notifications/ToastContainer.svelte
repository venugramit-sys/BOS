<script>
  import { notificationStore } from "$lib/services/notificationStore.svelte.js";
  import { CheckCircle2, AlertTriangle, AlertCircle, Info } from "lucide-svelte";
  import ToastNotificationItem from "./ToastNotificationItem.svelte";

  let { embedded = false } = $props();

  /**
   * @param {'info' | 'success' | 'warning' | 'error'} severity
   */
  function getSeverityConfig(severity) {
    switch (severity) {
      case "success":
        return {
          icon: CheckCircle2,
          border: "border-emerald-500/40 dark:border-emerald-500/30",
          bg: "bg-white dark:bg-slate-900",
          iconColor: "text-emerald-500 dark:text-emerald-400",
          barColor: "bg-emerald-500",
          titleColor: "text-emerald-950 dark:text-emerald-200",
        };
      case "warning":
        return {
          icon: AlertTriangle,
          border: "border-amber-500/40 dark:border-amber-500/30",
          bg: "bg-white dark:bg-slate-900",
          iconColor: "text-amber-500 dark:text-amber-400",
          barColor: "bg-amber-500",
          titleColor: "text-amber-950 dark:text-amber-200",
        };
      case "error":
        return {
          icon: AlertCircle,
          border: "border-rose-500/50 dark:border-rose-500/30",
          bg: "bg-white dark:bg-slate-900",
          iconColor: "text-rose-500 dark:text-rose-400",
          barColor: "bg-rose-500",
          titleColor: "text-rose-950 dark:text-rose-200",
        };
      case "info":
      default:
        return {
          icon: Info,
          border: "border-indigo-500/40 dark:border-indigo-500/30",
          bg: "bg-white dark:bg-slate-900",
          iconColor: "text-indigo-500 dark:text-indigo-400",
          barColor: "bg-indigo-500",
          titleColor: "text-indigo-950 dark:text-indigo-200",
        };
    }
  }
</script>

<div
  aria-live="polite"
  aria-atomic="true"
  class={embedded
    ? "flex flex-col gap-2.5 w-full pointer-events-none"
    : "fixed bottom-4 right-4 z-50 flex flex-col gap-2.5 max-w-sm w-full pointer-events-none px-3 sm:px-0"}
>
  {#each notificationStore.toasts as toast (toast.id)}
    {@const conf = getSeverityConfig(toast.severity)}
    <ToastNotificationItem {toast} {conf} />
  {/each}
</div>
