<script>
  /**
   * Enterprise Worksheet Showcase
   * High-speed spreadsheet grid with Excel & Business Central feature parity:
   * - QuickEntry traversal (Enter)
   * - F8 copy above & Ctrl+D row duplicate
   * - 2D rectangular range selection & drag-fill handle
   * - In-cell formula calculations (=1200 * 1.18) & date formulas (w, t, cm)
   * - Multi-column sticky freezes & live totals
   */
  import { Worksheet } from "$lib/bos-ui/index.js";
  import { Sparkles, Keyboard, FileSpreadsheet, Layers, Info } from "lucide-svelte";

  // Generate 150 seed rows for virtualization demo
  const initialRows = Array.from({ length: 150 }, (_, i) => {
    const items = [
      { id: "DRILL-10", desc: "Cordless drill 18V", loc: "MAIN", qty: 25, price: 89.5 },
      { id: "SAW-02", desc: "Circular saw 1500W", loc: "MAIN", qty: 10, price: 145 },
      { id: "BIT-04", desc: "Driver bit set 32pc", loc: "EAST", qty: 100, price: 12.75 },
      { id: "HAM-01", desc: "Claw hammer 16oz", loc: "WEST", qty: 40, price: 22 },
      { id: "LVL-08", desc: "Spirit level 60cm", loc: "MAIN", qty: 15, price: 34.5 }
    ];
    const pick = items[i % items.length];
    const qty = pick.qty + (i % 5);
    const price = pick.price;
    return {
      id: String(10000 + (i + 1) * 10),
      itemId: pick.id,
      description: pick.desc,
      location: pick.loc,
      quantity: qty,
      unitPrice: price,
      amount: Math.round(qty * price * 100) / 100,
      status: ["Active", "Pending", "Locked"][i % 3],
      posted: i % 4 === 0,
      postingDate: `2026-11-${String((i % 28) + 1).padStart(2, "0")}`
    };
  });

  let rows = $state(initialRows);
  let workDate = $state("2026-11-20");
  let active = $state(rows[0] || null);
  let lastEdit = $state("Ready for data entry. Use arrow keys to navigate or click a cell to edit.");

  const itemOptions = [
    { value: "DRILL-10", label: "Cordless drill 18V" },
    { value: "SAW-02", label: "Circular saw 1500W" },
    { value: "BIT-04", label: "Driver bit set 32pc" },
    { value: "HAM-01", label: "Claw hammer 16oz" },
    { value: "LVL-08", label: "Spirit level 60cm" }
  ];

  const locationOptions = [
    { value: "MAIN", label: "Main Warehouse (MAIN)" },
    { value: "EAST", label: "East Hub (EAST)" },
    { value: "WEST", label: "West Depot (WEST)" }
  ];

  const statusOptions = [
    { value: "Active", label: "Active" },
    { value: "Pending", label: "Pending" },
    { value: "Locked", label: "Locked" }
  ];

  const columns = [
    { key: "id", label: "Line No", editor: "text", width: 90, editable: false, keepVisible: true },
    { key: "itemId", label: "Item No", editor: "lookup", width: 140, options: itemOptions, quickEntry: true, required: true },
    { key: "description", label: "Description", editor: "text", width: 220, quickEntry: false },
    { key: "location", label: "Location", editor: "select", width: 150, options: locationOptions, quickEntry: true },
    { key: "status", label: "Status", editor: "select", width: 120, options: statusOptions, quickEntry: true },
    {
      key: "quantity",
      label: "Quantity",
      editor: "number",
      decimals: 2,
      total: "sum",
      width: 110,
      quickEntry: true,
      required: true,
      attention: (val) => (Number(val) > 80 ? "High quantity order" : ""),
      validate: (val) => (val !== "" && val != null && Number(val) < 0 ? "Quantity cannot be negative" : "")
    },
    { key: "unitPrice", label: "Unit Price", editor: "number", decimals: 2, width: 120, quickEntry: true },
    { key: "amount", label: "Line Amount", editor: "number", decimals: 2, total: "sum", editable: false, hint: "Calculated", width: 130 },
    { key: "posted", label: "Posted", editor: "checkbox", width: 80 },
    { key: "postingDate", label: "Posting Date", editor: "date", width: 140, quickEntry: true, required: true }
  ];

  function syncAmount(row) {
    const qty = Number(row.quantity) || 0;
    const price = Number(row.unitPrice) || 0;
    row.amount = Math.round(qty * price * 100) / 100;
  }

  function onCommitCell(row, key, value) {
    row[key] = value;
    if (key === "itemId") {
      const match = itemOptions.find((o) => o.value === value);
      if (match) row.description = match.label;
    }
    if (key === "quantity" || key === "unitPrice") {
      syncAmount(row);
    }
    lastEdit = `Row ${row.id} · ${key} = ${value}`;
    if (active?.id === row.id) active = row;
  }
</script>

