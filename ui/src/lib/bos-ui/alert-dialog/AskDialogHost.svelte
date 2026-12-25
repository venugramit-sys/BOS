<script>
  import { askStore } from "./askStore.svelte.js";
  import AskDialog from "./AskDialog.svelte";

  const p = $derived(askStore.currentPrompt);
</script>

{#if p}
  <AskDialog
    open={p.open}
    title={p.title}
    description={p.description}
    tone={p.tone}
    size={p.size}
    confirmLabel={p.confirmLabel}
    cancelLabel={p.cancelLabel}
    confirmVariant={p.confirmVariant}
    showCancel={p.showCancel}
    showClose={p.showClose}
    requireMatch={p.requireMatch}
    checkboxLabel={p.checkboxLabel}
    input={p.input}
    actions={p.actions}
    onConfirm={(val) => p.resolve(val ?? true)}
    onCancel={() => p.resolve(false)}
    onAction={(val, inputVal) => p.resolve({ action: val, value: inputVal })}
  />
{/if}
