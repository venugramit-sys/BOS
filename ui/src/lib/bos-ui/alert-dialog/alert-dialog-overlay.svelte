<script>
  import { AlertDialog as AlertDialogPrimitive } from "bits-ui";
  import { cn } from "$lib/utils.js";

  let {
    ref = $bindable(null),
    class: className = "",
    ...restProps
  } = $props();
</script>

<AlertDialogPrimitive.Overlay
  bind:ref
  class={cn(
    "fixed inset-0 z-50 bg-slate-950/60 backdrop-blur-xs transition-opacity duration-150 data-[state=open]:animate-in data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=open]:fade-in-0",
    className
  )}
  {...restProps}
/>
