<script>
  /**
   * TableDesigner.svelte (Svelte 5 Runes)
   * Microsoft Access-Style Table Designer & Live Datasheet Grid
   * Dual-mode workspace: Design View (Schema Grid + Property Sheet) <--> Datasheet View (Live Records)
   */
  import { onMount } from "svelte";
  import { Play, RefreshCw, Sliders, FileCode, AppWindow } from "lucide-svelte";
  import { Button, Tabs, Toolbar, Banner, Spinner, AskDialog, Dialog, Input, Datasheet, columnsFromFields } from "$lib/bos-ui/index.js";
  import { toastStore } from "$lib/bos-ui/toast/index.js";
  import TableFieldsGrid from "./TableFieldsGrid.svelte";
  import TablePropertySheet from "./TablePropertySheet.svelte";
  import TableKeysModal from "./TableKeysModal.svelte";
  import TableScaffoldModal from "./TableScaffoldModal.svelte";
  import { StudioApi } from "../stores/studioApi.js";
  import { studioStore } from "../stores/studioStore.svelte.js";
  import { formatBosScriptSource } from "../code-editor/bosPrettier.js";
  import {
    addDocumentStatus,
    addField,
    addSecondaryKey,
    adoptModel,
    bosTypeFromSql,
    createEmptyTable,
    createField,
    documentFromDetails,
    emitDocument,
    ensureEvent,
    ensureMethod,
    ensureValidate,
    eventLine,
    lengthOf,
    moveLogicToCompanion,
    normalizeTableModel,
    parseTableDocument,
    syncPrimaryKey,
  } from "./tableModel.js";

  let {
    tableName = "",
    mode = $bindable("design"),
    isDirty = $bindable(false),
    packageName = "bos.app",
    sourceCode = "",
    objectDetails = null,
    detailsLoaded = false,
    onJumpToCode = null,
    onSourceChange = null,
  } = $props();

  let isMobile = $state(false);
  let isPropertyPanelOpen = $state(false);
  let isKeysModalOpen = $state(false);
  let isScaffoldModalOpen = $state(false);
  let model = $state(createEmptyTable(tableName));
  let fields = $derived(model.fields);
  let selectedField = $state(null);
  let hydrated = $state(false);

  // Datasheet View State (100% Real Live Rows)
  let liveRecords = $state([]);
  let totalRecords = $state(0);
  let isLoadingRecords = $state(false);
  let recordError = $state(null);
  let pageOffset = $state(0);
  let pageSize = $state(50);
  let pendingDeleteId = $state("");
  // Tracks which datasheet page has been fetched so the load effect runs once per
  // view/page instead of re-firing forever when a table legitimately has zero rows.
  // Plain (non-reactive) on purpose: it is only a guard, so writing it must not
  // re-trigger the effect — the effect re-runs on tableName / pageOffset changes.
  let loadedSheetKey = "";
  let sheetColumns = $derived(columnsFromFields(fields));

  // Schema deployment state
  let isDeploying = $state(false);
  let deployMessage = $state("");
  let deploySuccess = $state(false);
  let previewOpen = $state(false);
  let previewDdl = $state("");
  let previewSteps = $state([]);
  let previewBlocked = $state([]);
  let previewMessage = $state("");
  let previewScript = $state("");
  let showHistory = $state(false);
  let schemaReady = $derived(hydrated && model.fields.length > 0);
  // Plain non-reactive baseline so writing it on hydration never re-triggers effects.
  let baselineScript = "";
  let initiallyDirty = false;

  function syncEmittedSource(script = emitDocument(model).combined) {
    if (!baselineScript) {
      baselineScript = script;
      if (!sourceCode) onSourceChange?.(script);
      return script;
    }
    if (script !== baselineScript) {
      isDirty = true;
      onSourceChange?.(script);
    } else if (!initiallyDirty && isDirty) {
      isDirty = false;
      onSourceChange?.(script);
    }
    return script;
  }

  onMount(() => {
    const checkViewport = () => {
      const mobile = window.innerWidth < 768;
      const wasMobile = isMobile;
      isMobile = mobile;
      if (!hydrated) {
        // Desktop docked panel (>= 768px) defaults open; phone (< 768px) keeps canvas unobstructed
        isPropertyPanelOpen = !mobile;
      } else if (mobile && !wasMobile) {
        isPropertyPanelOpen = false;
      }
    };
    checkViewport();
    window.addEventListener("resize", checkViewport);
    // Initial datasheet load is handled by the keyed $effect below (avoids a double fetch).
    return () => window.removeEventListener("resize", checkViewport);
  });

  $effect(() => {
    // Fetch once per (table, page) when the datasheet is shown. Keying on the fetch
    // target — not liveRecords.length — stops an endless request loop on empty tables.
    const key = `${tableName}@${pageOffset}`;
    if ((mode === "datasheet" || mode === "preview") && !isLoadingRecords && loadedSheetKey !== key) {
      loadedSheetKey = key;
      loadLiveRecords();
    }
  });

  $effect(() => {
    if (hydrated || !detailsLoaded) return;
    const details = objectDetails;
    const source = sourceCode;
    const fromDetails = details && (details.definition?.columns?.length || details.fields?.length)
      ? documentFromDetails(tableName, details)
      : null;
    const parsed = source && /\btable\s+[A-Za-z_]/.test(source) ? parseTableDocument(source, tableName) : null;

    if (fromDetails && parsed) {
      if (!fromDetails.triggers?.length && parsed.triggers?.length) fromDetails.triggers = parsed.triggers;
      if (!fromDetails.methods?.length && parsed.methods?.length) fromDetails.methods = parsed.methods;
      if (!fromDetails.extensions?.length && parsed.extensions?.length) fromDetails.extensions = parsed.extensions;
      if (parsed.logicName) fromDetails.logicName = parsed.logicName;
      for (const pf of parsed.fields || []) {
        if (pf.validate) {
          const df = fromDetails.fields.find((f) => f.name === pf.name);
          if (df && !df.validate) df.validate = pf.validate;
        }
      }
    }

    // Prefer the richer of parsed source vs IR hydrate so package tables keep FlowFields/keys/captions
    // even when source_script was previously reconstructed as columns+PK only.
    const parsedScore = parsed
      ? parsed.fields.length +
        (parsed.keys?.length || 0) +
        parsed.fields.filter((f) => f.computed || f.flowField).length +
        parsed.fields.filter((f) => f.caption).length
      : 0;
    const detailsScore = fromDetails
      ? fromDetails.fields.length +
        (fromDetails.keys?.length || 0) +
        fromDetails.fields.filter((f) => f.computed || f.flowField).length +
        fromDetails.fields.filter((f) => f.caption).length
      : 0;

    if (isDirty && parsed?.fields.length) {
      adoptModel(model, parsed);
    } else if (fromDetails && detailsScore >= parsedScore && detailsScore > 0) {
      adoptModel(model, fromDetails);
    } else if (parsed?.fields.length) {
      adoptModel(model, parsed);
    } else if (fromDetails) {
      adoptModel(model, fromDetails);
    } else {
      void loadInitialSchema();
    }
    if (model.fields.length > 0) {
      normalizeTableModel(model);
      initiallyDirty = isDirty;
      baselineScript = emitDocument(model).combined;
      if (!sourceCode) onSourceChange?.(baselineScript);
    }
    hydrated = true;
    if (!model.fields.includes(selectedField)) {
      selectedField = model.triggers.length ? null : (model.fields[0] ?? null);
    }
  });

  $effect(() => {
    if (!hydrated || !model.fields.length) return;
    void model.caption;
    void model.description;
    void model.tableType;
    void model.dataPerCompany;
    void model.lookupPage;
    void model.drillDownPage;
    void model.dataClassification;
    void model.obsoleteState;
    void model.obsoleteReason;
    for (const pk of model.primaryKey || []) void pk;
    for (const k of model.keys || []) {
      void k.name;
      void k.unique;
      void k.clustered;
      void k.enabled;
      void k.columns;
      void k.fields;
      for (const col of k.fields || []) void col;
    }
    for (const g of model.fieldGroups || []) {
      void g.name;
      for (const col of g.fields || []) void col;
    }
    for (const t of model.triggers || []) {
      void t.name;
      void t.body;
      for (const p of t.params || []) void p;
    }
    for (const m of model.methods || []) {
      void m.name;
      void m.isPublic;
      void m.params;
      void m.body;
    }
    for (const field of model.fields) {
      void field.name;
      void field.caption;
      void field.notNull;
      void field.unique;
      void field.isPrimaryKey;
      void field.defaultVal;
      void field.dataType;
      void field.length;
      void field.computed;
      void field.foreignTable;
      void field.foreignColumn;
      void field.onDeleteAction;
      void field.editable;
      void field.visible;
      void field.searchable;
      void field.mask;
      void field.dataClassification;
      void field.drillDownPage;
      void field.validate?.param;
      void field.validate?.oldParam;
      void field.validate?.body;
    }
    normalizeTableModel(model);
    syncEmittedSource();
  });

  async function loadInitialSchema() {
    try {
      const schema = await StudioApi.getEntitySchema(tableName);
      if (!schema?.columns?.length || model.fields.length) return;
      model.fields = schema.columns.map((column) => createField({
        name: column.name,
        dataType: bosTypeFromSql(column.data_type),
        isPrimaryKey: Boolean(column.is_primary_key),
        notNull: column.is_nullable === false || Boolean(column.is_primary_key),
        unique: Boolean(column.is_unique),
        defaultVal: column.default_val || "",
        caption: column.caption && column.caption !== column.name ? column.caption : "",
      }));
      normalizeTableModel(model);
      initiallyDirty = isDirty;
      baselineScript = emitDocument(model).combined;
      if (!sourceCode) onSourceChange?.(baselineScript);
      selectedField = model.fields[0] ?? null;
    } catch {
      if (!model.fields.length) {
        const starter = addField(model, { name: "code", dataType: "String(20)", notNull: true, unique: true, isPrimaryKey: true });
        normalizeTableModel(model);
        initiallyDirty = isDirty;
        baselineScript = emitDocument(model).combined;
        if (!sourceCode) onSourceChange?.(baselineScript);
        selectedField = starter;
      }
    }
  }

  let notices = $derived.by(() => {
    const items = [];
    if (hydrated && model.fields.length && !model.primaryKey.length) {
      items.push("This table has no primary key.");
    }
    if (model.tableType === "Document" && !model.fields.some((field) => field.name === "status")) {
      items.push("Document tables keep a status field. New documents start as Draft.");
    }
    if (model.tableType === "Ledger") {
      items.push("Ledger tables are write-once. Corrections are new rows.");
    }
    const names = model.fields.map((field) => field.name);
    if (new Set(names).size !== names.length) items.push("Two fields share the same name.");
    return items;
  });

  async function loadLiveRecords() {
    isLoadingRecords = true;
    recordError = null;
    try {
      const entity =
        showHistory && model.tableType === "Temporal"
          ? `${tableName}_history`
          : tableName;
      const res = await StudioApi.getEntities(entity, {
        limit: pageSize,
        offset: pageOffset,
      });
      liveRecords = res.records;
      totalRecords = res.total;
    } catch (err) {
      recordError = err.message || "Failed to load live records";
      liveRecords = [];
    } finally {
      isLoadingRecords = false;
    }
  }

  function openCode(line = 0) {
    if (!schemaReady) return;
    const script = syncEmittedSource();
    const targetScript = script !== baselineScript ? script : (sourceCode || script);
    if (onJumpToCode) onJumpToCode(targetScript, line);
    else studioStore.openObject(tableName, "code", "table");
  }

  function findCompanionLogicName() {
    const catalog = studioStore.catalog || [];
    const hit = catalog.find(
      (obj) =>
        (obj.object_type === "tablelogic" || obj.object_type === "tablelogicextension") &&
        (obj.target_table === model.name ||
          obj.definition?.target_table === model.name ||
          obj.name === `${model.name}Logic` ||
          String(obj.name || "").toLowerCase() === `${model.name.toLowerCase()}logic`)
    );
    return hit?.name || model.logicName || `${model.name}Logic`;
  }

  function openEvent(token) {
    const text = String(token || "");
    let lookup = text;
    if (text.startsWith("validate ")) {
      const fieldName = text.slice("validate ".length);
      const field = model.fields.find((item) => item.name === fieldName);
      if (field) ensureValidate(field);
    } else if (text.startsWith("method:")) {
      lookup = text.slice("method:".length);
    }

    // Prefer the existing tablelogic companion — never append an empty stub that would
    // clobber package-authored logic (e.g. UserLogic) on the next Save & Apply.
    const catalog = studioStore.catalog || [];
    const companion = catalog.find(
      (obj) =>
        (obj.object_type === "tablelogic" || obj.object_type === "tablelogicextension") &&
        (obj.target_table === model.name ||
          obj.definition?.target_table === model.name ||
          obj.name === `${model.name}Logic` ||
          String(obj.name || "").toLowerCase() === `${model.name.toLowerCase()}logic`)
    );
    if (companion && !text.startsWith("method:")) {
      studioStore.openObject(companion.name, "code", companion.object_type, companion.package_name);
      return;
    }

    if (text && !text.startsWith("validate ") && !text.startsWith("method:")) {
      ensureEvent(model, text);
    }
    const script = syncEmittedSource();
    openCode(eventLine(script, lookup || findCompanionLogicName()));
  }

  async function previewApplySchema() {
    if (!schemaReady) return;
    isDeploying = true;
    deployMessage = "";
    try {
      const rawScript = emitDocument(model).combined;
      const script = await formatBosScriptSource(rawScript);
      previewScript = script;
      if (rawScript !== baselineScript || isDirty) {
        onSourceChange?.(script);
      }
      const res = await StudioApi.compileScript(script, model.packageName || packageName);
      previewDdl = res.compiled_ddl || "";
      previewSteps = res.schema_sync?.steps || [];
      previewBlocked = res.schema_sync?.blocked || [];
      previewMessage = res.message || "Compile preview";
      previewOpen = true;
    } catch (err) {
      deployMessage = err.message || "Failed to compile schema preview";
      toastStore.push({ tone: "danger", title: "Preview failed", description: deployMessage });
    } finally {
      isDeploying = false;
    }
  }

  function onPagesScaffolded(result) {
    if (result?.listName) studioStore.openObject(result.listName, "design", "page", model.packageName || packageName);
    if (result?.cardName) studioStore.openObject(result.cardName, "design", "page", model.packageName || packageName);
  }

  function recordId(record) {
    return record._id ?? record.id;
  }

  async function commitSheetCell(record, column, value) {
    try {
      /** @type {Record<string, unknown>} */
      const patch = { [column]: value };
      if (record._system_version != null) patch._system_version = record._system_version;
      const result = await StudioApi.updateEntity(tableName, recordId(record), patch);
      const version = result?.data?._system_version ?? result?._system_version;
      if (version != null) record._system_version = version;
    } catch (err) {
      toastStore.push({ tone: "danger", title: "Update failed", description: err.message });
      if (err.status === 409) await loadLiveRecords();
      throw err;
    }
  }

  async function insertSheetRow(payload) {
    try {
      await StudioApi.createEntity(tableName, payload);
      await loadLiveRecords();
      toastStore.push({ tone: "success", title: "Row inserted" });
    } catch (err) {
      toastStore.push({ tone: "danger", title: "Insert failed", description: err.message });
      throw err;
    }
  }

  async function confirmDeleteRow() {
    const id = pendingDeleteId;
    pendingDeleteId = "";
    if (!id) return;
    try {
      await StudioApi.deleteEntity(tableName, id);
      await loadLiveRecords();
      toastStore.push({ tone: "success", title: "Row deleted" });
    } catch (err) {
      toastStore.push({ tone: "danger", title: "Delete failed", description: err.message });
    }
  }
