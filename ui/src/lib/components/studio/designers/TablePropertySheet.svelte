<script>
  /**
   * TablePropertySheet.svelte
   * Right-edge extended inspector for the selected field or table (table.bos).
   * Logic members live in the table.bl.bos companion.
   */
  import { X, Ellipsis, Calculator, Plus, Link, Play, CheckCircle2, Split } from "lucide-svelte";
  import { Button, Input, Select, Combobox, Checkbox, Badge, EmptyState, PropertyRow } from "$lib/bos-ui/index.js";
  import FlowFieldWizardModal from "./FlowFieldWizardModal.svelte";
  import CreateEnumModal from "./CreateEnumModal.svelte";
  import TableRelationModal from "./TableRelationModal.svelte";
  import { StudioApi } from "../stores/studioApi.js";
  import { studioStore } from "../stores/studioStore.svelte.js";
  import { DATA_CLASSIFICATIONS, TABLE_EVENTS, typeParts, toPascalCaseIdentifier } from "./tableModel.js";
  import { resolveAvailableEnums } from "./enumCatalog.js";

  let {
    model = null,
    selectedField = null,
    onClose = null,
    onJumpToCode = null,
    onOpenEvent = null,
    onAddMethod = null,
    onSelectField = null,
    onSelectTable = null,
    onMoveLogic = null,
  } = $props();

  function handleTableCaptionInput(event) {
    const val = event.target.value;
    model.caption = val;
    if (!model._nameManuallyEdited && (model.name === "Table" || !model.name)) {
      const derived = toPascalCaseIdentifier(val);
      if (derived) {
        model.name = derived;
      }
    }
  }

  function handleTableNameInput(event) {
    model.name = event.target.value;
    model._nameManuallyEdited = true;
  }

  let isFlowFieldWizardOpen = $state(false);
  let isRelationModalOpen = $state(false);
  let tableTypes = $state([]);
  let tableTypesError = $state("");
  let classifications = $state(DATA_CLASSIFICATIONS);
  $effect(() => {
    let cancelled = false;
    StudioApi.listKinds()
      .then((catalog) => {
        if (cancelled) return;
        tableTypes = (catalog.table_types || []).map((t) => ({ value: t.id, label: t.label }));
        if (Array.isArray(catalog.data_classifications) && catalog.data_classifications.length) {
          classifications = [
            { value: "", label: "Default (Unset)" },
            ...catalog.data_classifications.map((c) => ({ value: c.id, label: c.label })),
          ];
        }
      })
      .catch((err) => {
        if (cancelled) return;
        tableTypes = [];
        tableTypesError = err.message || "Could not load table types";
      });
    return () => {
      cancelled = true;
    };
  });
  const deleteOptions = [
    { value: "Restrict", label: "Restrict" },
    { value: "Cascade", label: "Cascade" },
    { value: "SetNull", label: "Set null" },
  ];

  let availableTables = $derived.by(() => {
    const byName = new Map();
    for (const obj of studioStore.catalog || []) {
      if (obj?.object_type !== "table" || !obj.name || obj.name === model?.name) continue;
      const key = obj.name.toLowerCase();
      const entry = {
        id: obj.name,
        name: obj.name,
        description: obj.caption || "",
      };
      const existing = byName.get(key);
      if (!existing || (!existing.description && entry.description)) {
        byName.set(key, entry);
      }
    }
    return Array.from(byName.values());
  });

  let availablePages = $derived.by(() => {
    const byName = new Map();
    for (const obj of studioStore.catalog || []) {
      if (obj?.object_type !== "page" || !obj.name) continue;
      const key = obj.name.toLowerCase();
      const entry = {
        id: obj.name,
        name: obj.name,
        description: obj.caption || "",
      };
      const existing = byName.get(key);
      if (!existing || (!existing.description && entry.description)) {
        byName.set(key, entry);
      }
    }
    return Array.from(byName.values());
  });

  let availableEnums = $derived(resolveAvailableEnums(studioStore.catalog));
  let isCreateEnumModalOpen = $state(false);
  let enumModalInitialName = $state("");

  function openCreateEnumModal(defaultName = "") {
    enumModalInitialName = defaultName || "OrderStatus";
    isCreateEnumModalOpen = true;
  }

  // Reverse Relations (Incoming Foreign Keys)
  let reverseRelations = $state([]);
  let isLoadingReverseRelations = $state(false);

  $effect(() => {
    if (!model?.name || selectedField) {
      reverseRelations = [];
      return;
    }
    let cancelled = false;
    isLoadingReverseRelations = true;

    StudioApi.listMetaObjects("table")
      .then(async (tables) => {
        if (cancelled || !Array.isArray(tables)) return;
        const currentName = model.name.toLowerCase();
        const incoming = [];

        const otherTables = tables.filter((t) => (t.object_name || t.name).toLowerCase() !== currentName).slice(0, 30);
        await Promise.all(
          otherTables.map(async (t) => {
            try {
              const name = t.object_name || t.name;
              const meta = await StudioApi.getMetaObject(name).catch(() => null);
              if (cancelled || !meta) return;

              if (Array.isArray(meta.relations)) {
                for (const r of meta.relations) {
                  if ((r.to_table || "").toLowerCase() === currentName) {
                    incoming.push({
                      from_table: r.from_table || name,
                      from_column: r.from_column,
                      to_table: model.name,
                      to_column: r.to_column || "code",
                    });
                  }
                }
              }

              if (Array.isArray(meta.fields)) {
                for (const f of meta.fields) {
                  const fTable = f.foreignTable || f.foreign_table;
                  if (fTable && fTable.toLowerCase() === currentName) {
                    const fromCol = f.name || f.field_name;
                    if (!incoming.some((inc) => inc.from_table === name && inc.from_column === fromCol)) {
                      incoming.push({
                        from_table: name,
                        from_column: fromCol,
                        to_table: model.name,
                        to_column: f.foreignColumn || f.foreign_column || "code",
                      });
                    }
                  }
                }
              }
            } catch {
              // Ignore fetch failures
            }
          })
        );

        if (!cancelled) {
          reverseRelations = incoming;
        }
      })
      .catch(() => {
        if (!cancelled) reverseRelations = [];
      })
      .finally(() => {
        if (!cancelled) isLoadingReverseRelations = false;
      });

    return () => {
      cancelled = true;
    };
  });

  // Live FlowField Calculation Test
  let flowFieldTestResult = $state(null);
  let isTestingFlowField = $state(false);

  function parseFlowField(expr) {
    if (!expr || typeof expr !== "string") return null;
    const match = /^([a-zA-Z_]+)\s*\(\s*([a-zA-Z0-9_]+)(?:\.([a-zA-Z0-9_]+))?(?:\s+where\s*\{([^}]+)\})?\s*\)$/i.exec(expr.trim());
    if (!match) return null;
    return {
      method: match[1].toLowerCase(),
      targetTable: match[2],
      targetField: match[3] || (match[1].toLowerCase() === "count" ? "id" : ""),
      filter: (match[4] || "").trim(),
    };
  }

  let parsedFlowField = $derived(parseFlowField(selectedField?.computed));

  async function testFlowFieldCalculation() {
    if (!parsedFlowField) return;
    isTestingFlowField = true;
    flowFieldTestResult = null;
    try {
      const data = await StudioApi.getEntities(parsedFlowField.targetTable, { limit: 10 });
      const records = data.records || [];
      const method = parsedFlowField.method;
      let calculated = 0;

      if (method === "count") {
        calculated = records.length;
      } else if (method === "exist") {
        calculated = records.length > 0;
      } else if (method === "sum") {
        calculated = records.reduce((acc, row) => acc + (Number(row[parsedFlowField.targetField]) || 0), 0);
      } else if (method === "min") {
        const nums = records.map((r) => Number(r[parsedFlowField.targetField])).filter((n) => !isNaN(n));
        calculated = nums.length ? Math.min(...nums) : 0;
      } else if (method === "max") {
        const nums = records.map((r) => Number(r[parsedFlowField.targetField])).filter((n) => !isNaN(n));
        calculated = nums.length ? Math.max(...nums) : 0;
      } else if (method === "lookup") {
        calculated = records[0]?.[parsedFlowField.targetField] ?? "—";
      }

      flowFieldTestResult = {
        ok: true,
        calculated,
        sampleCount: records.length,
        targetTable: parsedFlowField.targetTable,
      };
    } catch (err) {
      flowFieldTestResult = {
        ok: false,
        error: err.message || "Failed to query target table",
      };
    } finally {
      isTestingFlowField = false;
    }
  }

  let foreignColumns = $state([]);
  let isLoadingForeignColumns = $state(false);

  $effect(() => {
    const fTable = selectedField?.foreignTable;
    if (!fTable) {
      foreignColumns = [];
      return;
    }
    let cancelled = false;
    isLoadingForeignColumns = true;
    StudioApi.getEntitySchema(fTable)
      .then((schema) => {
        if (cancelled) return;
        if (schema?.columns?.length) {
          foreignColumns = schema.columns.map((c) => ({
            id: c.name,
            name: c.name,
            description: c.data_type || "",
          }));
        } else {
          foreignColumns = [];
        }
      })
      .catch(() => {
        if (!cancelled) foreignColumns = [];
      })
      .finally(() => {
        if (!cancelled) isLoadingForeignColumns = false;
      });
    return () => {
      cancelled = true;
    };
  });
