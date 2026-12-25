<script>
  import { cn } from "$lib/utils.js";
  import { Popover } from "bits-ui";
  import { Palette, Pipette, X, AlertCircle } from "lucide-svelte";
  import { resolveSurface } from "../theme/index.js";

  let {
    value = $bindable("#000000"),
    id = "",
    name = "",
    label = "",
    helperText = "",
    errorMessage = "",
    density = null,
    variant = null,
    rounded = null,
    disabled = false,
    readonly = false,
    onChange = null,
    class: className = "",
    open = $bindable(false),
    ...restProps
  } = $props();

  const HEX_RE = /^#[0-9a-f]{6}$/i;

  const PRESETS = [
    "#4f46e5", "#0891b2", "#15803d", "#dc2626",
    "#b45309", "#2563eb", "#7c3aed", "#0d9488",
    "#0f172a", "#334155", "#64748b", "#94a3b8",
    "#f8fafc", "#e2e8f0", "#cbd5e1", "#ffffff"
  ];

  let hexInput = $state(value || "#000000");

  $effect(() => {
    hexInput = value || "#000000";
  });

  let surface = $derived(resolveSurface("field", { density, variant, rounded, status: errorMessage ? "error" : "default" }));

  function commitColor(hex) {
    if (!hex) return;
    const clean = hex.startsWith("#") ? hex : `#${hex}`;
    if (HEX_RE.test(clean)) {
      value = clean.toLowerCase();
      hexInput = clean.toLowerCase();
      onChange?.(clean.toLowerCase());
    }
  }

  async function openEyeDropper() {
    if (typeof window !== "undefined" && "EyeDropper" in window) {
      try {
        const eyeDropper = new window.EyeDropper();
        const result = await eyeDropper.open();
        if (result?.sRGBHex) commitColor(result.sRGBHex);
      } catch {
        // User cancelled eyedropper
      }
    }
  }

  const hasEyeDropper = typeof window !== "undefined" && "EyeDropper" in window;
</script>

<div class={cn("flex flex-col gap-1 w-full text-left font-sans select-none min-w-0", className)}>
  {#if label}
    <label for={id || undefined} class="text-xs font-medium text-[var(--bos-color-subordinate,#64748b)] flex items-center gap-1">
      <span>{label}</span>
    </label>
  {/if}

  <Popover.Root bind:open>
    <div
      class={cn(
        "group relative flex items-center w-full transition-all outline-hidden gap-2 p-1.5",
        surface.controlClass,
        disabled && "opacity-50 cursor-not-allowed bg-[var(--bos-color-surfaceMuted,#f8fafc)] pointer-events-none",
        readonly && "bg-[var(--bos-color-surfaceMuted,#f8fafc)] pointer-events-none cursor-default"
      )}
    >
      <Popover.Trigger
        type="button"
        {disabled}
        class="size-6 rounded-md border border-[var(--bos-color-border,#e2e8f0)] shadow-2xs shrink-0 cursor-pointer transition-transform hover:scale-105"
        style="background-color: {value || '#000000'};"
        title="Open color palette"
        aria-label="Open color palette"
      />

      <input
        {id}
        {name}
        type="text"
        bind:value={hexInput}
        maxlength="7"
        oninput={(e) => {
          hexInput = e.currentTarget.value;
          if (HEX_RE.test(hexInput)) commitColor(hexInput);
        }}
        onblur={() => commitColor(hexInput)}
        {disabled}
        {readonly}
        class="flex-1 min-w-0 bg-transparent px-1 font-mono text-xs uppercase outline-hidden text-[var(--bos-color-text,#0f172a)]"
        {...restProps}
      />

      <Palette class="size-4 text-[var(--bos-color-subordinate,#64748b)] shrink-0 mr-1" />
    </div>

    <Popover.Portal>
      <Popover.Content
        side="bottom"
        align="start"
        sideOffset={4}
        class={cn(
          "z-50 w-64 p-3 bg-[var(--bos-color-surface,#ffffff)] border border-[var(--bos-color-border,#e2e8f0)] shadow-xl outline-hidden animate-in fade-in-0 zoom-in-95 duration-150 select-none",
          surface.radiusClass
        )}
      >
        <div class="flex flex-col gap-2.5">
          <div class="flex items-center justify-between pb-1.5 border-b border-[var(--bos-color-border,#e2e8f0)]">
            <span class="text-xs font-semibold text-[var(--bos-color-text,#0f172a)]">Preset Palette</span>
            {#if hasEyeDropper}
              <button
                type="button"
                onclick={openEyeDropper}
                class="flex items-center gap-1 text-[11px] font-medium text-[var(--bos-color-primary,#4f46e5)] hover:underline cursor-pointer"
                title="Pick color from screen"
              >
                <Pipette class="size-3" />
                <span>Eyedropper</span>
              </button>
            {/if}
          </div>

          <!-- Color Swatches Grid -->
          <div class="grid grid-cols-8 gap-1.5">
            {#each PRESETS as preset}
              <button
                type="button"
                onclick={() => commitColor(preset)}
                class={cn(
                  "size-5.5 rounded-md border border-slate-300 dark:border-slate-700 cursor-pointer transition-transform hover:scale-115 shadow-2xs",
                  value?.toLowerCase() === preset.toLowerCase() && "ring-2 ring-[var(--bos-color-primary,#4f46e5)] ring-offset-1"
                )}
                style="background-color: {preset};"
                title={preset}
              ></button>
            {/each}
          </div>

          <!-- Custom Native Input Picker & Hex Input -->
          <div class="pt-2 border-t border-[var(--bos-color-border,#e2e8f0)] flex items-center gap-2">
            <input
              type="color"
              value={HEX_RE.test(value) ? value : "#000000"}
              oninput={(e) => commitColor(e.currentTarget.value)}
              class="size-8 rounded border border-[var(--bos-color-border,#e2e8f0)] bg-transparent cursor-pointer"
              title="Custom Color"
            />
            <input
              type="text"
              bind:value={hexInput}
              maxlength="7"
              oninput={(e) => {
                hexInput = e.currentTarget.value;
                if (HEX_RE.test(hexInput)) commitColor(hexInput);
              }}
              class="flex-1 h-8 px-2 rounded border border-[var(--bos-color-border,#e2e8f0)] bg-[var(--bos-color-surface,#ffffff)] font-mono text-xs uppercase outline-hidden"
              placeholder="#000000"
            />
          </div>
        </div>
      </Popover.Content>
    </Popover.Portal>
  </Popover.Root>

  {#if errorMessage}
    <div class="flex items-center gap-1.5 text-xs pt-0.5 text-[var(--bos-color-unfavorable,#dc2626)]">
      <AlertCircle class="size-3.5 shrink-0" />
      <span>{errorMessage}</span>
    </div>
  {/if}
</div>