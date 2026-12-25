<script>
  import { AlertDialog as AlertDialogPrimitive } from "bits-ui";

  let {
    ref = $bindable(null),
    children,
    ...restProps
  } = $props();
</script>

<AlertDialogPrimitive.Trigger bind:ref {...restProps}>
  {@render children?.()}
</AlertDialogPrimitive.Trigger>
