<script>
  import { Plus, Trash2 } from "lucide-svelte";
  import { cn } from "$lib/utils.js";
  import Button from "../button/Button.svelte";
  import Select from "../select/Select.svelte";
  import Input from "../input/Input.svelte";

  /**
   * @typedef {{ id: string, field: string, operator: string, valueMode: 'CONST'|'FIELD', value: string }} ConditionClause
   * @typedef {{ name: string, caption?: string, type?: string }} FieldDef
   */

  let {
    clauses = $bindable([]),
    fields = [],
    operators = [
      { id: "=", name: "= (Equal)" },
      { id: "<>", name: "<> (Not Equal)" },
      { id: ">", name: "> (Greater Than)" },
      { id: ">=", name: ">= (Greater/Equal)" },
      { id: "<", name: "< (Less Than)" },
      { id: "<=", name: "<= (Less/Equal)" },
      { id: "..", name: ".. (Range)" },
      { id: "IN", name: "IN (List)" },
      { id: "LIKE", name: "LIKE (Wildcard)" }
    ],
    conjunction = $bindable("AND"),
    showConjunction = true,
    emptyMessage = "No filter criteria configured. Add a clause below.",
    class: className = ""
  } = $props();

  const fieldOptions = $derived(
    fields.map((f) => ({
      id: f.name,
      name: f.caption ? `${f.caption} (${f.name})` : f.name
    }))
  );

  function addClause() {
    const defaultField = fields[0]?.name || "";
    clauses = [
      ...clauses,
      {
        id: `clause_${Date.now()}_${Math.random().toString(36).slice(2, 6)}`,
        field: defaultField,
        operator: "=",
        valueMode: "CONST",
        value: ""
      }
    ];
  }

  function removeClause(index) {
    clauses = clauses.filter((_, idx) => idx !== index);
  }
</script>

<div class={cn("space-y-2.5", className)}>
  {#if showConjunction && clauses.length > 1}
    <div class="flex items-center gap-2 pb-1">
      <span class="text-[11px] font-semibold text-slate-500 uppercase tracking-wider">Match</span>
      <div class="inline-flex rounded-lg p-0.5 bg-slate-100 dark:bg-slate-800 border border-slate-200 dark:border-slate-700">
        <button
          type="button"
          onclick={() => (conjunction = "AND")}
          class={cn(
            "px-2.5 py-0.5 text-xs font-semibold rounded-md transition-all cursor-pointer",
            conjunction === "AND"
              ? "bg-white dark:bg-slate-900 text-indigo-600 dark:text-indigo-400 shadow-2xs"
              : "text-slate-500 hover:text-slate-900 dark:hover:text-slate-200"
          )}
        >
          ALL (AND)
        </button>
        <button
          type="button"
          onclick={() => (conjunction = "OR")}
          class={cn(
            "px-2.5 py-0.5 text-xs font-semibold rounded-md transition-all cursor-pointer",
            conjunction === "OR"
              ? "bg-white dark:bg-slate-900 text-indigo-600 dark:text-indigo-400 shadow-2xs"
              : "text-slate-500 hover:text-slate-900 dark:hover:text-slate-200"
          )}
        >
          ANY (OR)
        </button>
      </div>
    </div>
  {/if}

  {#if clauses.length === 0}
    <div class="p-4 rounded-xl border border-dashed border-slate-200 dark:border-slate-800 text-center text-xs text-slate-400">
      <p>{emptyMessage}</p>
    </div>
  {:else}
    <div class="space-y-2">
      {#each clauses as clause, idx (clause.id || idx)}
        <div class="flex items-center gap-2 p-2 rounded-xl bg-slate-50/80 dark:bg-slate-800/40 border border-slate-200/80 dark:border-slate-800 text-xs">
          <!-- Field Selector -->
          <div class="w-40 shrink-0">
            <Select
              bind:value={clause.field}
              options={fieldOptions}
              size="sm"
            />
          </div>

          <!-- Operator Selector -->
          <div class="w-32 shrink-0">
            <Select
              bind:value={clause.operator}
              options={operators}
              size="sm"
            />
          </div>

          <!-- Value Input -->
          <div class="flex-1 min-w-0">
            <Input
              size="sm"
              placeholder="Value / Expression..."
              bind:value={clause.value}
            />
          </div>

          <!-- Remove Action -->
          <Button
            variant="ghost"
            size="xs"
            iconOnly
            icon={Trash2}
            onclick={() => removeClause(idx)}
            aria-label="Remove clause"
            class="text-slate-400 hover:text-rose-600 hover:bg-rose-50 dark:hover:bg-rose-950/40 shrink-0"
          />
        </div>
      {/each}
    </div>
  {/if}

  <Button
    variant="outline"
    size="xs"
    icon={Plus}
    onclick={addClause}
  >
    Add Clause
  </Button>
</div>
