<script>
  import { cn } from "$lib/utils.js";
  import { Popover } from "bits-ui";
  import { Clock, X, AlertCircle, AlertTriangle, Info } from "lucide-svelte";
  import { resolveSurface } from "../theme/index.js";

  let {
    ref = $bindable(null),
    value = $bindable(""),
    id = "",
    name = "",
    label = "",
    helperText = "",
    errorMessage = "",
    warningMessage = "",
    placeholder = "HH:MM",
    density = null,
    variant = null,
    rounded = null,
    status = "default",
    required = false,
    disabled = false,
    readonly = false,
    clearable = true,
    onChange = null,
    class: className = "",
    open = $bindable(false),
    ...restProps
  } = $props();

  function pad(n) {
    return String(n).padStart(2, "0");
  }

  let selectedHour = $state("12");
  let selectedMinute = $state("00");
  let selectedPeriod = $state("AM");
  let textInputVal = $state("");
  let isFocused = $state(false);

  $effect(() => {
    if (!value) {
      if (!isFocused) textInputVal = "";
      return;
    }
    const match = String(value).trim().match(/^(\d{1,2}):(\d{2})(?::(\d{2}))?\s*(am|pm)?$/i);
    if (match) {
      let h = parseInt(match[1], 10);
      const m = pad(parseInt(match[2], 10));
      let p = match[4] ? match[4].toUpperCase() : null;
      if (!p) {
        p = h >= 12 ? "PM" : "AM";
        h = h % 12;
        h = h === 0 ? 12 : h;
      }
      selectedHour = pad(h);
      selectedMinute = m;
      selectedPeriod = p;
      if (!isFocused) {
        textInputVal = `${selectedHour}:${selectedMinute} ${selectedPeriod}`;
      }
    } else if (!isFocused) {
      textInputVal = String(value);
    }
  });

  let resolvedStatus = $derived.by(() => {
    if (errorMessage) return "error";
    if (warningMessage) return "warning";
    return status;
  });

  let surface = $derived(resolveSurface("field", { density, variant, rounded, status: resolvedStatus }));

  function commitTime() {
    let h = parseInt(selectedHour, 10) || 0;
    if (selectedPeriod === "PM" && h < 12) h += 12;
    if (selectedPeriod === "AM" && h === 12) h = 0;
    const m = parseInt(selectedMinute, 10) || 0;
    const formatted24 = `${pad(h)}:${pad(m)}`;
    value = formatted24;
    textInputVal = `${selectedHour}:${selectedMinute} ${selectedPeriod}`;
    onChange?.(formatted24);
  }

  function setNow() {
    const now = new Date();
    let h = now.getHours();
    selectedPeriod = h >= 12 ? "PM" : "AM";
    h = h % 12;
    selectedHour = pad(h === 0 ? 12 : h);
    selectedMinute = pad(now.getMinutes());
    commitTime();
  }

  function handleClear(e) {
    e?.stopPropagation();
    value = "";
    textInputVal = "";
    onChange?.(null);
  }

  function parseAndCommitText() {
    const s = textInputVal.trim();
    if (!s) {
      handleClear();
      return;
    }
    const match = s.match(/^(\d{1,2})(?::(\d{2}))?\s*(am|pm)?$/i);
    if (match) {
      let h = parseInt(match[1], 10);
      const m = match[2] ? pad(parseInt(match[2], 10)) : "00";
      let p = match[3] ? match[3].toUpperCase() : selectedPeriod;
      selectedHour = pad(h > 12 ? h - 12 : (h === 0 ? 12 : h));
      if (h > 12) p = "PM";
      selectedMinute = m;
      selectedPeriod = p;
      commitTime();
    }
  }
</script>

