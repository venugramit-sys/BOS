<script>
  /**
   * PageLinkMapper.svelte
   * Visual key-value mapper for BOS `link { childField = rec.parentField; }` (`part`)
   * and `runPageLink { targetField = rec.sourceField; }` (`action`) blocks.
   */
  import { Plus, Trash2, Link } from "lucide-svelte";
  import { Button } from "$lib/bos-ui/index.js";
  import { classifyLinkExpr, formatLinkExpr } from "./design-values.js";

  let {
    entries = [],
    childFields = [],
    parentFields = [],
    targetPage = "",
    label = "Link Mapping",
    disabled = false,
    onSave = null
  } = $props();

  let draftRows = $state([]);
  let rowError = $state("");

  function toDrafts(list) {
    return (list ?? []).map((e) => {
      const { mode, value } = classifyLinkExpr(e.expr);
      return { field: e.field ?? "", mode, value };
    });
  }

  $effect(() => {
    draftRows = toDrafts(entries);
    rowError = "";
  });

  const childFieldNames = $derived(new Set((childFields ?? []).map((f) => f.name)));
  const parentFieldNames = $derived(new Set((parentFields ?? []).map((f) => f.name)));

  async function commit(nextDrafts) {
    rowError = "";
    const prevFields = (entries ?? []).map((e) => e.field).filter(Boolean);
    const serialized = [];
    try {
      for (const r of nextDrafts) {
        const field = String(r.field ?? "").trim();
        const val = String(r.value ?? "").trim();
        if (!field || !val) continue;
        const expr = formatLinkExpr(r.mode, val);
        if (expr) serialized.push({ field, expr });
      }
      if (onSave) await onSave(serialized, prevFields);
    } catch (e) {
      rowError = e?.message ?? String(e);
    }
  }

  function addRow() {
    if (disabled) return;
    // Suggest a natural key match when target and parent share a column name.
    const match = (childFields ?? []).find((cf) =>
      (parentFields ?? []).some((pf) => pf.name.toLowerCase() === cf.name.toLowerCase())
    );
    const parentMatch = match
      ? (parentFields ?? []).find((pf) => pf.name.toLowerCase() === match.name.toLowerCase())
      : null;
    const next = [
      ...draftRows,
      {
        field: match?.name ?? childFields[0]?.name ?? "",
        mode: "FIELD",
        value: parentMatch?.name ?? parentFields[0]?.name ?? ""
      }
    ];
    draftRows = next;
    if (next[next.length - 1].field && next[next.length - 1].value) {
      commit(next);
    }
  }

  function removeRow(index) {
    if (disabled) return;
    const next = draftRows.filter((_, i) => i !== index);
    draftRows = next;
    commit(next);
  }

  function updateRow(index, patch, shouldCommit = true) {
    const next = draftRows.map((r, i) => {
      if (i !== index) return r;
      const updated = { ...r, ...patch };
      if (patch.mode && patch.mode !== r.mode) {
        if (patch.mode === "FIELD" && !parentFieldNames.has(updated.value)) {
          updated.value = parentFields[0]?.name ?? "";
        } else if (patch.mode !== "FIELD" && r.mode === "FIELD" && updated.value) {
          updated.value = updated.mode === "EXPR" ? `rec.${updated.value}` : updated.value;
        }
      }
      return updated;
    });
    draftRows = next;
    if (shouldCommit) commit(next);
  }
</script>

