<script>
  /**
   * AddBandModal.svelte
   * Enterprise modal to add a new visual band to a report layout.
   */
  import { Layers, Plus, X } from "lucide-svelte";
  import { Button, Input, Select, Badge, Dialog } from "$lib/bos-ui/index.js";

  let {
    isOpen = false,
    existingBands = [],
    onClose = null,
    onAdd = null
  } = $props();

  let selectedBandType = $state("PageHeader");
  let bandName = $state("");
  let bandHeight = $state("20");

  const bandTypePresets = [
    { type: "ReportHeader", label: "Report Header", desc: "Prints once at the very top of the entire document", defaultH: "20" },
    { type: "PageHeader", label: "Page Header", desc: "Prints at top of every page (logo, title, date)", defaultH: "25" },
    { type: "TransHeader", label: "TransHeader (Carry-Fwd)", desc: "Brought forward subtotals when page continues", defaultH: "8" },
    { type: "GroupHeader", label: "Group Header", desc: "Header printed at each logical group change", defaultH: "12" },
    { type: "Detail", label: "Detail Repeater", desc: "Repeats for every individual record in the dataset", defaultH: "10" },
    { type: "GroupFooter", label: "Group Footer", desc: "Footer printed at group break with subtotals", defaultH: "12" },
    { type: "TransFooter", label: "TransFooter (Carry-Fwd)", desc: "Carried forward subtotals at page breaks", defaultH: "8" },
    { type: "ReportSummary", label: "Report Summary", desc: "Prints at the end with grand totals and sign-offs", defaultH: "25" },
    { type: "PageFooter", label: "Page Footer", desc: "Prints at bottom of every page (pagination, audit)", defaultH: "15" }
  ];

  function handleSelectType(p) {
    selectedBandType = p.type;
    bandHeight = p.defaultH;
    bandName = `${p.type}_${Date.now().toString().slice(-3)}`;
  }

  function handleSubmit() {
    if (!selectedBandType) return;
    const finalName = bandName.trim() || selectedBandType;
    onAdd?.({
      band_type: selectedBandType,
      name: finalName,
      height: parseFloat(bandHeight) || 20
    });
    reset();
  }

  function reset() {
    selectedBandType = "PageHeader";
    bandName = "";
    bandHeight = "20";
    onClose?.();
  }
</script>

<Dialog
  bind:open={isOpen}
  size="md"
  title="Add Band to Report Layout"
  description="Select band role and initial physical height in millimeters"
  onClose={reset}
>
  <div class="p-5 space-y-4 text-xs">
    <!-- Band Type Presets Grid -->
    <div class="space-y-1.5">
      <span class="text-[11px] font-semibold text-slate-500 dark:text-slate-400 uppercase tracking-wider block">Band Role / Type</span>
      <div class="grid grid-cols-2 gap-2 max-h-56 overflow-y-auto bg-slate-50 dark:bg-slate-800/40 p-2 rounded-md border border-slate-200 dark:border-slate-700">
            {#each bandTypePresets as p}
              <button
                class="p-2.5 rounded-md text-left transition border {selectedBandType === p.type ? 'bg-indigo-50 dark:bg-indigo-950/50 border-indigo-500 text-indigo-950 dark:text-indigo-100 shadow-xs' : 'border-slate-200 dark:border-slate-700/80 text-slate-700 dark:text-slate-300 hover:bg-slate-200/60 dark:hover:bg-slate-700/60'}"
                onclick={() => handleSelectType(p)}
              >
                <div class="font-semibold text-xs flex items-center justify-between">
                  <span>{p.label}</span>
                  {#if p.type === 'TransHeader' || p.type === 'TransFooter'}
                    <span class="text-[9px] px-1 bg-amber-100 text-amber-800 dark:bg-amber-900/40 dark:text-amber-300 rounded font-mono">carry-fwd</span>
                  {/if}
                </div>
                <div class="text-[10px] text-slate-500 dark:text-slate-400 mt-1 leading-snug">{p.desc}</div>
              </button>
            {/each}
          </div>
        </div>

        <!-- Band Name and Height -->
        <div class="grid grid-cols-2 gap-3 pt-2 border-t border-slate-200 dark:border-slate-800">
          <div>
            <label for="band-modal-name" class="text-xs font-medium text-slate-700 dark:text-slate-300 block mb-1">Band Identifier Name</label>
            <input
              id="band-modal-name"
              type="text"
              placeholder="e.g. PageHeader or InvoiceLines"
              bind:value={bandName}
              class="w-full px-3 py-1.5 bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100 focus:border-indigo-500 focus:outline-none"
            />
          </div>

          <div>
            <label for="band-modal-height" class="text-xs font-medium text-slate-700 dark:text-slate-300 block mb-1">Height (mm)</label>
            <div class="flex items-center gap-1.5">
              <input
                id="band-modal-height"
                type="number"
                min="2"
                max="250"
                bind:value={bandHeight}
                class="w-full px-3 py-1.5 bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100 font-mono focus:border-indigo-500 focus:outline-none"
              />
              <span class="text-slate-500 dark:text-slate-400 text-xs">mm</span>
            </div>
          </div>
        </div>
  </div>

  {#snippet footer()}
    <div class="flex items-center justify-end gap-2 w-full">
      <Button variant="ghost" size="sm" onclick={reset}>
        Cancel
      </Button>
      <Button
        variant="primary"
        size="sm"
        onclick={handleSubmit}
        disabled={!selectedBandType}
      >
        Add Band
      </Button>
    </div>
  {/snippet}
</Dialog>
