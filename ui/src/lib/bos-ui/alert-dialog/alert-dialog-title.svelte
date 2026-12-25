<script>
  import { AlertDialog as AlertDialogPrimitive } from "bits-ui";
  import { cn } from "$lib/utils.js";

  let {
    ref = $bindable(null),
    class: className = "",
    children,
    ...restProps
  } = $props();
</script>

<AlertDialogPrimitive.Title
  bind:ref
  class={cn("text-base font-semibold text-slate-900 dark:text-slate-100", className)}
  {...restProps}
>
  {@render children?.()}
</AlertDialogPrimitive.Title>
