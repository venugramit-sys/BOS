<script>
  /**
   * Enterprise Report Viewer (Svelte 5 runes).
   * - Print Preview: same PDF bytes as Export PDF (iframe).
   * - Layout debug: JSON paginated paper/matrix view.
   * - Export PDF/Excel/Word/CSV; mobile Web Share when available.
   * Drill-through: layout-debug text with drillPage calls onNavigate({ page, filter }).
   */
  import { onMount, onDestroy } from "svelte";
  import {
    ChevronLeft, ChevronRight, ChevronsLeft, ChevronsRight,
    ZoomIn, ZoomOut, Maximize2, Search, Download, Printer,
    Filter, FileText, Table, Layers, ArrowLeft, RefreshCw,
    Share2, Check, Copy
  } from "lucide-svelte";
  import { Button, Spinner, Tabs, SplitButton } from "$lib/bos-ui/index.js";
  import ReportRequestDialog from "./ReportRequestDialog.svelte";

  let {
    reportName = "",
    payload = null,
    reportDef = null,
    onClose = null,
    /** @type {null | ((nav: { page: string, filter?: string, text?: string }) => void)} */
    onNavigate = null,
  } = $props();

  let loading = $state(true);
  let error = $state(null);
  let reportData = $state(null);
  let viewMode = $state("pdf");
  let pdfUrl = $state(null);
  let pdfBlob = $state(null);

  let currentPage = $state(1);
  let zoomLevel = $state(1.0);
  let searchQuery = $state("");
  let isRequestDialogOpen = $state(false);
  let isExportMenuOpen = $state(false);

  onMount(() => { executeReport(); });

  onDestroy(() => {
    if (pdfUrl) window.URL.revokeObjectURL(pdfUrl);
  });

  async function fetchPdfBlob() {
    const res = await fetch(`/api/v1/reports/${encodeURIComponent(reportName)}/execute`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ ...(payload || {}), format: "pdf" }),
    });
    if (!res.ok) throw new Error(`PDF execution failed: ${res.statusText}`);
    return await res.blob();
  }

  async function executeReport() {
    loading = true;
    error = null;
    try {
      const [jsonRes, blob] = await Promise.all([
        fetch(`/api/v1/reports/${encodeURIComponent(reportName)}/execute`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ ...(payload || {}), format: "json" }),
        }),
        fetchPdfBlob(),
      ]);
      if (!jsonRes.ok) throw new Error(`Report execution failed: ${jsonRes.statusText}`);
      reportData = await jsonRes.json();
      currentPage = 1;
      if (pdfUrl) window.URL.revokeObjectURL(pdfUrl);
      pdfBlob = blob;
      pdfUrl = window.URL.createObjectURL(blob);
    } catch (e) {
      error = e.message;
    } finally {
      loading = false;
    }
  }

  function handleDrill(elem) {
    if (!elem?.drill_page || typeof onNavigate !== 'function') return;
    onNavigate({
      page: elem.drill_page,
      filter: elem.drill_filter || undefined,
      text: elem.text,
    });
  }

    function handleZoom(delta) {
    zoomLevel = Math.max(0.5, Math.min(2.0, zoomLevel + delta));
  }

  function downloadBlob(blob, filename) {
    const url = window.URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = filename;
    document.body.appendChild(a);
    a.click();
    a.remove();
    window.URL.revokeObjectURL(url);
  }

  async function handleExport(format) {
    isExportMenuOpen = false;
    try {
      if (format === "pdf" && pdfBlob) {
        downloadBlob(pdfBlob, `${reportName}.pdf`);
        return;
      }
      const res = await fetch(`/api/v1/reports/${encodeURIComponent(reportName)}/execute`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ...(payload || {}), format }),
      });
      if (!res.ok) throw new Error(res.statusText);
      downloadBlob(await res.blob(), `${reportName}.${format}`);
    } catch (err) {
      alert(`Export failed: ${err.message}`);
    }
  }

  async function handleShare() {
    try {
      const blob = pdfBlob || (await fetchPdfBlob());
      const file = new File([blob], `${reportName}.pdf`, { type: "application/pdf" });
      if (navigator.share && navigator.canShare?.({ files: [file] })) {
        await navigator.share({ title: reportName, files: [file] });
        return;
      }
      downloadBlob(blob, `${reportName}.pdf`);
    } catch (err) {
      if (err?.name !== "AbortError") alert(`Share failed: ${err.message}`);
    }
  }

  function handlePrint() {
    if (viewMode === "pdf" && pdfUrl) {
      const w = window.open(pdfUrl);
      w?.addEventListener("load", () => w.print());
      return;
    }
    window.print();
  }

  let totalPages = $derived(reportData?.paginated?.total_pages || 1);
  let currentPageData = $derived(
    reportData?.paginated?.pages?.find((p) => p.page_number === currentPage) ||
    reportData?.paginated?.pages?.[0]
  );
  let flattenedRows = $derived(reportData?.dataset?.flattened_rows || []);
