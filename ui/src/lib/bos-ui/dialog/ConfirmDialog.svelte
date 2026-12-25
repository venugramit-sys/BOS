<script>
  import AskDialog from "../alert-dialog/AskDialog.svelte";

  let {
    open = $bindable(false),
    title = "Confirm",
    description = "",
    confirmLabel = "Confirm",
    cancelLabel = "Cancel",
    tone = "default",
    loading = false,
    onConfirm = null,
    onCancel = null,
    ...restProps
  } = $props();
</script>

<AskDialog
  bind:open
  {title}
  {description}
  {confirmLabel}
  {cancelLabel}
  {tone}
  {loading}
  {onConfirm}
  {onCancel}
  {...restProps}
/>
