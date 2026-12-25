<script>
  import { cn } from "$lib/utils.js";
  import { Image as ImageIcon, Upload, Trash2, AlertCircle } from "lucide-svelte";

  let {
    value = $bindable(""),
    id = "",
    label = "",
    compact = false,
    maxBytes = 2 * 1024 * 1024, // 2 MB default
    disabled = false,
    readonly = false,
    onChange = null,
    class: className = ""
  } = $props();

  let fileInputRef = $state(null);
  let errorMsg = $state("");
  let isDragging = $state(false);

  function safeImage(src) {
    const s = String(src ?? "");
    return /^(https?:\/\/|\/|data:image\/(png|jpe?g|gif|webp|svg\+xml);base64,)/i.test(s) ? s : "";
  }

  function handleFile(file) {
    if (!file) return;
    if (!file.type.startsWith("image/")) {
      errorMsg = "Please choose an image file (PNG, JPG, WEBP, SVG)";
      return;
    }
    if (file.size > maxBytes) {
      errorMsg = `Image size exceeds ${Math.round(maxBytes / 1024 / 1024)} MB limit`;
      return;
    }
    const reader = new FileReader();
    reader.onload = () => {
      errorMsg = "";
      const result = String(reader.result);
      value = result;
      onChange?.(result);
    };
    reader.readAsDataURL(file);
  }

  function onFileChange(e) {
    const file = e.currentTarget.files?.[0];
    handleFile(file);
  }

  function removeImage() {
    value = "";
    errorMsg = "";
    if (fileInputRef) fileInputRef.value = "";
    onChange?.(null);
  }

  function onDrop(e) {
    e.preventDefault();
    isDragging = false;
    if (disabled || readonly) return;
    const file = e.dataTransfer?.files?.[0];
    handleFile(file);
  }
</script>

<div class={cn("flex flex-col gap-2 min-w-0 select-none", className)}>
  {#if label}
    <span class="text-xs font-medium text-[var(--bos-color-subordinate,#64748b)]">{label}</span>
  {/if}

  <div class="flex flex-wrap items-center gap-3">
    {#if safeImage(value)}
      <div class="relative group rounded-lg overflow-hidden border border-[var(--bos-color-border,#e2e8f0)] bg-[var(--bos-color-surfaceMuted,#f8fafc)] shadow-2xs">
        <img
          src={safeImage(value)}
          alt={label || "Uploaded preview"}
          class={compact ? "size-10 object-cover" : "max-h-36 max-w-xs object-contain"}
        />
        {#if !disabled && !readonly}
          <div class="absolute inset-0 bg-black/40 opacity-0 group-hover:opacity-100 transition-opacity flex items-center justify-center gap-2">
            <button
              type="button"
              onclick={() => fileInputRef?.click()}
              class="p-1.5 rounded-full bg-white/90 text-slate-800 hover:bg-white shadow-xs cursor-pointer"
              title="Replace image"
            >
              <Upload class="size-3.5" />
            </button>
            <button
              type="button"
              onclick={removeImage}
              class="p-1.5 rounded-full bg-rose-600 text-white hover:bg-rose-700 shadow-xs cursor-pointer"
              title="Delete image"
            >
              <Trash2 class="size-3.5" />
            </button>
          </div>
        {/if}
      </div>
    {:else}
      <!-- Empty Drop / Click Zone -->
      <div
        role="button"
        tabindex="0"
        onclick={() => !disabled && !readonly && fileInputRef?.click()}
        onkeydown={(e) => (e.key === "Enter" || e.key === " ") && !disabled && !readonly && fileInputRef?.click()}
        ondragover={(e) => { e.preventDefault(); isDragging = true; }}
        ondragleave={() => (isDragging = false)}
        {onDrop}
        class={cn(
          "flex flex-col items-center justify-center border-2 border-dashed rounded-lg transition-colors p-3 cursor-pointer",
          compact ? "size-10 border-slate-300" : "h-24 px-6 text-center w-full max-w-sm",
          isDragging
            ? "border-[var(--bos-color-primary,#4f46e5)] bg-[var(--bos-color-primary,#4f46e5)]/5"
            : "border-[var(--bos-color-border,#e2e8f0)] hover:border-[var(--bos-color-primary,#4f46e5)] bg-[var(--bos-color-surfaceMuted,#f8fafc)]",
          (disabled || readonly) && "opacity-50 pointer-events-none cursor-default"
        )}
      >
        <ImageIcon class={cn("text-[var(--bos-color-subordinate,#64748b)]", compact ? "size-4" : "size-6 mb-1")} />
        {#if !compact}
          <span class="text-xs font-medium text-[var(--bos-color-text,#0f172a)]">
            Click to upload or drag image here
          </span>
          <span class="text-[10px] text-[var(--bos-color-subordinate,#64748b)] mt-0.5">
            PNG, JPG, WEBP up to 2MB
          </span>
        {/if}
      </div>
    {/if}

    <input
      bind:this={fileInputRef}
      {id}
      type="file"
      accept="image/*"
      class="hidden"
      onchange={onFileChange}
      {disabled}
    />

    {#if safeImage(value) && !compact && !disabled && !readonly}
      <button
        type="button"
        onclick={removeImage}
        class="text-xs font-medium text-[var(--bos-color-unfavorable,#dc2626)] hover:underline cursor-pointer"
      >
        Remove
      </button>
    {/if}
  </div>

  {#if errorMsg}
    <div class="flex items-center gap-1.5 text-xs text-[var(--bos-color-unfavorable,#dc2626)] mt-1 animate-in fade-in-50">
      <AlertCircle class="size-3.5 shrink-0" />
      <span>{errorMsg}</span>
    </div>
  {/if}
</div>