<div class="space-y-4">
  <!-- Header & Controls -->
  <div class="flex flex-wrap items-end justify-between gap-3 border-b border-slate-200 pb-3 dark:border-slate-800">
    <div>
      <h2 class="text-xl font-bold text-slate-900 dark:text-slate-100 flex items-center gap-2">
        <FileSpreadsheet class="size-6 text-indigo-600 dark:text-indigo-400" />
        <span>Enterprise Worksheet (`bos-ui/worksheet`)</span>
      </h2>
      <p class="mt-1 max-w-3xl text-xs text-slate-500 dark:text-slate-400">
        Enterprise fast-entry spreadsheet for journals, orders, and worksheets. Built with Svelte 5 runes, virtualized rendering (150+ lines), 2D selection, QuickEntry, and keyboard shortcuts.
      </p>
    </div>

    <div class="flex items-center gap-2">
      <label class="text-xs text-slate-500 flex items-center gap-1.5">
        <span class="font-medium">Company Work Date:</span>
        <input
          type="date"
          class="h-7 rounded border border-slate-300 px-2 text-xs text-slate-800 dark:border-slate-700 dark:bg-slate-950 dark:text-slate-100"
          bind:value={workDate}
        />
      </label>
    </div>
  </div>

  <!-- Keyboard Shortcuts Cheat-sheet Bar -->
  <div class="flex flex-wrap items-center gap-4 rounded-md bg-slate-50 px-3 py-2 text-[11px] text-slate-600 dark:bg-slate-900/60 dark:text-slate-400">
    <div class="flex items-center gap-1 font-semibold text-slate-800 dark:text-slate-200">
      <Keyboard class="size-3.5" />
      <span>Shortcuts:</span>
    </div>
    <span><kbd class="rounded bg-white px-1.5 py-0.5 border font-mono dark:bg-slate-800">Enter</kbd> Walk QuickEntry fields</span>
    <span><kbd class="rounded bg-white px-1.5 py-0.5 border font-mono dark:bg-slate-800">F8</kbd> Copy cell above</span>
    <span><kbd class="rounded bg-white px-1.5 py-0.5 border font-mono dark:bg-slate-800">Ctrl+D</kbd> Duplicate row above</span>
    <span><kbd class="rounded bg-white px-1.5 py-0.5 border font-mono dark:bg-slate-800">Ctrl+C / V</kbd> Excel TSV clipboard</span>
    <span><kbd class="rounded bg-white px-1.5 py-0.5 border font-mono dark:bg-slate-800">w / t</kbd> Work date / Today</span>
    <span><kbd class="rounded bg-white px-1.5 py-0.5 border font-mono dark:bg-slate-800">=1200*1.18</kbd> In-cell math</span>
  </div>

  <!-- Main Grid + FactBox Split View -->
  <div class="grid h-[34rem] grid-cols-1 gap-3 lg:grid-cols-[minmax(0,1fr)_18rem]">
    <!-- Worksheet Grid -->
    <div class="h-full min-h-0">
      <Worksheet
        label="Item Journal Worksheet"
        layoutKey="item-journal-showcase"
        bind:rows
        {columns}
        {workDate}
        freezeCount={2}
        showTotals={true}
        {onCommitCell}
        onActiveRow={(row) => (active = row)}
        onInsertRow={(payload) => {
          const row = {
            id: String(10000 + (rows.length + 1) * 10),
            amount: 0,
            postingDate: workDate,
            ...payload
          };
          syncAmount(row);
          rows = [...rows, row];
          lastEdit = `Inserted row ${row.id}`;
        }}
        onDeleteRow={(row) => {
          rows = rows.filter((item) => item.id !== row.id);
          lastEdit = `Deleted row ${row.id}`;
        }}
      />
    </div>

    <!-- Right Side FactBox Preview (NAV/BC Line Details) -->
    <aside class="flex flex-col rounded-lg border border-slate-200 bg-slate-50 p-3 text-xs dark:border-slate-800 dark:bg-slate-900/60">
      <div class="flex items-center gap-1.5 border-b border-slate-200 pb-2 font-semibold text-slate-800 dark:border-slate-800 dark:text-slate-200">
        <Info class="size-4 text-indigo-500" />
        <span>Line FactBox (Live Sync)</span>
      </div>

      {#if active}
        <div class="mt-3 flex-1 space-y-2.5">
          <div>
            <span class="text-[10px] uppercase font-semibold text-slate-400">Item No</span>
            <p class="font-bold text-slate-900 dark:text-slate-100">{active.itemId || "—"}</p>
            <p class="text-slate-500">{active.description || ""}</p>
          </div>

          <div class="grid grid-cols-2 gap-2 rounded bg-white p-2.5 border border-slate-200 dark:bg-slate-950 dark:border-slate-800">
            <div>
              <span class="text-[10px] text-slate-400">Location</span>
              <p class="font-semibold">{active.location || "—"}</p>
            </div>
            <div>
              <span class="text-[10px] text-slate-400">Quantity</span>
              <p class="font-mono font-semibold">{active.quantity ?? 0}</p>
            </div>
            <div>
              <span class="text-[10px] text-slate-400">Unit Price</span>
              <p class="font-mono font-semibold">${active.unitPrice ?? 0}</p>
            </div>
            <div>
              <span class="text-[10px] text-slate-400">Line Total</span>
              <p class="font-mono font-bold text-indigo-600 dark:text-indigo-400">${active.amount ?? 0}</p>
            </div>
          </div>

          <div>
            <span class="text-[10px] uppercase font-semibold text-slate-400">Posting Date</span>
            <p class="font-medium text-slate-700 dark:text-slate-300">{active.postingDate || "—"}</p>
          </div>

          <div class="rounded bg-indigo-50/60 p-2 text-[11px] text-indigo-800 dark:bg-indigo-950/40 dark:text-indigo-300">
            <span class="font-semibold">Live Audit:</span>
            <p class="mt-0.5 truncate">{lastEdit}</p>
          </div>
        </div>
      {:else}
        <div class="flex flex-1 items-center justify-center text-center text-slate-400">
          <p>Select a line to view details.</p>
        </div>
      {/if}
    </aside>
  </div>
</div>
