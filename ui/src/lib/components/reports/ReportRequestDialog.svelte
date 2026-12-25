<script>
  /**
   * Enterprise Report Request Dialog (Svelte 5 runes).
   * Inspired by Dynamics 365 BC Request Pages.
   * Auto-synthesizes Option controls and Request Filter Fields with smart criteria tokens.
   */
  import { onMount } from "svelte";
  import { FileText, Filter, Download, Eye, X, Calendar, RefreshCw, Check, Sparkles, Layers } from "lucide-svelte";
  import { Button, Input, Select, Spinner, Dialog, Banner, Tabs } from "$lib/bos-ui/index.js";

  let {
    reportName = "",
    isOpen = $bindable(false),
    onPreview = null,
    onClose = null,
  } = $props();

  let loading = $state(true);
  let estimating = $state(false);
  let error = $state(null);
  let reportDef = $state(null);
  let activeTab = $state("options"); // "options" | "destination"

  let parameters = $state({});
  let filters = $state({});
  let selectedLayout = $state("");
  let selectedFormat = $state("preview"); // "preview" | "pdf" | "xlsx" | "docx" | "csv"
  let estimatedCount = $state(null);
  let saveValues = $state(true);
  let scheduleEnabled = $state(false);
  let emailTo = $state("");
  let emailSubject = $state("");
  let scheduling = $state(false);

  // Load report definition on open
  $effect(() => {
    if (isOpen && reportName) {
      loadReportDefinition();
    }
  });

  async function loadReportDefinition() {
    loading = true;
    error = null;
    try {
      const res = await fetch(`/api/v1/reports/${encodeURIComponent(reportName)}/definition`);
      if (!res.ok) {
        throw new Error(`Failed to load report definition: ${res.statusText}`);
      }
      const data = await res.json();
      reportDef = data;

      // Initialize default parameters
      const initialParams = {};
      for (const p of data.parameters || []) {
        if (p.data_type === "Boolean" || p.param_type === "Boolean" || p.data_type === "bool") {
          initialParams[p.name] = p.default_value === true || p.default_value === "true";
        } else {
          initialParams[p.name] = p.default_value !== undefined && p.default_value !== null ? p.default_value : "";
        }
      }
      parameters = initialParams;

      // Initialize filter fields from DataItems
      const initialFilters = {};
      for (const di of data.dataItems || []) {
        for (const f of di.request_filter_fields || []) {
          initialFilters[f] = "";
        }
      }
      filters = initialFilters;

      // Select default layout
      if (data.layouts && data.layouts.length > 0) {
        selectedLayout = data.layouts[0].name;
      }

      // Restore saved values if available
      if (typeof localStorage !== "undefined") {
        const saved = localStorage.getItem(`bos_report_params_${reportName}`);
        if (saved) {
          try {
            const parsed = JSON.parse(saved);
            parameters = { ...parameters, ...(parsed.parameters || {}) };
            filters = { ...filters, ...(parsed.filters || {}) };
          } catch (_) {}
        }
      }

      // Estimate initial row count
      estimateRowCount();
    } catch (e) {
      error = e.message;
    } finally {
      loading = false;
    }
  }

  async function estimateRowCount() {
    if (!reportName) return;
    estimating = true;
    try {
      const res = await fetch(`/api/v1/reports/${encodeURIComponent(reportName)}/estimate`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ parameters, filters }),
      });
      if (res.ok) {
        const data = await res.json();
        estimatedCount = data.estimated_rows;
      }
    } catch (_) {
    } finally {
      estimating = false;
    }
  }

  function isDateField(key) {
    if (!key) return false;
    const k = key.toLowerCase();
    return k.includes("date") || k.includes("time") || k.endsWith("_at") || k.endsWith("_on");
  }

  function handleQuickDate(field, token) {
    filters[field] = token;
    estimateRowCount();
  }

  function saveValuesToStorage() {
    if (saveValues && typeof localStorage !== "undefined") {
      localStorage.setItem(
        `bos_report_params_${reportName}`,
        JSON.stringify({ parameters, filters })
      );
    }
  }

  async function handleRun(destination) {
    saveValuesToStorage();
    const payload = {
      parameters,
      filters,
      format: destination,
      layout_name: selectedLayout || undefined,
    };

    if (destination === "preview") {
      isOpen = false;
      onPreview?.({ reportName, payload, reportDef });
    } else {
      // Trigger instant file download
      try {
        const res = await fetch(`/api/v1/reports/${encodeURIComponent(reportName)}/execute`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(payload),
        });
        if (!res.ok) throw new Error("Export failed");
        const blob = await res.blob();
        const url = window.URL.createObjectURL(blob);
        const a = document.createElement("a");
        a.href = url;
        a.download = `${reportName}.${destination}`;
        document.body.appendChild(a);
        a.click();
        a.remove();
        window.URL.revokeObjectURL(url);
      } catch (err) {
        alert(`Export failed: ${err.message}`);
      }
    }
  }

  function handleClose() {
    isOpen = false;
    onClose?.();
  }

  async function handleSchedule() {
    const recipients = emailTo
      .split(/[,;\s]+/)
      .map((x) => x.trim())
      .filter(Boolean);
    if (!recipients.length) {
      alert("Enter at least one email recipient to schedule delivery.");
      return;
    }
    scheduling = true;
    try {
      const payload = {
        parameters,
        filters,
        format: selectedFormat === "preview" ? "pdf" : selectedFormat,
        layout_name: selectedLayout || undefined,
        emailTo: recipients,
        emailSubject: emailSubject || undefined,
      };
      const res = await fetch(`/api/v1/reports/${encodeURIComponent(reportName)}/schedule`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(payload),
      });
      if (!res.ok) {
        const text = await res.text();
        throw new Error(text || res.statusText);
      }
      const data = await res.json().catch(() => ({}));
      alert(`Report scheduled${data.job_id ? ` (job ${data.job_id})` : ""}.`);
      isOpen = false;
    } catch (err) {
      alert(`Schedule failed: ${err.message || err}`);
    } finally {
      scheduling = false;
    }
  }
