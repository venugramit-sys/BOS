<script>
  /**
   * CreateEnumModal.svelte (Svelte 5 Runes)
   * Instant 1-Click Enum Creation & Compilation for BOS Studio.
   * Compiles enum definition to PostgreSQL and registers it in _bos_meta_objects catalog.
   */
  import { Plus, X, Code2, Tag, Check, Sparkles } from "lucide-svelte";
  import { Dialog, Button, Input, Checkbox, Banner, Badge } from "$lib/bos-ui/index.js";
  import { toastStore } from "$lib/bos-ui/toast/index.js";
  import { StudioApi } from "../stores/studioApi.js";
  import { studioStore } from "../stores/studioStore.svelte.js";
  import { toPascalCaseIdentifier } from "./tableModel.js";
  import { ENUM_PRESETS, generateEnumScript } from "./enumCatalog.js";

  let {
    isOpen = $bindable(false),
    initialName = "",
    packageName = "bos.app",
    onCreated = null,
  } = $props();

  let name = $state("");
  let caption = $state("");
  let extensible = $state(true);
  let members = $state(["Draft", "Active", "Archived"]);
  let memberInput = $state("");
  let showCodePreview = $state(false);
  let isCreating = $state(false);
  let errorMessage = $state("");
  let nameManuallyEdited = $state(false);

  // Sync initial name when modal opens
  $effect(() => {
    if (isOpen) {
      if (initialName && !nameManuallyEdited) {
        name = toPascalCaseIdentifier(initialName);
        caption = initialName.replace(/([A-Z])/g, " $1").trim();
      } else if (!name) {
        name = "CustomStatus";
        caption = "Custom Status";
      }
      errorMessage = "";
    } else {
      nameManuallyEdited = false;
    }
  });

  function handleCaptionInput(e) {
    caption = e.target.value;
    if (!nameManuallyEdited) {
      name = toPascalCaseIdentifier(caption);
    }
  }

  function handleNameInput(e) {
    name = e.target.value;
    nameManuallyEdited = true;
  }

  function addMemberFromInput() {
    const raw = memberInput.trim();
    if (!raw) return;

    // Handle comma-separated input (e.g. pasted list "Draft, Open, Closed")
    const parts = raw.split(/[\s,]+/).filter(Boolean);
    for (const part of parts) {
      const clean = toPascalCaseIdentifier(part);
      if (clean && !members.includes(clean)) {
        members.push(clean);
      }
    }
    memberInput = "";
  }

  function handleMemberKeyDown(e) {
    if (e.key === "Enter" || e.key === ",") {
      e.preventDefault();
      addMemberFromInput();
    }
  }

  function removeMember(index) {
    if (members.length <= 1) return;
    members.splice(index, 1);
  }

  function applyPreset(preset) {
    members = [...preset.members];
    if (!caption || caption === "Custom Status") {
      caption = preset.caption;
      if (!nameManuallyEdited) {
        name = preset.defaultName;
      }
    }
  }

  let generatedScript = $derived.by(() => {
    try {
      return generateEnumScript({
        name: name || "Status",
        caption,
        extensible,
        members: members.length > 0 ? members : ["Default"],
      });
    } catch {
      return "";
    }
  });

  async function handleCreateEnum() {
    const cleanName = toPascalCaseIdentifier(name);
    if (!cleanName) {
      errorMessage = "A valid PascalCase identifier name is required (e.g. OrderStatus).";
      return;
    }
    if (members.length === 0) {
      errorMessage = "At least one enum member is required.";
      return;
    }

    isCreating = true;
    errorMessage = "";

    try {
      const script = generateEnumScript({
        name: cleanName,
        caption,
        extensible,
        members,
      });

      const targetPkg = packageName || "bos.app";
      await StudioApi.applyScript(script, targetPkg);
      await studioStore.loadCatalog();

      toastStore.push({
        tone: "success",
        title: "Enum Created",
        description: `Enum '${cleanName}' compiled and registered into catalog.`,
      });

      onCreated?.({
        name: cleanName,
        caption,
        members: [...members],
        script,
      });

      isOpen = false;
    } catch (err) {
      errorMessage = err.message || "Failed to create enum definition.";
    } finally {
      isCreating = false;
    }
  }
</script>

<Dialog
  bind:open={isOpen}
  title="New Enum Definition"
  description="Declare and compile a strongly-typed Enum meta-object for BOS."
  size="md"
