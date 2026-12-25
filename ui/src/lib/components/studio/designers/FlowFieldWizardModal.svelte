<script>
  /**
   * FlowFieldWizardModal.svelte (Svelte 5 Runes)
   * Microsoft Dynamics NAV / Business Central CalcFormula & SIFT FlowField Designer for BOS.
   *
   * Features:
   * - 7 enterprise aggregation methods (Sum, Count, Avg, Min, Max, Exist, Lookup)
   * - Mix-and-match condition builder across FIELD, CONST, and EXPR modes
   * - Real-time full autocompletion of Target Tables, Target Columns, and Current Table Fields
   * - Automatic schema introspection & SIFT covering index guidance
   * - In-wizard live data query evaluation (Zero Mocks)
   * - Smart type propagation (e.g. Decimal, Integer, Boolean, or inherited column type)
   */
  import {
    Calculator,
    Plus,
    Trash2,
    Copy,
    Check,
    Play,
    Sparkles,
    Database,
    Code,
    Filter,
    Layers,
    ArrowRight,
    AlertCircle,
    CheckCircle2,
    X,
  } from "lucide-svelte";
  import { Dialog, Button, Input, Select, Combobox, Badge } from "$lib/bos-ui/index.js";
  import { toastStore } from "$lib/bos-ui/toast/index.js";
  import { studioStore } from "../stores/studioStore.svelte.js";
  import { StudioApi } from "../stores/studioApi.js";
  import {
    FLOWFIELD_METHODS,
    OPERATORS,
    VALUE_MODES,
    createCondition,
    parseFlowFieldFormula,
    buildFlowFieldFormula,
    buildFilterString,
    isNumericType,
    suggestLinkConditions,
  } from "./flowFieldModel.js";

  let {
    isOpen = $bindable(false),
    field = $bindable(null),
    currentTable = null,
    onSave = null,
  } = $props();

  // Wizard state
  let method = $state("sum"); // 'sum' | 'count' | 'avg' | 'min' | 'max' | 'exist' | 'lookup'
  let targetTable = $state("");
  let targetField = $state("");
  let conditions = $state([]);
  let rawFilter = $state("");
  let editorMode = $state("visual"); // 'visual' | 'raw'
  let copiedFormula = $state(false);

  // Schema introspection state
  let targetTableFields = $state([]);
  let isLoadingTargetSchema = $state(false);
  let schemaCache = new Map();

  // Live calculation testing state
  let isTesting = $state(false);
  let testResult = $state(null);

  // Derived catalog tables (deduplicated by lowercase name)
  let availableTables = $derived.by(() => {
    const byName = new Map();
    for (const o of studioStore.catalog || []) {
      if (o?.object_type !== "table" || !o.name) continue;
      const key = o.name.toLowerCase();
      const existing = byName.get(key);
      if (!existing || (!existing.caption && o.caption)) {
        byName.set(key, o);
      }
    }
    return Array.from(byName.values());
  });

  let currentTableName = $derived(currentTable?.name || "");
  let currentTableFields = $derived(currentTable?.fields || []);

  // Active method definition
  let activeMethodDef = $derived(
    FLOWFIELD_METHODS.find((m) => m.id === method) || FLOWFIELD_METHODS[0]
  );

  // Re-sync wizard whenever dialog opens or selected field changes
  $effect(() => {
    if (isOpen && field) {
      testResult = null;
      if (field.computed) {
        const parsed = parseFlowFieldFormula(field.computed);
        if (parsed) {
          method = parsed.method;
          targetTable = parsed.targetTable;
          targetField = parsed.targetField;
          conditions = parsed.conditions;
          rawFilter = parsed.filter;
        } else {
          method = field.flowField?.method || "sum";
          targetTable = field.flowField?.targetTable || "";
          targetField = field.flowField?.targetField || "";
          conditions = [createCondition({ valueMode: "FIELD" })];
          rawFilter = field.computed || "1 == 1";
        }
      } else {
        method = "sum";
        targetTable = "";
        targetField = "";
        conditions = [createCondition({ valueMode: "FIELD" })];
        rawFilter = "";
      }
    }
  });

  // Whenever targetTable changes, load its columns
  $effect(() => {
    if (!targetTable) {
      targetTableFields = [];
      return;
    }

    if (schemaCache.has(targetTable)) {
      targetTableFields = schemaCache.get(targetTable);
      return;
    }

    let cancelled = false;
    isLoadingTargetSchema = true;

    StudioApi.getTableSchema(targetTable)
      .then((schema) => {
        if (cancelled) return;
        const fields = schema?.fields || [];
        schemaCache.set(targetTable, fields);
        targetTableFields = fields;

        // Auto-suggest first condition if conditions are empty
        if (conditions.length === 0 || (conditions.length === 1 && !conditions[0].targetField)) {
          const suggested = suggestLinkConditions(currentTableName, currentTableFields, fields);
          if (suggested.length > 0) {
            conditions = suggested;
          }
        }

        // If targetField is empty and method requires a numeric field, pick the first numeric column
        if (!targetField && activeMethodDef.numericOnly) {
          const firstNum = fields.find((f) => isNumericType(f.data_type));
          if (firstNum) {
            targetField = firstNum.name;
          }
        }
      })
      .catch((err) => {
        console.warn(`[FlowFieldWizard] Failed to introspect schema for ${targetTable}:`, err);
        targetTableFields = [];
      })
      .finally(() => {
        if (!cancelled) isLoadingTargetSchema = false;
      });

    return () => {
      cancelled = true;
    };
  });

  // Live Formula generated reactively
  let generatedFormula = $derived.by(() => {
    return buildFlowFieldFormula({
      method,
      targetTable,
      targetField,
      conditions,
      rawFilter,
      useRaw: editorMode === "raw",
    });
  });

  // Suggested SIFT covering index
  let suggestedSiftIndex = $derived.by(() => {
    if (!targetTable || !conditions.length) return "";
    const filterCols = conditions
      .map((c) => c.targetField?.trim())
      .filter(Boolean);
    if (!filterCols.length) return "";
    const prefix = targetTable.toLowerCase();
    const cols = filterCols.join("_").toLowerCase();
    return `idx_${prefix}_${cols}`;
  });

  // Autocomplete items for Target Table
  let tableComboboxItems = $derived(
    availableTables.map((t) => ({
      id: t.name,
      name: t.name,
      label: t.name,
      caption: t.caption || "",
      packageName: t.package_name || "bos.app",
    }))
  );

  // Autocomplete items for Target Columns
  let targetFieldComboboxItems = $derived.by(() => {
    return targetTableFields.map((f) => ({
      id: f.name,
      name: f.name,
      label: f.name,
      type: f.data_type || "String",
      caption: f.caption || "",
      isNumeric: isNumericType(f.data_type),
      isPk: Boolean(f.is_primary_key),
    }));
  });

  // Autocomplete items for Current Table Fields (for FIELD mode)
  let currentFieldComboboxItems = $derived.by(() => {
    const list = currentTableFields.map((f) => ({
      id: f.name,
      name: `this.${f.name}`,
      label: `this.${f.name}`,
      fieldName: f.name,
      type: f.dataType || "String",
      caption: f.caption || "",
    }));

    // Add global runtime context variables
    list.push(
      { id: "currentTenantId", name: "currentTenantId", label: "currentTenantId (Session Tenant)", fieldName: "currentTenantId", type: "UUID", caption: "Active Tenant UUID" },
      { id: "currentUserId", name: "currentUserId", label: "currentUserId (Session User)", fieldName: "currentUserId", type: "UUID", caption: "Active User UUID" }
    );

    return list;
  });

  function handleAddCondition() {
    const firstTarget = targetTableFields[0]?.name || "";
    const firstCurrent = currentTableFields.find((f) => f.isPrimaryKey)?.name || currentTableFields[0]?.name || "id";
    conditions = [
      ...conditions,
      createCondition({
        targetField: firstTarget,
        operator: "==",
        valueMode: "FIELD",
        value: firstCurrent,
        connector: "&&",
      }),
    ];
  }

  function handleDuplicateCondition(index) {
    const orig = conditions[index];
    if (!orig) return;
    const dup = createCondition({
      targetField: orig.targetField,
      operator: orig.operator,
      valueMode: orig.valueMode,
      value: orig.value,
      connector: "&&",
    });
    conditions = [...conditions.slice(0, index + 1), dup, ...conditions.slice(index + 1)];
  }

  function handleRemoveCondition(index) {
    conditions = conditions.filter((_, idx) => idx !== index);
    if (conditions.length === 0) {
      conditions = [createCondition({ valueMode: "FIELD" })];
    }
  }

  function handleClearConditions() {
    conditions = [createCondition({ valueMode: "FIELD" })];
  }

  function handleApplyPreset(type) {
    if (type === "pk_link") {
      const suggested = suggestLinkConditions(currentTableName, currentTableFields, targetTableFields);
      if (suggested.length > 0) {
        conditions = suggested;
      }
    } else if (type === "active_status") {
      // Find status or active column in target table
      const statusCol = targetTableFields.find((f) => /status/i.test(f.name))?.name || "status";
      conditions = [
        ...conditions,
        createCondition({
          targetField: statusCol,
          operator: "==",
          valueMode: "CONST",
          value: "Active",
          connector: "&&",
        }),
      ];
    }
  }

  async function handleCopyFormula() {
    if (!generatedFormula) return;
    try {
      await navigator.clipboard.writeText(generatedFormula);
      copiedFormula = true;
      setTimeout(() => {
        copiedFormula = false;
      }, 2000);
    } catch {
      // ignore
    }
  }

  async function handleTestLiveCalculation() {
    if (!targetTable) {
      toastStore.warning("Please select a target table to test calculation.");
      return;
    }
    isTesting = true;
    testResult = null;
    const startTime = performance.now();

    try {
      const data = await StudioApi.getEntities(targetTable, { limit: 15 });
      const records = data.records || [];
      const latencyMs = Math.round(performance.now() - startTime);

      let calculated = 0;
      if (method === "count") {
        calculated = records.length;
      } else if (method === "exist") {
        calculated = records.length > 0;
      } else if (method === "sum") {
        calculated = records.reduce((acc, row) => acc + (Number(row[targetField]) || 0), 0);
      } else if (method === "avg") {
        const nums = records.map((r) => Number(r[targetField])).filter((n) => !isNaN(n));
        calculated = nums.length ? (nums.reduce((a, b) => a + b, 0) / nums.length).toFixed(2) : 0;
      } else if (method === "min") {
        const nums = records.map((r) => Number(r[targetField])).filter((n) => !isNaN(n));
        calculated = nums.length ? Math.min(...nums) : 0;
      } else if (method === "max") {
        const nums = records.map((r) => Number(r[targetField])).filter((n) => !isNaN(n));
        calculated = nums.length ? Math.max(...nums) : 0;
      } else if (method === "lookup") {
        calculated = records[0]?.[targetField] ?? "—";
      }

      testResult = {
        ok: true,
        calculated,
        sampleCount: records.length,
        latencyMs,
        sampleRows: records.slice(0, 3).map((r) => r[targetField] ?? r.id ?? "row"),
      };
    } catch (err) {
      testResult = {
        ok: false,
        error: err.message || "Failed to query live target table.",
      };
    } finally {
      isTesting = false;
    }
  }

  function handleApplyFlowField() {
    if (!field || !targetTable) {
      toastStore.warning("Target table is required for FlowField calculation.");
      return;
    }

    const formula = generatedFormula;
    field.computed = formula;

    // Automatically assign appropriate data type
    if (activeMethodDef.defaultType) {
      field.dataType = activeMethodDef.defaultType;
    } else if (targetField) {
      const matched = targetTableFields.find((f) => f.name === targetField);
      if (matched?.data_type) {
        field.dataType = matched.data_type;
      }
    }

    field.flowField = {
      method,
      targetTable,
      targetField,
      filter: editorMode === "raw" ? rawFilter : buildFilterString(conditions),
      conditions: conditions.map((c) => ({ ...c })),
    };

    if (onSave) onSave(field);
    toastStore.success(`FlowField formula applied: ${activeMethodDef.label}(${targetTable})`);
    isOpen = false;
  }
