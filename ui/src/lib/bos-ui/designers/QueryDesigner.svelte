<script>
  /**
   * QueryDesigner.svelte
   * Loads the compiler parse of the open query. Visual edits go through span edits.
   * Opening the designer does not rewrite source or mark the tab dirty.
   */
  import { Play, FileCode, Plus, Trash2 } from "lucide-svelte";
  import { Button, Tabs, Toolbar, Banner, Spinner, EmptyState, Input, Select } from "$lib/bos-ui/index.js";
  import { StudioApi } from "$lib/components/studio/stores/studioApi.js";
  import { studioStore } from "$lib/components/studio/stores/studioStore.svelte.js";
  import { objectDesignerApi } from "$lib/components/studio/designers/object-designer-api.js";

  let {
    queryName = "",
    sourceCode = "",
    packageName = "bos.app",
    isDirty = $bindable(false),
    onSourceChange = null,
    onJumpToCode = null,
    mode = $bindable("design"),
  } = $props();

  let model = $state(null);
  let parseError = $state("");
  let isLoading = $state(false);
  let loadedSource = $state("");
  let queryResults = $state([]);
  let isRunning = $state(false);
  let runError = $state(null);
  let durationMs = $state(0);
  let columnName = $state("");
  let columnField = $state("");
  let columnDataitem = $state("");
  let columnAgg = $state("");
  let joinName = $state("");
  let joinTable = $state("");
  let joinParent = $state("");
  let joinType = $state("left");
  let joinCondition = $state("");
  let tableChoices = $derived(
    (studioStore.catalog || [])
      .filter((obj) => obj.object_type === "table" && (!packageName || !obj.package_name || obj.package_name === packageName))
      .map((obj) => obj.name || obj.object_name)
      .filter(Boolean)
  );

  let dataitems = $derived(flatten(model?.elements || []));
  let sqlText = $derived(model?.compiled_ir?.queries?.[0]?.sql_query || "");

  function flatten(items, depth = 0) {
    const out = [];
    for (const item of items) {
      out.push({ ...item, depth });
      out.push(...flatten(item.data_items || [], depth + 1));
    }
    return out;
  }

  $effect(() => {
    const src = sourceCode;
    if (!src) {
      isLoading = false;
      parseError = "This query has no source.";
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
        if (parsed.kind !== "query") {
          parseError = `This source is a ${parsed.kind || "unknown"} object, not a query.`;
          model = null;
        } else {
          model = parsed;
          columnDataitem = parsed.elements?.[0]?.name || "";
          if (!joinParent) joinParent = parsed.elements?.[0]?.name || "";
        }
        loadedSource = src;
      })
      .catch((err) => {
        if (!cancelled) parseError = err.message || "Could not parse this query";
      })
      .finally(() => {
        isLoading = false;
      });
    return () => {
      cancelled = true;
    };
  });

  $effect(() => {
    if (mode === "preview") handleRunQuery();
  });

  async function applyOp(op) {
    parseError = "";
    try {
      const next = await objectDesignerApi.edit(sourceCode, op, packageName);
      loadedSource = next.source;
      model = next;
      isDirty = true;
      onSourceChange?.(next.source);
    } catch (err) {
      parseError = err.message || "Edit failed";
    }
  }

  async function handleRunQuery() {
    if (mode !== "preview") mode = "results";
    isRunning = true;
    runError = null;
    queryResults = [];
    const start = performance.now();
    try {
      const targetName = queryName || model?.name;
      if (isDirty) {
        runError = "Apply the draft before previewing this query.";
        return;
      }
      const res = await StudioApi.runQuery(targetName, 100);
      durationMs = Math.round(performance.now() - start);
      queryResults = Array.isArray(res) ? res : res.rows || res.records || res.data || [];
    } catch (err) {
      durationMs = Math.round(performance.now() - start);
      runError = err.message || "Failed to execute query";
    } finally {
      isRunning = false;
    }
  }

</script>

