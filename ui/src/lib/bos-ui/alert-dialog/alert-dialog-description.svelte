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

<AlertDialogPrimitive.Description
  bind:ref
  class={cn("text-xs leading-relaxed text-slate-500 dark:text-slate-400", className)}
  {...restProps}
>
  {@render children?.()}
</AlertDialogPrimitive.Description>
