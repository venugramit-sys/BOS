<!-- ExpressionBuilder wired below -->
<script>
  import ExpressionBuilder from "./ExpressionBuilder.svelte";
  let exprOpen = $state(false);

  /**
   * ReportPropertyPanel.svelte
   * Enterprise Property Sheet for BOS Visual Report Designer.
   * Matches the modern studio design language with responsive light/dark support.
   */
  import {
    Sliders,
    Layers,
    Type,
    Maximize2,
    Database,
    Trash2,
    Plus,
    Tag,
    Eye,
    QrCode,
    FileText,
    AlignLeft,
    AlignCenter,
    AlignRight,
    Bold,
    Italic,
    X
  } from "lucide-svelte";
  import { Button, Input, Select, Badge } from "$lib/bos-ui/index.js";

  let {
    selectedNode = null,
    dataset = [],
    reportParameters = [],
    onPropertyChange = null,
    onDelete = null,
    onAddControl = null,
    onClose = null
  } = $props();

  let exprTarget = $state("sourceExpr");
  function openExpr(target, _current) {
    exprTarget = target;
    exprOpen = true;
  }

  let activeTab = $state("properties"); // "properties" | "data" | "style"

  // Helper to extract a property value from props array or direct object fields
  function getProp(node, name, defaultValue = "") {
    if (!node) return defaultValue;
    const props = node.props;
    if (Array.isArray(props)) {
      const found = props.find((p) => p.name?.toLowerCase() === name.toLowerCase());
      if (found && found.value !== undefined) return found.value;
    }
    // Direct field check
    if (node[name] !== undefined) return node[name];
    const camel = name.charAt(0).toLowerCase() + name.slice(1);
    if (node[camel] !== undefined) return node[camel];
    const snake = name.replace(/[A-Z]/g, letter => `_${letter.toLowerCase()}`);
    if (node[snake] !== undefined) return node[snake];
    return defaultValue;
  }

  // Flattened list of all dataset columns available for binding
  let availableColumns = $derived(() => {
    const list = [];
    if (!Array.isArray(dataset)) return list;
    for (const di of dataset) {
      if (Array.isArray(di.columns)) {
        for (const col of di.columns) {
          list.push({
            dataItem: di.name,
            name: col.name,
            expr: col.expr || col.source_expr || col.name,
            label: `${di.name}.${col.name}`
          });
        }
      }
    }
    return list;
  });

  // Common format presets
  const formatPresets = [
    { label: "None (Raw)", value: "" },
    { label: "Currency ($#,##0.00)", value: "$#,##0.00" },
    { label: "Integer (#,##0)", value: "#,##0" },
    { label: "Decimal (#,##0.00)", value: "#,##0.00" },
    { label: "Percentage (0.0%)", value: "0.0%" },
    { label: "Date (YYYY-MM-DD)", value: "yyyy-MM-dd" },
    { label: "Date & Time", value: "yyyy-MM-dd HH:mm" }
  ];

  const barcodeSymbologies = [
    { label: "Code 128 (Standard)", value: "Code128" },
    { label: "QR Code (2D)", value: "QRCode" }
  ];
</script>

