<script>
  /**
   * Auto-generated template thumbnail from real BOS source.
   * Uses extractTemplatePreview → TemplateApplyPreview (density=thumb),
   * so list cards always match Apply Preview / Apply output — including user imports.
   */
  import TemplateApplyPreview from "./TemplateApplyPreview.svelte";
  import { getTemplateById, extractTemplatePreview } from "./pageTemplateCatalog.js";

  let { id = "", template = null, size = "sm" } = $props();

  const resolved = $derived(template ?? (id ? getTemplateById(id) : null));
  const preview = $derived(resolved?.source ? extractTemplatePreview(resolved.source) : null);
  const isLg = $derived(size === "lg");
</script>

<div
  class={"w-full overflow-hidden select-none border border-slate-200/80 dark:border-slate-800 rounded-lg relative flex items-start justify-center font-sans " +
    (isLg
      ? "h-64 sm:h-72 bg-slate-100/80 dark:bg-slate-950 p-3"
      : "h-24 bg-slate-100/70 dark:bg-slate-900/80 p-1.5")}
  title={resolved ? `${resolved.title} · auto thumbnail from source` : "Template thumbnail"}
>
  {#if preview}
    <div class={"w-full " + (isLg ? "max-w-sm" : "max-w-[11rem]")}>
      <TemplateApplyPreview preview={preview} density="thumb" />
    </div>
  {:else}
    <div class="w-full h-full flex items-center justify-center text-[10px] text-slate-400 px-2 text-center">
      {id || "No template source"}
    </div>
  {/if}
</div>
