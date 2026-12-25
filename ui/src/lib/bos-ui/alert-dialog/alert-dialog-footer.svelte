<script>
  import { cn } from "$lib/utils.js";

  let {
    ref = $bindable(null),
    class: className = "",
    children,
    ...restProps
  } = $props();
</script>

<div
  bind:this={ref}
  class={cn("flex flex-col-reverse sm:flex-row sm:justify-end sm:space-x-2 gap-2 sm:gap-0", className)}
  {...restProps}
>
  {@render children?.()}
</div>