<div class="h-full flex flex-col bg-white dark:bg-slate-950 border border-slate-200 dark:border-slate-800 rounded-xl overflow-hidden">
  <Toolbar label="Query designer">
    <Tabs
      value={mode === "sql" ? "sql" : "design"}
      variant="segmented"
      items={[
        { id: "design", label: "Joins" },
        { id: "sql", label: "SQL" },
      ]}
      onValueChange={(next) => {
        if (mode !== "preview") mode = next;
      }}
    />
  </Toolbar>

  {#if (model?.diagnostics || []).length}
    <div class="px-3 pt-2 text-xs">
      {#each model.diagnostics as diag}
        <div>{diag.severity || "error"}: {diag.message}</div>
      {/each}
    </div>
  {/if}
  {#if parseError}
    <div class="px-3 pt-2">
      <Banner tone="danger" title="Query source">{parseError}</Banner>
    </div>
  {/if}

  <div class="flex-1 flex flex-col min-h-0 overflow-auto">
    {#if isLoading}
      <div class="py-12 text-center"><Spinner class="mx-auto" /></div>
    {:else if mode === "design" && model}
      <div class="p-4 space-y-4">
        <Input
          label="Caption"
          value={model.caption || ""}
          onchange={(event) => applyOp({ op: "set_caption", value: event.currentTarget.value })}
        />
        <div class="grid grid-cols-2 md:grid-cols-5 gap-2 items-end">
          <Input label="Join name" bind:value={joinName} />
          {#if tableChoices.length}
            <Select
              label="Join table"
              value={joinTable}
              options={tableChoices.map((name) => ({ value: name, label: name }))}
              onValueChange={(next) => (joinTable = next)}
            />
          {:else}
            <Input label="Join table" bind:value={joinTable} />
          {/if}
          <Select
            label="Parent"
            value={joinParent}
            options={[{ value: "", label: "Query root" }, ...dataitems.map((item) => ({ value: item.name, label: item.name }))]}
            onValueChange={(next) => (joinParent = next)}
          />
          <Select
            label="Join"
            value={joinType}
            options={[
              { value: "left", label: "Left" },
              { value: "inner", label: "Inner" },
            ]}
            onValueChange={(next) => (joinType = next)}
          />
          <Input label="Condition" bind:value={joinCondition} />
          <Button
            size="xs"
            icon={Plus}
            onclick={() => {
              if (!joinName || !joinTable) return;
              applyOp({
                op: "add_dataitem",
                name: joinName,
                table: joinTable,
                parent: joinParent,
                join: joinType,
                condition: joinCondition,
              });
              joinName = "";
              joinTable = "";
              joinCondition = "";
            }}
          >
            Add join
          </Button>
        </div>
        {#each dataitems as item}
          <section class="rounded-lg border border-slate-200 dark:border-slate-800 p-3" style={`margin-left: ${item.depth * 16}px`}>
            <div class="flex items-center justify-between gap-2">
              <div>
                <div class="text-sm font-semibold">{item.name} · {item.table_name}</div>
                {#if item.join_condition}
                  <div class="text-xs font-mono text-slate-500">{item.join_type || "join"} {item.join_condition}</div>
                {/if}
              </div>
              {#if item.depth > 0}
                <Button size="xs" variant="ghost" icon={Trash2} onclick={() => applyOp({ op: "remove_dataitem", name: item.name })}>
                  Remove
                </Button>
              {/if}
            </div>
            <ul class="mt-2 space-y-1">
              {#each item.columns || [] as col}
                <li class="flex items-center justify-between text-xs font-mono">
                  <span>{col.name} ← {col.source_field}{col.aggregation ? ` (${col.aggregation})` : ""}</span>
                  <Button size="xs" variant="ghost" icon={Trash2} aria-label={`Remove ${col.name}`} onclick={() => applyOp({ op: "remove_column", dataitem: item.name, name: col.name })} />
                </li>
              {/each}
            </ul>
          </section>
        {/each}

        <div class="grid grid-cols-2 md:grid-cols-5 gap-2 items-end">
          <Select
            label="Dataitem"
            value={columnDataitem}
            options={dataitems.map((d) => ({ value: d.name, label: d.name }))}
            onValueChange={(next) => (columnDataitem = next)}
          />
          <Input label="Column" bind:value={columnName} />
          <Input label="Field" bind:value={columnField} />
          <Select
            label="Aggregate"
            value={columnAgg}
            options={[
              { value: "", label: "None" },
              { value: "sum", label: "Sum" },
              { value: "count", label: "Count" },
              { value: "average", label: "Average" },
              { value: "min", label: "Min" },
              { value: "max", label: "Max" },
            ]}
            onValueChange={(next) => (columnAgg = next)}
          />
          <Button
            size="xs"
            icon={Plus}
            onclick={() => {
              if (!columnName || !columnField || !columnDataitem) return;
              applyOp({
                op: "add_column",
                dataitem: columnDataitem,
                name: columnName,
                field: columnField,
                aggregation: columnAgg || null,
              });
              columnName = "";
              columnField = "";
            }}
          >
            Add column
          </Button>
        </div>

        <div class="text-xs text-slate-500">
          Group by: {(model.group_by || []).join(", ") || "none"}.
          Order by: {(model.order_by || []).map((o) => `${o.column}${o.ascending ? "" : " desc"}`).join(", ") || "none"}.
        </div>
      </div>
    {:else if mode === "preview" || mode === "results"}
      <div class="flex-1 p-4">
        {#if isRunning}
          <Spinner class="mx-auto" />
        {:else if runError}
          <Banner tone="danger" title="Query failed">{runError}</Banner>
        {:else if queryResults.length === 0}
          <EmptyState title="No rows" description="The query returned nothing." />
        {:else}
          <p class="text-xs text-slate-500 mb-2">{queryResults.length} rows · {durationMs} ms</p>
          <table class="w-full text-left text-xs font-mono">
            <thead>
              <tr>
                {#each Object.keys(queryResults[0]) as key}
                  <th class="py-2 px-3 border-b">{key}</th>
                {/each}
              </tr>
            </thead>
            <tbody>
              {#each queryResults as row}
                <tr>
                  {#each Object.values(row) as val}
                    <td class="py-1.5 px-3 border-b">{val !== null && val !== undefined ? String(val) : ""}</td>
                  {/each}
                </tr>
              {/each}
            </tbody>
          </table>
        {/if}
      </div>
    {:else if mode === "sql"}
      <pre class="p-4 text-xs font-mono text-sky-400 bg-slate-950 h-full overflow-auto">{sqlText || "Compile the query to see the generated SQL."}</pre>
    {/if}
  </div>
</div>
