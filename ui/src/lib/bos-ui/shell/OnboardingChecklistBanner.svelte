<script>
  import { onMount } from "svelte";
  import { ListChecks, X, ArrowRight, ShieldAlert } from "lucide-svelte";
  import { shell } from "./shellStore.svelte.js";
  import { cn } from "$lib/utils.js";
  import { runCodeunit } from "$lib/bos-ui/page-kit/api.js";

  let openItems = $state([]);
  let dismissed = $state(false);
  let loading = $state(false);
  let loadError = $state("");

  const visible = $derived(
    Boolean(shell.currentUser) && !dismissed && (openItems.length > 0 || Boolean(loadError))
  );

  const hasOpsGate = $derived(
    openItems.some((item) => String(item.code || "").toUpperCase() === "BACKUP_ATTEST")
  );

  const hasInviteSteps = $derived(
    openItems.some((item) =>
      ["INVITE_ADMIN", "INVITE_BUSINESS"].includes(String(item.code || "").toUpperCase())
    )
  );

  async function loadChecklist() {
    if (!shell.currentUser) return;
    loading = true;
    loadError = "";
    try {
      // Canonical route: POST /api/codeunits/{name}/run { method, params }
      // (there is no /api/v1/codeunits/{name}/{method} — that yields HTTP 405).
      const data = await runCodeunit("OnboardingManager.ListOpenForCaller", {});
      const items = data?.return_value?.items || data?.items || [];
      openItems = Array.isArray(items) ? items.slice(0, 5) : [];
    } catch (e) {
      openItems = [];
      const status = e?.status ? ` (HTTP ${e.status})` : "";
      loadError = e?.message
        ? `${e.message}${status}`
        : `Checklist could not be loaded${status}.`;
    } finally {
      loading = false;
    }
  }

  function openItem(item) {
    const page = String(item?.targetPage || "").trim();
    if (!page) return;
    shell.openPage(page, item.title || page);
  }

  onMount(() => {
    loadChecklist();
  });

  $effect(() => {
    if (shell.currentUser?.username) {
      loadChecklist();
    }
  });
</script>

{#if visible}
  <div
    class={cn(
      "shrink-0 border-b border-indigo-200 dark:border-indigo-900/50 bg-indigo-50/90 dark:bg-indigo-950/40 px-3 py-2 flex items-start gap-3"
    )}
    role="region"
    aria-label="Assisted setup checklist"
  >
    <div class="size-8 rounded-lg bg-indigo-600 text-white flex items-center justify-center shrink-0 mt-0.5">
      <ListChecks class="size-4" />
    </div>
    <div class="flex-1 min-w-0 space-y-1">
      <div class="flex items-center justify-between gap-2">
        <p class="text-xs font-bold text-indigo-950 dark:text-indigo-100">
          Get Started {#if loading}<span class="font-normal opacity-70">…</span>{/if}
        </p>
        <button
          type="button"
          class="p-1 rounded hover:bg-indigo-100 dark:hover:bg-indigo-900/60 cursor-pointer"
          aria-label="Dismiss checklist"
          onclick={() => (dismissed = true)}
        >
          <X class="size-3.5 text-indigo-700 dark:text-indigo-300" />
        </button>
      </div>
      {#if loadError}
        <div class="flex items-center justify-between gap-2 text-[11px] text-rose-700 dark:text-rose-300">
          <span>{loadError}</span>
          <button
            type="button"
            class="underline cursor-pointer shrink-0"
            onclick={() => loadChecklist()}
          >Retry</button>
        </div>
      {:else}
      <ul class="space-y-0.5">
        {#each openItems as item}
          <li>
            {#if item.targetPage}
              <button
                type="button"
                class="text-[11px] text-indigo-900/90 dark:text-indigo-100/90 flex items-center gap-1.5 w-full text-left hover:underline cursor-pointer"
                onclick={() => openItem(item)}
              >
                <ArrowRight class="size-3 shrink-0 opacity-60" />
                <span class="truncate">{item.title || item.code}</span>
                <span class="text-indigo-600/80 dark:text-indigo-300/80 shrink-0">Open</span>
              </button>
            {:else}
              <div class="text-[11px] text-indigo-900/90 dark:text-indigo-100/90 flex items-center gap-1.5">
                <ArrowRight class="size-3 shrink-0 opacity-60" />
                <span class="truncate">{item.title || item.code}</span>
              </div>
            {/if}
          </li>
        {/each}
      </ul>
      {/if}
      {#if hasOpsGate}
        <p class="text-[10px] text-amber-800/90 dark:text-amber-200/80 flex items-start gap-1">
          <ShieldAlert class="size-3 shrink-0 mt-0.5" />
          <span>
            Ops gate: attest backup before business invites unlock.
            {#if hasInviteSteps}
              Invite steps stay listed but are blocked until backup attestation.
            {/if}
          </span>
        </p>
      {:else}
        <p class="text-[10px] text-indigo-800/70 dark:text-indigo-200/60">
          Click a step to open its page. Shared steps (Email, Backup) complete for anyone with the role.
        </p>
      {/if}
    </div>
  </div>
{/if}
