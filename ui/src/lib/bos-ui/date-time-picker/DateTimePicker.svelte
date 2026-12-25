<script>
  import { cn } from "$lib/utils.js";
  import { Popover } from "bits-ui";
  import {
    Calendar as CalendarIcon,
    ChevronLeft,
    ChevronRight,
    Clock,
    X,
    Sparkles,
    AlertCircle,
    AlertTriangle,
    Info
  } from "lucide-svelte";
  import {
    evaluateDateFormula,
    formatISODate,
    formatDisplayDate,
    parseISODate,
    shiftIsoMonth
  } from "../date-picker/evaluator.js";
  import { resolveSurface } from "../theme/index.js";

  let {
    ref = $bindable(null),
    value = $bindable(""),
    id = "",
    name = "",
    workDate = "",
    label = "",
    helperText = "",
    errorMessage = "",
    warningMessage = "",
    placeholder = "Pick date & time",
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

  function parseDateTime(val) {
    if (!val) return null;
    const d = new Date(val);
    if (isNaN(d.getTime())) return null;
    return d;
  }

  function formatDateTimeLocal(d) {
    if (!d) return "";
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
  }

  function formatDisplayDateTime(val) {
    const d = parseDateTime(val);
    if (!d) return "";
    const day = pad(d.getDate());
    const month = pad(d.getMonth() + 1);
    const year = d.getFullYear();
    let hours = d.getHours();
    const minutes = pad(d.getMinutes());
    const ampm = hours >= 12 ? "PM" : "AM";
    hours = hours % 12;
    hours = hours ? hours : 12;
    return `${day}-${month}-${year} ${pad(hours)}:${minutes} ${ampm}`;
  }

  let textInputVal = $state("");
  let isFocused = $state(false);

  // Time sub-state
  let selectedHour = $state("12");
  let selectedMinute = $state("00");
  let selectedPeriod = $state("PM");

  // Calendar Viewport month & year
  let viewYear = $state(new Date().getFullYear());
  let viewMonth = $state(new Date().getMonth());

  let showCalcBadge = $state(false);
  let lastFormula = $state("");

  $effect(() => {
    const d = parseDateTime(value);
    if (d) {
      if (!isFocused) {
        textInputVal = formatDisplayDateTime(value);
      }
      viewYear = d.getFullYear();
      viewMonth = d.getMonth();
      let h = d.getHours();
      selectedPeriod = h >= 12 ? "PM" : "AM";
      h = h % 12;
      selectedHour = pad(h === 0 ? 12 : h);
      selectedMinute = pad(d.getMinutes());
    } else if (!isFocused) {
      textInputVal = "";
    }
  });

  let resolvedStatus = $derived.by(() => {
    if (errorMessage) return "error";
    if (warningMessage) return "warning";
    return status;
  });

  let surface = $derived(resolveSurface("date", { density, variant, rounded, status: resolvedStatus }));

  const monthNames = [
    "January", "February", "March", "April", "May", "June",
    "July", "August", "September", "October", "November", "December"
  ];

  let calendarDays = $derived.by(() => {
    const firstDayIndex = new Date(viewYear, viewMonth, 1).getDay();
    const daysInMonth = new Date(viewYear, viewMonth + 1, 0).getDate();
    const daysInPrevMonth = new Date(viewYear, viewMonth, 0).getDate();
    const days = [];

    for (let i = firstDayIndex - 1; i >= 0; i--) {
      const dayNum = daysInPrevMonth - i;
      const prevDate = new Date(viewYear, viewMonth - 1, dayNum);
      days.push({ dayNumber: dayNum, iso: formatISODate(prevDate), isCurrentMonth: false });
    }

    for (let i = 1; i <= daysInMonth; i++) {
      const curDate = new Date(viewYear, viewMonth, i);
      days.push({ dayNumber: i, iso: formatISODate(curDate), isCurrentMonth: true });
    }

    const remaining = (7 - (days.length % 7)) % 7;
    for (let i = 1; i <= remaining; i++) {
      const nextDate = new Date(viewYear, viewMonth + 1, i);
      days.push({ dayNumber: i, iso: formatISODate(nextDate), isCurrentMonth: false });
    }
    return days;
  });

  function commitDateTime(dateObj) {
    if (!dateObj) {
      value = null;
      onChange?.(null);
      return;
    }
    let h = parseInt(selectedHour, 10) || 0;
    if (selectedPeriod === "PM" && h < 12) h += 12;
    if (selectedPeriod === "AM" && h === 12) h = 0;
    const m = parseInt(selectedMinute, 10) || 0;

    dateObj.setHours(h, m, 0, 0);
    const isoUtc = dateObj.toISOString();
    value = isoUtc;
    textInputVal = formatDisplayDateTime(isoUtc);
    onChange?.(isoUtc);
  }

  function handleDayClick(day) {
    const parts = day.iso.split("-");
    const d = new Date(Number(parts[0]), Number(parts[1]) - 1, Number(parts[2]));
    commitDateTime(d);
  }

  function handleTimeChange() {
    const current = parseDateTime(value) || new Date();
    commitDateTime(current);
  }

  function setNow() {
    const now = new Date();
    viewYear = now.getFullYear();
    viewMonth = now.getMonth();
    let h = now.getHours();
    selectedPeriod = h >= 12 ? "PM" : "AM";
    h = h % 12;
    selectedHour = pad(h === 0 ? 12 : h);
    selectedMinute = pad(now.getMinutes());
    commitDateTime(now);
  }

  function handleClear(e) {
    e?.stopPropagation();
    value = null;
    textInputVal = "";
    onChange?.(null);
  }

  function handleTextInput(e) {
    textInputVal = e.currentTarget.value;
  }

  function handleKeyDown(e) {
    if (e.key === "Enter") {
      e.preventDefault();
      evaluateFormulaInput();
    } else if (e.key === "Escape") {
      open = false;
    } else if (e.key === "F4") {
      e.preventDefault();
      open = !open;
    }
  }

  function evaluateFormulaInput() {
    const trimmed = textInputVal.trim();
    if (!trimmed) {
      handleClear();
      return;
    }
    const evalRes = evaluateDateFormula(trimmed, workDate ? new Date(workDate) : new Date());
    if (evalRes && evalRes.date) {
      showCalcBadge = true;
      lastFormula = evalRes.formula;
      setTimeout(() => (showCalcBadge = false), 2000);
      commitDateTime(evalRes.date);
    } else {
      const parsed = parseDateTime(trimmed);
      if (parsed) {
        commitDateTime(parsed);
      }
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
        title="Open calendar & time picker (F4)"
        aria-label="Open calendar & time picker"
      >
        <CalendarIcon class={surface.iconClass} />
      </Popover.Trigger>

      <input
        bind:this={ref}
        {id}
        {name}
        type="text"
        bind:value={textInputVal}
        oninput={handleTextInput}
        onkeydown={handleKeyDown}
        onfocus={() => (isFocused = true)}
        onblur={() => {
          isFocused = false;
          if (!open) evaluateFormulaInput();
        }}
        {placeholder}
        {disabled}
        {readonly}
        class="flex-1 min-w-0 bg-transparent px-1 text-[var(--bos-color-text,#0f172a)] placeholder:text-[var(--bos-color-subordinate,#64748b)]/60 outline-hidden font-mono text-xs sm:text-sm"
        {...restProps}
      />

      <div class="shrink-0 flex items-center gap-1 self-center">
        {#if showCalcBadge}
          <span
            class="shrink-0 inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-[10px] font-mono font-semibold bg-indigo-50 dark:bg-indigo-950/60 text-indigo-700 dark:text-indigo-300 border border-indigo-200 dark:border-indigo-800 animate-in fade-in zoom-in-95 duration-150"
          >
            <Sparkles class="size-2.5 text-[var(--bos-color-primary,#4f46e5)]" />
            <span class="max-w-[100px] truncate">{lastFormula}</span>
          </span>
        {/if}

        {#if clearable && (textInputVal || value) && !disabled && !readonly}
          <button
            type="button"
            onclick={handleClear}
            class="p-0.5 rounded text-[var(--bos-color-subordinate,#64748b)] hover:text-[var(--bos-color-text,#0f172a)] hover:bg-[var(--bos-color-surfaceMuted,#f8fafc)] transition-colors cursor-pointer"
            title="Clear datetime (Esc)"
            aria-label="Clear datetime"
          >
            <X class="size-3.5" />
          </button>
        {/if}
      </div>
    </div>

    <Popover.Portal>
      <Popover.Content
        side="bottom"
        align="start"
        sideOffset={4}
        class={cn(
          "z-50 w-72 p-3 bg-[var(--bos-color-surface,#ffffff)] border border-[var(--bos-color-border,#e2e8f0)] shadow-xl outline-hidden animate-in fade-in-0 zoom-in-95 duration-150 select-none",
          surface.radiusClass
        )}
      >
        <div class="flex flex-col gap-2.5">
          <!-- Month/Year Navigation Bar -->
          <div class="flex items-center justify-between pb-1.5 border-b border-[var(--bos-color-border,#e2e8f0)]">
            <button
              type="button"
              onclick={() => {
                if (viewMonth === 0) {
                  viewMonth = 11;
                  viewYear -= 1;
                } else {
                  viewMonth -= 1;
                }
              }}
              class="p-1 rounded text-[var(--bos-color-subordinate,#64748b)] hover:text-[var(--bos-color-text,#0f172a)] hover:bg-[var(--bos-color-surfaceMuted,#f8fafc)] cursor-pointer"
              title="Previous Month"
            >
              <ChevronLeft class="size-4" />
            </button>
            <span class="text-xs font-semibold text-[var(--bos-color-text,#0f172a)]">
              {monthNames[viewMonth]} {viewYear}
            </span>
            <button
              type="button"
              onclick={() => {
                if (viewMonth === 11) {
                  viewMonth = 0;
                  viewYear += 1;
                } else {
                  viewMonth += 1;
                }
              }}
              class="p-1 rounded text-[var(--bos-color-subordinate,#64748b)] hover:text-[var(--bos-color-text,#0f172a)] hover:bg-[var(--bos-color-surfaceMuted,#f8fafc)] cursor-pointer"
              title="Next Month"
            >
              <ChevronRight class="size-4" />
            </button>
          </div>

          <!-- Day Grid -->
          <div class="grid grid-cols-7 gap-1 text-center text-[10px] font-semibold text-[var(--bos-color-subordinate,#64748b)]">
            <span>Su</span><span>Mo</span><span>Tu</span><span>We</span><span>Th</span><span>Fr</span><span>Sa</span>
          </div>

          <div class="grid grid-cols-7 gap-1 text-xs">
            {#each calendarDays as d}
              {@const selected = value && d.iso === formatISODate(new Date(value))}
              {@const isToday = d.iso === formatISODate(new Date())}
              <button
                type="button"
                onclick={() => handleDayClick(d)}
                class={cn(
                  "size-8 rounded-md flex items-center justify-center font-medium transition-colors cursor-pointer",
                  !d.isCurrentMonth && "opacity-35 text-[var(--bos-color-subordinate,#64748b)]",
                  d.isCurrentMonth && "text-[var(--bos-color-text,#0f172a)] hover:bg-[var(--bos-color-surfaceMuted,#f8fafc)]",
                  isToday && !selected && "border border-[var(--bos-color-primary,#4f46e5)]/50 font-bold text-[var(--bos-color-primary,#4f46e5)]",
                  selected && "bg-[var(--bos-color-primary,#4f46e5)] text-white font-bold shadow-xs hover:brightness-95"
                )}
              >
                <span>{d.dayNumber}</span>
              </button>
            {/each}
          </div>

          <!-- Time Selector Frame -->
          <div class="pt-2 border-t border-[var(--bos-color-border,#e2e8f0)] flex items-center justify-between text-xs">
            <span class="text-[var(--bos-color-subordinate,#64748b)] flex items-center gap-1 font-medium">
              <Clock class="size-3.5 text-[var(--bos-color-primary,#4f46e5)]" />
              <span>Time:</span>
            </span>

            <div class="flex items-center gap-1">
              <select
                bind:value={selectedHour}
                onchange={handleTimeChange}
                class="h-7 px-1.5 rounded border border-[var(--bos-color-border,#e2e8f0)] bg-[var(--bos-color-surface,#ffffff)] font-mono text-xs outline-hidden"
              >
                {#each Array.from({ length: 12 }, (_, i) => pad(i + 1)) as h}
                  <option value={h}>{h}</option>
                {/each}
              </select>
              <span class="font-bold text-[var(--bos-color-subordinate,#64748b)]">:</span>
              <select
                bind:value={selectedMinute}
                onchange={handleTimeChange}
                class="h-7 px-1.5 rounded border border-[var(--bos-color-border,#e2e8f0)] bg-[var(--bos-color-surface,#ffffff)] font-mono text-xs outline-hidden"
              >
                {#each ["00", "05", "10", "15", "20", "25", "30", "35", "40", "45", "50", "55"] as m}
                  <option value={m}>{m}</option>
                {/each}
              </select>
              <button
                type="button"
                onclick={() => {
                  selectedPeriod = selectedPeriod === "AM" ? "PM" : "AM";
                  handleTimeChange();
                }}
                class="h-7 px-2 rounded font-semibold text-[10px] border border-[var(--bos-color-border,#e2e8f0)] bg-[var(--bos-color-surfaceMuted,#f8fafc)] hover:bg-slate-200/70 dark:hover:bg-slate-800 cursor-pointer"
              >
                {selectedPeriod}
              </button>
              <button
                type="button"
                onclick={setNow}
                class="h-7 px-2 rounded text-[10px] font-semibold text-[var(--bos-color-primary,#4f46e5)] hover:underline cursor-pointer"
              >
                Now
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