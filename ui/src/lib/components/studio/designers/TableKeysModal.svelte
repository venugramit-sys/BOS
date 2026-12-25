<script>
  /**
   * TableKeysModal.svelte
   * Visual Keys & Indexes Manager for Table Designer.
   * Supports Primary Key and Composite / Secondary / Unique Keys
   * with full autocomplete field selection and drag/reorder.
   */
  import {
    Plus,
    Trash2,
    ArrowLeft,
    ArrowRight,
    X,
    ShieldAlert,
    Check,
    Search,
    Fingerprint,
    ListTree
  } from "lucide-svelte";
  import { Button, Dialog } from "$lib/bos-ui/index.js";
  import { syncPrimaryKey } from "./tableModel.js";

  let {
    model = null,
    isOpen = $bindable(false),
    onClose = null,
    onSave = null
  } = $props();

  let activeAddDropdown = $state(null); // 'pk' or key.id
  let fieldSearch = $state("");

  let availableFields = $derived(model?.fields || []);

  function getFieldType(fieldName) {
    const field = availableFields.find((f) => f.name === fieldName);
    return field?.dataType || "String";
  }

  // --- Primary Key Methods ---
  function removePkField(fieldName) {
    if (!model) return;
    model.primaryKey = model.primaryKey.filter((name) => name !== fieldName);
    const field = availableFields.find((f) => f.name === fieldName);
    if (field) field.isPrimaryKey = false;
    syncPrimaryKey(model);
    onSave?.();
  }

  function addPkField(fieldName) {
    if (!model || model.primaryKey.includes(fieldName)) return;
    model.primaryKey = [...model.primaryKey, fieldName];
    const field = availableFields.find((f) => f.name === fieldName);
    if (field) {
      field.isPrimaryKey = true;
      field.notNull = true;
    }
    syncPrimaryKey(model);
    activeAddDropdown = null;
    fieldSearch = "";
    onSave?.();
  }

  function movePkField(index, direction) {
    if (!model) return;
    const target = index + direction;
    if (target < 0 || target >= model.primaryKey.length) return;
    const copy = [...model.primaryKey];
    const [moved] = copy.splice(index, 1);
    copy.splice(target, 0, moved);
    model.primaryKey = copy;
    syncPrimaryKey(model);
    onSave?.();
  }

  // --- Secondary Key Methods ---
  function createNewKey() {
    if (!model) return;
    const nextIdx = (model.keys?.length || 0) + 1;
    const newKey = {
      id: `k_${Date.now()}_${Math.random().toString(36).substring(2, 6)}`,
      name: `Idx_${model.name}_${nextIdx}`,
      fields: [],
      unique: false
    };
    model.keys = [...(model.keys || []), newKey];
    activeAddDropdown = newKey.id;
    fieldSearch = "";
    onSave?.();
  }

  function deleteKey(keyId) {
    if (!model) return;
    model.keys = model.keys.filter((k) => k.id !== keyId);
    if (activeAddDropdown === keyId) activeAddDropdown = null;
    onSave?.();
  }

  function addKeyField(key, fieldName) {
    if (!key || (key.fields || []).includes(fieldName)) return;
    key.fields = [...(key.fields || []), fieldName];
    activeAddDropdown = null;
    fieldSearch = "";
    onSave?.();
  }

  function removeKeyField(key, fieldName) {
    if (!key) return;
    key.fields = (key.fields || []).filter((f) => f !== fieldName);
    onSave?.();
  }

  function moveKeyField(key, index, direction) {
    if (!key || !key.fields) return;
    const target = index + direction;
    if (target < 0 || target >= key.fields.length) return;
    const copy = [...key.fields];
    const [moved] = copy.splice(index, 1);
    copy.splice(target, 0, moved);
    key.fields = copy;
    onSave?.();
  }

  function close() {
    isOpen = false;
    activeAddDropdown = null;
    fieldSearch = "";
    onClose?.();
  }
</script>

