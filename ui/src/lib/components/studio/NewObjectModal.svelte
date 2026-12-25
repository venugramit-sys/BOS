<script>
  /**
   * NewObjectModal.svelte
   * Create dialog. Object kinds come from GET /api/meta/kinds.
   */
  import { Table, Cpu, Workflow, Layout, ListFilter, GitBranch, Layers, Printer, Check, Shield, Clock, Box } from "lucide-svelte";
  import { Dialog, Button, Input, Select, Banner } from "$lib/bos-ui/index.js";
  import { studioStore } from "./stores/studioStore.svelte.js";
  import { StudioApi } from "./stores/studioApi.js";
  import { scaffoldBos } from "./scaffoldBos.js";

  let objectName = $state("");
  let selectedType = $state("table");
  let selectedSubtype = $state("Normal");
  let targetObject = $state("");
  let packageName = $state("bos.app");
  let errorMessage = $state("");
  let kinds = $state([]);
  let tableTypes = $state([]);
  let pageTypes = $state([]);
  let kindsError = $state("");

  const icons = {
    table: Table,
    tablelogic: Cpu,
    tableextension: Layers,
    tablelogicextension: Layers,
    codeunit: Cpu,
    statemachine: Workflow,
    statemachineextension: Workflow,
    page: Layout,
    pageextension: Layers,
    report: Printer,
    reportextension: Layers,
    query: ListFilter,
    enum: GitBranch,
    enumextension: Layers,
    navmenu: ListFilter,
    interface: Box,
    permissionset: Shield,
    view: ListFilter,
    custommetadata: Box,
    job: Clock,
    wasmplugin: Box,
  };

  let selectedKind = $derived(kinds.find((k) => k.id === selectedType) || null);
  let isExtension = $derived(Boolean(selectedKind?.extension));
  let targetType = $derived(selectedKind?.target_kind || null);
  let subtypeOptions = $derived(
    selectedType === "table" || selectedType === "tableextension"
      ? tableTypes
      : selectedType === "page" || selectedType === "pageextension"
        ? pageTypes
        : []
  );

  let availableTargets = $derived(
    targetType
      ? (studioStore.catalog || [])
          .filter((o) => (o.object_type === targetType || (targetType === "navmenu" && o.object_type === "menu")) && (!packageName || !o.package_name || o.package_name === packageName))
          .map((o) => o.name || o.object_name)
      : []
  );

  let targetOptions = $derived(availableTargets.map((t) => ({ value: t, label: t })));

  $effect(() => {
    if (!studioStore.isNewObjectModalOpen) return;
    let cancelled = false;
    kindsError = "";
    StudioApi.listKinds()
      .then((catalog) => {
        if (cancelled) return;
        kinds = catalog.kinds;
        tableTypes = catalog.table_types || [];
        pageTypes = catalog.page_types || [];
        if (!kinds.some((k) => k.id === selectedType) && kinds[0]) selectedType = kinds[0].id;
      })
      .catch((err) => {
        if (cancelled) return;
        kinds = [];
        tableTypes = [];
        pageTypes = [];
        kindsError = err.message || "Could not load object kinds";
      });
    return () => {
      cancelled = true;
    };
  });

  $effect(() => {
    if (subtypeOptions.length && !subtypeOptions.some((s) => s.id === selectedSubtype)) {
      selectedSubtype = subtypeOptions[0].id;
    }
  });

  function defaultPackage() {
    const active = (studioStore.openTabs || []).find((tab) => tab.id === studioStore.activeTabId);
    if (active?.packageName) return active.packageName;
    const first = studioStore.packages?.[0];
    return first?.package_id || first?.id || first?.name || "bos.core";
  }

  $effect(() => {
    if (!studioStore.isNewObjectModalOpen) return;
    packageName = defaultPackage();
  });

  const SOURCE_TABLE_KINDS = new Set([
    "page",
    "query",
    "view",
    "report",
    "tablelogic",
    "tablelogicextension",
    "statemachine",
    "permissionset",
  ]);
  const SOURCE_PAGE_KINDS = new Set(["navmenu", "menu"]);
  const SOURCE_CODEUNIT_KINDS = new Set(["job"]);
  let sourceKind = $derived(
    SOURCE_TABLE_KINDS.has(selectedType)
      ? "table"
      : SOURCE_PAGE_KINDS.has(selectedType)
        ? "page"
        : SOURCE_CODEUNIT_KINDS.has(selectedType)
          ? "codeunit"
          : null
  );
  let sharedBinding = $derived(Boolean(sourceKind && targetType && sourceKind === targetType));
  let sourceChoices = $derived(
    sourceKind
      ? (studioStore.catalog || [])
          .filter((o) => o.object_type === sourceKind && (!packageName || !o.package_name || o.package_name === packageName))
          .map((o) => o.name || o.object_name)
      : []
  );
  let sourceObject = $state("");

  function validatePascalCase(name) {
    if (!name.trim()) return "Object name is required.";
    if (!/^[A-Z][a-zA-Z0-9]*$/.test(name.trim())) {
      return "Object name must be singular PascalCase (e.g. Customer, SalesHeader).";
    }
    if (/^[A-Z]{2,3}[A-Z]/.test(name.trim())) {
      return "Avoid module acronym prefixes such as SecUser. The package name is the namespace.";
    }
    return "";
  }

  function handleCreate() {
    const error = validatePascalCase(objectName);
    if (error) {
      errorMessage = error;
      return;
    }
    if (!selectedKind) {
      errorMessage = kindsError || "Object kinds are not loaded.";
      return;
    }
    if (sharedBinding && !sourceObject.trim() && !targetObject.trim()) {
      errorMessage = `Select an existing ${sourceKind}.`;
      return;
    }
    if (!sharedBinding && targetType && !targetObject.trim()) {
      errorMessage = `Select an existing ${targetType} to bind.`;
      return;
    }
    if (!sharedBinding && sourceKind && !sourceObject.trim()) {
      errorMessage = `Select an existing ${sourceKind}.`;
      return;
    }
    errorMessage = "";
    const chosen = sourceObject.trim() || targetObject.trim();
    const sourceCode = scaffoldBos(selectedType, objectName.trim(), {
      target: targetObject.trim() || chosen,
      subtype: selectedSubtype,
      table: sourceKind === "table" ? chosen : "",
      page: sourceKind === "page" ? chosen : "",
    });
    studioStore.openObject(
      objectName.trim(),
      "design",
      selectedType,
      packageName.trim() || defaultPackage(),
      { sourceCode }
    );
    sourceObject = "";
    objectName = "";
    targetObject = "";
    studioStore.isNewObjectModalOpen = false;
  }
