<script>
  import { shell } from "./shellStore.svelte.js";
  import { ChevronsUpDown, Check, Command } from "lucide-svelte";
  import { cn } from "$lib/utils.js";
  import { ask } from "../alert-dialog/index.js";

  let { collapsed = false } = $props();

  let isOpen = $state(false);

  let activeCompanyName = $derived(shell.companyDisplayName);
  let hasMultipleCompanies = $derived((shell.companies?.length || 0) > 1);

  async function handleSelectCompany(comp) {
    const name = comp.name || comp.code;
    if (name === shell.activeCompany) {
      isOpen = false;
      return;
    }

    // Guard: Check for unsaved changes in active document tabs
    const dirtyTab = shell.openTabs?.find((t) => t.isDirty);
    if (dirtyTab) {
      const confirmSwitch = await ask({
        title: "Switch Company?",
        description: `You have unsaved changes in "${dirtyTab.title}". Switching companies will close open documents without saving. Do you want to proceed?`,
        tone: "warning",
        confirmLabel: "Switch Company",
        cancelLabel: "Stay Here"
      });
      if (!confirmSwitch) {
        isOpen = false;
        return;
      }
    }

    // 1. Atomic tab reset to prevent cross-company data bleed or inconsistent saves
    shell.openTabs = [];
    shell.activeTabId = "";

    // 2. Switch active company
    shell.activeCompany = name;
    isOpen = false;

    // 3. Apply company-specific role from UserCompanyAccess if assigned (preserving global privileges like SUPER)
    const access = (shell.currentUser?.authorizedCompanies || []).find((a) => {
      const code = String(a.code || a.companyCode || "").trim();
      if (!code) return false;
      return (
        String(comp.code || "").localeCompare(code, undefined, { sensitivity: "accent" }) === 0 ||
        String(comp.name || "").localeCompare(code, undefined, { sensitivity: "accent" }) === 0
      );
    });
    if (access?.roleId && shell.currentUser) {
      const existingRoles = Array.isArray(shell.currentUser.roles) ? shell.currentUser.roles : [];
      const globalRoles = existingRoles.filter((r) => {
        const up = String(r || "").trim().toUpperCase();
        return up === "SUPER" || up === "GLOBAL ADMIN" || up === "GLOBAL_ADMIN";
      });
      const mergedRoles = Array.from(new Set([...globalRoles, access.roleId, ...existingRoles]));
      shell.currentUser.roles = mergedRoles;
      if (globalRoles.length === 0) {
        shell.currentUser.role = access.roleId;
        shell.currentUser.designation = access.roleId;
      }
    }

    // 4. Update persistent environment and refresh system state cleanly
    shell.persistEnvironment();
    await shell.refreshSystem();

    // 5. Dispatch global company-change event for reactive UI re-querying
    if (typeof window !== "undefined") {
      window.dispatchEvent(
        new CustomEvent("bos:company-changed", {
          detail: { companyName: name, companyCode: comp.code, roleId: access?.roleId }
        })
      );
    }
  }

  function closeDropdown(e) {
    if (!e.target.closest(".nav-switcher-container")) {
      isOpen = false;
    }
  }
</script>

<svelte:window onclick={closeDropdown} />