>
  {#snippet children()}
    <div class="space-y-4 text-xs">
      {#if errorMessage}
        <Banner tone="danger" title="Creation failed">{errorMessage}</Banner>
      {/if}

      <!-- Caption & Name -->
      <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
        <div class="space-y-1">
          <label class="font-medium text-slate-700 dark:text-slate-300">
            Caption <span class="text-rose-500 font-bold">*</span>
          </label>
          <Input
            size="sm"
            value={caption}
            placeholder="e.g. Order Status"
            oninput={handleCaptionInput}
          />
        </div>

        <div class="space-y-1">
          <label class="font-medium text-slate-700 dark:text-slate-300">
            Identifier Name <span class="text-rose-500 font-bold">*</span>
          </label>
          <Input
            size="sm"
            type="mono"
            value={name}
            placeholder="e.g. OrderStatus"
            oninput={handleNameInput}
          />
        </div>
      </div>

      <!-- Extensible Checkbox -->
      <label class="flex items-center gap-2 select-none cursor-pointer text-slate-700 dark:text-slate-300">
        <Checkbox bind:checked={extensible} />
        <span>Extensible (allows modules & extensions to declare additional enum members)</span>
      </label>

      <!-- Presets Toolbar -->
      <div class="space-y-1.5 pt-1">
        <div class="flex items-center gap-1.5 text-[11px] text-slate-500 dark:text-slate-400 font-medium">
          <Sparkles class="size-3 text-indigo-500" />
          <span>Quick Presets:</span>
        </div>
        <div class="flex flex-wrap gap-1.5">
          {#each ENUM_PRESETS as preset}
            <button
              type="button"
              onclick={() => applyPreset(preset)}
              class="px-2 py-1 rounded-md text-[11px] font-medium border border-slate-200 dark:border-slate-700 hover:border-indigo-400 dark:hover:border-indigo-600 bg-slate-50 hover:bg-indigo-50/50 dark:bg-slate-800 dark:hover:bg-indigo-950/40 text-slate-700 dark:text-slate-300 transition-colors cursor-pointer"
            >
              {preset.caption}
            </button>
          {/each}
        </div>
      </div>

      <!-- Members Tag Builder -->
      <div class="space-y-2 pt-1 border-t border-slate-100 dark:border-slate-800">
        <div class="flex items-center justify-between">
          <label class="font-medium text-slate-700 dark:text-slate-300 flex items-center gap-1.5">
            <Tag class="size-3.5 text-indigo-500" />
            <span>Enum Members ({members.length})</span>
          </label>
          <span class="text-[10px] text-slate-400">Press Enter or Comma to add</span>
        </div>

        <!-- Tag Chips Container -->
        <div class="flex flex-wrap gap-1.5 p-2 rounded-lg border border-slate-200 dark:border-slate-800 bg-slate-50/60 dark:bg-slate-900/40 min-h-12 items-center">
          {#each members as member, idx}
            <span class="inline-flex items-center gap-1 px-2 py-1 rounded-md text-xs font-mono font-medium bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 text-indigo-600 dark:text-indigo-400 shadow-2xs">
              <span>{member}</span>
              <button
                type="button"
                onclick={() => removeMember(idx)}
                disabled={members.length <= 1}
                class="hover:text-rose-500 text-slate-400 disabled:opacity-30 cursor-pointer"
                title="Remove member"
              >
                <X class="size-3" />
              </button>
            </span>
          {/each}

          <div class="flex-1 min-w-32">
            <input
              type="text"
              bind:value={memberInput}
              onkeydown={handleMemberKeyDown}
              placeholder="+ Add member..."
              class="w-full h-7 px-2 text-xs font-mono bg-transparent outline-hidden text-slate-800 dark:text-slate-200 placeholder:text-slate-400"
            />
          </div>
        </div>
      </div>

      <!-- Code Preview Toggle -->
      <div class="pt-1">
        <button
          type="button"
          onclick={() => (showCodePreview = !showCodePreview)}
          class="flex items-center gap-1 text-[11px] font-medium text-indigo-600 dark:text-indigo-400 hover:underline cursor-pointer"
        >
          <Code2 class="size-3.5" />
          <span>{showCodePreview ? "Hide" : "Preview"} BOS-Script code</span>
        </button>

        {#if showCodePreview && generatedScript}
          <pre class="mt-2 p-2.5 rounded-lg bg-slate-950 text-slate-200 font-mono text-[11px] max-h-40 overflow-y-auto leading-relaxed border border-slate-800 select-text"><code>{generatedScript}</code></pre>
        {/if}
      </div>
    </div>
  {/snippet}

  {#snippet footer()}
    <Button variant="ghost" onclick={() => (isOpen = false)}>Cancel</Button>
    <Button
      icon={Plus}
      loading={isCreating}
      disabled={!name || members.length === 0}
      onclick={handleCreateEnum}
    >
      Create & Link Enum
    </Button>
  {/snippet}
</Dialog>