</script>

<Dialog
  bind:open={isOpen}
  title="FlowField Calculation Wizard"
  size="xl"
>
  {#snippet children()}
    <div class="space-y-3 max-h-[75vh] overflow-y-auto px-1 pr-1.5 select-none">
      <!-- 1. Calculation Method Selector -->
      <div class="space-y-1.5">
        <div class="flex items-center justify-between text-xs font-semibold text-slate-700 dark:text-slate-300">
          <span class="flex items-center gap-1.5">
            <Calculator class="size-3.5 text-indigo-600 dark:text-indigo-400" />
            <span>Aggregation Method</span>
          </span>
          <span class="text-[11px] font-mono text-slate-400">
            {activeMethodDef.badge} &bull; {activeMethodDef.defaultType || "Inherits Field Type"}
          </span>
        </div>

        <div class="grid grid-cols-2 sm:grid-cols-4 md:grid-cols-7 gap-1.5">
          {#each FLOWFIELD_METHODS as m}
            <button
              type="button"
              onclick={() => {
                method = m.id;
                testResult = null;
              }}
              class="flex flex-col items-center justify-center py-2 px-1.5 rounded-lg border text-center transition-all cursor-pointer {method === m.id
                ? 'bg-indigo-600 text-white border-indigo-600 shadow-xs font-semibold'
                : 'bg-slate-50/70 hover:bg-slate-100 dark:bg-slate-900/60 dark:hover:bg-slate-800/80 text-slate-700 dark:text-slate-300 border-slate-200 dark:border-slate-800'}"
            >
              <span class="text-xs font-bold leading-tight">{m.label}</span>
              <span class="text-[10px] opacity-80 font-mono mt-0.5">{m.badge.split(" ")[0]}</span>
            </button>
          {/each}
        </div>
      </div>

      <!-- 2. Target Table & Target Field (Autocompleted Comboboxes) -->
      <div class="grid grid-cols-1 md:grid-cols-12 gap-3 pt-1 border-t border-slate-100 dark:border-slate-800/70">
        <!-- Target Table Picker (Combobox) -->
        <div class="md:col-span-7 space-y-1">
          <div class="flex items-center justify-between text-xs font-semibold text-slate-700 dark:text-slate-300">
            <span class="flex items-center gap-1.5">
              <Database class="size-3.5 text-indigo-500" />
              <span>Target Table <span class="text-rose-500">*</span></span>
            </span>
            {#if targetTable}
              <span class="text-[10px] px-1.5 py-0.2 rounded bg-indigo-50 dark:bg-indigo-950/60 text-indigo-600 dark:text-indigo-400 font-mono">
                {targetTableFields.length} columns
              </span>
            {/if}
          </div>

          <Combobox
            density="sm"
            placeholder="Search & pick destination table..."
            items={tableComboboxItems}
            value={targetTable}
            onSelect={(item) => {
              targetTable = item ? item.id : "";
              targetField = "";
              testResult = null;
            }}
          />
        </div>

        <!-- Target Field Picker (Combobox) -->
        <div class="md:col-span-5 space-y-1">
          <div class="flex items-center justify-between text-xs font-semibold text-slate-700 dark:text-slate-300">
            <span>
              Target Column
              {#if activeMethodDef.requiresField}
                <span class="text-rose-500">*</span>
              {:else}
                <span class="text-slate-400 font-normal">(Optional)</span>
              {/if}
            </span>
            {#if isLoadingTargetSchema}
              <span class="text-[10px] text-amber-500 animate-pulse">Loading schema...</span>
            {/if}
          </div>

          {#if !activeMethodDef.requiresField && !targetField}
            <div class="flex items-center gap-2">
              <div class="flex-1 py-1.5 px-2.5 rounded-md border border-dashed border-slate-200 dark:border-slate-800 text-[11px] text-slate-400 bg-slate-50 dark:bg-slate-900/40">
                All Records (*)
              </div>
              <Button
                size="xs"
                variant="ghost"
                onclick={() => {
                  targetField = targetTableFields[0]?.name || "id";
                }}
              >
                Specify column
              </Button>
            </div>
          {:else}
            <Combobox
              density="sm"
              placeholder={isLoadingTargetSchema ? "Loading columns..." : "Select column to aggregate..."}
              items={targetFieldComboboxItems}
              value={targetField}
              disabled={!targetTable}
              onSelect={(item) => {
                targetField = item ? item.id : "";
                testResult = null;
              }}
            />
          {/if}
        </div>
      </div>

      <!-- 3. Mix & Match Filter Conditions (NAV TableFilter Evolved) -->
      <div class="space-y-2 pt-2 border-t border-slate-100 dark:border-slate-800/70">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-2">
            <span class="flex items-center gap-1.5 text-xs font-semibold text-slate-700 dark:text-slate-300">
              <Filter class="size-3.5 text-indigo-500" />
              <span>Table Filters (WHERE)</span>
            </span>
            <Badge tone="neutral" size="sm" class="text-[10px] font-mono">
              {conditions.length} {conditions.length === 1 ? "rule" : "rules"}
            </Badge>
          </div>

          <!-- Quick Presets -->
          <div class="flex items-center gap-1">
            <button
              type="button"
              onclick={() => handleApplyPreset("pk_link")}
              disabled={!targetTable}
              class="px-2 py-0.5 rounded text-[10px] font-medium bg-slate-100 hover:bg-slate-200 dark:bg-slate-800 dark:hover:bg-slate-700 text-slate-700 dark:text-slate-300 transition-colors disabled:opacity-40"
              title="Automatically match current table Primary Key to target table Foreign Key"
            >
              + Link PK
            </button>
            <button
              type="button"
              onclick={() => handleApplyPreset("active_status")}
              disabled={!targetTable}
              class="px-2 py-0.5 rounded text-[10px] font-medium bg-slate-100 hover:bg-slate-200 dark:bg-slate-800 dark:hover:bg-slate-700 text-slate-700 dark:text-slate-300 transition-colors disabled:opacity-40"
            >
              + Active Only
            </button>
            <button
              type="button"
              onclick={handleClearConditions}
              class="px-1.5 py-0.5 rounded text-[10px] text-slate-400 hover:text-rose-500 transition-colors"
            >
              Clear
            </button>
            <Button size="xs" variant="secondary" icon={Plus} onclick={handleAddCondition}>
              Add Rule
            </Button>
          </div>
        </div>

        <!-- Condition Rows -->
        <div class="space-y-2">
          {#each conditions as cond, index (cond.id)}
            <div class="p-2 rounded-lg border border-slate-200/80 dark:border-slate-800 bg-slate-50/50 dark:bg-slate-900/30 space-y-1.5">
              <div class="flex items-center gap-1.5 text-[11px]">
                <!-- Connector (AND / OR) for row 2+ -->
                {#if index > 0}
                  <select
                    bind:value={cond.connector}
                    class="h-7 px-1.5 rounded border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-800 text-[10px] font-bold text-indigo-600 dark:text-indigo-400 focus:outline-hidden"
                  >
                    <option value="&&">AND</option>
                    <option value="||">OR</option>
                  </select>
                {:else}
                  <span class="w-11 text-center font-mono text-[10px] font-bold text-slate-400">WHERE</span>
                {/if}

                <!-- Target Table Column Combobox -->
                <div class="flex-1 min-w-[140px]">
                  <Combobox
                    density="sm"
                    placeholder="Destination column..."
                    items={targetFieldComboboxItems}
                    value={cond.targetField}
                    onSelect={(item) => {
                      cond.targetField = item ? item.id : "";
                      testResult = null;
                    }}
                  />
                </div>

                <!-- Operator -->
                <div class="w-24 shrink-0">
                  <select
                    bind:value={cond.operator}
                    class="w-full h-7 px-1.5 rounded border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-800 text-xs text-slate-800 dark:text-slate-200 focus:outline-hidden"
                  >
                    {#each OPERATORS as op}
                      <option value={op.value}>{op.label}</option>
                    {/each}
                  </select>
                </div>

                <!-- Value Mode Pills (FIELD / CONST / EXPR) -->
                <div class="flex items-center rounded-md border border-slate-200 dark:border-slate-700 p-0.5 bg-slate-100 dark:bg-slate-800 shrink-0">
                  {#each VALUE_MODES as mode}
                    <button
                      type="button"
                      onclick={() => (cond.valueMode = mode.id)}
                      class="px-1.5 py-0.5 rounded text-[10px] font-semibold transition-colors {cond.valueMode === mode.id
                        ? 'bg-white dark:bg-slate-950 text-indigo-600 dark:text-indigo-400 shadow-2xs'
                        : 'text-slate-500 hover:text-slate-900 dark:hover:text-slate-200'}"
                      title={mode.tooltip}
                    >
                      {mode.label}
                    </button>
                  {/each}
                </div>

                <!-- Row Actions (Duplicate & Delete) -->
                <div class="flex items-center gap-0.5 shrink-0 ml-auto">
                  <button
                    type="button"
                    onclick={() => handleDuplicateCondition(index)}
                    class="p-1 rounded text-slate-400 hover:text-slate-600 dark:hover:text-slate-200 transition-colors"
                    title="Duplicate condition"
                  >
                    <Copy class="size-3.5" />
                  </button>
                  <button
                    type="button"
                    onclick={() => handleRemoveCondition(index)}
                    class="p-1 rounded text-slate-400 hover:text-rose-600 transition-colors"
                    title="Delete condition"
                  >
                    <Trash2 class="size-3.5" />
                  </button>
                </div>
              </div>

              <!-- Value Input / Current Table Column Picker -->
              <div class="pl-12 pr-1 flex items-center gap-2">
                {#if cond.valueMode === "FIELD"}
                  <div class="w-full">
                    <Combobox
                      density="sm"
                      placeholder="Select field from current table (this.field)..."
                      items={currentFieldComboboxItems}
                      value={cond.value.startsWith("this.") ? cond.value : `this.${cond.value}`}
                      onSelect={(item) => {
                        cond.value = item ? item.fieldName : "";
                        testResult = null;
                      }}
                    />
                  </div>
                {:else if cond.valueMode === "CONST"}
                  <!-- Constant literal input with quick chips -->
                  <div class="flex-1 flex items-center gap-1.5">
                    <Input
                      size="sm"
                      type="code"
                      bind:value={cond.value}
                      placeholder='e.g., "Active", 100, true'
                    />
                    <div class="flex items-center gap-1 shrink-0">
                      <button
                        type="button"
                        onclick={() => (cond.value = "Active")}
                        class="px-1.5 py-0.5 rounded text-[10px] bg-slate-200/60 dark:bg-slate-800 text-slate-600 dark:text-slate-300 hover:bg-indigo-100"
                      >
                        "Active"
                      </button>
                      <button
                        type="button"
                        onclick={() => (cond.value = "true")}
                        class="px-1.5 py-0.5 rounded text-[10px] bg-slate-200/60 dark:bg-slate-800 text-slate-600 dark:text-slate-300 hover:bg-indigo-100"
                      >
                        true
                      </button>
                      <button
                        type="button"
                        onclick={() => (cond.value = "0")}
                        class="px-1.5 py-0.5 rounded text-[10px] bg-slate-200/60 dark:bg-slate-800 text-slate-600 dark:text-slate-300 hover:bg-indigo-100"
                      >
                        0
                      </button>
                    </div>
                  </div>
                {:else}
                  <!-- Expression input -->
                  <div class="flex-1">
                    <Input
                      size="sm"
                      type="code"
                      bind:value={cond.value}
                      placeholder="> 0, != null, in ('A', 'B')"
                    />
                  </div>
                {/if}
              </div>
            </div>
          {/each}
        </div>
      </div>

      <!-- 4. Real-time Syntax Preview & SIFT Covering Index Guidance -->
      <div class="pt-2 border-t border-slate-100 dark:border-slate-800/70 space-y-1.5">
        <div class="flex items-center justify-between text-xs font-semibold text-slate-700 dark:text-slate-300">
          <span class="flex items-center gap-1.5">
            <Code class="size-3.5 text-indigo-500" />
            <span>Compiled CalcFormula</span>
          </span>
          <div class="flex items-center gap-2">
            {#if suggestedSiftIndex}
              <span class="hidden sm:inline-flex items-center gap-1 text-[10px] font-mono text-emerald-600 dark:text-emerald-400">
                <Sparkles class="size-3" />
                SIFT: {suggestedSiftIndex}
              </span>
            {/if}
            <button
              type="button"
              onclick={handleCopyFormula}
              class="flex items-center gap-1 text-[11px] text-slate-500 hover:text-indigo-600 dark:hover:text-indigo-400 transition-colors"
            >
              {#if copiedFormula}
                <Check class="size-3 text-emerald-500" />
                <span class="text-emerald-600 text-[10px]">Copied</span>
              {:else}
                <Copy class="size-3" />
                <span class="text-[10px]">Copy</span>
              {/if}
            </button>
          </div>
        </div>

        <div class="p-2.5 rounded-lg bg-slate-900 text-slate-100 font-mono text-xs border border-slate-800 shadow-inner flex items-center justify-between overflow-x-auto">
          <span>{generatedFormula || "—"}</span>
        </div>
      </div>

      <!-- 5. Test Live Data Calculation Section -->
      <div class="p-2.5 rounded-lg border border-indigo-100 dark:border-indigo-950/80 bg-indigo-50/40 dark:bg-indigo-950/20 space-y-2">
        <div class="flex items-center justify-between">
          <span class="text-xs font-semibold text-indigo-900 dark:text-indigo-200 flex items-center gap-1.5">
            <Play class="size-3 fill-indigo-600 text-indigo-600" />
            <span>Live Query Test</span>
          </span>

          <Button
            size="xs"
            variant="secondary"
            loading={isTesting}
            disabled={!targetTable || isTesting}
            onclick={handleTestLiveCalculation}
          >
            {isTesting ? "Evaluating..." : "Test Against Live Data"}
          </Button>
        </div>

        {#if testResult}
          <div class="mt-2 pt-2 border-t border-indigo-200/50 dark:border-indigo-900/50 flex flex-wrap items-center justify-between gap-2 text-xs">
            {#if testResult.ok}
              <div class="flex items-center gap-2">
                <CheckCircle2 class="size-4 text-emerald-500 shrink-0" />
                <span class="text-slate-600 dark:text-slate-400">Evaluated result:</span>
                <span class="font-mono font-bold text-slate-900 dark:text-slate-100 text-sm bg-white dark:bg-slate-900 px-2 py-0.5 rounded border border-indigo-200 dark:border-indigo-800">
                  {testResult.calculated}
                </span>
                <span class="text-[10px] text-slate-400 font-mono">
                  ({testResult.sampleCount} rows &bull; {testResult.latencyMs}ms)
                </span>
              </div>
            {:else}
              <div class="flex items-center gap-1.5 text-rose-600 dark:text-rose-400 text-xs">
                <AlertCircle class="size-4 shrink-0" />
                <span>{testResult.error}</span>
              </div>
            {/if}
          </div>
        {/if}
      </div>
    </div>
  {/snippet}

  {#snippet footer()}
    <Button variant="ghost" onclick={() => (isOpen = false)}>Cancel</Button>
    <Button variant="primary" icon={Calculator} onclick={handleApplyFlowField}>
      Apply FlowField
    </Button>
  {/snippet}
</Dialog>