<div class={cn("flex flex-col gap-1 w-full text-left font-sans select-none min-w-0", className)}>
  {#if label}
    <div class="flex items-center justify-between text-xs">
      <label for={id || undefined} class="font-medium text-[var(--bos-color-subordinate,#64748b)] flex items-center gap-1">
        <span>{label}</span>
        {#if required}
          <span class="text-[var(--bos-color-unfavorable,#dc2626)] font-bold">*</span>
        {/if}
      </label>
    </div>
  {/if}

  <Popover.Root bind:open>
    <div
      class={cn(
        "group relative flex items-center w-full transition-all outline-hidden gap-1",
        surface.controlClass,
        disabled && "opacity-50 cursor-not-allowed bg-[var(--bos-color-surfaceMuted,#f8fafc)] pointer-events-none",
        readonly && "bg-[var(--bos-color-surfaceMuted,#f8fafc)] pointer-events-none cursor-default"
      )}
    >
      <Popover.Trigger
        type="button"
        {disabled}
        class="shrink-0 text-[var(--bos-color-subordinate,#64748b)] hover:text-[var(--bos-color-primary,#4f46e5)] cursor-pointer transition-colors p-0.5"
        title="Open time picker (F4)"
        aria-label="Open time picker"
      >
        <Clock class={surface.iconClass} />
      </Popover.Trigger>

      <input
        bind:this={ref}
        {id}
        {name}
        type="text"
        bind:value={textInputVal}
        oninput={(e) => (textInputVal = e.currentTarget.value)}
        onfocus={() => (isFocused = true)}
        onblur={() => {
          isFocused = false;
          if (!open) parseAndCommitText();
        }}
        onkeydown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            parseAndCommitText();
          } else if (e.key === "F4") {
            e.preventDefault();
            open = !open;
          }
        }}
        {placeholder}
        {disabled}
        {readonly}
        class="flex-1 min-w-0 bg-transparent px-1 text-[var(--bos-color-text,#0f172a)] placeholder:text-[var(--bos-color-subordinate,#64748b)]/60 outline-hidden font-mono text-xs sm:text-sm"
        {...restProps}
      />

      {#if clearable && (textInputVal || value) && !disabled && !readonly}
        <button
          type="button"
          onclick={handleClear}
          class="p-0.5 rounded text-[var(--bos-color-subordinate,#64748b)] hover:text-[var(--bos-color-text,#0f172a)] hover:bg-[var(--bos-color-surfaceMuted,#f8fafc)] transition-colors cursor-pointer mr-1"
          title="Clear time (Esc)"
          aria-label="Clear time"
        >
          <X class="size-3.5" />
        </button>
      {/if}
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
        <div class="flex flex-col gap-3">
          <div class="flex items-center justify-between pb-1.5 border-b border-[var(--bos-color-border,#e2e8f0)]">
            <span class="text-xs font-semibold text-[var(--bos-color-text,#0f172a)] flex items-center gap-1.5">
              <Clock class="size-3.5 text-[var(--bos-color-primary,#4f46e5)]" />
              <span>Select Time</span>
            </span>
            <button
              type="button"
              onclick={setNow}
              class="text-xs font-semibold text-[var(--bos-color-primary,#4f46e5)] hover:underline cursor-pointer"
            >
              Current Time
            </button>
          </div>

          <div class="flex items-center justify-center gap-2 py-2">
            <div class="flex flex-col items-center gap-1">
              <span class="text-[10px] uppercase font-bold text-[var(--bos-color-subordinate,#64748b)]">Hour</span>
              <select
                bind:value={selectedHour}
                onchange={commitTime}
                class="h-8 px-2 rounded border border-[var(--bos-color-border,#e2e8f0)] bg-[var(--bos-color-surface,#ffffff)] font-mono text-sm font-semibold outline-hidden"
              >
                {#each Array.from({ length: 12 }, (_, i) => pad(i + 1)) as h}
                  <option value={h}>{h}</option>
                {/each}
              </select>
            </div>

            <span class="font-bold text-lg text-[var(--bos-color-subordinate,#64748b)] pt-3">:</span>

            <div class="flex flex-col items-center gap-1">
              <span class="text-[10px] uppercase font-bold text-[var(--bos-color-subordinate,#64748b)]">Minute</span>
              <select
                bind:value={selectedMinute}
                onchange={commitTime}
                class="h-8 px-2 rounded border border-[var(--bos-color-border,#e2e8f0)] bg-[var(--bos-color-surface,#ffffff)] font-mono text-sm font-semibold outline-hidden"
              >
                {#each ["00", "05", "10", "15", "20", "25", "30", "35", "40", "45", "50", "55"] as m}
                  <option value={m}>{m}</option>
                {/each}
              </select>
            </div>

            <div class="flex flex-col items-center gap-1">
              <span class="text-[10px] uppercase font-bold text-[var(--bos-color-subordinate,#64748b)]">Period</span>
              <button
                type="button"
                onclick={() => {
                  selectedPeriod = selectedPeriod === "AM" ? "PM" : "AM";
                  commitTime();
                }}
                class="h-8 px-2.5 rounded font-bold text-xs border border-[var(--bos-color-border,#e2e8f0)] bg-[var(--bos-color-surfaceMuted,#f8fafc)] hover:bg-slate-200/70 dark:hover:bg-slate-800 cursor-pointer transition-colors"
              >
                {selectedPeriod}
              </button>
            </div>
          </div>
        </div>
      </Popover.Content>
    </Popover.Portal>
  </Popover.Root>

  {#if errorMessage || warningMessage || helperText}
    <div class="flex items-center gap-1.5 text-xs pt-0.5 animate-in fade-in-50 duration-150">
      {#if resolvedStatus === "error" && errorMessage}
        <AlertCircle class="size-3.5 text-[var(--bos-color-unfavorable,#dc2626)] shrink-0" />
        <span class="text-[var(--bos-color-unfavorable,#dc2626)] font-medium">{errorMessage}</span>
      {:else if resolvedStatus === "warning" && warningMessage}
        <AlertTriangle class="size-3.5 text-[var(--bos-color-attention,#b45309)] shrink-0" />
        <span class="text-[var(--bos-color-attention,#b45309)] font-medium">{warningMessage}</span>
      {:else if helperText}
        <Info class="size-3.5 text-[var(--bos-color-subordinate,#64748b)] shrink-0" />
        <span class="text-[var(--bos-color-subordinate,#64748b)]">{helperText}</span>
      {/if}
    </div>
  {/if}
</div>