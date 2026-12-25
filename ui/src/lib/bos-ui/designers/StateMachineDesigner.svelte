<script>
  /**
   * StateMachineDesigner.svelte
   * Loads states and transitions from the compiler parse.
   * Edits insert or remove spans. Opening does not reprint the file.
   */
  import { Workflow, Plus, Trash2, Code2, Play } from "lucide-svelte";
  import { Button, Input, Badge, Banner } from "$lib/bos-ui/index.js";
  import { objectDesignerApi } from "$lib/components/studio/designers/object-designer-api.js";

  let {
    stateMachineName = "",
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
  let newState = $state("");
  let newTransition = $state("");
  let newFrom = $state("");
  let newTo = $state("");

  let states = $derived(model?.states || []);
  let transitions = $derived(model?.transitions || []);

  let statePositions = $derived.by(() => {
    const coords = {};
    const count = states.length;
    states.forEach((s, idx) => {
      coords[s.name] = { x: 80 + idx * 160, y: 90 };
    });
    return { coords, count };
  });

  $effect(() => {
    const src = sourceCode;
    if (!src || src === loadedSource) return;
    let cancelled = false;
    objectDesignerApi
      .parse(src, packageName)
      .then((parsed) => {
        if (cancelled) return;
        if (parsed.kind !== "statemachine" && parsed.kind !== "statemachineextension") {
          parseError = `This source is a ${parsed.kind || "unknown"} object, not a state machine.`;
          model = null;
        } else {
          model = parsed;
          parseError = "";
          newFrom = parsed.states?.[0]?.name || "";
          newTo = parsed.states?.[1]?.name || parsed.states?.[0]?.name || "";
        }
        loadedSource = src;
      })
      .catch((err) => {
        if (!cancelled) parseError = err.message || "Could not parse this state machine";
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

</script>

<div class="h-full flex flex-col bg-white dark:bg-slate-950 rounded-lg border border-slate-200 dark:border-slate-800 overflow-hidden">
  <div class="px-4 py-2.5 border-b flex items-center justify-between bg-slate-50 dark:bg-slate-900">
    <div class="flex items-center gap-3">
      <Workflow class="size-4 text-indigo-500" />
      <span class="font-semibold text-sm">{stateMachineName || model?.name || "StateMachine"}</span>
      {#if model?.target_table}
        <Badge tone="info">{model.target_table}.{model.status_field}</Badge>
      {:else if model?.target_state_machine}
        <Badge tone="info">extends {model.target_state_machine}</Badge>
      {/if}
    </div>
    <div class="flex items-center gap-2"></div>
  </div>

  {#if parseError}
    <div class="p-3 pb-0"><Banner tone="danger">{parseError}</Banner></div>
  {/if}

  <div class="flex-1 overflow-auto p-4 space-y-4">
    <svg class="w-full h-40 bg-slate-50 dark:bg-slate-900 rounded-lg" role="img" aria-label="State diagram">
      {#each transitions as tr}
        {@const from = statePositions.coords[tr.from_states?.[0]]}
        {@const to = statePositions.coords[tr.to_state]}
        {#if from && to}
          <line x1={from.x} y1={from.y} x2={to.x} y2={to.y} stroke="currentColor" stroke-width="1.5" />
        {/if}
      {/each}
      {#each states as st}
        {@const pos = statePositions.coords[st.name]}
        {#if pos}
          <g>
            <circle cx={pos.x} cy={pos.y} r="22" class={st.initial ? "fill-indigo-500" : "fill-slate-400"} />
            <text x={pos.x} y={pos.y + 40} text-anchor="middle" class="fill-current text-[10px]">{st.name}</text>
          </g>
        {/if}
      {/each}
    </svg>

    <div class="flex items-end gap-2">
      <Input label="New state" bind:value={newState} />
      <Button size="xs" icon={Plus} onclick={() => newState && applyOp({ op: "add_state", name: newState })}>Add state</Button>
    </div>

    <div class="grid gap-2">
      {#each states as st}
        <div class="flex items-center justify-between border rounded px-3 py-2 text-sm">
          <span>{st.name}{st.initial ? " · initial" : ""}</span>
          <div class="flex items-center gap-3 text-xs">
            {#if !model?.list_form}
              <label class="flex items-center gap-1">
                <input type="checkbox" checked={st.allow_modify} onchange={(e) => applyOp({ op: "set_state_flag", name: st.name, flag: "allowModify", value: e.currentTarget.checked })} />
                Modify
              </label>
              <label class="flex items-center gap-1">
                <input type="checkbox" checked={st.allow_delete} onchange={(e) => applyOp({ op: "set_state_flag", name: st.name, flag: "allowDelete", value: e.currentTarget.checked })} />
                Delete
              </label>
            {/if}
            <Button size="xs" variant="ghost" icon={Trash2} aria-label={`Remove ${st.name}`} onclick={() => applyOp({ op: "remove_state", name: st.name })} />
          </div>
        </div>
      {/each}
    </div>

    <div class="grid grid-cols-1 md:grid-cols-4 gap-2 items-end">
      <Input label="Transition" bind:value={newTransition} />
      <Input label="From" bind:value={newFrom} />
      <Input label="To" bind:value={newTo} />
      <Button size="xs" icon={Plus} onclick={() => newTransition && newFrom && newTo && applyOp({ op: "add_transition", name: newTransition, from: newFrom, to: newTo })}>Add transition</Button>
    </div>

    <div class="space-y-1">
      {#each transitions as tr}
        <div class="flex items-center justify-between text-xs font-mono border rounded px-2 py-1">
          <span>{tr.name}: {(tr.from_states || []).join(", ")} → {tr.to_state}</span>
          <Button size="xs" variant="ghost" icon={Trash2} aria-label={`Remove ${tr.name}`} onclick={() => applyOp({ op: "remove_transition", name: tr.name })} />
        </div>
      {/each}
    </div>
  </div>
</div>
