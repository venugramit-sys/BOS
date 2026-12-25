<script>
  import { AlertDialog as AlertDialogPrimitive } from "bits-ui";
  import { cn } from "$lib/utils.js";

  let {
    ref = $bindable(null),
    variant = "primary",
    class: className = "",
    children,
    ...restProps
  } = $props();

  const variants = {
    primary: "bg-indigo-600 hover:bg-indigo-700 text-white shadow-xs focus-visible:ring-indigo-500/40",
    destructive: "bg-rose-600 hover:bg-rose-700 text-white shadow-xs focus-visible:ring-rose-500/40",
    secondary: "bg-slate-100 hover:bg-slate-200 text-slate-900 dark:bg-slate-800 dark:hover:bg-slate-700 dark:text-slate-100 focus-visible:ring-slate-500/40"
  };
</script>

<AlertDialogPrimitive.Action
  bind:ref
  class={cn(
    "inline-flex h-9 items-center justify-center rounded-md px-4 py-2 text-xs font-semibold cursor-pointer transition-colors disabled:opacity-50 disabled:pointer-events-none focus-visible:outline-none focus-visible:ring-2",
    variants[variant] || variants.primary,
    className
  )}
  {...restProps}
>
  {@render children?.()}
</AlertDialogPrimitive.Action>