<div class="space-y-2 rounded-xl border border-slate-200/80 bg-slate-50/50 p-2.5 dark:border-slate-800 dark:bg-slate-900/40 text-xs">
  <div class="flex items-center justify-between gap-1.5">
    <div class="flex items-center gap-1.5 font-bold text-slate-700 dark:text-slate-300 text-[10px] uppercase tracking-wider min-w-0">
      <Link class="size-3 text-indigo-500 shrink-0" />
      <span class="truncate">{label}</span>
      {#if targetPage}
        <span class="rounded bg-indigo-100/80 dark:bg-indigo-950 px-1 py-0.2 font-mono text-[9px] font-normal normal-case text-indigo-700 dark:text-indigo-300 truncate">
          {targetPage}
        </span>
      {/if}
    </div>
    <Button size="xs" variant="ghost" class="h-5 px-1.5 text-[10px] gap-1 text-indigo-600 dark:text-indigo-400 shrink-0" {disabled} onclick={addRow}>
      <Plus class="size-2.5" /> Add
    </Button>
  </div>

  {#if rowError}
    <p class="text-[10px] text-rose-600 dark:text-rose-400 font-medium">{rowError}</p>
  {/if}

  {#if draftRows.length === 0}
    <p class="text-[10px] text-slate-400 italic py-0.5">
      {#if targetPage}
        No link filters configured for {targetPage}.
      {:else}
        Select a target page first, then add link field criteria.
      {/if}
    </p>
  {:else}
    <div class="space-y-1.5 pt-0.5">
      {#each draftRows as r, i (i)}
        <div class="space-y-1 bg-white dark:bg-slate-800 p-1.5 rounded-lg border border-slate-200 dark:border-slate-700 shadow-2xs">
          <div class="flex items-center gap-1">
            {#if childFields.length > 0 && (!r.field || childFieldNames.has(r.field))}
              <select
                class="min-w-0 flex-1 rounded border border-slate-200 bg-slate-50 px-1.5 py-1 text-[11px] dark:border-slate-700 dark:bg-slate-900 focus:outline-none focus:ring-1 focus:ring-indigo-500 font-mono"
                value={r.field}
                {disabled}
                onchange={(e) => updateRow(i, { field: e.currentTarget.value }, true)}
              >
                <option value="">Target field...</option>
                {#each childFields as cf (cf.name)}
                  <option value={cf.name}>{cf.name}{cf.type ? ` (${cf.type})` : ""}</option>
                {/each}
              </select>
            {:else}
              <input
                type="text"
                placeholder="targetField"
                class="min-w-0 flex-1 rounded border border-slate-200 bg-slate-50 px-1.5 py-1 text-[11px] dark:border-slate-700 dark:bg-slate-900 focus:outline-none focus:ring-1 focus:ring-indigo-500 font-mono"
                value={r.field}
                {disabled}
                oninput={(e) => updateRow(i, { field: e.currentTarget.value }, false)}
                onchange={(e) => updateRow(i, { field: e.currentTarget.value }, true)}
              />
            {/if}

            <button
              type="button"
              class="p-1 rounded text-slate-400 hover:text-rose-600 hover:bg-rose-50 dark:hover:bg-rose-950 shrink-0"
              title="Remove link criterion"
              {disabled}
              onclick={() => removeRow(i)}
            >
              <Trash2 class="size-3" />
            </button>
          </div>

          <div class="flex items-center gap-1">
            <select
              class="rounded border border-slate-200 bg-white px-1 py-1 text-[10px] font-semibold text-slate-600 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-300 shrink-0"
              value={r.mode}
              {disabled}
              onchange={(e) => updateRow(i, { mode: e.currentTarget.value }, true)}
            >
              <option value="FIELD">= rec.</option>
              <option value="CONST">= const</option>
              <option value="EXPR">= expr</option>
            </select>

            {#if r.mode === "FIELD" && parentFields.length > 0 && (!r.value || parentFieldNames.has(r.value))}
              <select
                class="min-w-0 flex-1 rounded border border-slate-200 bg-slate-50 px-1.5 py-1 text-[11px] dark:border-slate-700 dark:bg-slate-900 focus:outline-none focus:ring-1 focus:ring-indigo-500 font-mono"
                value={r.value}
                {disabled}
                onchange={(e) => updateRow(i, { value: e.currentTarget.value }, true)}
              >
                <option value="">Parent field...</option>
                {#each parentFields as pf (pf.name)}
                  <option value={pf.name}>{pf.name}{pf.type ? ` (${pf.type})` : ""}</option>
                {/each}
              </select>
            {:else}
              <input
                type="text"
                placeholder={r.mode === "CONST" ? "Constant value" : r.mode === "FIELD" ? "parentField" : "rec.no"}
                class="min-w-0 flex-1 rounded border border-slate-200 bg-slate-50 px-1.5 py-1 text-[11px] dark:border-slate-700 dark:bg-slate-900 focus:outline-none focus:ring-1 focus:ring-indigo-500 font-mono"
                value={r.value}
                {disabled}
                oninput={(e) => updateRow(i, { value: e.currentTarget.value }, false)}
                onchange={(e) => updateRow(i, { value: e.currentTarget.value }, true)}
              />
            {/if}
          </div>
        </div>
      {/each}
    </div>
  {/if}
</div>