</script>

<div class="flex flex-col h-full w-full bg-slate-50 dark:bg-slate-950 text-slate-800 dark:text-slate-100 select-none overflow-hidden">
  <!-- Top Navigation & Action Toolbar -->
  <header class="h-13 bg-white dark:bg-slate-900 border-b border-slate-200 dark:border-slate-800 px-4 flex items-center justify-between gap-4 shrink-0 shadow-xs">
    <!-- Left: Back & Title -->
    <div class="flex items-center gap-3">
      {#if onClose}
        <button
          onclick={onClose}
          class="p-1.5 text-slate-500 hover:text-slate-900 dark:text-slate-400 dark:hover:text-white hover:bg-slate-100 dark:hover:bg-slate-800 rounded-lg transition"
          title="Back to Designer"
        >
          <ArrowLeft class="w-4 h-4" />
        </button>
      {/if}

      <div class="flex items-center gap-2">
        <div class="w-7 h-7 rounded-lg bg-blue-50 dark:bg-blue-950/60 border border-blue-200/70 dark:border-blue-800/60 flex items-center justify-center text-blue-600 dark:text-blue-400">
          <FileText class="w-4 h-4" />
        </div>
        <div>
          <h1 class="text-xs font-semibold text-slate-900 dark:text-white tracking-wide leading-tight">
            {reportDef?.caption || reportName}
          </h1>
          <span class="text-[10px] text-slate-500 dark:text-slate-400">
            {reportData?.dataset?.total_records || 0} records &bull; {reportData?.dataset?.execution_time_utc ? new Date(reportData.dataset.execution_time_utc).toLocaleTimeString() : ''}
          </span>
        </div>
      </div>
    </div>

    <!-- Center: View Mode, Paging & Zoom -->
    <div class="flex items-center gap-3">
      <!-- View Mode Switcher -->
      <Tabs
        items={[
          { id: "pdf", label: "Print Preview" },
          { id: "paper", label: "Layout Debug" },
          { id: "matrix", label: "Data Matrix" }
        ]}
        bind:value={viewMode}
        variant="pills"
        size="xs"
      />

      {#if viewMode === 'paper'}
        <!-- Page Navigation Buttons -->
        <div class="flex items-center gap-1 bg-slate-100 dark:bg-slate-800 px-2 py-1 rounded-lg border border-slate-200 dark:border-slate-700">
          <button
            disabled={currentPage <= 1}
            onclick={() => currentPage = 1}
            class="p-1 text-slate-500 hover:text-slate-900 dark:text-slate-400 dark:hover:text-white disabled:opacity-30 transition"
            title="First Page"
          >
            <ChevronsLeft class="w-3.5 h-3.5" />
          </button>
          <button
            disabled={currentPage <= 1}
            onclick={() => currentPage--}
            class="p-1 text-slate-500 hover:text-slate-900 dark:text-slate-400 dark:hover:text-white disabled:opacity-30 transition"
            title="Previous Page"
          >
            <ChevronLeft class="w-3.5 h-3.5" />
          </button>

          <span class="text-xs text-slate-700 dark:text-slate-200 font-medium px-2">
            Page {currentPage} of {totalPages}
          </span>

          <button
            disabled={currentPage >= totalPages}
            onclick={() => currentPage++}
            class="p-1 text-slate-500 hover:text-slate-900 dark:text-slate-400 dark:hover:text-white disabled:opacity-30 transition"
            title="Next Page"
          >
            <ChevronRight class="w-3.5 h-3.5" />
          </button>
          <button
            disabled={currentPage >= totalPages}
            onclick={() => currentPage = totalPages}
            class="p-1 text-slate-500 hover:text-slate-900 dark:text-slate-400 dark:hover:text-white disabled:opacity-30 transition"
            title="Last Page"
          >
            <ChevronsRight class="w-3.5 h-3.5" />
          </button>
        </div>

        <!-- Zoom Controls -->
        <div class="flex items-center gap-1 bg-slate-100 dark:bg-slate-800 px-2 py-1 rounded-lg border border-slate-200 dark:border-slate-700">
          <button
            onclick={() => handleZoom(-0.1)}
            class="p-1 text-slate-500 hover:text-slate-900 dark:text-slate-400 dark:hover:text-white transition"
            title="Zoom Out"
          >
            <ZoomOut class="w-3.5 h-3.5" />
          </button>
          <span class="text-xs text-slate-700 dark:text-slate-200 font-mono w-12 text-center">
            {Math.round(zoomLevel * 100)}%
          </span>
          <button
            onclick={() => handleZoom(0.1)}
            class="p-1 text-slate-500 hover:text-slate-900 dark:text-slate-400 dark:hover:text-white transition"
            title="Zoom In"
          >
            <ZoomIn class="w-3.5 h-3.5" />
          </button>
          <button
            onclick={() => zoomLevel = 1.0}
            class="text-[10px] text-slate-500 hover:text-slate-900 dark:text-slate-400 dark:hover:text-white px-1.5 py-0.5 rounded transition"
            title="Reset Zoom"
          >
            100%
          </button>
        </div>
      {/if}
    </div>

    <!-- Right: Search, Filter Parameters & Export -->
    <div class="flex items-center gap-2">
      <!-- Search Input -->
      <div class="relative w-44">
        <Search class="w-3.5 h-3.5 text-slate-400 absolute left-2.5 top-2" />
        <input
          type="text"
          bind:value={searchQuery}
          placeholder="Search text..."
          class="w-full pl-8 pr-3 py-1 text-xs bg-slate-50 dark:bg-slate-800 border border-slate-200 dark:border-slate-700 rounded-lg text-slate-800 dark:text-white placeholder-slate-400 focus:outline-none focus:border-blue-500"
        />
      </div>

      <!-- Modify Criteria / Filters Button -->
      <button
        onclick={() => isRequestDialogOpen = true}
        class="px-2.5 py-1.5 text-xs text-slate-700 dark:text-slate-200 hover:bg-slate-100 dark:hover:bg-slate-800 bg-white dark:bg-slate-900 rounded-lg border border-slate-200 dark:border-slate-700 flex items-center gap-1.5 transition"
        title="Adjust filters and parameters"
      >
        <Filter class="w-3.5 h-3.5 text-blue-600 dark:text-blue-400" />
        Criteria
      </button>

      <!-- Share PDF -->
      <button
        type="button"
        onclick={handleShare}
        class="p-1.5 text-slate-600 dark:text-slate-300 hover:text-slate-900 dark:hover:text-white bg-white dark:bg-slate-900 hover:bg-slate-100 dark:hover:bg-slate-800 rounded-lg border border-slate-200 dark:border-slate-700 transition"
        title="Share PDF"
      >
        <Share2 class="w-4 h-4" />
      </button>

      <!-- Print Button -->
      <button
        type="button"
        onclick={handlePrint}
        class="p-1.5 text-slate-600 dark:text-slate-300 hover:text-slate-900 dark:hover:text-white bg-white dark:bg-slate-900 hover:bg-slate-100 dark:hover:bg-slate-800 rounded-lg border border-slate-200 dark:border-slate-700 transition"
        title="Print Document"
      >
        <Printer class="w-4 h-4" />
      </button>

      <!-- Export Dropdown -->
      <SplitButton
        label="Export"
        icon={Download}
        variant="primary"
        size="xs"
        items={[
          { id: "pdf", label: "Download PDF (.pdf)", icon: FileText, onclick: () => handleExport("pdf") },
          { id: "xlsx", label: "Export Excel (.xlsx)", icon: FileText, onclick: () => handleExport("xlsx") },
          { id: "docx", label: "Export Word (.docx)", icon: FileText, onclick: () => handleExport("docx") },
          { id: "csv", label: "Export CSV (.csv)", icon: Table, onclick: () => handleExport("csv") },
        ]}
        onclick={() => handleExport("pdf")}
      />
    </div>
  </header>

  <!-- Main Viewport Body -->
  <main class="flex-1 overflow-auto bg-slate-100/90 dark:bg-slate-950 flex justify-center p-8 relative">
    {#if loading}
      <div class="flex flex-col items-center justify-center my-auto gap-3">
        <Spinner class="w-8 h-8 text-blue-600" />
        <span class="text-xs text-slate-500 dark:text-slate-400 font-medium tracking-wide">Executing report queries and paginating layout...</span>
      </div>
    {:else if error}
      <div class="p-6 bg-red-50 dark:bg-red-950/40 border border-red-200 dark:border-red-800/60 rounded-xl text-red-700 dark:text-red-200 text-xs max-w-lg my-auto space-y-2">
        <div class="font-semibold text-sm">Failed to execute report</div>
        <div class="text-red-600 dark:text-red-300">{error}</div>
        <Button variant="ghost" onclick={executeReport} class="mt-2 text-xs">
          <RefreshCw class="w-3.5 h-3.5 mr-1" /> Retry
        </Button>
      </div>
    {:else if viewMode === "pdf"}
      <div class="w-full h-full min-h-[70vh] -m-8">
        {#if pdfUrl}
          <iframe title="PDF Print Preview" src={pdfUrl} class="w-full h-full min-h-[70vh] border-0 bg-white"></iframe>
        {:else}
          <div class="h-full flex items-center justify-center text-sm text-slate-500">No PDF preview</div>
        {/if}
      </div>
    {:else if viewMode === "paper"}
      <!-- Paginated Paper Sheet View -->
      {#if currentPageData}
        <div
          class="bg-white text-slate-900 shadow-xl border border-slate-200/80 relative transition-transform origin-top select-text print:shadow-none print:m-0"
          style="
            width: {currentPageData.width_pt}pt;
            min-height: {currentPageData.height_pt}pt;
            transform: scale({zoomLevel});
          "
        >
          {#each currentPageData.elements as elem}
            {#if elem.type === 'text'}
              <div
                class="absolute overflow-hidden whitespace-nowrap text-ellipsis"
                class:cursor-pointer={!!elem.drill_page}
                class:underline={!!elem.drill_page}
                role={elem.drill_page ? 'link' : undefined}
                tabindex={elem.drill_page ? 0 : undefined}
                onclick={() => handleDrill(elem)}
                onkeydown={(e) => { if (elem.drill_page && (e.key === 'Enter' || e.key === ' ')) { e.preventDefault(); handleDrill(elem); } }}
                style="
                  left: {elem.x}pt;
                  top: {elem.y}pt;
                  width: {elem.width}pt;
                  height: {elem.height}pt;
                  font-family: {elem.font_family}, sans-serif;
                  font-size: {elem.font_size}pt;
                  font-weight: {elem.font_weight};
                  font-style: {elem.font_style};
                  color: {elem.color};
                  text-align: {elem.align};
                  line-height: 1.2;
                "
              >
                {#if searchQuery && elem.text.toLowerCase().includes(searchQuery.toLowerCase())}
                  <mark class="bg-yellow-300 text-black px-0.5 rounded">{elem.text}</mark>
                {:else}
                  {elem.text}
                {/if}
              </div>
            {:else if elem.type === 'rect'}
              <div
                class="absolute"
                style="
                  left: {elem.x}pt;
                  top: {elem.y}pt;
                  width: {elem.width}pt;
                  height: {elem.height}pt;
                  background-color: {elem.fill_color || 'transparent'};
                  border: {elem.border_width}pt solid {elem.border_color || 'transparent'};
                "
              ></div>
            {:else if elem.type === 'line'}
              <div
                class="absolute"
                style="
                  left: {elem.x1}pt;
                  top: {elem.y1}pt;
                  width: {elem.x2 - elem.x1}pt;
                  height: {elem.line_width}pt;
                  background-color: {elem.color};
                "
              ></div>
            {:else if elem.type === 'barcode'}
              <div
                class="absolute flex flex-col items-center justify-center border border-slate-400 bg-slate-50 text-[9px] font-mono"
                style="
                  left: {elem.x}pt;
                  top: {elem.y}pt;
                  width: {elem.width}pt;
                  height: {elem.height}pt;
                "
              >
                <div class="tracking-widest font-bold">|||| | | ||||| || |||</div>
                <span>{elem.data}</span>
              </div>
            {/if}
          {/each}
        </div>
      {/if}
    {:else}
      <!-- Continuous Web Data Matrix View -->
      <div class="w-full max-w-6xl bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 rounded-xl overflow-hidden flex flex-col shadow-sm">
        <div class="px-6 py-4 border-b border-slate-200 dark:border-slate-800 flex items-center justify-between">
          <div class="text-xs font-semibold text-slate-800 dark:text-white tracking-wide">
            Tabular Dataset Rows ({flattenedRows.length} records)
          </div>
        </div>

        <div class="overflow-x-auto">
          {#if flattenedRows.length > 0}
            <table class="w-full text-left text-xs border-collapse">
              <thead>
                <tr class="bg-slate-50 dark:bg-slate-800/70 border-b border-slate-200 dark:border-slate-800 text-slate-600 dark:text-slate-300 font-semibold uppercase tracking-wider text-[11px]">
                  {#each Object.keys(flattenedRows[0]) as header}
                    <th class="px-4 py-3">{header.replace(/_/g, ' ')}</th>
                  {/each}
                </tr>
              </thead>
              <tbody class="divide-y divide-slate-200 dark:divide-slate-800">
                {#each flattenedRows as row, idx}
                  <tr class="hover:bg-blue-50/40 dark:hover:bg-slate-800/40 transition {idx % 2 === 0 ? 'bg-white dark:bg-slate-900' : 'bg-slate-50/50 dark:bg-slate-900/50'}">
                    {#each Object.values(row) as cell}
                      <td class="px-4 py-2.5 text-slate-700 dark:text-slate-200 font-mono">
                        {cell !== null && cell !== undefined ? String(cell) : '-'}
                      </td>
                    {/each}
                  </tr>
                {/each}
              </tbody>
            </table>
          {:else}
            <div class="p-12 text-center text-xs text-slate-500 dark:text-slate-400">
              No records returned for the current filter criteria. Click <strong>Criteria</strong> above to adjust parameters or filters.
            </div>
          {/if}
        </div>
      </div>
    {/if}
  </main>

  <!-- Re-trigger Request Dialog -->
  <ReportRequestDialog
    bind:isOpen={isRequestDialogOpen}
    {reportName}
    onPreview={(updated) => {
      payload = updated.payload;
      executeReport();
    }}
  />
</div>