</script>

<Dialog
  bind:open={isOpen}
  size="lg"
  title={reportDef?.caption || reportName || "Report Request"}
  description="Specify criteria, parameters, and output destination"
  onClose={handleClose}
>
  <!-- Navigation FastTabs -->
  <div class="px-6 pt-2 border-b border-slate-200 dark:border-slate-800">
    <Tabs
      items={[
        { id: "options", label: "Options & Filters" },
        { id: "destination", label: "Layout & Destination" }
      ]}
      bind:value={activeTab}
    />
  </div>

  <!-- Content Area -->
  <div class="p-6 overflow-y-auto max-h-[60vh] space-y-6">
    {#if loading}
      <div class="flex flex-col items-center justify-center py-12 gap-3">
        <Spinner class="w-7 h-7 text-blue-600" />
        <p class="text-xs text-slate-500 dark:text-slate-400">Loading report parameters and catalog filters...</p>
      </div>
    {:else if error}
      <Banner tone="danger" title={error} />
        {:else}
          {#if activeTab === 'options'}
            <!-- Report Parameters FastTab -->
            {#if reportDef?.parameters && reportDef.parameters.length > 0}
                {#if reportDef?.parameters?.some((p) => (p.name || '').toLowerCase() === 'companyscope')}
                  <div class="space-y-2 p-3 rounded-lg border border-slate-200 dark:border-slate-800 bg-slate-50/50 dark:bg-slate-900/40">
                    <div class="text-xs font-semibold text-slate-700 dark:text-slate-200">Company scope</div>
                    <select
                      class="w-full px-3 py-2 text-xs border rounded-lg bg-white dark:bg-slate-900"
                      value={parameters.companyScope || parameters.CompanyScope || 'Current'}
                      onchange={(e) => { parameters = { ...parameters, companyScope: e.target.value }; }}
                    >
                      <option value="Current">Current company</option>
                      <option value="Selected">Selected companies</option>
                      <option value="All">All companies (tenant RLS)</option>
                    </select>
                    {#if (parameters.companyScope || '').toLowerCase() === 'selected'}
                      <input
                        class="w-full px-3 py-2 text-xs border rounded-lg font-mono"
                        placeholder="company UUIDs, comma-separated"
                        value={parameters.companyIds || ''}
                        oninput={(e) => { parameters = { ...parameters, companyIds: e.target.value }; }}
                      />
                    {/if}
                  </div>
                {/if}

              <div class="space-y-3">
                <h3 class="text-xs font-semibold uppercase tracking-wider text-slate-500 dark:text-slate-400 flex items-center gap-2">
                  <Sparkles class="w-3.5 h-3.5 text-blue-600 dark:text-blue-400" />
                  Report Parameters
                </h3>
                <div class="grid grid-cols-2 gap-4 bg-slate-50 dark:bg-slate-800/50 p-4 rounded-lg border border-slate-200 dark:border-slate-800">
                  {#each reportDef.parameters as p}
                    <div class="space-y-1">
                      <label for={`param-${p.name}`} class="text-xs text-slate-700 dark:text-slate-300 font-medium">
                        {p.caption || p.name}
                      </label>
                      {#if p.data_type === 'Boolean' || p.data_type === 'bool'}
                        <div class="flex items-center gap-2 pt-1">
                          <input
                            id={`param-${p.name}`}
                            type="checkbox"
                            bind:checked={parameters[p.name]}
                            class="rounded border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700 text-blue-600 focus:ring-blue-500"
                          />
                          <span class="text-xs text-slate-600 dark:text-slate-400">{parameters[p.name] ? 'Yes' : 'No'}</span>
                        </div>
                      {:else}
                        <input
                          id={`param-${p.name}`}
                          type="text"
                          bind:value={parameters[p.name]}
                          placeholder={p.default_value !== undefined ? String(p.default_value) : ""}
                          class="w-full px-3 py-1.5 text-xs bg-white dark:bg-slate-900 border border-slate-300 dark:border-slate-700 rounded-md text-slate-800 dark:text-white focus:outline-none focus:border-blue-500"
                        />
                      {/if}
                    </div>
                  {/each}
                </div>
              </div>
            {/if}

            <!-- DataItem Filter Fields FastTab -->
            <div class="space-y-3">
              <div class="flex items-center justify-between">
                <h3 class="text-xs font-semibold uppercase tracking-wider text-slate-500 dark:text-slate-400 flex items-center gap-2">
                  <Filter class="w-3.5 h-3.5 text-emerald-600 dark:text-emerald-400" />
                  Filter Criteria
                </h3>
                <span class="text-[11px] text-slate-400 dark:text-slate-500">Supports .. (ranges), | (or), * (wildcard)</span>
              </div>

              {#if Object.keys(filters).length === 0}
                <div class="p-4 bg-slate-50 dark:bg-slate-800/50 rounded-lg border border-slate-200 dark:border-slate-800 text-center text-xs text-slate-500 dark:text-slate-400">
                  No specific filter fields configured. Entire dataset will be processed.
                </div>
              {:else}
                <div class="space-y-3 bg-slate-50 dark:bg-slate-800/50 p-4 rounded-lg border border-slate-200 dark:border-slate-800">
                  {#each Object.keys(filters) as fieldKey}
                    <div class="space-y-1.5">
                      <div class="flex items-center justify-between">
                        <label for={`filter-${fieldKey}`} class="text-xs text-slate-700 dark:text-slate-300 font-medium capitalize">
                          {fieldKey.replace(/_/g, ' ')}
                        </label>
                        {#if isDateField(fieldKey)}
                          <div class="flex items-center gap-1">
                            <button
                              type="button"
                              class="text-[10px] px-1.5 py-0.5 bg-slate-200/80 dark:bg-slate-700 hover:bg-slate-300 dark:hover:bg-slate-600 rounded text-slate-700 dark:text-slate-300 transition"
                              onclick={() => handleQuickDate(fieldKey, "today")}
                            >
                              Today
                            </button>
                            <button
                              type="button"
                              class="text-[10px] px-1.5 py-0.5 bg-slate-200/80 dark:bg-slate-700 hover:bg-slate-300 dark:hover:bg-slate-600 rounded text-slate-700 dark:text-slate-300 transition"
                              onclick={() => handleQuickDate(fieldKey, "thisMonth")}
                            >
                              Month
                            </button>
                            <button
                              type="button"
                              class="text-[10px] px-1.5 py-0.5 bg-slate-200/80 dark:bg-slate-700 hover:bg-slate-300 dark:hover:bg-slate-600 rounded text-slate-700 dark:text-slate-300 transition"
                              onclick={() => handleQuickDate(fieldKey, "YTD")}
                            >
                              YTD
                            </button>
                          </div>
                        {/if}
                      </div>
                      <input
                        id={`filter-${fieldKey}`}
                        type="text"
                        bind:value={filters[fieldKey]}
                        oninput={() => estimateRowCount()}
                        placeholder="e.g. 1000..2000 or *Acme* or Open|Released"
                        class="w-full px-3 py-1.5 text-xs bg-white dark:bg-slate-900 border border-slate-300 dark:border-slate-700 rounded-md text-slate-800 dark:text-white focus:outline-none focus:border-blue-500"
                      />
                    </div>
                  {/each}
                </div>
              {/if}
            </div>

            <!-- Live Estimator & Save Values -->
            <div class="flex items-center justify-between pt-2 px-1 text-xs text-slate-500 dark:text-slate-400">
              <label class="flex items-center gap-2 cursor-pointer select-none">
                <input
                  type="checkbox"
                  bind:checked={saveValues}
                  class="rounded border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700 text-blue-600 focus:ring-blue-500"
                />
                Remember my choices for next time
              </label>

              <div class="flex items-center gap-2">
                {#if estimating}
                  <Spinner class="w-3.5 h-3.5 text-slate-400" />
                  <span>Estimating rows...</span>
                {:else if estimatedCount !== null}
                  <span class="text-emerald-600 dark:text-emerald-400 font-medium">~{estimatedCount} records match</span>
                {/if}
              </div>
            </div>
          {:else}
            <!-- Destination & Layout FastTab -->
            <div class="space-y-5">
              <div class="space-y-2">
                <label for="report-layout-select" class="text-xs font-semibold uppercase tracking-wider text-slate-500 dark:text-slate-400">Report Layout</label>
                <select
                  id="report-layout-select"
                  bind:value={selectedLayout}
                  class="w-full px-3 py-2 text-xs bg-white dark:bg-slate-900 border border-slate-300 dark:border-slate-700 rounded-lg text-slate-800 dark:text-white focus:outline-none focus:border-blue-500"
                >
                  {#each reportDef?.layouts || [] as layout}
                    <option value={layout.name}>{layout.caption || layout.name} ({layout.layout_type})</option>
                  {/each}
                </select>
              </div>

              <div class="space-y-3">
                <span class="text-xs font-semibold uppercase tracking-wider text-slate-500 dark:text-slate-400 block">Output Format</span>
                <div class="grid grid-cols-2 gap-3">
                  <button
                    type="button"
                    class="p-3 rounded-lg border text-left transition flex items-center gap-3 {selectedFormat === 'preview' ? 'border-blue-500 bg-blue-50/70 dark:bg-blue-950/50 text-blue-900 dark:text-white' : 'border-slate-200 dark:border-slate-800 bg-slate-50/50 dark:bg-slate-800/40 text-slate-700 dark:text-slate-300 hover:border-slate-300 dark:hover:border-slate-700'}"
                    onclick={() => selectedFormat = 'preview'}
                  >
                    <Eye class="w-5 h-5 text-blue-600 dark:text-blue-400" />
                    <div>
                      <div class="text-xs font-semibold">Interactive Preview</div>
                      <div class="text-[10px] text-slate-500 dark:text-slate-400">Web paper viewer with drill-down</div>
                    </div>
                  </button>

                  <button
                    type="button"
                    class="p-3 rounded-lg border text-left transition flex items-center gap-3 {selectedFormat === 'pdf' ? 'border-blue-500 bg-blue-50/70 dark:bg-blue-950/50 text-blue-900 dark:text-white' : 'border-slate-200 dark:border-slate-800 bg-slate-50/50 dark:bg-slate-800/40 text-slate-700 dark:text-slate-300 hover:border-slate-300 dark:hover:border-slate-700'}"
                    onclick={() => selectedFormat = 'pdf'}
                  >
                    <FileText class="w-5 h-5 text-red-500" />
                    <div>
                      <div class="text-xs font-semibold">PDF Document (.pdf)</div>
                      <div class="text-[10px] text-slate-500 dark:text-slate-400">Print-ready ISO vector PDF</div>
                    </div>
                  </button>

                  <button
                    type="button"
                    class="p-3 rounded-lg border text-left transition flex items-center gap-3 {selectedFormat === 'xlsx' ? 'border-blue-500 bg-blue-50/70 dark:bg-blue-950/50 text-blue-900 dark:text-white' : 'border-slate-200 dark:border-slate-800 bg-slate-50/50 dark:bg-slate-800/40 text-slate-700 dark:text-slate-300 hover:border-slate-300 dark:hover:border-slate-700'}"
                    onclick={() => selectedFormat = 'xlsx'}
                  >
                    <FileText class="w-5 h-5 text-emerald-600" />
                    <div>
                      <div class="text-xs font-semibold">Excel Workbook (.xlsx)</div>
                      <div class="text-[10px] text-slate-500 dark:text-slate-400">Data rows with =SUM() formulas</div>
                    </div>
                  </button>

                  <button
                    type="button"
                    class="p-3 rounded-lg border text-left transition flex items-center gap-3 {selectedFormat === 'docx' ? 'border-blue-500 bg-blue-50/70 dark:bg-blue-950/50 text-blue-900 dark:text-white' : 'border-slate-200 dark:border-slate-800 bg-slate-50/50 dark:bg-slate-800/40 text-slate-700 dark:text-slate-300 hover:border-slate-300 dark:hover:border-slate-700'}"
                    onclick={() => selectedFormat = 'docx'}
                  >
                    <FileText class="w-5 h-5 text-blue-600" />
                    <div>
                      <div class="text-xs font-semibold">Word Document (.docx)</div>
                      <div class="text-[10px] text-slate-500 dark:text-slate-400">OpenXML document template</div>
                    </div>
                  </button>
                </div>
              </div>

              <div class="space-y-3 pt-2 border-t border-slate-200 dark:border-slate-800">
                <label class="flex items-center gap-2 text-xs font-semibold uppercase tracking-wider text-slate-500 dark:text-slate-400">
                  <input type="checkbox" bind:checked={scheduleEnabled} class="rounded border-slate-300" />
                  Schedule email delivery
                </label>
                {#if scheduleEnabled}
                  <div class="space-y-2">
                    <label class="text-[11px] text-slate-500 dark:text-slate-400" for="report-email-to">Recipients (comma-separated)</label>
                    <input
                      id="report-email-to"
                      bind:value={emailTo}
                      placeholder="ops@example.com, finance@example.com"
                      class="w-full px-3 py-2 text-xs bg-white dark:bg-slate-900 border border-slate-300 dark:border-slate-700 rounded-lg"
                    />
                    <label class="text-[11px] text-slate-500 dark:text-slate-400" for="report-email-subject">Subject (optional)</label>
                    <input
                      id="report-email-subject"
                      bind:value={emailSubject}
                      placeholder={`BOS Report: ${reportName}`}
                      class="w-full px-3 py-2 text-xs bg-white dark:bg-slate-900 border border-slate-300 dark:border-slate-700 rounded-lg"
                    />
                    <p class="text-[10px] text-slate-500">Uses POST /api/v1/reports/{reportName}/schedule with PDF/XLSX attachment via email outbox.</p>
                  </div>
                {/if}
              </div>
            </div>
          {/if}
        {/if}
  </div>

  {#snippet footer()}
    <div class="flex items-center justify-between w-full">
      <Button variant="ghost" onclick={handleClose} class="text-xs">
        Cancel
      </Button>

      <div class="flex items-center gap-2">
        {#if scheduleEnabled}
          <Button
            variant="secondary"
            disabled={loading || scheduling}
            onclick={handleSchedule}
            class="text-xs px-4 py-2 font-medium flex items-center gap-2"
          >
            <Calendar class="w-4 h-4" />
            {scheduling ? "Scheduling…" : "Schedule & Email"}
          </Button>
        {/if}
        {#if selectedFormat === 'preview'}
          <Button
            variant="primary"
            disabled={loading}
            onclick={() => handleRun("preview")}
            class="text-xs px-4 py-2 bg-blue-600 hover:bg-blue-500 text-white font-medium flex items-center gap-2"
          >
            <Eye class="w-4 h-4" />
            Preview Report
          </Button>
        {:else}
          <Button
            variant="primary"
            disabled={loading}
            onclick={() => handleRun(selectedFormat)}
            class="text-xs px-4 py-2 bg-emerald-600 hover:bg-emerald-500 text-white font-medium flex items-center gap-2"
          >
            <Download class="w-4 h-4" />
            Download {selectedFormat.toUpperCase()}
          </Button>
        {/if}
      </div>
    </div>
  {/snippet}
</Dialog>