</script>

<Dialog
  bind:open={studioStore.isNewObjectModalOpen}
  title="Create meta-object"
  description="Use a singular PascalCase name. The package supplies the namespace."
  size="md"
>
  {#snippet children()}
    <div class="space-y-4">
      {#if kindsError}
        <Banner tone="danger" title="Object kinds unavailable">{kindsError}</Banner>
      {/if}
      <div class="grid grid-cols-2 sm:grid-cols-3 gap-2">
        {#each kinds as type}
          {@const Icon = icons[type.id] || Layers}
        <Button
          variant={selectedType === type.id ? "secondary" : "ghost"}
          class="h-auto w-full whitespace-normal justify-start p-2.5 text-left"
          onclick={() => {
            selectedType = type.id;
            targetObject = "";
            sourceObject = "";
          }}
        >
          <span class="flex w-full items-center gap-1.5 text-xs font-bold">
            <Icon class="size-3.5 text-indigo-500 shrink-0" />
            <span class="truncate">{type.name}</span>
            {#if selectedType === type.id}<Check class="size-3.5 ml-auto text-indigo-600 shrink-0" />{/if}
          </span>
          <span class="block text-[10px] font-normal text-slate-400 mt-1 line-clamp-1">{type.description}</span>
        </Button>
        {/each}
      </div>

      {#if subtypeOptions.length}
        <Select
          label="Subtype"
          bind:value={selectedSubtype}
          options={subtypeOptions.map((s) => ({ value: s.id, label: s.label }))}
        />
      {/if}

      <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
        <Input label="Object name" bind:value={objectName} placeholder="Customer" required />
        <Input label="Package" type="code" bind:value={packageName} placeholder="bos.core" />
      </div>

      {#if sourceKind}
        <div class="space-y-1">
          <label for="source-obj" class="text-xs font-semibold text-slate-700 dark:text-slate-300">
            {sharedBinding ? "Table" : `Source ${sourceKind}`} <span class="text-rose-500">*</span>
          </label>
          {#if sourceChoices.length > 0}
            <Select id="source-obj" bind:value={sourceObject} options={sourceChoices.map((t) => ({ value: t, label: t }))} placeholder={`Select ${sourceKind}`} />
          {:else}
            <Input id="source-obj" type="text" bind:value={sourceObject} placeholder={`Existing ${sourceKind}`} />
          {/if}
        </div>
      {/if}

      {#if targetType && !sharedBinding}
        <div class="space-y-1">
          <label for="target-ext-obj" class="text-xs font-semibold text-slate-700 dark:text-slate-300">
            Target {targetType} <span class="text-rose-500">*</span>
          </label>
          {#if availableTargets.length > 0}
            <Select
              id="target-ext-obj"
              bind:value={targetObject}
              options={targetOptions}
            />
          {:else}
            <Input
              id="target-ext-obj"
              type="text"
              bind:value={targetObject}
              placeholder={`Existing ${targetType}`}
            />
          {/if}
        </div>
      {/if}

      {#if errorMessage}
        <Banner tone="danger" title="Validation notice">{errorMessage}</Banner>
      {/if}
    </div>
  {/snippet}
  {#snippet footer()}
    <Button variant="ghost" onclick={() => (studioStore.isNewObjectModalOpen = false)}>Cancel</Button>
    <Button onclick={handleCreate} disabled={Boolean(kindsError) || kinds.length === 0}>Create & Open</Button>
  {/snippet}
</Dialog>
