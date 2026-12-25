<script>
  /**
   * Guided workspace for kinds without a canvas designer.
   * Outline, problems, and Run come from the compiler parse. Visual edits are span edits.
   * Opening does not rewrite source.
   */
  import { Play, FileCode } from "lucide-svelte";
  import { Button, Toolbar, Banner, Spinner, Input } from "$lib/bos-ui/index.js";
  import { StudioApi } from "../stores/studioApi.js";
  import { studioStore } from "../stores/studioStore.svelte.js";
  import { objectDesignerApi } from "./object-designer-api.js";
  import { whereUsed as catalogWhereUsed } from "../studioWhereUsed.js";

  let {
    objectName = "",
    objectType = "",
    sourceCode = "",
    packageName = "bos.app",
    detailsLoaded = false,
    mode = "design",
    isDirty = $bindable(false),
    onSourceChange = null,
    onJumpToCode = null,
  } = $props();

  let model = $state(null);
  let loadedSource = $state("");
  let parseError = $state("");
  let problems = $state([]);
  let runResult = $state("");
  let jobRuns = $state([]);
  let busy = $state(false);
  let draft = $state("");
  let wasmExport = $state("run");
  let implementers = $derived(
    (studioStore.catalog || []).filter((o) => o.object_type === "codeunit" && JSON.stringify(o.definition || {}).includes(objectName))
  );
  let whereUsed = $derived(catalogWhereUsed(studioStore.catalog || [], objectName));

  $effect(() => {
    const src = sourceCode;
    if (!src) {
      if (detailsLoaded) {
        parseError = "This object has no source. Open Code to author it, or check that the catalog stored the script.";
        model = null;
      }
      return;
    }
    if (src === loadedSource) return;
    let cancelled = false;
    objectDesignerApi
      .parse(src, packageName)
      .then((parsed) => {
        if (cancelled) return;
        model = parsed;
        problems = parsed.diagnostics || parsed.compiled_ir?.diagnostics || [];
        parseError = "";
        loadedSource = src;
        if (parsed.kind === "job" && parsed.codeunit && parsed.procedure) {
          fetch("/api/v1/objects/jobs", {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ codeunit: parsed.codeunit, procedure: parsed.procedure }),
          })
            .then((res) => res.json())
            .then((data) => {
              if (!cancelled) jobRuns = data.jobs || [];
            })
            .catch(() => {
              if (!cancelled) jobRuns = [];
            });
        }
      })
      .catch((err) => {
        if (!cancelled) parseError = err.message || "Could not parse this object";
      });
    return () => {
      cancelled = true;
    };
  });

  async function applyOp(op) {
    try {
      const next = await objectDesignerApi.edit(sourceCode, op, packageName);
      loadedSource = next.source;
      model = next;
      isDirty = true;
      onSourceChange?.(next.source);
      parseError = "";
    } catch (err) {
      parseError = err.message || "Edit failed";
    }
  }

  async function compileNow() {
    busy = true;
    try {
      const res = await StudioApi.compileScript(sourceCode, packageName);
      problems = res.diagnostics || [];
    } catch (err) {
      parseError = err.message;
    } finally {
      busy = false;
    }
  }

  async function runNow() {
    busy = true;
    runResult = "";
    try {
      if (objectType === "wasmplugin") {
        const res = await fetch(`/api/wasm/${encodeURIComponent(objectName)}/execute`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ export: wasmExport || model?.exports?.[0] || "run", params: [] }),
        });
        const data = await res.json();
        if (!res.ok) throw new Error(data.message || "WASM invoke failed");
        runResult = JSON.stringify(data, null, 2);
      } else {
        const res = await StudioApi.runObject(objectType, objectName, model || {});
        runResult = JSON.stringify(res, null, 2);
      }
    } catch (err) {
      runResult = err.message || "Run failed";
    } finally {
      busy = false;
    }
  }

  const errorCount = $derived(problems.filter((d) => (d.severity || "error") === "error").length);

  $effect(() => {
    if (mode === "preview" && model && objectType !== "codeunit" && objectType !== "job" && objectType !== "wasmplugin") runNow();
  });
