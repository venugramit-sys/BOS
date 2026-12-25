<script>
  import { Delete } from "lucide-svelte";

  let { p = null, c = null } = $props();

  let maxDigits = $derived(Number(c?.properties?.maxLength || 8));
  let pin = $derived(String(p?.vars?.pin || ""));

  function pushDigit(d) {
    if (p?.design || pin.length >= maxDigits) return;
    if (p?.vars) p.vars.pin = `${pin}${d}`;
  }

  function backspace() {
    if (p?.design || !pin.length) return;
    if (p?.vars) p.vars.pin = pin.slice(0, -1);
  }

  function clearPin() {
    if (p?.design) return;
    if (p?.vars) p.vars.pin = "";
  }
</script>

<div class="w-full space-y-3 py-1" role="group" aria-label={c?.caption || "Numeric PIN Pad"}>
  <div class="flex items-center justify-center gap-2 py-2" aria-label="Entered PIN length">
    {#each Array.from({ length: Math.min(maxDigits, 8) }) as _, idx}
      <span
        class={[
          "size-2.5 rounded-full transition-colors",
          idx < pin.length ? "bg-indigo-600 dark:bg-indigo-400" : "bg-slate-200 dark:bg-slate-700"
        ].join(" ")}
      ></span>
    {/each}
  </div>

  <div class="grid grid-cols-3 gap-2">
    {#each ["1", "2", "3", "4", "5", "6", "7", "8", "9"] as d}
      <button
        type="button"
        onclick={() => pushDigit(d)}
        class="h-11 rounded-lg border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-900 hover:bg-slate-100 dark:hover:bg-slate-800 text-slate-900 dark:text-slate-100 font-semibold text-sm transition-colors cursor-pointer"
      >
        {d}
      </button>
    {/each}
    <button
      type="button"
      onclick={clearPin}
      class="h-11 rounded-lg border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-900 hover:bg-slate-100 dark:hover:bg-slate-800 text-slate-500 dark:text-slate-400 text-xs font-medium cursor-pointer"
    >
      Clear
    </button>
    <button
      type="button"
      onclick={() => pushDigit("0")}
      class="h-11 rounded-lg border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-900 hover:bg-slate-100 dark:hover:bg-slate-800 text-slate-900 dark:text-slate-100 font-semibold text-sm cursor-pointer"
    >
      0
    </button>
    <button
      type="button"
      aria-label="Backspace"
      onclick={backspace}
      class="h-11 rounded-lg border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-900 hover:bg-slate-100 dark:hover:bg-slate-800 text-slate-600 dark:text-slate-300 inline-flex items-center justify-center cursor-pointer"
    >
      <Delete class="size-4" />
    </button>
  </div>
</div>
