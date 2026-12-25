<script>
  /**
   * Field list for the table designer.
   * One row is one field. Length, precision, and scale follow the data type.
   */
  import { Plus, Trash2, KeyRound, Sparkles, ClipboardPaste } from "lucide-svelte";
  import { Datasheet, Button, NEW_ROW_KEY, SplitButton } from "$lib/bos-ui/index.js";
  import { toastStore } from "$lib/bos-ui/toast/index.js";
  import { FIELD_TYPES, FIELD_PRESETS, parseSpreadsheetFields, applyBaseType, applyLength, applyPrecision, createField, typeParts, bosTypeFromSql, toCamelCaseIdentifier } from "./tableModel.js";

  let {
    fields = $bindable([]),
    selectedField = $bindable(null),
    onFieldSelect = null,
    model = null,
    onOpenKeysModal = null,
  } = $props();

  let focusKey = $state("");
  let isAddPresetMenuOpen = $state(false);
  let opened = false;

  const TEXT_TYPES_WITH_LEN = new Set([
    "String", "Code", "Name", "Description", "Secret", "PasswordHash", "Email", "Phone", "Url", "IpAddress", "Hash256"
  ]);

  const NUMERIC_TYPES = new Set([
    "Decimal", "Money", "Amount", "Quantity", "UnitPrice", "Percent"
  ]);

  const presetMenuItems = $derived([
    ...FIELD_PRESETS.map((preset) => ({
      id: preset.id || preset.name,
      label: `${preset.name} (+${preset.fields.length})`,
      icon: Sparkles,
      onclick: () => applyPreset(preset)
    })),
    {
      id: "paste_clipboard",
      label: "Paste from Clipboard",
      icon: ClipboardPaste,
      onclick: handlePasteFromClipboard
    }
  ]);

  $effect(() => {
    if (opened || !fields.length) return;
    const current = fields.find((field) => field.id === focusKey);
    opened = true;
    if (current) {
      choose(current);
      return;
    }
    if (focusKey && focusKey !== NEW_ROW_KEY) return;
    const first = fields[0];
    focusKey = first.id;
    choose(first);
  });

  const typeChoices = FIELD_TYPES.map((type) => ({ value: type.id, label: type.name }));

  const SQL_KEYWORDS = new Set([
    "VARCHAR", "CHARACTERVARYING", "CHAR", "TEXT", "BPCHAR",
    "INTEGER", "INT", "INT4", "SMALLINT", "INT2", "SERIAL",
    "BIGINT", "INT8", "BIGSERIAL",
    "BOOLEAN", "BOOL",
    "DATE", "TIMESTAMP", "TIMESTAMPTZ", "TIMESTAMPWITHTIMEZONE", "TIMESTAMPWITHOUTTIMEZONE",
    "JSON", "JSONB", "BYTEA", "BLOB", "UUID", "NUMERIC", "DECIMAL", "FLOAT", "REAL"
  ]);

  function project(field) {
    const canonical = bosTypeFromSql(field.dataType);
    if (field.dataType !== canonical) {
      field.dataType = canonical;
    }
    const parts = typeParts(field.dataType);
    if (field.typeName !== parts.base) field.typeName = parts.base;
    if (field.charLength !== parts.length) field.charLength = parts.length;
    if (field.numPrecision !== parts.precision) field.numPrecision = parts.precision;
    if (field.numScale !== parts.scale) field.numScale = parts.scale;
  }

  $effect(() => {
    for (const field of fields) project(field);
  });

  let columns = $derived.by(() => {
    const known = new Set(typeChoices.map((type) => type.value));
    const extras = [];
    for (const field of fields) {
      const base = typeParts(field.dataType).base;
      if (base && !known.has(base) && !SQL_KEYWORDS.has(base.toUpperCase()) && !extras.some((type) => type.value === base)) {
        extras.push({ value: base, label: base });
      }
    }
    const types = [...extras, ...typeChoices];
    return [
      {
        key: "isPrimaryKey",
        label: "PK",
        editor: "checkbox",
        width: 58,
        quickEntry: false,
        keepVisible: true,
        hint: "Primary key"
      },
      {
        key: "caption",
        label: "Caption",
        editor: "text",
        width: 190,
        required: true,
        keepVisible: true,
        hint: "Business-friendly display caption"
      },
      {
        key: "name",
        label: "Field name",
        editor: "text",
        width: 170,
        required: true,
        keepVisible: true,
        validate: (value, row) => {
          const name = String(value ?? "").trim();
          if (!name) return "A field needs a name";
          if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(name)) return "Use a letter, then letters, digits, or underscores";
          if (fields.some((field) => field !== row && field.name === name)) return "Another field already uses this name";
          return "";
        }
      },
      {
        key: "typeName",
        label: "Data type",
        editor: "select",
        width: 140,
        options: types,
        keepVisible: true,
        quickEntry: true
      },
      {
        key: "charLength",
        label: "Length",
        editor: "code",
        width: 80,
        keepVisible: true,
        hint: "Text / code character length",
        editable: (row) => TEXT_TYPES_WITH_LEN.has(row?.typeName),
        validate: (value, row) => {
          if (!TEXT_TYPES_WITH_LEN.has(row?.typeName)) return "";
          const text = String(value ?? "").trim();
          if (!text && row?.typeName === "String") return "A string needs a length";
          if (text && (!/^\d+$/.test(text) || Number(text) < 1)) return "Length is a whole number of 1 or more";
          return "";
        }
      },
      {
        key: "numPrecision",
        label: "Precision",
        editor: "code",
        width: 85,
        keepVisible: true,
        editable: (row) => NUMERIC_TYPES.has(row?.typeName),
        validate: (value, row) => {
          if (!NUMERIC_TYPES.has(row?.typeName)) return "";
          const text = String(value ?? "").trim();
          if (!text && row?.typeName === "Decimal") return "A decimal needs a precision";
          if (text && (!/^\d+$/.test(text) || Number(text) < 1)) return "Precision is a whole number of 1 or more";
          return "";
        }
      },
      {
        key: "numScale",
        label: "Scale",
        editor: "code",
        width: 75,
        keepVisible: true,
        editable: (row) => NUMERIC_TYPES.has(row?.typeName),
        validate: (value, row) => {
          if (!NUMERIC_TYPES.has(row?.typeName)) return "";
          const text = String(value ?? "").trim();
          if (text === "" && row?.typeName === "Decimal") return "A decimal needs a scale";
          if (text && !/^\d+$/.test(text)) return "Scale is a whole number";
          const precision = Number(String(row?.numPrecision ?? "").replace(/\D/g, ""));
          if (precision && Number(text) > precision) return "Scale cannot be larger than precision";
          return "";
        }
      },
      { key: "notNull", label: "Required", editor: "checkbox", width: 85, quickEntry: false, keepVisible: true },
      { key: "unique", label: "Unique", editor: "checkbox", width: 75, quickEntry: false, keepVisible: true },
      { key: "defaultVal", label: "Default value", editor: "text", width: 150, keepVisible: true }
    ];
  });

  let selectedIndex = $derived(fields.findIndex((field) => field === selectedField || (selectedField && field.id === selectedField.id)));

  function choose(row) {
    if (!row) return;
    selectedField = row;
    onFieldSelect?.(row);
  }

  function dataTypeFrom(payload) {
    const base = payload.typeName || "String";
    if (TEXT_TYPES_WITH_LEN.has(base)) {
      const len = payload.charLength || (base === "String" ? "50" : "");
      return len ? `${base}(${len})` : base;
    }
    if (NUMERIC_TYPES.has(base)) {
      return `Decimal(${payload.numPrecision || "18"}, ${payload.numScale || "2"})`;
    }
    if (base === "Enum") return "Enum(Status)";
    return base;
  }

  function insertField(payload = {}) {
    const field = createField({
      name: String(payload.name || `field_${fields.length + 1}`).trim() || `field_${fields.length + 1}`,
      dataType: dataTypeFrom(payload),
      notNull: Boolean(payload.notNull),
      unique: Boolean(payload.unique),
      isPrimaryKey: Boolean(payload.isPrimaryKey),
      defaultVal: payload.defaultVal || "",
      caption: payload.caption || ""
    });
    if (field.isPrimaryKey) field.notNull = true;
    project(field);
    fields = [...fields, field];
    selectedField = field;
    focusKey = field.id;
    onFieldSelect?.(field);
    return field;
  }

  function duplicateSelectedField() {
    if (selectedIndex < 0 || !fields[selectedIndex]) return;
    const src = fields[selectedIndex];
    const copy = createField({
      name: `${src.name}_copy`,
      dataType: src.dataType,
      caption: src.caption ? `${src.caption} (Copy)` : "",
      notNull: src.notNull,
      unique: false,
      isPrimaryKey: false,
      defaultVal: src.defaultVal,
      editable: src.editable,
      visible: src.visible,
      searchable: src.searchable,
      mask: src.mask,
      foreignTable: src.foreignTable,
      foreignColumn: src.foreignColumn,
    });
    project(copy);
    const nextFields = [...fields];
    nextFields.splice(selectedIndex + 1, 0, copy);
    fields = nextFields;
    selectedField = copy;
    focusKey = copy.id;
    onFieldSelect?.(copy);
  }

  function applyPreset(preset) {
    isAddPresetMenuOpen = false;
    const existingNames = new Set(fields.map((f) => f.name.toLowerCase()));
    const newFields = [];
    for (const template of preset.fields) {
      let candidate = template.name;
      let counter = 1;
      while (existingNames.has(candidate.toLowerCase())) {
        candidate = `${template.name}${counter}`;
        counter++;
      }
      existingNames.add(candidate.toLowerCase());
      const f = createField({
        ...template,
        name: candidate,
      });
      project(f);
      newFields.push(f);
    }
    fields = [...fields, ...newFields];
    if (newFields.length > 0) {
      selectedField = newFields[0];
      focusKey = newFields[0].id;
      onFieldSelect?.(newFields[0]);
    }
    toastStore.push({
      tone: "success",
      title: `Added ${preset.name}`,
      description: `Appended ${newFields.length} fields to schema`,
    });
  }

  function handlePasteText(text) {
    if (!text || !text.trim()) return false;
    const lines = text.split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
    if (lines.length === 1 && !lines[0].includes("\t") && !lines[0].includes(",")) {
      return false;
    }
    const parsed = parseSpreadsheetFields(text);
    if (!parsed.length) return false;

    const existingNames = new Set(fields.map((f) => f.name.toLowerCase()));
    const added = [];
    for (const item of parsed) {
      let candidate = item.name;
      let counter = 1;
      while (existingNames.has(candidate.toLowerCase())) {
        candidate = `${item.name}${counter}`;
        counter++;
      }
      existingNames.add(candidate.toLowerCase());
      const f = createField({
        ...item,
        name: candidate,
      });
      project(f);
      added.push(f);
    }
    fields = [...fields, ...added];
    if (added.length > 0) {
      selectedField = added[0];
      focusKey = added[0].id;
      onFieldSelect?.(added[0]);
    }
    toastStore.push({
      tone: "success",
      title: "Pasted fields from clipboard",
      description: `Added ${added.length} fields to schema`,
    });
    return true;
  }

  async function handlePasteFromClipboard() {
    isAddPresetMenuOpen = false;
    try {
      const text = await navigator.clipboard.readText();
      const ok = handlePasteText(text);
      if (!ok) {
        toastStore.push({ tone: "warning", title: "No structured fields found in clipboard" });
      }
    } catch (err) {
      toastStore.push({ tone: "danger", title: "Clipboard access failed", description: err.message });
    }
  }

  function handleContainerPaste(event) {
    const target = event.target;
    if (target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA")) return;
    const clipboardData = event.clipboardData || window.clipboardData;
    const text = clipboardData?.getData("text");
    if (text && handlePasteText(text)) {
      event.preventDefault();
    }
  }

  async function commitField(field, key, value) {
    if (key === "caption") {
      field.caption = String(value ?? "");
      if (!field._nameManuallyEdited) {
        const derived = toCamelCaseIdentifier(field.caption);
        if (derived) {
          let candidate = derived;
          let counter = 1;
          while (fields.some((f) => f !== field && f.name === candidate)) {
            candidate = `${derived}${counter}`;
            counter++;
          }
          field.name = candidate;
        }
      }
    } else if (key === "name") {
      const name = String(value ?? "").trim();
      if (fields.some((item) => item !== field && item.name === name)) return { ok: false, message: "Another field already uses this name" };
      field.name = name;
      field._nameManuallyEdited = true;
    } else if (key === "typeName") applyBaseType(field, value);
    else if (key === "charLength") {
      if (!TEXT_TYPES_WITH_LEN.has(typeParts(field.dataType).base)) return { ok: false, message: "Length applies to text types" };
      applyLength(field, value);
    } else if (key === "numPrecision") {
      if (!NUMERIC_TYPES.has(typeParts(field.dataType).base)) return { ok: false, message: "Precision applies to decimal and financial types" };
      applyPrecision(field, value, typeParts(field.dataType).scale || "2");
    } else if (key === "numScale") {
      if (!NUMERIC_TYPES.has(typeParts(field.dataType).base)) return { ok: false, message: "Scale applies to decimal and financial types" };
      applyPrecision(field, typeParts(field.dataType).precision || "18", value);
    } else if (key === "isPrimaryKey" && value) field.notNull = true;
    project(field);
    return { ok: true };
  }

  function deleteField(record) {
    if (fields.length <= 1) return { ok: false, message: "A table keeps at least one field" };
    const next = fields.filter((field) => field !== record && field.id !== record?.id);
    if (next.length === fields.length) return { ok: false, message: "That field is already gone" };
    fields = next;
    if (selectedField === record || selectedField?.id === record?.id) {
      selectedField = fields[0] ?? null;
      focusKey = selectedField?.id ?? "";
      onFieldSelect?.(selectedField);
    }
    return { ok: true };
  }

  function moveField(direction) {
    const index = selectedIndex;
    const target = index + direction;
    if (index < 0 || target < 0 || target >= fields.length) return;
    const copy = [...fields];
    const [moved] = copy.splice(index, 1);
    copy.splice(target, 0, moved);
    fields = copy;
    focusKey = moved.id;
  }
</script>

<div class="flex min-h-0 min-w-0 flex-1 flex-col bg-white dark:bg-slate-950" onpaste={handleContainerPaste}>
  <Datasheet
    class="min-h-0 flex-1 rounded-none border-x-0 border-t-0"
    label="Table fields"
    layoutKey="studio-table-fields"
    rowKey="id"
    bind:rows={fields}
    bind:focusKey
    columns={columns}
    freezeCount={2}
    sortable={false}
    showFilter={false}
    allowFill={false}
    showRequiredMark={false}
    showStatusBar={false}
    emptyTitle="No fields"
    emptyDescription="Insert a field to start the table."
    onActiveRow={choose}
    onCommitCell={commitField}
    onInsertRow={insertField}
    onDeleteRow={deleteField}
  />
  <div class="flex h-8 shrink-0 items-center justify-between gap-1.5 border-t border-slate-200 bg-slate-50/80 px-2 dark:border-slate-800 dark:bg-slate-900/70 select-none">
    <div class="flex items-center gap-1 shrink-0">
      <SplitButton
        label="Add field"
        icon={Plus}
        size="xs"
        variant="secondary"
        items={presetMenuItems}
        onclick={() => insertField()}
        menuClass="bottom-8 mb-1"
      />
      <Button variant="ghost" size="xs" icon={Trash2} iconOnly aria-label="Delete field" tooltip="Delete field" disabled={fields.length <= 1 || selectedIndex < 0} onclick={() => selectedIndex >= 0 && deleteField(fields[selectedIndex])} />
    </div>

    <div class="flex items-center gap-1.5 shrink-0 ml-auto">
      {#if selectedField && typeParts(selectedField.dataType).base === "Enum"}
        {@const curEnum = typeParts(selectedField.dataType).param || "Status"}
        <span class="hidden sm:inline-flex items-center gap-1 px-1.5 py-0.5 rounded border border-indigo-200 dark:border-indigo-800 bg-indigo-50/70 dark:bg-indigo-950/40 text-[10px] font-mono text-indigo-800 dark:text-indigo-200">
          ENUM: {curEnum}
        </span>
      {/if}
      {#if selectedField && selectedField.computed}
        <span class="hidden sm:inline-flex items-center gap-1 px-1.5 py-0.5 rounded border border-purple-200 dark:border-purple-800 bg-purple-50/70 dark:bg-purple-950/40 text-[10px] font-mono text-purple-800 dark:text-purple-200">
          FLOW: {selectedField.computed.split("(")[0]}
        </span>
      {/if}
      {#if model && onOpenKeysModal}
        <button
          type="button"
          class="flex items-center gap-1 px-2 py-0.5 rounded border border-amber-300/80 dark:border-amber-800 bg-amber-50/70 dark:bg-amber-950/40 text-[11px] font-mono text-amber-900 dark:text-amber-200 hover:bg-amber-100 dark:hover:bg-amber-900/60 cursor-pointer transition-colors"
          onclick={onOpenKeysModal}
          title="Manage Primary Key & Secondary Indexes"
        >
          <KeyRound class="size-3 text-amber-600 dark:text-amber-400" />
          <span class="font-semibold">PK:</span>
          <span class="truncate max-w-[120px]">{model.primaryKey.join(", ") || "None"}</span>
          {#if model.keys?.length}
            <span class="text-slate-400">·</span>
            <span class="font-sans text-[10px] text-indigo-600 dark:text-indigo-400 font-semibold">+{model.keys.length} idx</span>
          {/if}
        </button>
      {/if}
      <span class="font-mono text-[10px] text-slate-400 shrink-0">
        {fields.length} {fields.length === 1 ? "col" : "cols"}
      </span>
    </div>
  </div>
</div>