{#snippet columnChip(fieldName, idx, total, isPk, onMove, onRemove)}
  {@const fType = getFieldType(fieldName)}
  <div
    class={isPk
      ? "inline-flex items-center gap-1 pl-2 pr-1 py-0.5 rounded-md bg-white dark:bg-slate-900 border border-amber-300/80 dark:border-amber-800 text-xs font-mono font-medium text-amber-900 dark:text-amber-200"
      : "inline-flex items-center gap-1 pl-2 pr-1 py-0.5 rounded-md bg-slate-50 dark:bg-slate-800/80 border border-slate-200 dark:border-slate-700 text-xs font-mono font-medium text-slate-800 dark:text-slate-200"}
  >
    <span>{fieldName}</span>
    <span
      class={isPk
        ? "text-[9px] px-1 rounded bg-amber-100/70 dark:bg-amber-950/80 text-amber-700 dark:text-amber-300"
        : "text-[9px] px-1 rounded bg-slate-200/70 dark:bg-slate-700/80 text-slate-600 dark:text-slate-300"}
    >
      {fType}
    </span>
    {#if total > 1}
      <div
        class={isPk
          ? "flex items-center gap-0.5 border-l border-amber-200 dark:border-amber-800 pl-1"
          : "flex items-center gap-0.5 border-l border-slate-200 dark:border-slate-700 pl-1"}
      >
        <button
          type="button"
          class={isPk
            ? "p-0.5 hover:bg-amber-100 dark:hover:bg-amber-900 rounded text-slate-500 hover:text-slate-800 disabled:opacity-30 cursor-pointer"
            : "p-0.5 hover:bg-slate-200 dark:hover:bg-slate-700 rounded text-slate-400 hover:text-slate-700 dark:hover:text-slate-200 disabled:opacity-30 cursor-pointer"}
          disabled={idx === 0}
          onclick={() => onMove(-1)}
          title="Move column earlier"
        >
          <ArrowLeft class="size-3" />
        </button>
        <button
          type="button"
          class={isPk
            ? "p-0.5 hover:bg-amber-100 dark:hover:bg-amber-900 rounded text-slate-500 hover:text-slate-800 disabled:opacity-30 cursor-pointer"
            : "p-0.5 hover:bg-slate-200 dark:hover:bg-slate-700 rounded text-slate-400 hover:text-slate-700 dark:hover:text-slate-200 disabled:opacity-30 cursor-pointer"}
          disabled={idx === total - 1}
          onclick={() => onMove(1)}
          title="Move column later"
        >
          <ArrowRight class="size-3" />
        </button>
      </div>
    {/if}
    <button
      type="button"
      class="p-0.5 hover:bg-rose-100 dark:hover:bg-rose-950 rounded text-slate-400 hover:text-rose-600 transition-colors cursor-pointer"
      onclick={onRemove}
      title={isPk ? "Remove from PK" : "Remove from index"}
    >
      <X class="size-3" />
    </button>
  </div>
{/snippet}

{#snippet fieldPicker(dropdownId, excludedFields, isPk, positionClass, buttonLabel, onPick)}
  <div class="relative" data-key-dropdown>
    <button
      type="button"
      class={isPk
        ? "inline-flex items-center gap-1 h-6 px-2 rounded-md border border-dashed border-amber-300/90 dark:border-amber-800 text-[11px] font-medium text-amber-800 dark:text-amber-300 hover:bg-amber-100/70 dark:hover:bg-amber-950/60 transition-colors cursor-pointer"
        : "inline-flex items-center gap-1 h-6 px-2 rounded-md border border-dashed border-slate-300 dark:border-slate-700 text-[11px] font-medium text-slate-500 hover:text-indigo-600 hover:border-indigo-300 hover:bg-indigo-50/50 dark:hover:bg-indigo-950/40 transition-colors cursor-pointer"}
      onclick={() => {
        activeAddDropdown = activeAddDropdown === dropdownId ? null : dropdownId;
        fieldSearch = "";
      }}
    >
      <Plus class="size-3" />
      <span>{buttonLabel}</span>
    </button>

    {#if activeAddDropdown === dropdownId}
      <div class="fixed inset-0 z-30" onclick={() => (activeAddDropdown = null)} role="presentation"></div>
      <div class={`absolute ${positionClass} w-56 bg-white dark:bg-slate-900 rounded-xl border border-slate-200 dark:border-slate-800 shadow-xl p-1 z-40 animate-in fade-in zoom-in-95 duration-100`}>
        <div class="p-1 border-b border-slate-100 dark:border-slate-800 mb-1">
          <div class="relative">
            <Search class="size-3 absolute left-2 top-2 text-slate-400" />
            <input
              type="search"
              bind:value={fieldSearch}
              placeholder="Search table fields..."
              class="w-full text-xs pl-6.5 pr-2 py-1 rounded bg-slate-50 dark:bg-slate-800 border-0 focus:outline-none"
            />
          </div>
        </div>
        <div class="max-h-48 overflow-y-auto space-y-0.5">
          {#each availableFields.filter((f) => !excludedFields.includes(f.name) && (!fieldSearch || f.name.toLowerCase().includes(fieldSearch.toLowerCase()))) as field (field.name)}
            <button
              type="button"
              class={`w-full px-2.5 py-1.5 flex items-center justify-between text-xs rounded transition-colors text-left cursor-pointer ${isPk ? "hover:bg-amber-50 dark:hover:bg-amber-950/60" : "hover:bg-indigo-50 dark:hover:bg-indigo-950/60"}`}
              onclick={() => onPick(field.name)}
            >
              <span class="font-medium text-slate-800 dark:text-slate-200">{field.name}</span>
              <span class="text-[10px] font-mono text-slate-400">{field.dataType}</span>
            </button>
          {:else}
            <div class="p-2 text-center text-[11px] text-slate-400">
              {availableFields.length === excludedFields.length ? "All fields added" : "No matching fields"}
            </div>
          {/each}
        </div>
      </div>
    {/if}
  </div>
{/snippet}

<Dialog
  bind:open={isOpen}
  size="lg"
  title={`Keys & Indexes • ${model?.name || ''}`}
  bodyClass="p-3 space-y-3"
  onClose={close}
>
  {#if model}
    <div
      class="space-y-2.5 text-xs"
      role="presentation"
      onclick={(e) => {
        if (activeAddDropdown && !(e.target instanceof Element && e.target.closest("[data-key-dropdown]"))) {
          activeAddDropdown = null;
        }
      }}
    >
      <!-- 1. PRIMARY KEY SINGLE-ROW BAR -->
      <div class="flex flex-wrap items-center gap-2 rounded-lg border border-amber-200/90 dark:border-amber-900/60 bg-amber-50/40 dark:bg-amber-950/20 px-2.5 py-1.5">
        <div class="flex items-center gap-1.5 shrink-0 min-w-[148px]">
          <Fingerprint class="size-3.5 text-amber-600 dark:text-amber-400 shrink-0" />
          <span class="font-semibold text-slate-900 dark:text-slate-100">Primary Key</span>
          <span class="text-[9px] font-mono uppercase px-1 py-0.2 rounded bg-amber-100 dark:bg-amber-950 text-amber-800 dark:text-amber-300 border border-amber-200/80 dark:border-amber-800">
            Clustered
          </span>
        </div>

        <div class="flex-1 flex flex-wrap items-center gap-1 min-w-0">
          {#if model.primaryKey.length}
            {#each model.primaryKey as fieldName, idx (fieldName)}
              {@render columnChip(
                fieldName,
                idx,
                model.primaryKey.length,
                true,
                (dir) => movePkField(idx, dir),
                () => removePkField(fieldName)
              )}
            {/each}
          {:else}
            <span class="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-rose-50 dark:bg-rose-950/40 border border-rose-200 dark:border-rose-900 text-rose-700 dark:text-rose-300 text-[11px]">
              <ShieldAlert class="size-3 shrink-0" />
              No primary key
            </span>
          {/if}

          {@render fieldPicker(
            "pk",
            model.primaryKey,
            true,
            "top-full mt-1 left-0",
            model.primaryKey.length ? "Field" : "Add PK field",
            addPkField
          )}
        </div>
      </div>

      <!-- 2. SECONDARY INDEXES & KEYS -->
      <div class="space-y-1.5">
        <div class="flex items-center justify-between">
          <div class="flex items-center gap-1.5">
            <ListTree class="size-3.5 text-indigo-600 dark:text-indigo-400" />
            <span class="font-semibold text-slate-900 dark:text-slate-100">Secondary Indexes</span>
            <span class="text-[10px] font-mono px-1.5 py-0.2 rounded-full bg-slate-100 dark:bg-slate-800 text-slate-600 dark:text-slate-300 font-semibold border border-slate-200 dark:border-slate-700">
              {(model.keys || []).length}
            </span>
          </div>

          <Button size="xs" variant="primary" icon={Plus} onclick={createNewKey}>
            Add Index
          </Button>
        </div>

        {#if (model.keys || []).length > 0}
          <div class="rounded-lg border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 divide-y divide-slate-100 dark:divide-slate-800/80">
            {#each model.keys as key, keyIdx (key.id)}
              {@const keyCols = key.fields || []}
              {@const isLastSecondary = keyIdx > 0 && keyIdx === model.keys.length - 1}
              <div class="flex flex-wrap items-center gap-2 px-2.5 py-1.5">
                <div class="flex items-center gap-1.5 shrink-0">
                  <span class="text-[10px] font-mono font-bold text-slate-400 w-5">#{keyIdx + 1}</span>
                  <input
                    type="text"
                    bind:value={key.name}
                    oninput={() => onSave?.()}
                    placeholder={`Key_${keyIdx + 1}`}
                    class="h-6 w-32 text-xs font-mono font-medium px-1.5 rounded border border-slate-200 dark:border-slate-700 bg-slate-50/70 dark:bg-slate-800/60 text-slate-800 dark:text-slate-200 focus:outline-none focus:ring-1 focus:ring-indigo-500"
                  />
                </div>

                <div class="flex-1 flex flex-wrap items-center gap-1 min-w-[180px]">
                  {#each keyCols as fieldName, colIdx (fieldName)}
                    {@render columnChip(
                      fieldName,
                      colIdx,
                      keyCols.length,
                      false,
                      (dir) => moveKeyField(key, colIdx, dir),
                      () => removeKeyField(key, fieldName)
                    )}
                  {/each}

                  {@render fieldPicker(
                    key.id,
                    keyCols,
                    false,
                    isLastSecondary ? "bottom-full mb-1 left-0" : "top-full mt-1 left-0",
                    "Field",
                    (fieldName) => addKeyField(key, fieldName)
                  )}
                </div>

                <div class="flex items-center gap-2 shrink-0 ml-auto">
                  <label class="inline-flex items-center gap-1 text-[11px] font-medium text-slate-600 dark:text-slate-300 cursor-pointer select-none">
                    <input
                      type="checkbox"
                      bind:checked={key.unique}
                      onchange={() => onSave?.()}
                      class="size-3.5 rounded border-slate-300 text-indigo-600 focus:ring-indigo-500"
                    />
                    <span>Unique</span>
                  </label>
                  <button
                    type="button"
                    onclick={() => deleteKey(key.id)}
                    class="p-1 rounded text-slate-400 hover:text-rose-600 hover:bg-rose-50 dark:hover:bg-rose-950/50 transition-colors cursor-pointer"
                    title="Delete index"
                    aria-label="Delete key"
                  >
                    <Trash2 class="size-3.5" />
                  </button>
                </div>
              </div>
            {/each}
          </div>
        {:else}
          <div class="px-2.5 py-2 rounded-lg border border-dashed border-slate-200 dark:border-slate-800 text-center text-slate-400 text-[11px]">
            No secondary indexes declared.
          </div>
        {/if}
      </div>
    </div>
  {/if}

  {#snippet footer()}
    <div class="flex items-center justify-between w-full text-[11px] text-slate-400 select-none">
      <span>
        {model?.primaryKey?.length || 0} PK col{(model?.primaryKey?.length || 0) === 1 ? '' : 's'}
        · {(model?.keys || []).length} index{(model?.keys || []).length === 1 ? '' : 'es'}
      </span>
      <Button variant="primary" size="xs" icon={Check} onclick={close}>
        Done
      </Button>
    </div>
  {/snippet}
</Dialog>