</script>

<div class="h-full flex flex-col bg-white dark:bg-slate-950 overflow-hidden min-w-0">
  <Toolbar label="Table designer" class="overflow-x-auto no-scrollbar shrink-0 py-1 px-2 gap-1.5 flex items-center justify-between">
    <div class="flex items-center gap-1 sm:gap-1.5 shrink-0">
      {#if mode === "design"}
        <Button
          size="xs"
          variant="ghost"
          icon={AppWindow}
          class="shrink-0 hidden md:inline-flex"
          onclick={() => (isScaffoldModalOpen = true)}
          title="Scaffold Companion List & Card Pages"
        >
          <span>Pages</span>
        </Button>
      {/if}
    </div>

    <div class="flex items-center gap-1 sm:gap-1.5 shrink-0 ml-auto">
      {#if mode === "design"}
        <Button size="xs" variant="ghost" loading={isDeploying} disabled={!schemaReady} class="shrink-0 text-xs hidden lg:inline-flex" onclick={previewApplySchema} title="Compile DDL preview without applying">
          Schema preview
        </Button>
        <Button
          size="xs"
          variant={isPropertyPanelOpen ? "secondary" : "ghost"}
          icon={Sliders}
          iconOnly
          class="shrink-0"
          title="Toggle Inspector"
          aria-label="Toggle properties"
          onclick={() => (isPropertyPanelOpen = !isPropertyPanelOpen)}
        />
      {:else}
        {#if model.tableType === "Temporal"}
          <Button
            size="xs"
            variant={showHistory ? "secondary" : "ghost"}
            class="shrink-0 text-xs"
            onclick={() => {
              showHistory = !showHistory;
              loadedSheetKey = "";
              loadLiveRecords();
            }}
            title="Toggle temporal history archive rows"
          >
            {showHistory ? "History" : "Current"}
          </Button>
        {/if}
        <Button size="xs" variant="secondary" icon={RefreshCw} loading={isLoadingRecords} class="shrink-0 text-xs" onclick={loadLiveRecords}>
          <span class="hidden sm:inline">Refresh Rows</span>
          <span class="sm:hidden">Refresh</span>
        </Button>
      {/if}
    </div>
  </Toolbar>
  {#if deployMessage}
    <div class="px-3 pt-2">
      <Banner tone={deploySuccess ? "success" : "danger"} dismissible onDismiss={() => (deployMessage = "")}>{deployMessage}</Banner>
    </div>
  {/if}

  <!-- Workspace Surface -->
  <div class="flex-1 flex flex-row min-h-0 min-w-0 overflow-hidden relative">
    {#if mode !== "datasheet" && mode !== "preview"}
      <!-- DESIGN VIEW: Fields grid, property sheet on the right edge -->
      <main class="flex-1 flex flex-col min-w-0 min-h-0 bg-white dark:bg-slate-950">
        {#if notices.length}
          <div class="flex flex-wrap items-center gap-2 border-b border-slate-200 px-2.5 py-1 dark:border-slate-800">
            {#each notices as notice}
              <span class="text-[11px] text-amber-700 dark:text-amber-300">{notice}</span>
            {/each}
            {#if model.tableType === "Document" && !model.fields.some((field) => field.name === "status")}
              <Button size="xs" variant="secondary" onclick={() => { selectedField = addDocumentStatus(model); }}>Add status</Button>
            {/if}
          </div>
        {/if}
        <div class="flex items-center justify-between gap-2 border-b border-slate-200 px-2.5 py-1 text-[11px] dark:border-slate-800">
          <span>Companion logic: {findCompanionLogicName()}</span>
          <Button size="xs" variant="secondary" onclick={() => studioStore.openObject(findCompanionLogicName(), "design", "tablelogic", null)}>Open logic</Button>
        </div>
        {#if !(model.primaryKey || []).length}
          <div class="px-2.5 py-1 text-[11px] text-amber-700">This table has no primary key in the designer model.</div>
        {/if}
        <TableFieldsGrid
          bind:fields={model.fields}
          bind:selectedField
          {model}
          onOpenKeysModal={() => (isKeysModalOpen = true)}
        />
      </main>

      <!-- Visual Keys & Indexes Modal -->
      <TableKeysModal
        bind:isOpen={isKeysModalOpen}
        {model}
        onSave={() => syncEmittedSource()}
      />

      <!-- Scaffold Companion Pages Modal -->
      <TableScaffoldModal
        bind:isOpen={isScaffoldModalOpen}
        {model}
        {packageName}
        onGenerated={(result) => {
          syncEmittedSource();
          onPagesScaffolded(result);
        }}
      />

      {#if isPropertyPanelOpen}
        <!-- Desktop Docked Aside (hidden on mobile <768px, visible on md:) -->
        <aside class="hidden md:flex w-80 xl:w-88 shrink-0 border-l border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-950 flex-col overflow-hidden">
          <TablePropertySheet
            {model}
            {selectedField}
            onClose={() => (isPropertyPanelOpen = false)}
            onSelectField={() => {
              if (!selectedField && model.fields.length) selectedField = model.fields[0];
            }}
            onSelectTable={() => (selectedField = null)}
            onMoveLogic={() => moveLogicToCompanion(model)}
            onOpenEvent={openEvent}
            onAddMethod={() => {
              const method = ensureMethod(model);
              const script = syncEmittedSource();
              openCode(eventLine(script, method.name));
            }}
            onJumpToCode={openCode}
          />
        </aside>

        <!-- Mobile Drawer Overlay (visible on phone < md, hidden on md:) -->
        <div class="md:hidden fixed inset-0 z-50 flex justify-end bg-slate-900/25" role="dialog" aria-modal="true">
          <button
            type="button"
            class="absolute inset-0 w-full h-full cursor-default focus:outline-none bg-transparent"
            aria-label="Close property sheet"
            onclick={() => (isPropertyPanelOpen = false)}
          ></button>
          <div class="relative w-full max-w-sm sm:max-w-md h-full bg-white dark:bg-slate-950 shadow-2xl flex flex-col z-10 border-l border-slate-200 dark:border-slate-800 animate-in slide-in-from-right duration-200">
            <TablePropertySheet
              {model}
              {selectedField}
              onClose={() => (isPropertyPanelOpen = false)}
              onSelectField={() => {
                if (!selectedField && model.fields.length) selectedField = model.fields[0];
              }}
              onSelectTable={() => (selectedField = null)}
              onMoveLogic={() => moveLogicToCompanion(model)}
              onOpenEvent={openEvent}
              onAddMethod={() => {
                const method = ensureMethod(model);
                const script = syncEmittedSource();
                openCode(eventLine(script, method.name));
              }}
              onJumpToCode={openCode}
            />
          </div>
        </div>
      {/if}
    {:else}
      <div class="flex min-h-0 min-w-0 flex-1 flex-col bg-white dark:bg-slate-950">
        {#if isLoadingRecords && liveRecords.length === 0}
          <div class="py-12 text-center text-xs text-slate-400 space-y-2">
            <Spinner class="mx-auto" />
            <p>Fetching real rows from /api/entities/{tableName}...</p>
          </div>
        {:else if recordError}
          <div class="m-4">
            <Banner tone="danger" title="Rows could not be loaded">{recordError}</Banner>
          </div>
        {:else}
          <Datasheet
            class="min-h-0 flex-1 rounded-none border-0"
            label="{tableName} records"
            bind:rows={liveRecords}
            columns={sheetColumns}
            freezeCount={1}
            totalCount={totalRecords}
            offset={pageOffset}
            onCommitCell={commitSheetCell}
            onInsertRow={insertSheetRow}
            onDeleteRow={(row) => (pendingDeleteId = recordId(row))}
            onPreviousPage={pageOffset === 0 ? null : () => {
              // Changing pageOffset re-keys the load effect, which performs the single
              // fetch for the new page — no direct call here (that caused a double fetch).
              pageOffset = Math.max(0, pageOffset - pageSize);
            }}
            onNextPage={pageOffset + liveRecords.length >= totalRecords ? null : () => {
              pageOffset += pageSize;
            }}
          />
        {/if}
      </div>
    {/if}
  </div>
</div>

<AskDialog
  bind:open={() => Boolean(pendingDeleteId), (next) => { if (!next) pendingDeleteId = ""; }}
  tone="danger"
  title="Delete this row?"
  description="The row is removed from the live table. This cannot be undone from the designer."
  confirmLabel="Delete row"
  onConfirm={confirmDeleteRow}
  onCancel={() => (pendingDeleteId = "")}
/>

<Dialog bind:open={previewOpen} title="Schema apply preview" size="lg">
  <div class="space-y-3">
    <p class="text-xs text-slate-600 dark:text-slate-300">
      {previewMessage}{previewSteps.length ? ` · ${previewSteps.length} planned step(s)` : ""}
    </p>
    {#if previewDdl}
      <div class="relative">
        <pre class="max-h-80 overflow-auto rounded-md border border-slate-200 bg-slate-950 p-3 text-[11px] leading-relaxed text-emerald-300 whitespace-pre font-mono dark:border-slate-700">{previewDdl}</pre>
        <Button
          size="sm"
          variant="secondary"
          class="absolute right-2 top-2"
          onclick={async () => {
            try {
              await navigator.clipboard.writeText(previewDdl);
              toastStore.push({ tone: "success", title: "DDL copied" });
            } catch (err) {
              toastStore.push({ tone: "danger", title: "Copy failed", description: err.message });
            }
          }}
        >Copy</Button>
      </div>
    {:else}
      <p class="text-xs text-slate-500">No DDL returned by compile preview.</p>
    {/if}
    {#if previewSteps.length || previewBlocked.length}
      <ul class="max-h-40 space-y-1 overflow-auto text-[11px]">
        {#each previewSteps as step}
          <li><span class="font-semibold">{step.risk}</span> {step.action}: {step.description}</li>
        {/each}
        {#each previewBlocked as step}
          <li class="text-rose-600">blocked {step.action}: {step.description}</li>
        {/each}
      </ul>
    {/if}
    <div class="flex justify-end gap-2 pt-1">
      <Button variant="secondary" onclick={() => (previewOpen = false)}>Close</Button>
      <Button onclick={() => (previewOpen = false)}>Close preview</Button>
    </div>
  </div>
</Dialog>