<div class="relative nav-switcher-container p-2 border-b border-slate-200/80 dark:border-slate-800/80 shrink-0 select-none">
  {#if hasMultipleCompanies}
    <!-- Interactive Company Selector (When user has access to more than one company) -->
    <button
      type="button"
      onclick={() => (isOpen = !isOpen)}
      class={cn(
        "w-full flex items-center gap-2.5 p-1.5 rounded-lg text-left transition-colors cursor-pointer",
        "hover:bg-slate-200/60 dark:hover:bg-slate-800/60 text-slate-900 dark:text-slate-100",
        isOpen && "bg-slate-200/80 dark:bg-slate-800/80",
        collapsed && "justify-center p-1"
      )}
      title={isOpen ? "" : activeCompanyName}
      aria-label="Switch workspace"
      aria-expanded={isOpen}
    >
      <!-- Rounded Dark Icon Container (Acme style) -->
      <div class="size-8 rounded-lg bg-slate-950 text-white dark:bg-slate-50 dark:text-slate-950 flex items-center justify-center font-bold text-xs shrink-0 shadow-xs">
        <Command class="size-4" />
      </div>

      {#if !collapsed}
        <div class="flex-1 min-w-0 text-left">
          <div class="text-sm font-semibold truncate leading-tight text-slate-900 dark:text-slate-100">
            {activeCompanyName}
          </div>
          <div class="text-xs text-slate-500 dark:text-slate-400 truncate leading-tight mt-0.5">
            Enterprise
          </div>
        </div>

        <ChevronsUpDown class="size-4 text-slate-400 shrink-0 ml-auto" />
      {/if}
    </button>
  {:else}
    <!-- Static Company Header (Single company access: no dropdown or chevron) -->
    <div
      class={cn(
        "w-full flex items-center gap-2.5 p-1.5 rounded-lg text-left text-slate-900 dark:text-slate-100",
        collapsed && "justify-center p-1"
      )}
      title={activeCompanyName}
    >
      <div class="size-8 rounded-lg bg-slate-950 text-white dark:bg-slate-50 dark:text-slate-950 flex items-center justify-center font-bold text-xs shrink-0 shadow-xs">
        <Command class="size-4" />
      </div>

      {#if !collapsed}
        <div class="flex-1 min-w-0 text-left">
          <div class="text-sm font-semibold truncate leading-tight text-slate-900 dark:text-slate-100">
            {activeCompanyName}
          </div>
          <div class="text-xs text-slate-500 dark:text-slate-400 truncate leading-tight mt-0.5">
            Enterprise
          </div>
        </div>
      {/if}
    </div>
  {/if}

  <!-- Dropdown Popover Menu (Contained with left-2 right-2 to prevent sidebar edge clipping) -->
  {#if hasMultipleCompanies && isOpen}
    <div
      role="menu"
      tabindex="-1"
      class="absolute left-2 right-2 top-full mt-1.5 rounded-xl bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 shadow-xl p-1.5 z-50 text-xs animate-in fade-in-0 zoom-in-95"
    >
      <div class="px-2.5 py-1 text-[10px] font-semibold text-slate-400 dark:text-slate-500 uppercase tracking-wider">
        Workspaces & Companies
      </div>

      <div class="max-h-56 overflow-y-auto space-y-0.5 my-1">
        {#each shell.companies as comp}
          {@const compName = shell.formatCompanyName(comp.name || comp.code)}
          {@const isSelected = activeCompanyName === compName}
          <button
            type="button"
            onclick={() => handleSelectCompany(comp)}
            class={cn(
              "w-full flex items-center justify-between px-2.5 py-2 rounded-lg text-left transition-colors cursor-pointer",
              isSelected
                ? "bg-slate-100 dark:bg-slate-800 font-semibold text-slate-900 dark:text-slate-100"
                : "text-slate-700 dark:text-slate-300 hover:bg-slate-100/70 dark:hover:bg-slate-800/70"
            )}
          >
            <div class="flex items-center gap-2 min-w-0 flex-1">
              <div class="size-6 rounded-md bg-slate-900 text-white dark:bg-slate-100 dark:text-slate-900 flex items-center justify-center shrink-0 text-[10px] font-bold">
                {compName.charAt(0)}
              </div>
              <div class="min-w-0 flex-1">
                <div class="truncate text-xs">{compName}</div>
                {#if comp.code && comp.name && comp.code !== comp.name}
                  <div class="text-[10px] text-slate-400">{comp.code}</div>
                {/if}
              </div>
            </div>
            {#if isSelected}
              <Check class="size-3.5 text-[var(--bos-color-primary,#4f46e5)] shrink-0 ml-2" />
            {/if}
          </button>
        {/each}
      </div>
    </div>
  {/if}
</div>