</script>

<div class="flex h-full w-full flex-col overflow-hidden bg-white select-none dark:bg-slate-950">
  {#snippet eventRow(label, active, home, onclick)}
    <div class="grid grid-cols-[7.25rem_minmax(0,1fr)_1.75rem] items-center gap-x-2 border-b border-slate-100 px-2.5 py-1 dark:border-slate-900">
      <span class="truncate text-[11px] text-slate-500">{label}</span>
      <button
        type="button"
        class="truncate text-left font-mono text-[11px] {active ? 'text-indigo-600 dark:text-indigo-400' : 'text-slate-300'}"
        title={home === "logic" ? "Saved in the logic companion" : home === "table" ? "Saved in the table" : ""}
        onclick={onclick}
      >
        {active ? "[Event Procedure]" : ""}
      </button>
      <Button variant="ghost" size="xs" iconOnly icon={Ellipsis} aria-label="Build {label}" title="Open in code editor" onclick={onclick} />
    </div>
  {/snippet}
  <div class="flex h-8 shrink-0 items-center justify-between gap-1.5 border-b border-slate-200 bg-slate-50/80 px-2 dark:border-slate-800 dark:bg-slate-900/60">
    <div class="flex items-center rounded-md border border-slate-200 dark:border-slate-700 bg-slate-200/60 dark:bg-slate-800 p-0.5 text-[11px]">
      <button
        type="button"
        disabled={!model?.fields?.length}
        onclick={() => { if (!selectedField) onSelectField?.(); }}
        class="px-2 py-0.5 rounded font-semibold transition-colors cursor-pointer disabled:opacity-40 {selectedField ? 'bg-white dark:bg-slate-950 text-indigo-600 dark:text-indigo-400 shadow-2xs' : 'text-slate-500 hover:text-slate-800 dark:hover:text-slate-200'}"
      >
        Field
      </button>
      <button
        type="button"
        onclick={() => onSelectTable?.()}
        class="px-2 py-0.5 rounded font-semibold transition-colors cursor-pointer {!selectedField ? 'bg-white dark:bg-slate-950 text-indigo-600 dark:text-indigo-400 shadow-2xs' : 'text-slate-500 hover:text-slate-800 dark:hover:text-slate-200'}"
      >
        Table
      </button>
    </div>
    <div class="flex min-w-0 items-center gap-1">
      {#if selectedField}
        <Badge tone="info" class="max-w-28 truncate shrink font-mono">{selectedField.name || "(unnamed)"}</Badge>
      {:else if model}
        <Badge class="shrink-0">{model.tableType || "Normal"}</Badge>
      {/if}
      {#if onClose}
        <Button
          variant="ghost"
          size="xs"
          icon={X}
          iconOnly
          class="shrink-0"
          title="Hide properties"
          aria-label="Hide properties"
          onclick={onClose}
        />
      {/if}
    </div>
  </div>

  <div class="flex-1 overflow-y-auto text-xs">
    {#if !model}
      <EmptyState title="No table" description="Open a table to edit its properties." />
    {:else if !selectedField}
      <div class="px-2.5 pt-2 pb-0.5 text-[10px] font-bold tracking-wider text-slate-400 uppercase">Table</div>
      <PropertyRow label="Caption" class="px-2.5 py-1">
        <Input size="sm" bind:value={model.caption} placeholder={model.name} oninput={handleTableCaptionInput} />
      </PropertyRow>
      <PropertyRow label="Name" class="px-2.5 py-1">
        <Input size="sm" type="mono" bind:value={model.name} oninput={handleTableNameInput} />
      </PropertyRow>
      <PropertyRow label="Description" class="px-2.5 py-1">
        <Input size="sm" bind:value={model.description} />
      </PropertyRow>
      <PropertyRow label="Table type" class="px-2.5 py-1">
        <Select bind:value={model.tableType} options={tableTypes} />
        {#if tableTypesError}
          <p class="text-[11px] text-rose-600">{tableTypesError}</p>
        {/if}
      </PropertyRow>
      <PropertyRow label="Per company" class="px-2.5 py-1">
        <Checkbox bind:checked={model.dataPerCompany} />
      </PropertyRow>
      <PropertyRow label="Lookup page" class="px-2.5 py-1">
        <Combobox
          density="sm"
          clearable={true}
          showFactBox={false}
          showRecordCount={false}
          sortable={false}
          placeholder="Lookup page"
          searchPlaceholder="Search pages..."
          dropdownClass="w-64 max-w-72"
          items={availablePages}
          value={model.lookupPage}
          onSelect={(item) => {
            model.lookupPage = item ? item.id : "";
          }}
        />
      </PropertyRow>
      <PropertyRow label="Drill down" class="px-2.5 py-1">
        <Combobox
          density="sm"
          clearable={true}
          showFactBox={false}
          showRecordCount={false}
          sortable={false}
          placeholder="Drill down page"
          searchPlaceholder="Search pages..."
          dropdownClass="w-64 max-w-72"
          items={availablePages}
          value={model.drillDownPage}
          onSelect={(item) => {
            model.drillDownPage = item ? item.id : "";
          }}
        />
      </PropertyRow>
      <div class="grid grid-cols-[7.25rem_minmax(0,1fr)] items-center gap-x-2 border-b border-slate-100 px-2.5 py-1 dark:border-slate-900">
        <span class="text-[11px] text-slate-500">Classification</span>
        <Select bind:value={model.dataClassification} options={classifications} />
      </div>
      <div class="grid grid-cols-[7.25rem_minmax(0,1fr)] items-center gap-x-2 border-b border-slate-100 px-2.5 py-1 dark:border-slate-900">
        <span class="text-[11px] text-slate-500">Obsolete</span>
        <Select
          bind:value={model.obsoleteState}
          options={[
            { value: "", label: "None" },
            { value: "Pending", label: "Pending" },
            { value: "Removed", label: "Removed" },
          ]}
        />
      </div>
      {#if model.obsoleteState}
        <div class="grid grid-cols-[7.25rem_minmax(0,1fr)] items-center gap-x-2 border-b border-slate-100 px-2.5 py-1 dark:border-slate-900">
          <span class="text-[11px] text-slate-500">Reason</span>
          <Input size="sm" bind:value={model.obsoleteReason} />
        </div>
      {/if}

      <div class="px-2.5 pt-2.5 pb-0.5 text-[10px] font-bold tracking-wider text-slate-400 uppercase flex items-center justify-between">
        <span>Referenced By ({reverseRelations.length})</span>
        {#if isLoadingReverseRelations}
          <span class="text-[10px] font-normal text-slate-400 lowercase">scanning...</span>
        {/if}
      </div>
      <div class="border-b border-slate-100 dark:border-slate-900 pb-1">
        {#if reverseRelations.length > 0}
          <div class="divide-y divide-slate-100 dark:divide-slate-900">
            {#each reverseRelations as rel}
              <div class="flex items-center justify-between px-2.5 py-1 hover:bg-slate-50 dark:hover:bg-slate-900/50">
                <div class="min-w-0 flex items-center gap-1.5 truncate">
                  <Link class="size-3 text-indigo-500 shrink-0" />
                  <span class="font-mono text-xs font-semibold text-slate-800 dark:text-slate-200">{rel.from_table}</span>
                  <span class="text-[10px] font-mono text-slate-400">.{rel.from_column}→.{rel.to_column}</span>
                </div>
                <button
                  type="button"
                  onclick={() => studioStore.openObject(rel.from_table, "design", "table")}
                  class="text-[10px] font-semibold text-indigo-600 dark:text-indigo-400 hover:underline cursor-pointer shrink-0 ml-2"
                >
                  Open
                </button>
              </div>
            {/each}
          </div>
        {:else if !isLoadingReverseRelations}
          <p class="px-2.5 py-1 text-[11px] text-slate-400">None</p>
        {/if}
      </div>

      <div class="px-2.5 pt-2.5 pb-0.5 text-[10px] font-bold tracking-wider text-slate-400 uppercase">Events</div>
      {#each TABLE_EVENTS as event (event.name)}
        {@const trigger = model.triggers.find((item) => item.name === event.name)}
        {@render eventRow(event.label, Boolean(trigger?.body?.trim()), trigger?.home, () => onOpenEvent?.(event.name))}
      {/each}
      {#if model.triggers.some((trigger) => trigger.home === "table") || model.fields.some((field) => field.validate?.home === "table")}
        <div class="px-2.5 py-1.5">
          <Button size="xs" variant="ghost" onclick={() => onMoveLogic?.()}>Move inline events to logic</Button>
        </div>
      {/if}

      <div class="px-2.5 pt-2.5 pb-0.5 text-[10px] font-bold tracking-wider text-slate-400 uppercase">Methods</div>
      {#each model.methods as method (method.id)}
        {@render eventRow(method.name || "method", Boolean(method.body?.trim()), method.home, () => onOpenEvent?.(`method:${method.name}`))}
      {/each}
      <div class="px-2.5 py-1.5">
        <Button size="xs" variant="secondary" onclick={() => onAddMethod?.()}>Add method</Button>
      </div>

      {#each model.extensions as extension}
        <div class="px-2.5 pt-2 pb-0.5 text-[10px] font-bold tracking-wider text-slate-400 uppercase">{extension.name}.ext.bl.bos</div>
        {#each extension.triggers as trigger (trigger.id)}
          {@render eventRow(trigger.name, Boolean(trigger.body?.trim()), "extension", () => onOpenEvent?.(`method:${trigger.name}`))}
        {/each}
      {/each}
    {:else}
      {@const parts = typeParts(selectedField.dataType)}
      <div class="flex items-center justify-between gap-2 border-b border-slate-100 px-2.5 py-1.5 dark:border-slate-900">
        <label class="inline-flex items-center gap-1.5 text-[11px] text-slate-600 dark:text-slate-300 cursor-pointer">
          <Checkbox bind:checked={selectedField.editable} />
          <span>Editable</span>
        </label>
        <label class="inline-flex items-center gap-1.5 text-[11px] text-slate-600 dark:text-slate-300 cursor-pointer">
          <Checkbox bind:checked={selectedField.visible} />
          <span>Visible</span>
        </label>
        <label class="inline-flex items-center gap-1.5 text-[11px] text-slate-600 dark:text-slate-300 cursor-pointer">
          <Checkbox bind:checked={selectedField.searchable} />
          <span>Searchable</span>
        </label>
      </div>

      {#if parts.base === "Enum"}
        {@const currentEnumName = parts.param || ""}
        {@const matchedEnum = availableEnums.find((e) => e.name.toLowerCase() === (currentEnumName || "status").toLowerCase())}
        <div class="grid grid-cols-[7.25rem_minmax(0,1fr)] items-center gap-x-2 border-b border-slate-100 px-2.5 py-1 dark:border-slate-900">
          <span class="text-[11px] text-slate-500">Enum Type</span>
          <div class="flex items-center gap-1 min-w-0">
            <div class="flex-1 min-w-0">
              <Combobox
                density="sm"
                clearable={false}
                showFactBox={false}
                showRecordCount={false}
                placeholder="Choose Enum..."
                searchPlaceholder="Search enums..."
                items={availableEnums}
                value={currentEnumName || matchedEnum?.name || ""}
                onSelect={(item) => {
                  selectedField.dataType = `Enum(${item.name})`;
                  if (!selectedField.defaultVal && item.members?.[0]) {
                    selectedField.defaultVal = item.members[0];
                  }
                }}
              />
            </div>
            <Button
              size="sm"
              variant="outline"
              icon={Plus}
              iconOnly
              tooltip="New Enum"
              onclick={() => openCreateEnumModal(currentEnumName)}
            />
          </div>
        </div>

        {#if matchedEnum}
          <div class="border-b border-slate-100 dark:border-slate-900 bg-slate-50/60 dark:bg-slate-900/40 px-2.5 py-1 flex flex-wrap gap-1 items-center">
            <span class="text-[10px] text-slate-400 font-mono mr-1">Values:</span>
            {#each matchedEnum.members as m}
              <button
                type="button"
                onclick={() => (selectedField.defaultVal = m)}
                class="px-1.5 py-0.5 rounded text-[10px] font-mono cursor-pointer transition-colors {selectedField.defaultVal === m || selectedField.defaultVal === `\"${m}\"` ? 'bg-indigo-600 text-white font-semibold' : 'bg-indigo-50 dark:bg-indigo-950/60 text-indigo-700 dark:text-indigo-300 border border-indigo-200/60 dark:border-indigo-800/60 hover:bg-indigo-100'}"
                title="Set as default"
              >
                {m}
              </button>
            {/each}
          </div>
        {:else if currentEnumName}
          <div class="border-b border-amber-200/60 dark:border-amber-800/40 bg-amber-50/70 dark:bg-amber-950/30 px-2.5 py-1 flex items-center justify-between text-[11px] text-amber-800 dark:text-amber-300">
            <span class="truncate">Enum <strong class="font-mono">{currentEnumName}</strong> not found</span>
            <button
              type="button"
              class="shrink-0 text-[10px] font-semibold text-indigo-600 dark:text-indigo-400 hover:underline cursor-pointer"
              onclick={() => openCreateEnumModal(currentEnumName)}
            >
              + Create
            </button>
          </div>
        {/if}
      {/if}

      <div class="px-2.5 pt-2 pb-0.5 text-[10px] font-bold tracking-wider text-slate-400 uppercase">Validation & Governance</div>
      <div class="grid grid-cols-[7.25rem_minmax(0,1fr)] items-center gap-x-2 border-b border-slate-100 px-2.5 py-1 dark:border-slate-900">
        <span class="text-[11px] text-slate-500">Mask</span>
        <Input size="sm" type="mono" bind:value={selectedField.mask} placeholder="e.g. AA-0000" />
      </div>
      <div class="grid grid-cols-[7.25rem_minmax(0,1fr)] items-center gap-x-2 border-b border-slate-100 px-2.5 py-1 dark:border-slate-900">
        <span class="text-[11px] text-slate-500">Classification</span>
        <Select bind:value={selectedField.dataClassification} options={classifications} />
      </div>
      <div class="grid grid-cols-[7.25rem_minmax(0,1fr)] items-center gap-x-2 border-b border-slate-100 px-2.5 py-1 dark:border-slate-900">
        <span class="text-[11px] text-slate-500">Drill down</span>
        <Combobox
          density="sm"
          clearable={true}
          showFactBox={false}
          showRecordCount={false}
          sortable={false}
          placeholder="Drill down page"
          searchPlaceholder="Search pages..."
          dropdownClass="w-64 max-w-72"
          items={availablePages}
          value={selectedField.drillDownPage}
          onSelect={(item) => {
            selectedField.drillDownPage = item ? item.id : "";
          }}
        />
      </div>

      <div class="px-2.5 pt-2 pb-0.5 text-[10px] font-bold tracking-wider text-slate-400 uppercase flex items-center justify-between">
        <span>Relation</span>
        <div class="flex items-center gap-1">
          <button
            type="button"
            class="text-[10px] font-medium px-1.5 py-0.5 rounded transition-colors {(!selectedField.relationMode || selectedField.relationMode === 'simple') ? 'bg-indigo-100 dark:bg-indigo-950 text-indigo-700 dark:text-indigo-300 font-semibold' : 'text-slate-400 hover:text-slate-600'}"
            onclick={() => { selectedField.relationMode = 'simple'; }}
          >
            Static
          </button>
          <button
            type="button"
            class="text-[10px] font-medium px-1.5 py-0.5 rounded transition-colors {selectedField.relationMode === 'conditional' ? 'bg-indigo-100 dark:bg-indigo-950 text-indigo-700 dark:text-indigo-300 font-semibold' : 'text-slate-400 hover:text-slate-600'}"
            onclick={() => { selectedField.relationMode = 'conditional'; isRelationModalOpen = true; }}
          >
            Conditional
          </button>
        </div>
      </div>

      {#if selectedField.relationMode === 'conditional'}
        <div class="border-b border-slate-100 px-2.5 py-2 dark:border-slate-900 space-y-2">
          <div class="flex items-center justify-between">
            <span class="text-[11px] text-slate-500">Matrix Rules</span>
            <span class="text-[10px] font-mono px-1.5 py-0.2 rounded-full bg-indigo-50 dark:bg-indigo-950 text-indigo-600 dark:text-indigo-400 border border-indigo-200 dark:border-indigo-800">
              {(selectedField.relationBranches || []).length} rule(s)
            </span>
          </div>
          <Button
            size="xs"
            variant="secondary"
            class="w-full justify-center"
            icon={Split}
            onclick={() => { isRelationModalOpen = true; }}
          >
            Edit Relation Matrix...
          </Button>
          {#if (selectedField.relationBranches || []).length > 0}
            <div class="space-y-1 max-h-24 overflow-y-auto text-[10px] font-mono p-1.5 rounded bg-slate-50 dark:bg-slate-900 border border-slate-200/70 dark:border-slate-800 text-slate-600 dark:text-slate-400">
              {#each selectedField.relationBranches as b}
                <div class="truncate">
                  {#if b.condition}
                    <span class="text-indigo-600 dark:text-indigo-400">when</span> ({b.condition}) =&gt; {b.table}.{b.field}
                  {:else}
                    <span class="text-amber-600 dark:text-amber-400">default</span> =&gt; {b.table}.{b.field}
                  {/if}
                </div>
              {/each}
            </div>
          {/if}
        </div>
      {:else}
        <div class="grid grid-cols-[7.25rem_minmax(0,1fr)] items-center gap-x-2 border-b border-slate-100 px-2.5 py-1 dark:border-slate-900">
          <span class="text-[11px] text-slate-500">Foreign table</span>
          <Combobox
            density="sm"
            clearable={true}
            showFactBox={false}
            showRecordCount={false}
            sortable={false}
            placeholder="Table"
            searchPlaceholder="Search tables..."
            dropdownClass="w-64 max-w-72"
            items={availableTables}
            value={selectedField.foreignTable}
            onSelect={(item) => {
              selectedField.foreignTable = item ? item.id : "";
            }}
          />
        </div>
        <div class="grid grid-cols-[7.25rem_minmax(0,1fr)] items-center gap-x-2 border-b border-slate-100 px-2.5 py-1 dark:border-slate-900">
          <span class="text-[11px] text-slate-500">Foreign col</span>
          {#if foreignColumns.length > 0}
            <Combobox
              density="sm"
              clearable={true}
              showFactBox={false}
              showRecordCount={false}
              sortable={false}
              placeholder="Column"
              searchPlaceholder="Search columns..."
              dropdownClass="w-64 max-w-72"
              items={foreignColumns}
              value={selectedField.foreignColumn}
              onSelect={(item) => {
                selectedField.foreignColumn = item ? item.id : "";
              }}
            />
          {:else}
            <Input size="sm" type="mono" bind:value={selectedField.foreignColumn} placeholder={isLoadingForeignColumns ? "Loading..." : "id or code"} />
          {/if}
        </div>
        <div class="grid grid-cols-[7.25rem_minmax(0,1fr)] items-center gap-x-2 border-b border-slate-100 px-2.5 py-1 dark:border-slate-900">
          <span class="text-[11px] text-slate-500">On delete</span>
          <Select bind:value={selectedField.onDeleteAction} options={deleteOptions} />
        </div>
      {/if}

      <div class="px-2.5 pt-2 pb-0.5 text-[10px] font-bold tracking-wider text-slate-400 uppercase flex items-center justify-between">
        <span>FlowField</span>
        {#if parsedFlowField}
          <span class="inline-flex items-center gap-1 text-[10px] font-mono text-emerald-600 dark:text-emerald-400 font-semibold">
            <CheckCircle2 class="size-3" />
            {parsedFlowField.method.toUpperCase()}
          </span>
        {/if}
      </div>
      <div class="space-y-2 border-b border-slate-100 px-2.5 py-2 dark:border-slate-900">
        <Input size="sm" type="mono" bind:value={selectedField.computed} placeholder={"sum(SalesLine.amount where { documentId == this.id })"} />

        {#if parsedFlowField}
          <div class="p-2 rounded-md bg-indigo-50/60 dark:bg-indigo-950/30 border border-indigo-200/60 dark:border-indigo-800/40 text-[11px] space-y-1.5">
            <div class="flex flex-wrap items-center justify-between gap-x-2 gap-y-0.5 break-all font-mono text-[10px] text-indigo-700 dark:text-indigo-300 font-medium">
              <span>Target: {parsedFlowField.targetTable}.{parsedFlowField.targetField}</span>
              {#if parsedFlowField.filter}
                <span class="text-slate-500">where &#123; {parsedFlowField.filter} &#125;</span>
              {/if}
            </div>

            <button
              type="button"
              onclick={testFlowFieldCalculation}
              disabled={isTestingFlowField}
              class="w-full py-1 px-2 rounded bg-indigo-600 hover:bg-indigo-700 text-white font-medium text-[11px] flex items-center justify-center gap-1 cursor-pointer transition-colors shadow-2xs disabled:opacity-50"
            >
              <Play class="size-3 fill-current" />
              <span>{isTestingFlowField ? "Evaluating..." : "Test Live"}</span>
            </button>

            {#if flowFieldTestResult}
              <div class="pt-1 border-t border-indigo-200/60 dark:border-indigo-800/40">
                {#if flowFieldTestResult.ok}
                  <div class="flex items-center justify-between text-[11px]">
                    <span class="text-slate-500">{flowFieldTestResult.sampleCount} rows:</span>
                    <span class="font-mono font-bold text-slate-900 dark:text-slate-100">{flowFieldTestResult.calculated}</span>
                  </div>
                {:else}
                  <div class="text-[10px] text-rose-600 dark:text-rose-400">
                    {flowFieldTestResult.error}
                  </div>
                {/if}
              </div>
            {/if}
          </div>
        {/if}

        <Button class="w-full" size="sm" icon={Calculator} variant="secondary" onclick={() => (isFlowFieldWizardOpen = true)}>
          Configure wizard
        </Button>
      </div>

      <div class="px-2.5 pt-2 pb-0.5 text-[10px] font-bold tracking-wider text-slate-400 uppercase">Events</div>
      {@render eventRow("On Validate", Boolean(selectedField.validate?.body?.trim()), selectedField.validate?.home, () => onOpenEvent?.(`validate ${selectedField.name}`))}
    {/if}
  </div>
</div>

<FlowFieldWizardModal bind:isOpen={isFlowFieldWizardOpen} bind:field={selectedField} currentTable={model} />

<TableRelationModal
  bind:isOpen={isRelationModalOpen}
  field={selectedField}
  {model}
  {availableTables}
/>

<CreateEnumModal
  bind:isOpen={isCreateEnumModalOpen}
  initialName={enumModalInitialName}
  packageName={model?.packageName || "bos.app"}
  onCreated={({ name, members }) => {
    if (selectedField) {
      selectedField.dataType = `Enum(${name})`;
      if (!selectedField.defaultVal && members[0]) {
        selectedField.defaultVal = members[0];
      }
    }
  }}
/>