<aside class="w-64 xl:w-72 bg-white dark:bg-slate-900 border-l border-slate-200 dark:border-slate-800 flex flex-col h-full shrink-0 select-none overflow-hidden text-slate-800 dark:text-slate-100">
  <!-- Panel Header -->
  <div class="h-10 px-3 bg-slate-50/70 dark:bg-slate-900/60 border-b border-slate-200 dark:border-slate-800 flex items-center justify-between gap-2 shrink-0">
    <div class="flex items-center gap-2 min-w-0">
      <Sliders class="w-3.5 h-3.5 text-indigo-600 dark:text-indigo-400 shrink-0" />
      <span class="text-xs font-semibold text-slate-800 dark:text-slate-100 tracking-wide uppercase truncate">Properties</span>
    </div>
    <div class="flex items-center gap-1.5 shrink-0">
      {#if selectedNode}
        <Badge variant="outline" class="text-[10px] px-1.5 py-0.2 bg-indigo-50 dark:bg-indigo-950/40 text-indigo-700 dark:text-indigo-300 border-indigo-200 dark:border-indigo-800">
          {selectedNode.type?.toUpperCase()}
        </Badge>
      {/if}
      {#if onClose}
        <button
          type="button"
          onclick={onClose}
          class="p-1 text-slate-400 hover:text-slate-600 dark:hover:text-slate-200 rounded hover:bg-slate-200/60 dark:hover:bg-slate-800 transition-colors cursor-pointer"
          title="Close properties panel"
          aria-label="Close properties panel"
        >
          <X class="w-3.5 h-3.5" />
        </button>
      {/if}
    </div>
  </div>

  <!-- Content Body -->
  <div class="flex-1 overflow-y-auto p-3 space-y-4 text-xs font-sans">
    {#if !selectedNode}
      <div class="py-12 px-4 text-center text-slate-400 dark:text-slate-500 space-y-2">
        <Layers class="w-8 h-8 mx-auto opacity-40 text-slate-400" />
        <p class="text-xs font-medium text-slate-600 dark:text-slate-400">No element selected</p>
        <p class="text-[11px] text-slate-400 dark:text-slate-500 leading-relaxed">
          Click any control or band on the canvas to inspect and edit its layout, expressions, and styling.
        </p>
      </div>

    {:else if selectedNode.type === "control"}
      <!-- CONTROL INSPECTOR -->
      {@const ctrl = selectedNode.control}

      <div class="space-y-4">
        <!-- Identity Card -->
        <div class="bg-slate-50 dark:bg-slate-800/50 p-2.5 rounded-lg border border-slate-200 dark:border-slate-700/60 space-y-2">
          <div class="flex items-center justify-between">
            <span class="text-[11px] font-semibold text-slate-900 dark:text-slate-100 flex items-center gap-1.5">
              <Tag class="w-3.5 h-3.5 text-indigo-600 dark:text-indigo-400" />
              {ctrl.name}
            </span>
            <span class="text-[10px] uppercase font-mono px-1.5 py-0.5 rounded bg-slate-200 dark:bg-slate-700 text-slate-700 dark:text-slate-300">
              {ctrl.control_type || ctrl.type || "control"}
            </span>
          </div>
          <div class="text-[10px] text-slate-500 dark:text-slate-400">
            Band: <span class="text-indigo-600 dark:text-indigo-400 font-mono font-medium">{selectedNode.bandName || selectedNode.band?.name}</span>
          </div>
        </div>

        <!-- Section: Layout & Dimensions (mm) -->
        <div class="space-y-2">
          <span class="text-[11px] font-semibold uppercase tracking-wider text-slate-500 dark:text-slate-400 flex items-center gap-1">
            <Maximize2 class="w-3 h-3 text-emerald-600 dark:text-emerald-400" />
            Geometry & Bounds (mm)
          </span>
          <div class="grid grid-cols-2 gap-2">
            <div>
              <label for="ctrl-x" class="text-[10px] text-slate-500 dark:text-slate-400 font-medium block mb-1">X Position</label>
              <input
                id="ctrl-x"
                type="text"
                value={getProp(ctrl, "x", "10mm")}
                onchange={(e) => onPropertyChange?.("x", e.target.value)}
                class="w-full px-2 py-1 text-xs bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100 font-mono focus:border-indigo-500 focus:outline-none"
              />
            </div>
            <div>
              <label for="ctrl-y" class="text-[10px] text-slate-500 dark:text-slate-400 font-medium block mb-1">Y Position</label>
              <input
                id="ctrl-y"
                type="text"
                value={getProp(ctrl, "y", "2mm")}
                onchange={(e) => onPropertyChange?.("y", e.target.value)}
                class="w-full px-2 py-1 text-xs bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100 font-mono focus:border-indigo-500 focus:outline-none"
              />
            </div>
            <div>
              <label for="ctrl-width" class="text-[10px] text-slate-500 dark:text-slate-400 font-medium block mb-1">Width</label>
              <input
                id="ctrl-width"
                type="text"
                value={getProp(ctrl, "width", "35mm")}
                onchange={(e) => onPropertyChange?.("width", e.target.value)}
                class="w-full px-2 py-1 text-xs bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100 font-mono focus:border-indigo-500 focus:outline-none"
              />
            </div>
            <div>
              <label for="ctrl-height" class="text-[10px] text-slate-500 dark:text-slate-400 font-medium block mb-1">Height</label>
              <input
                id="ctrl-height"
                type="text"
                value={getProp(ctrl, "height", "6mm")}
                onchange={(e) => onPropertyChange?.("height", e.target.value)}
                class="w-full px-2 py-1 text-xs bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100 font-mono focus:border-indigo-500 focus:outline-none"
              />
            </div>
          </div>
        </div>

        <!-- Section: Data Binding & Expression -->
        {#if (ctrl.control_type || ctrl.type) === "textbox" || (ctrl.control_type || ctrl.type) === "barcode"}
          <div class="space-y-2 pt-2 border-t border-slate-200 dark:border-slate-800">
            <span class="text-[11px] font-semibold uppercase tracking-wider text-slate-500 dark:text-slate-400 flex items-center gap-1">
              <Database class="w-3 h-3 text-cyan-600 dark:text-cyan-400" />
              Data Source Binding
            </span>
            <div class="space-y-2">
              <div>
                <label for="ctrl-source-expr" class="text-[10px] text-slate-500 dark:text-slate-400 font-medium block mb-1">Source Field Expression</label>
                <div class="flex gap-1.5">
                  <input
                    id="ctrl-source-expr"
                    type="text"
                    placeholder="e.g. =Fields!amount.Value"
                    value={getProp(ctrl, "sourceExpr", "")}
                    onchange={(e) => onPropertyChange?.("sourceExpr", e.target.value)}
                    class="flex-1 px-2 py-1 text-xs bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-indigo-700 dark:text-indigo-300 font-mono focus:border-indigo-500 focus:outline-none"
                  />
                  <button
                    type="button"
                    class="px-2 py-1 text-[10px] font-semibold rounded border border-indigo-300 text-indigo-700 dark:text-indigo-300"
                    title="Open Expression Builder"
                    onclick={() => (exprOpen = true)}
                  >fx</button>
                  <!-- Column Picker Dropdown -->
                  {#if availableColumns().length > 0}
                    <select
                      class="px-2 py-1 text-xs bg-slate-50 dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-700 dark:text-slate-200 focus:border-indigo-500 focus:outline-none cursor-pointer"
                      title="Quick bind to dataset column"
                      onchange={(e) => {
                        if (e.target.value) {
                          onPropertyChange?.("sourceExpr", e.target.value);
                          e.target.value = "";
                        }
                      }}
                    >
                      <option value="">Bind...</option>
                      {#each availableColumns() as c}
                        <option value={c.expr}>{c.label}</option>
                      {/each}
                    </select>
                  {/if}
                </div>
              </div>


          <div class="space-y-2 pt-2 border-t border-slate-200 dark:border-slate-800">
            <span class="text-[11px] font-semibold uppercase tracking-wider text-slate-500">Expressions</span>
            <div class="flex flex-wrap gap-1.5">
              <button type="button" class="text-[10px] px-2 py-1 rounded border border-indigo-200 text-indigo-700" onclick={() => openExpr("sourceExpr", getProp(ctrl,"sourceExpr",""))}>fx sourceExpr</button>
              <button type="button" class="text-[10px] px-2 py-1 rounded border border-slate-200" onclick={() => openExpr("visible", getProp(ctrl,"visible",""))}>fx visible</button>
              <button type="button" class="text-[10px] px-2 py-1 rounded border border-slate-200" onclick={() => openExpr("groupOn", getProp(ctrl,"groupOn",""))}>fx groupOn</button>
            </div>
            <input class="w-full px-2 py-1 text-xs font-mono border rounded" placeholder="visible expression" value={getProp(ctrl, "visible", "")} onchange={(e) => onPropertyChange?.("visible", e.target.value)} />
            <input class="w-full px-2 py-1 text-xs font-mono border rounded" placeholder="groupOn expression" value={getProp(ctrl, "groupOn", "")} onchange={(e) => onPropertyChange?.("groupOn", e.target.value)} />
          </div>
          {#if (ctrl.control_type || ctrl.type) === "chart"}
            <div class="space-y-2 pt-2 border-t border-slate-200 dark:border-slate-800">
              <span class="text-[11px] font-semibold uppercase tracking-wider text-slate-500">Chart</span>
              <label class="text-[10px] text-slate-500 block">chartType</label>
              <select class="w-full px-2 py-1 text-xs border rounded" value={getProp(ctrl, "chartType", "bar")} onchange={(e) => onPropertyChange?.("chartType", e.target.value)}>
                <option value="bar">bar</option>
                <option value="line">line</option>
                <option value="pie">pie</option>
              </select>
              <label class="text-[10px] text-slate-500 block">seriesFields</label>
              <input class="w-full px-2 py-1 text-xs font-mono border rounded" value={getProp(ctrl, "seriesFields", "")} onchange={(e) => onPropertyChange?.("seriesFields", e.target.value)} />
              <label class="text-[10px] text-slate-500 block">categoryField</label>
              <input class="w-full px-2 py-1 text-xs font-mono border rounded" value={getProp(ctrl, "categoryField", "")} onchange={(e) => onPropertyChange?.("categoryField", e.target.value)} />
              <label class="text-[10px] text-slate-500 block">axisLabel</label>
              <input class="w-full px-2 py-1 text-xs font-mono border rounded" value={getProp(ctrl, "axisLabel", "")} onchange={(e) => onPropertyChange?.("axisLabel", e.target.value)} />
            </div>
          {/if}
          {#if (ctrl.control_type || ctrl.type) === "subreport"}
            <div class="space-y-2 pt-2 border-t border-slate-200 dark:border-slate-800">
              <span class="text-[11px] font-semibold uppercase tracking-wider text-slate-500">Subreport</span>
              <label class="text-[10px] text-slate-500 block">reportName</label>
              <input class="w-full px-2 py-1 text-xs font-mono border rounded" value={getProp(ctrl, "reportName", "")} onchange={(e) => onPropertyChange?.("reportName", e.target.value)} />
              <label class="text-[10px] text-slate-500 block">paramMap (JSON child←parent)</label>
              <input class="w-full px-2 py-1 text-xs font-mono border rounded" placeholder={'{"ChildParam":"=Fields!x.Value"}'} value={getProp(ctrl, "paramMap", "")} onchange={(e) => onPropertyChange?.("paramMap", e.target.value)} />
              <label class="text-[10px] text-slate-500 block">overflowPolicy</label>
              <select class="w-full px-2 py-1 text-xs border rounded" value={getProp(ctrl, "overflowPolicy", "clip")} onchange={(e) => onPropertyChange?.("overflowPolicy", e.target.value)}>
                <option value="clip">clip</option>
                <option value="pagebreak">pagebreak</option>
                <option value="error">error (keepTogether)</option>
              </select>
            </div>
          {/if}
          {#if (ctrl.control_type || ctrl.type) === "tablix"}
            <div class="space-y-2 pt-2 border-t border-slate-200 dark:border-slate-800">
              <span class="text-[11px] font-semibold uppercase tracking-wider text-slate-500">Tablix groups</span>
              <label class="text-[10px] text-slate-500 block">rowGroup</label>
              <input class="w-full px-2 py-1 text-xs font-mono border rounded" value={getProp(ctrl, "rowGroup", "")} onchange={(e) => onPropertyChange?.("rowGroup", e.target.value)} />
              <label class="text-[10px] text-slate-500 block">drillPage (optional)</label>
              <input class="w-full px-2 py-1 text-xs font-mono border rounded" value={getProp(ctrl, "drillPage", "")} onchange={(e) => onPropertyChange?.("drillPage", e.target.value)} />
            </div>
          {/if}
              <!-- Format String -->
              <div>
                <label for="ctrl-format" class="text-[10px] text-slate-500 dark:text-slate-400 font-medium block mb-1">Format String</label>
                <div class="flex gap-1.5">
                  <input
                    id="ctrl-format"
                    type="text"
                    placeholder="e.g. $#,##0.00"
                    value={getProp(ctrl, "format", "")}
                    onchange={(e) => onPropertyChange?.("format", e.target.value)}
                    class="flex-1 px-2 py-1 text-xs bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100 font-mono focus:border-indigo-500 focus:outline-none"
                  />
                  <select
                    class="px-2 py-1 text-xs bg-slate-50 dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-700 dark:text-slate-200 focus:border-indigo-500 focus:outline-none cursor-pointer"
                    onchange={(e) => {
                      if (e.target.value !== undefined) {
                        onPropertyChange?.("format", e.target.value);
                      }
                    }}
                  >
                    <option value="">Presets...</option>
                    {#each formatPresets as p}
                      <option value={p.value}>{p.label}</option>
                    {/each}
                  </select>
                </div>
              </div>
            </div>
          </div>
        {/if}

        <!-- Section: Caption / Static Text -->
        <div class="space-y-2 pt-2 border-t border-slate-200 dark:border-slate-800">
          <label for="ctrl-caption" class="text-[11px] font-semibold uppercase tracking-wider text-slate-500 dark:text-slate-400 block">
            Caption / Text Value
          </label>
          <input
            id="ctrl-caption"
            type="text"
            placeholder="Display title or label text..."
            value={getProp(ctrl, "caption", "")}
            onchange={(e) => onPropertyChange?.("caption", e.target.value)}
            class="w-full px-2 py-1.5 text-xs bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100 focus:border-indigo-500 focus:outline-none"
          />
        </div>

        <!-- Section: Barcode Symbology -->
        
        {#if (ctrl.control_type || ctrl.type) === "image"}
          <div class="space-y-1.5">
            <label for="ctrl-image-source" class="text-[10px] text-slate-500 dark:text-slate-400 font-medium block mb-1">Image Source (logoUrl / path / data URI)</label>
            <input
              id="ctrl-image-source"
              type="text"
              value={getProp(ctrl, "source", getProp(ctrl, "sourceExpr", ""))}
              onchange={(e) => { onPropertyChange?.("source", e.target.value); onPropertyChange?.("sourceExpr", e.target.value); }}
              class="w-full text-xs px-2 py-1.5 rounded-md border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-950"
              placeholder="logoUrl or data:image/png;base64,..."
            />
          </div>
        {/if}
        {#if (ctrl.control_type || ctrl.type) === "barcode"}
          <div class="space-y-2 pt-2 border-t border-slate-200 dark:border-slate-800">
            <span class="text-[11px] font-semibold uppercase tracking-wider text-slate-500 dark:text-slate-400 flex items-center gap-1">
              <QrCode class="w-3 h-3 text-purple-600 dark:text-purple-400" />
              Barcode Symbology
            </span>
            <div class="space-y-2">
              <div>
                <label for="ctrl-symbology" class="text-[10px] text-slate-500 dark:text-slate-400 font-medium block mb-1">Symbology Standard</label>
                <select
                  id="ctrl-symbology"
                  value={getProp(ctrl, "barcodeFormat", getProp(ctrl, "symbology", "Code128"))}
                  onchange={(e) => onPropertyChange?.("barcodeFormat", e.target.value)}
                  class="w-full px-2 py-1.5 text-xs bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100 focus:border-indigo-500 focus:outline-none"
                >
                  {#each barcodeSymbologies as b}
                    <option value={b.value}>{b.label}</option>
                  {/each}
                </select>
              </div>
            </div>
          </div>
        {/if}

        <!-- Section: Typography & Styling -->
        <div class="space-y-2 pt-2 border-t border-slate-200 dark:border-slate-800">
          <span class="text-[11px] font-semibold uppercase tracking-wider text-slate-500 dark:text-slate-400 flex items-center gap-1">
            <Type class="w-3 h-3 text-amber-600 dark:text-amber-400" />
            Typography & Alignment
          </span>
          <div class="grid grid-cols-2 gap-2">
            <div>
              <label for="ctrl-fontsize" class="text-[10px] text-slate-500 dark:text-slate-400 font-medium block mb-1">Font Size</label>
              <select
                id="ctrl-fontsize"
                value={getProp(ctrl, "fontSize", "10pt")}
                onchange={(e) => onPropertyChange?.("fontSize", e.target.value)}
                class="w-full px-2 py-1 text-xs bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100 focus:border-indigo-500 focus:outline-none"
              >
                {#each ["8pt", "9pt", "10pt", "11pt", "12pt", "14pt", "16pt", "18pt", "24pt"] as sz}
                  <option value={sz}>{sz}</option>
                {/each}
              </select>
            </div>

            <div>
              <label for="ctrl-fontweight" class="text-[10px] text-slate-500 dark:text-slate-400 font-medium block mb-1">Weight</label>
              <select
                id="ctrl-fontweight"
                value={getProp(ctrl, "fontWeight", "normal")}
                onchange={(e) => onPropertyChange?.("fontWeight", e.target.value)}
                class="w-full px-2 py-1 text-xs bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100 focus:border-indigo-500 focus:outline-none"
              >
                <option value="normal">Normal</option>
                <option value="bold">Bold</option>
                <option value="600">Semi-Bold</option>
              </select>
            </div>
          </div>

          <!-- Alignment Buttons -->
          <div>
            <span class="text-[10px] text-slate-500 dark:text-slate-400 font-medium block mb-1">Text Alignment</span>
            <div class="grid grid-cols-3 gap-1 bg-slate-100 dark:bg-slate-800 p-1 rounded-md border border-slate-200 dark:border-slate-700">
              <button
                class="py-1 flex items-center justify-center rounded text-slate-600 dark:text-slate-300 hover:text-slate-900 dark:hover:text-white {getProp(ctrl, 'textAlign') === 'left' ? 'bg-white dark:bg-slate-700 shadow-xs font-bold text-indigo-600 dark:text-indigo-300' : 'hover:bg-slate-200/60 dark:hover:bg-slate-700/60'}"
                onclick={() => onPropertyChange?.("textAlign", "left")}
                title="Align Left"
              >
                <AlignLeft class="w-3.5 h-3.5" />
              </button>
              <button
                class="py-1 flex items-center justify-center rounded text-slate-600 dark:text-slate-300 hover:text-slate-900 dark:hover:text-white {getProp(ctrl, 'textAlign') === 'center' ? 'bg-white dark:bg-slate-700 shadow-xs font-bold text-indigo-600 dark:text-indigo-300' : 'hover:bg-slate-200/60 dark:hover:bg-slate-700/60'}"
                onclick={() => onPropertyChange?.("textAlign", "center")}
                title="Align Center"
              >
                <AlignCenter class="w-3.5 h-3.5" />
              </button>
              <button
                class="py-1 flex items-center justify-center rounded text-slate-600 dark:text-slate-300 hover:text-slate-900 dark:hover:text-white {getProp(ctrl, 'textAlign') === 'right' ? 'bg-white dark:bg-slate-700 shadow-xs font-bold text-indigo-600 dark:text-indigo-300' : 'hover:bg-slate-200/60 dark:hover:bg-slate-700/60'}"
                onclick={() => onPropertyChange?.("textAlign", "right")}
                title="Align Right"
              >
                <AlignRight class="w-3.5 h-3.5" />
              </button>
            </div>
          </div>
        </div>

        <!-- Delete Action -->
        <div class="pt-4 border-t border-slate-200 dark:border-slate-800">
          <button
            class="w-full text-xs py-1.5 flex items-center justify-center gap-1.5 bg-rose-50 hover:bg-rose-100 dark:bg-rose-950/40 dark:hover:bg-rose-900/50 border border-rose-200 dark:border-rose-900/60 text-rose-700 dark:text-rose-300 font-medium rounded-md transition cursor-pointer"
            onclick={onDelete}
          >
            <Trash2 class="w-3.5 h-3.5" />
            Delete Control
          </button>
        </div>
      </div>

    {:else if selectedNode.type === "band"}
      <!-- BAND INSPECTOR -->
      {@const band = selectedNode.band}

      <div class="space-y-4">
        <!-- Identity Card -->
        <div class="bg-slate-50 dark:bg-slate-800/50 p-2.5 rounded-lg border border-slate-200 dark:border-slate-700/60 space-y-1">
          <div class="flex items-center justify-between">
            <span class="text-xs font-semibold text-slate-900 dark:text-slate-100">{band.name}</span>
            <Badge variant="outline" class="text-[10px] bg-amber-50 dark:bg-amber-950/40 text-amber-800 dark:text-amber-300 border-amber-200 dark:border-amber-800">
              {band.band_type || band.type || "Band"}
            </Badge>
          </div>
          <div class="text-[10px] text-slate-500 dark:text-slate-400">
            Controls inside: <span class="text-indigo-600 dark:text-indigo-400 font-mono font-medium">{band.controls?.length || 0}</span>
          </div>
        </div>

        <!-- Section: Band Geometry -->
        <div class="space-y-2">
          <label for="band-height" class="text-[11px] font-semibold uppercase tracking-wider text-slate-500 dark:text-slate-400 block">
            Band Height (mm)
          </label>
          <input
            id="band-height"
            type="text"
            value={getProp(band, "height", "20mm")}
            onchange={(e) => onPropertyChange?.("height", e.target.value)}
            class="w-full px-2 py-1 text-xs bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100 font-mono focus:border-indigo-500 focus:outline-none"
          />
        </div>

        <!-- Section: Pagination & Behavior -->
        <div class="space-y-2 pt-2 border-t border-slate-200 dark:border-slate-800">
          <span class="text-[11px] font-semibold uppercase tracking-wider text-slate-500 dark:text-slate-400 block">
            Pagination & Layout Rules
          </span>
          <div class="space-y-2">
            <label class="flex items-center gap-2 cursor-pointer text-slate-700 dark:text-slate-200">
              <input
                type="checkbox"
                checked={getProp(band, "printOnEveryPage", "false") === "true"}
                onchange={(e) => onPropertyChange?.("printOnEveryPage", String(e.target.checked))}
                class="rounded border-slate-300 text-indigo-600 focus:ring-indigo-500"
              />
              <span class="text-xs">Print On Every Page</span>
            </label>

            <label class="flex items-center gap-2 cursor-pointer text-slate-700 dark:text-slate-200">
              <input
                type="checkbox"
                checked={getProp(band, "keepTogether", "false") === "true"}
                onchange={(e) => onPropertyChange?.("keepTogether", String(e.target.checked))}
                class="rounded border-slate-300 text-indigo-600 focus:ring-indigo-500"
              />
              <span class="text-xs">Keep Band Together (No page split)</span>
            </label>

            <label class="flex items-center gap-2 cursor-pointer text-slate-700 dark:text-slate-200">
              <input
                type="checkbox"
                checked={getProp(band, "printAtBottom", "false") === "true"}
                onchange={(e) => onPropertyChange?.("printAtBottom", String(e.target.checked))}
                class="rounded border-slate-300 text-indigo-600 focus:ring-indigo-500"
              />
              <span class="text-xs">Print At Absolute Bottom of Page</span>
            </label>
          </div>
        </div>

        <!-- Quick Add Control To This Band -->
        <div class="space-y-2 pt-2 border-t border-slate-200 dark:border-slate-800">
          <span class="text-[11px] font-semibold uppercase tracking-wider text-slate-500 dark:text-slate-400 block">
            Insert Control Into This Band
          </span>
          <div class="grid grid-cols-2 gap-1.5">
            <button
              onclick={() => onAddControl?.("textbox")}
              class="px-2 py-1.5 text-xs bg-slate-50 hover:bg-slate-100 dark:bg-slate-800 dark:hover:bg-slate-700 border border-slate-200 dark:border-slate-700 rounded-md text-left text-slate-700 dark:text-slate-200 transition font-medium"
            >
              + Textbox
            </button>
            <button
              onclick={() => onAddControl?.("label")}
              class="px-2 py-1.5 text-xs bg-slate-50 hover:bg-slate-100 dark:bg-slate-800 dark:hover:bg-slate-700 border border-slate-200 dark:border-slate-700 rounded-md text-left text-slate-700 dark:text-slate-200 transition font-medium"
            >
              + Label
            </button>
            <button
              onclick={() => onAddControl?.("barcode")}
              class="px-2 py-1.5 text-xs bg-slate-50 hover:bg-slate-100 dark:bg-slate-800 dark:hover:bg-slate-700 border border-slate-200 dark:border-slate-700 rounded-md text-left text-slate-700 dark:text-slate-200 transition font-medium"
            >
              + Barcode
            </button>
            <button
              onclick={() => onAddControl?.("image")}
              class="px-2 py-1.5 text-xs bg-slate-50 hover:bg-slate-100 dark:bg-slate-800 dark:hover:bg-slate-700 border border-slate-200 dark:border-slate-700 rounded-md text-left text-slate-700 dark:text-slate-200 transition font-medium"
            >
              + Image
            </button>
            <button
              onclick={() => onAddControl?.("line")}
              class="px-2 py-1.5 text-xs bg-slate-50 hover:bg-slate-100 dark:bg-slate-800 dark:hover:bg-slate-700 border border-slate-200 dark:border-slate-700 rounded-md text-left text-slate-700 dark:text-slate-200 transition font-medium"
            >
              + Line
            </button>
            <button
              onclick={() => onAddControl?.("pagebreak")}
              class="px-2 py-1.5 text-xs bg-slate-50 hover:bg-slate-100 dark:bg-slate-800 dark:hover:bg-slate-700 border border-slate-200 dark:border-slate-700 rounded-md text-left text-slate-700 dark:text-slate-200 transition font-medium"
            >
              + Page Break
            </button>
            <button onclick={() => onAddControl?.("tablix")} class="px-2 py-1.5 text-xs bg-slate-50 hover:bg-slate-100 dark:bg-slate-800 dark:hover:bg-slate-700 border border-slate-200 dark:border-slate-700 rounded-md text-left transition font-medium">+ Tablix</button>
            <button onclick={() => onAddControl?.("chart")} class="px-2 py-1.5 text-xs bg-slate-50 hover:bg-slate-100 dark:bg-slate-800 dark:hover:bg-slate-700 border border-slate-200 dark:border-slate-700 rounded-md text-left transition font-medium">+ Chart</button>
            <button onclick={() => onAddControl?.("checkbox")} class="px-2 py-1.5 text-xs bg-slate-50 hover:bg-slate-100 dark:bg-slate-800 dark:hover:bg-slate-700 border border-slate-200 dark:border-slate-700 rounded-md text-left transition font-medium">+ Checkbox</button>
            <button onclick={() => onAddControl?.("subreport")} class="px-2 py-1.5 text-xs bg-slate-50 hover:bg-slate-100 dark:bg-slate-800 dark:hover:bg-slate-700 border border-slate-200 dark:border-slate-700 rounded-md text-left transition font-medium">+ Subreport</button>
            <button onclick={() => onAddControl?.("box")} class="px-2 py-1.5 text-xs bg-slate-50 hover:bg-slate-100 dark:bg-slate-800 dark:hover:bg-slate-700 border border-slate-200 dark:border-slate-700 rounded-md text-left transition font-medium">+ Box</button>
          </div>
        </div>

        <!-- Delete Band Action -->
        <div class="pt-4 border-t border-slate-200 dark:border-slate-800">
          <button
            class="w-full text-xs py-1.5 flex items-center justify-center gap-1.5 bg-rose-50 hover:bg-rose-100 dark:bg-rose-950/40 dark:hover:bg-rose-900/50 border border-rose-200 dark:border-rose-900/60 text-rose-700 dark:text-rose-300 font-medium rounded-md transition cursor-pointer"
            onclick={onDelete}
          >
            <Trash2 class="w-3.5 h-3.5" />
            Delete Band
          </button>
        </div>
      </div>

    {:else if selectedNode.type === "report"}
      <!-- REPORT SETUP INSPECTOR -->
      {@const rep = selectedNode.report}

      <div class="space-y-4">
        <!-- Identity Card -->
        <div class="bg-slate-50 dark:bg-slate-800/50 p-2.5 rounded-lg border border-slate-200 dark:border-slate-700/60 space-y-1">
          <div class="text-xs font-semibold text-slate-900 dark:text-slate-100">{rep.name}</div>
          <div class="text-[10px] text-slate-500 dark:text-slate-400">Report Meta-Object Settings</div>
        </div>

        <div class="space-y-2">
          <label for="rep-caption" class="text-[10px] text-slate-500 dark:text-slate-400 font-medium block mb-1">Report Caption</label>
          <input
            id="rep-caption"
            type="text"
            value={getProp(rep, "caption", rep.name)}
            onchange={(e) => onPropertyChange?.("caption", e.target.value)}
            class="w-full px-2 py-1 text-xs bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100 focus:border-indigo-500 focus:outline-none"
          />
        </div>

        <div class="space-y-2">
          <label for="rep-usage-cat" class="text-[10px] text-slate-500 dark:text-slate-400 font-medium block mb-1">Usage Category</label>
          <select
            id="rep-usage-cat"
            value={getProp(rep, "usageCategory", "ReportsAndAnalysis")}
            onchange={(e) => onPropertyChange?.("usageCategory", e.target.value)}
            class="w-full px-2 py-1 text-xs bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100 focus:border-indigo-500 focus:outline-none"
          >
            <option value="ReportsAndAnalysis">Reports and Analysis</option>
            <option value="Documents">Documents / Invoices</option>
            <option value="Administration">System Administration</option>
            <option value="Tasks">Tasks</option>
            <option value="None">None (Hidden from Search)</option>
          </select>
        </div>

        <div class="space-y-2 pt-2 border-t border-slate-200 dark:border-slate-800">
          <span class="text-[11px] font-semibold uppercase tracking-wider text-slate-500 dark:text-slate-400 block">
            Paper & Page Dimensions
          </span>
          <div class="grid grid-cols-2 gap-2">
            <div>
              <span class="text-[10px] text-slate-500 dark:text-slate-400 font-medium block mb-1">Standard Size</span>
              <div class="px-2 py-1 text-xs bg-slate-50 dark:bg-slate-800 border border-slate-200 dark:border-slate-700 rounded text-slate-700 dark:text-slate-300 font-mono">
                A4 (210 &times; 297mm)
              </div>
            </div>
            <div>
              <span class="text-[10px] text-slate-500 dark:text-slate-400 font-medium block mb-1">Orientation</span>
              <div class="px-2 py-1 text-xs bg-slate-50 dark:bg-slate-800 border border-slate-200 dark:border-slate-700 rounded text-slate-700 dark:text-slate-300 font-mono">
                Portrait
              </div>
            </div>
          </div>
        </div>
      </div>
    {/if}
  </div>
</aside>

<ExpressionBuilder
  bind:open={exprOpen}
  value={selectedNode?.type === "control" ? getProp(selectedNode.control, exprTarget, "") : ""}
  fields={availableColumns().map((c) => c.expr || c.label).filter(Boolean)}
  parameters={(Array.isArray(reportParameters) ? reportParameters : []).map((p) => (typeof p === "string" ? p : p.name)).filter(Boolean)}
  onApply={(v) => onPropertyChange?.(exprTarget, v.startsWith("=") ? v : `=${v}`)}
/>
