<script>
  /**
   * ViewDesigner.svelte
   * Edits view select / from / join / where through compiler span edits.
   * Opening does not rewrite the view as a query.
   */
  import { Play, FileCode, Plus, Trash2 } from "lucide-svelte";
  import { Button, Toolbar, Banner, Spinner, EmptyState, Input } from "$lib/bos-ui/index.js";
  import { StudioApi } from "$lib/components/studio/stores/studioApi.js";
  import { objectDesignerApi } from "$lib/components/studio/designers/object-designer-api.js";

  let {
    viewName = "",
    sourceCode = "",
    packageName = "bos.app",
    isDirty = $bindable(false),
    onSourceChange = null,
    onJumpToCode = null,
    mode = $bindable("design"),
  } = $props();

  let model = $state(null);
  let parseError = $state("");
  let loadedSource = $state("");
  let isLoading = $state(false);
  let selectText = $state("");
  let whereText = $state("");
  let joinTable = $state("");
  let joinCondition = $state("");
  let rows = $state([]);
  let runError = $state("");
  let isRunning = $state(false);

  $effect(() => {
    const src = sourceCode;
    if (!src) {
      isLoading = false;
      parseError = "This view has no source.";
      model = null;
      return;
    }
    if (src === loadedSource) return;
    let cancelled = false;
    isLoading = true;
    parseError = "";
    objectDesignerApi
      .parse(src, packageName)
      .then((parsed) => {
        if (cancelled) return;
        if (parsed.kind !== "view") {
          parseError = `This source is a ${parsed.kind || "unknown"} object, not a view.`;
          model = null;
        } else {
          model = parsed;
          selectText = (parsed.select_fields || []).map((f) => f.alias ? `${f.expr} as ${f.alias}` : f.expr).join(", ");
          whereText = (parsed.where_filter || "").replace(/^\(|\)$/g, "");
          parseError = "";
        }
        loadedSource = src;
      })
      .catch((err) => {
        if (!cancelled) parseError = err.message || "Could not parse this view";
      })
      .finally(() => {
        isLoading = false;
      });
    return () => {
      cancelled = true;
    };
  });

  $effect(() => {
    if (mode === "preview") runView();
  });

  async function applyOp(op) {
    try {
      const next = await objectDesignerApi.edit(sourceCode, op, packageName);
      loadedSource = next.source;
      model = next;
      selectText = (next.select_fields || []).map((f) => f.expr).join(", ");
      whereText = (next.where_filter || "").replace(/^\(|\)$/g, "");
      isDirty = true;
      onSourceChange?.(next.source);
      parseError = "";
    } catch (err) {
      parseError = err.message || "Edit failed";
    }
  }

  async function runView() {
    if (mode !== "preview") mode = "results";
    isRunning = true;
    runError = "";
    try {
      if (isDirty) {
        runError = "Apply the draft before previewing this view.";
        return;
      }
      const res = await StudioApi.runObject("view", viewName, {});
      rows = Array.isArray(res) ? res : res.rows || res.records || res.data || [];
    } catch (err) {
      runError = err.message || "View run failed";
    } finally {
      isRunning = false;
    }
  }

</script>

<div class="h-full flex flex-col bg-white dark:bg-slate-950 border border-slate-200 dark:border-slate-800 rounded-xl overflow-hidden">
  <Toolbar label="View designer">
    <span class="text-xs font-semibold">{viewName || model?.name || "View"}</span>
  </Toolbar>

  {#if parseError}
    <div class="px-3 pt-2"><Banner tone="danger" title="View source">{parseError}</Banner></div>
  {/if}

  <div class="flex-1 overflow-auto p-4">
    {#if isLoading}
      <Spinner class="mx-auto" />
    {:else if mode === "preview" || mode === "results"}
      {#if runError}
        <Banner tone="danger">{runError}</Banner>
      {:else if rows.length === 0}
        <EmptyState title="No rows" description="Apply the view, then run it." />
      {:else}
        <table class="w-full text-xs font-mono">
          <thead><tr>{#each Object.keys(rows[0]) as key}<th class="text-left px-2 py-1 border-b">{key}</th>{/each}</tr></thead>
          <tbody>
            {#each rows as row}
              <tr>{#each Object.values(row) as val}<td class="px-2 py-1 border-b">{val ?? ""}</td>{/each}</tr>
            {/each}
          </tbody>
        </table>
      {/if}
    {:else if model}
      <div class="space-y-3 max-w-3xl">
        <Input label="Caption" value={model.caption || ""} onchange={(e) => applyOp({ op: "set_caption", value: e.currentTarget.value })} />
        <Input label="From" value={model.source_table || ""} onchange={(e) => applyOp({ op: "set_from", table: e.currentTarget.value })} />
        <Input
          label="Select"
          value={selectText}
          onchange={(e) => applyOp({ op: "set_select", fields: e.currentTarget.value.split(",").map((s) => s.trim()).filter(Boolean) })}
        />
        <Input label="Where" value={whereText} onchange={(e) => applyOp({ op: "set_where", filter: e.currentTarget.value })} />
        <div class="space-y-2">
          <div class="text-xs font-semibold uppercase text-slate-500">Joins</div>
          {#each model.joins || [] as join}
            <div class="flex items-center justify-between text-xs font-mono border rounded px-2 py-1">
              <span>{join.join_type} {join.target_table} on {join.condition}</span>
              <Button size="xs" variant="ghost" icon={Trash2} aria-label={`Remove join ${join.target_table}`} onclick={() => applyOp({ op: "remove_join", table: join.target_table })} />
            </div>
          {/each}
          <div class="grid grid-cols-1 md:grid-cols-3 gap-2 items-end">
            <Input label="Join table" bind:value={joinTable} />
            <Input label="On" bind:value={joinCondition} />
            <Button size="xs" icon={Plus} onclick={() => joinTable && joinCondition && applyOp({ op: "add_join", table: joinTable, condition: joinCondition, join: "left" })}>Add join</Button>
          </div>
        </div>
      </div>
    {/if}
  </div>
</div>
