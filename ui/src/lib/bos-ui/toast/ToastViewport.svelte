<script>
  import { toastStore } from "./toastStore.svelte.js";
  import ToastItem from "./ToastItem.svelte";

  let { embedded = false } = $props();
</script>

<div
  aria-live="polite"
  aria-atomic="true"
  class={embedded
    ? "pointer-events-none flex w-full flex-col gap-2"
    : "pointer-events-none fixed bottom-4 right-4 z-[70] flex w-80 max-w-[calc(100vw-2rem)] flex-col gap-2"}
>
  {#each toastStore.items as item (item.id)}
    <div class="pointer-events-auto">
      <ToastItem {item} />
    </div>
  {/each}
</div>