</script>

<div class="h-full flex flex-col bg-white dark:bg-slate-950 border border-slate-200 dark:border-slate-800 rounded-xl overflow-hidden">
  <Toolbar label="Object workspace">
    <span class="text-xs font-semibold">{objectType} {objectName}</span>
  </Toolbar>

  {#if parseError}
    <div class="px-3 pt-2"><Banner tone="danger">{parseError}</Banner></div>
  {/if}

  <div class="flex-1 min-h-0 grid grid-cols-1 lg:grid-cols-[16rem_1fr] overflow-hidden">
    <aside class="border-r border-slate-200 dark:border-slate-800 overflow-auto p-3 text-xs">
      <div class="font-semibold mb-2">Outline</div>
      {#each model?.outline || [] as item}
        <button type="button" class="block w-full text-left py-0.5 hover:underline" onclick={() => onJumpToCode?.(sourceCode, item.line || 1)}>
          {item.kind}: {item.name}
        </button>
      {/each}
      {#if model?.target_table || model?.target_enum}
        <div class="mt-3 text-slate-500">Base: {model.target_table || model.target_enum}</div>
      {/if}
      {#if model?.fields}
        <div class="mt-2">Added: {model.fields.join(", ")}</div>
      {/if}
    </aside>

    <div class="overflow-auto p-4 space-y-3 text-sm">
      {#if !model && !parseError}
        <Spinner class="mx-auto" />
      {:else if !model}
        <Banner tone="danger">{parseError}</Banner>
        <Button size="xs" variant="secondary" onclick={() => onJumpToCode?.(sourceCode, 1)}>Open Code</Button>
      {:else if model.kind === "enum" || model.kind === "enumextension"}
        {#if model.kind === "enum"}
          <Input
            label="Caption"
            value={model.caption || ""}
            onchange={(event) => event.currentTarget.value && applyOp({ op: "set_caption", value: event.currentTarget.value })}
          />
          <div class="text-xs text-slate-500">Extensible: {model.extensible ? "yes" : "no"}</div>
        {/if}
        {#each model.members || [] as member}
          {@const valueName = typeof member === "string" ? member : member.name}
          <div class="flex items-center justify-between gap-2 border rounded px-2 py-1 font-mono text-xs">
            <span>{valueName}{member?.ordinal != null ? ` · ${member.ordinal}` : ""}</span>
            <div class="flex items-center gap-1">
              <Input
                label="Ordinal"
                value={member?.ordinal ?? ""}
                onchange={(event) => applyOp({ op: "set_enum_member", name: valueName, ordinal: Number(event.currentTarget.value || 0) })}
              />
              <Button size="xs" variant="ghost" onclick={() => applyOp({ op: "remove_enum_value", name: valueName })}>Remove</Button>
            </div>
          </div>
        {/each}
        <div class="flex gap-2 items-end">
          <Input label="New value" bind:value={draft} />
          <Button size="xs" onclick={() => draft && applyOp({ op: "add_enum_value", name: draft, ordinal: 10 })}>Add</Button>
        </div>
        <div class="text-xs">
          <div class="font-semibold">Where used</div>
          {#each whereUsed as hit}
            <button type="button" class="block text-left underline" onclick={() => studioStore.openObject(hit.name, "design", hit.object_type, hit.package_name)}>
              {hit.object_type} {hit.name}
            </button>
          {:else}
            <div class="text-slate-500">No catalog object mentions this name.</div>
          {/each}
        </div>
      {:else if model.kind === "job"}
        <Input label="Cron" value={model.cron || ""} onchange={(e) => applyOp({ op: "set_job_field", field: "cron", value: e.currentTarget.value })} />
        <Input label="Codeunit" value={model.codeunit || ""} onchange={(e) => applyOp({ op: "set_job_field", field: "codeunit", value: e.currentTarget.value })} />
        <Input label="Procedure" value={model.procedure || ""} onchange={(e) => applyOp({ op: "set_job_field", field: "procedure", value: e.currentTarget.value })} />
        <label class="flex items-center gap-2 text-xs">
          <input type="checkbox" checked={model.enabled} onchange={(e) => applyOp({ op: "set_job_field", field: "enabled", value: e.currentTarget.checked ? "true" : "false" })} />
          Enabled
        </label>
        <div class="text-xs">
          <div class="font-semibold">Recent queue runs</div>
          {#each jobRuns as job}
            <div>{job.status} {job.completed_at || job.created_at || ""} {job.error_message || ""}</div>
          {:else}
            <div class="text-slate-500">No queue rows for this codeunit and procedure.</div>
          {/each}
        </div>
      {:else if model.kind === "wasmplugin"}
        <Input label="Path" value={model.path || ""} onchange={(e) => applyOp({ op: "set_wasm_field", field: "path", value: e.currentTarget.value })} />
        <Input label="Memory limit MB" value={String(model.memory_limit_mb ?? "")} onchange={(e) => applyOp({ op: "set_wasm_field", field: "memoryLimit", value: e.currentTarget.value })} />
        <div class="text-xs">Exports: {(model.exports || []).join(", ") || "none"}</div>
        <Input label="Invoke export" bind:value={wasmExport} />
      {:else if model.kind === "custommetadata"}
        {#each model.properties || [] as prop}
          <Input label={prop.name} value={prop.value || ""} onchange={(e) => applyOp({ op: "set_metadata_field", field: prop.name, value: e.currentTarget.value })} />
        {/each}
        <div class="text-xs">Fields: {(model.fields || []).join(", ") || "none"}</div>
      {:else if model.kind === "interface"}
        {#each model.methods || [] as method}
          <div class="font-mono text-xs">{method.name}({(method.params || []).map((p) => `${p.name}: ${p.param_type}`).join(", ")}){method.return_type ? `: ${method.return_type}` : ""}</div>
        {/each}
        <div class="text-xs">
          <div class="font-semibold">Implementing codeunits</div>
          {#each implementers as cu}
            <div>{cu.name || cu.object_name}</div>
          {:else}
            <div class="text-slate-500">No codeunit definition mentions this interface.</div>
          {/each}
        </div>
      {:else if model.kind === "codeunit" || model.kind === "tablelogic" || model.kind === "tablelogicextension"}
        {#each model.methods || model.outline || [] as method}
          <button type="button" class="block text-left font-mono text-xs underline" onclick={() => onJumpToCode?.(sourceCode, method.line || 1)}>
            {method.name}{method.params ? `(${method.params.map((p) => p.name).join(", ")})` : ""}
          </button>
        {:else}
          <div class="text-xs text-slate-500">No procedures or triggers parsed. Open Code to edit the body.</div>
        {/each}
      {:else if model.kind === "feature" || objectType === "feature"}
        <div class="text-xs">Feature {objectName}. Members stay in Code.</div>
        <Button size="xs" variant="secondary" onclick={() => onJumpToCode?.(sourceCode, 1)}>Open Code</Button>
      {:else}
        <div class="text-xs text-slate-500">Use Code for members this workspace does not edit.</div>
      {/if}

      <div class="text-xs">
        <div class="font-semibold">{errorCount} errors, {problems.length - errorCount} other diagnostics</div>
        {#each problems as problem}
          <button type="button" class="block text-left" onclick={() => onJumpToCode?.(sourceCode, problem.line || 1)}>
            {problem.severity || "error"}: {problem.message}
          </button>
        {/each}
      </div>

      {#if runResult}
        <pre class="text-xs font-mono bg-slate-950 text-slate-100 p-3 rounded overflow-auto max-h-64">{runResult}</pre>
      {/if}
    </div>
  </div>
</div>
