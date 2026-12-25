<script>
  /**
   * PermissionSetDesigner.svelte
   * Loads grants from the compiler parse. Edits replace the grant span only.
   * Opening does not reprint the file or mark the tab dirty.
   */
  import { Shield, Plus, Trash2, Code2, Play } from "lucide-svelte";
  import { Button, Input, Badge, Banner } from "$lib/bos-ui/index.js";
  import { objectDesignerApi } from "$lib/components/studio/designers/object-designer-api.js";

  let {
    permissionSetName = "",
    sourceCode = "",
    packageName = "bos.app",
    isDirty = $bindable(false),
    mode = $bindable("design"),
    onSourceChange = null,
    onJumpToCode = null,
  } = $props();

  let model = $state(null);
  let loadedSource = $state("");
  let parseError = $state("");
  let newTable = $state("");

  $effect(() => {
    const src = sourceCode;
    if (!src || src === loadedSource) return;
    let cancelled = false;
    objectDesignerApi
      .parse(src, packageName)
      .then((parsed) => {
        if (cancelled) return;
        if (parsed.kind !== "permissionset") {
          parseError = `This source is a ${parsed.kind || "unknown"} object, not a permission set.`;
          model = null;
        } else {
          model = parsed;
          parseError = "";
        }
        loadedSource = src;
      })
      .catch((err) => {
        if (!cancelled) parseError = err.message || "Could not parse this permission set";
      });
    return () => {
      cancelled = true;
    };
  });

  function maskOf(perm) {
    return perm.actions || "";
  }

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

  function toggle(perm, letter) {
    const current = maskOf(perm);
    const next = current.includes(letter) ? current.replace(letter, "") : `${current}${letter}`;
    const order = ["R", "I", "M", "D"].filter((ch) => next.includes(ch)).join("");
    applyOp({
      op: "set_permission",
      table: perm.table_name,
      actions: order || "R",
      filter: perm.row_filter || null,
      exclude: perm.exclude_fields || [],
    });
  }

</script>

<div class="h-full flex flex-col bg-white dark:bg-slate-950 rounded-lg border border-slate-200 dark:border-slate-800 overflow-hidden">
  <div class="px-4 py-2.5 border-b border-slate-200 dark:border-slate-800 bg-slate-50 dark:bg-slate-900 flex items-center justify-between">
    <div class="flex items-center gap-3">
      <Shield class="size-4 text-emerald-500" />
      <span class="font-semibold text-sm">{permissionSetName || model?.name || "PermissionSet"}</span>
      <Badge tone="success">{model?.permissions?.length || 0} Entity Grants</Badge>
    </div>
    <div class="flex items-center gap-2 shrink-0"></div>
  </div>

  {#if parseError}
    <div class="p-3 pb-0"><Banner tone="danger">{parseError}</Banner></div>
  {/if}

  <div class="flex-1 overflow-y-auto p-4 space-y-4">
    {#if model}
      <Input label="Role Caption" value={model.caption || ""} onchange={(e) => applyOp({ op: "set_caption", value: e.currentTarget.value })} />
      <div class="flex items-end gap-2">
        <Input label="Add table grant" bind:value={newTable} />
        <Button size="xs" variant="secondary" icon={Plus} onclick={() => newTable && applyOp({ op: "add_permission", table: newTable, actions: "R" })}>Add</Button>
      </div>
      <div class="rounded-lg border border-slate-200 dark:border-slate-800 overflow-x-auto">
        <table class="w-full min-w-[44rem] text-left text-xs">
          <thead class="bg-slate-100 dark:bg-slate-900 text-slate-600 dark:text-slate-400">
            <tr>
              <th class="px-3 py-2">Target</th>
              <th class="px-2 py-2 text-center">R</th>
              <th class="px-2 py-2 text-center">I</th>
              <th class="px-2 py-2 text-center">M</th>
              <th class="px-2 py-2 text-center">D</th>
              <th class="px-3 py-2">Row filter</th>
              <th class="px-3 py-2">Exclude</th>
              <th class="px-3 py-2 w-10"></th>
            </tr>
          </thead>
          <tbody class="divide-y divide-slate-200 dark:divide-slate-800">
            {#each model.permissions || [] as perm}
              <tr>
                <td class="px-3 py-2 font-mono">{perm.table_name}</td>
                {#each ["R", "I", "M", "D"] as letter}
                  <td class="px-2 py-2 text-center">
                    <input type="checkbox" checked={maskOf(perm).includes(letter)} onchange={() => toggle(perm, letter)} aria-label={`${perm.table_name} ${letter}`} />
                  </td>
                {/each}
                <td class="px-3 py-2">
                  <input
                    class="font-mono text-xs bg-transparent border rounded px-2 py-1 w-full"
                    value={perm.row_filter || ""}
                    onchange={(e) => applyOp({ op: "set_permission", table: perm.table_name, actions: maskOf(perm) || "R", filter: e.currentTarget.value, exclude: perm.exclude_fields || [] })}
                  />
                </td>
                <td class="px-3 py-2 font-mono">{(perm.exclude_fields || []).join(", ")}</td>
                <td class="px-3 py-2">
                  <button type="button" onclick={() => applyOp({ op: "remove_permission", table: perm.table_name })} aria-label={`Remove ${perm.table_name}`}>
                    <Trash2 class="size-3.5" />
                  </button>
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  </div>
</div>
