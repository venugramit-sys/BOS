<script>
  import { onMount } from "svelte";
  import { Dialog as DialogPrimitive } from "bits-ui";
  import { shell } from "./shellStore.svelte.js";
  import { notificationStore } from "$lib/components/notifications/index.js";
  import { toastStore } from "$lib/bos-ui/toast/index.js";
  import * as api from "$lib/bos-ui/page-kit/api.js";
  import {
    flushOfflineQueue,
    offlineQueueCount,
  } from "$lib/bos-ui/page-kit/offline-queue.js";
  import SidebarNav from "./SidebarNav.svelte";
  import WorkspaceTabs from "./WorkspaceTabs.svelte";
  import TopCommandBar from "./TopCommandBar.svelte";
  import FactBoxDrawer from "./FactBoxDrawer.svelte";
  import MobileBottomNav from "./MobileBottomNav.svelte";
  import OnboardingChecklistBanner from "./OnboardingChecklistBanner.svelte";
  import {
    PanelLeft,
    Search,
    Bell,
    X,
    Activity,
    Layers,
    ChevronRight,
    ShieldAlert,
    Building2
  } from "lucide-svelte";
  import { cn } from "$lib/utils.js";
  import { isSuperUser } from "$lib/services/routeGuard.js";

  let hasNoAssignedRoles = $derived(
    Boolean(shell.currentUser && (!shell.currentUser.roles || shell.currentUser.roles.length === 0))
  );

  let hasNoAssignedCompany = $derived(
    Boolean(
      shell.currentUser &&
      !isSuperUser(shell.currentUser) &&
      (!shell.currentUser.authorizedCompanies || shell.currentUser.authorizedCompanies.length === 0)
    )
  );

  let {
    children,
    menus = [],
    sidebarMenus = undefined,
    user = null,
    searchQuery = $bindable(""),
    searchPlaceholder = "Search (⌘K)...",
    onSearch,
    menubarSnippet,
    factboxSnippet,
    onOpenSearch,
    onOpenQuickCreate,
    forceMobile = false
  } = $props();

  let browserOnline = $state(typeof navigator === "undefined" ? true : navigator.onLine);
  let sseArmed = $state(false);
  let queuedOffline = $state(0);

  const showConnectivityBanner = $derived(
    Boolean(shell.currentUser) &&
      (!browserOnline || (sseArmed && !notificationStore.isSseConnected) || queuedOffline > 0)
  );

  async function tryFlushOfflineQueue() {
    if (!browserOnline || !shell.isOnline) return;
    const before = offlineQueueCount();
    if (!before) {
      queuedOffline = 0;
      return;
    }
    const result = await flushOfflineQueue(async (entry) => {
      await api.updateRecord(entry.table, entry.recordId, entry.body);
      return true;
    });
    queuedOffline = result.remaining;
    if (result.flushed > 0) {
      toastStore.success(`Synced ${result.flushed} offline change${result.flushed === 1 ? "" : "s"}`);
    }
  }

  onMount(() => {
    shell.initTheme();
    queuedOffline = offlineQueueCount();
    const onOnline = () => {
      browserOnline = true;
      void tryFlushOfflineQueue();
    };
    const onOffline = () => {
      browserOnline = false;
      queuedOffline = offlineQueueCount();
    };
    window.addEventListener("online", onOnline);
    window.addEventListener("offline", onOffline);
    const arm = setTimeout(() => {
      sseArmed = true;
    }, 4000);
    return () => {
      clearTimeout(arm);
      window.removeEventListener("online", onOnline);
      window.removeEventListener("offline", onOffline);
      notificationStore.destroy();
    };
  });

  $effect(() => {
    if (shell.currentUser) {
      notificationStore.initSse();
    } else {
      notificationStore.destroy();
    }
  });

  $effect(() => {
    if (notificationStore.isSseConnected && browserOnline && shell.isOnline) {
      void tryFlushOfflineQueue();
    }
  });

  function handleKeydown(e) {
    if (e.key === "Escape" && shell.isNotificationsOpen) {
      e.preventDefault();
      e.stopPropagation();
      shell.isNotificationsOpen = false;
      return;
    }
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "b") {
      e.preventDefault();
      e.stopPropagation();
      shell.toggleSidebar();
      return;
    }
    if ((e.metaKey || e.ctrlKey || e.altKey) && e.key.toLowerCase() === "w" && shell.activeTabId) {
      e.preventDefault();
      e.stopPropagation();
      shell.closeTab(shell.activeTabId);
    }
  }

  // Dynamic breadcrumb trail matching shadcn-svelte sidebar-07
  let breadcrumbs = $derived.by(() => {
    if (!shell.activeTab) {
      return [
        { label: "Platform" },
        { label: "Overview" }
      ];
    }
    const pageId = shell.activeTab.id;
    const title = shell.activeTab.title || pageId;

    for (const obj of shell.metaObjects) {
      if (obj.object_type === "navmenu" || obj.object_type === "menu") {
        const def = obj.definition || obj;
        for (const grp of def.items || []) {
          for (const item of grp.items || []) {
            if (item.page === pageId) {
              return [
                { label: grp.label || grp.caption || grp.name || "Platform" },
                { label: title }
              ];
            }
            for (const sub of item.items || []) {
              if (sub.page === pageId) {
                return [
                  { label: item.label || item.caption || item.name },
                  { label: title }
                ];
              }
            }
          }
        }
      }
    }
    return [
      { label: "Platform" },
      { label: title }
    ];
  });
</script>

<svelte:window onkeydown={handleKeydown} />

<div class="h-screen w-screen flex overflow-hidden bg-slate-100/90 dark:bg-slate-950 text-slate-900 dark:text-slate-100 font-sans transition-colors select-none">
  {#if showConnectivityBanner}
    <div
      class="fixed top-0 inset-x-0 z-[80] flex items-center justify-center gap-2 px-3 py-1.5 text-[11px] font-medium text-white bg-rose-600 dark:bg-rose-700 shadow-sm"
      role="status"
      aria-live="polite"
    >
      <span class="size-2 rounded-full bg-white animate-pulse" aria-hidden="true"></span>
      {#if !browserOnline || !shell.isOnline}
        Disconnected — changes are queued locally until the network returns.
      {:else if queuedOffline > 0}
        Reconnecting… {queuedOffline} offline change{queuedOffline === 1 ? "" : "s"} waiting to sync.
      {:else}
        Reconnecting notification stream…
      {/if}
    </div>
  {/if}
  <!-- 1. Left Docked Enterprise Sidebar (Desktop: hidden on mobile, totally hidden when collapsed) -->
  <div
    class={cn(
      "h-full shrink-0 transition-all duration-200 ease-in-out",
      forceMobile ? "hidden" : "hidden md:flex",
      shell.isSidebarCollapsed ? "w-0 opacity-0 pointer-events-none overflow-hidden" : "w-64 opacity-100"
    )}
  >
    <SidebarNav menus={sidebarMenus || menus} />
  </div>

  <!-- 2. SHADCN SIDEBAR-08 INSET CANVAS CONTAINER -->
  <div class="flex-1 flex flex-col min-w-0 h-full p-1 sm:p-1.5 overflow-hidden relative">
    <!-- Rounded Elevated Inset Box -->
    <div class="flex-1 flex flex-col min-w-0 rounded-lg border border-slate-200/90 dark:border-slate-800/90 bg-white dark:bg-slate-900 shadow-xs overflow-hidden relative">
      
      <!-- Inset Top Command Bar (Dynamic Active Page Actions, Menus, Stepper & Controls) -->
      <TopCommandBar
        {onOpenSearch}
        {user}
      />

      <!-- Context Menubar Slot (Optional) -->
      {#if menubarSnippet && !forceMobile}
        <div class="border-b border-slate-200 dark:border-slate-800 bg-slate-50/80 dark:bg-slate-900/80 px-3 py-1 shrink-0">
          {@render menubarSnippet()}
        </div>
      {/if}

      <!-- Multi-Document Workspace Tab Bar -->
      <WorkspaceTabs />

      {#if shell.currentUser && !hasNoAssignedRoles && !hasNoAssignedCompany}
        <OnboardingChecklistBanner />
      {/if}

      <!-- Active Document Canvas Surface + FactBox Drawer -->
      <div class="flex-1 min-h-0 flex overflow-hidden relative">
        {#if hasNoAssignedRoles}
          <div class="flex-1 flex items-center justify-center p-6 bg-slate-50/80 dark:bg-slate-950/80">
            <div class="max-w-md w-full bg-white dark:bg-slate-900 border border-amber-200 dark:border-amber-900/60 rounded-2xl shadow-xl p-6 text-center space-y-4">
              <div class="size-12 rounded-full bg-amber-50 dark:bg-amber-950/50 text-amber-600 dark:text-amber-400 flex items-center justify-center mx-auto border border-amber-200 dark:border-amber-800">
                <ShieldAlert class="size-6" />
              </div>
              <h2 class="text-base font-bold text-slate-900 dark:text-slate-100">No Security Roles Assigned</h2>
              <p class="text-xs text-slate-600 dark:text-slate-400 leading-relaxed">
                Your account is authenticated, but no security roles have been assigned to your profile in the database. Access is strictly blocked until an administrator assigns appropriate permissions.
              </p>
              <div class="pt-2 flex justify-center">
                <button
                  type="button"
                  onclick={() => shell.signOut()}
                  class="px-4 py-2 text-xs font-semibold rounded-lg bg-slate-900 dark:bg-slate-100 text-white dark:text-slate-900 hover:opacity-90 transition-opacity cursor-pointer"
                >
                  Sign Out
                </button>
              </div>
            </div>
          </div>
        {:else if hasNoAssignedCompany}
          <div class="flex-1 flex items-center justify-center p-6 bg-slate-50/80 dark:bg-slate-950/80">
            <div class="max-w-md w-full bg-white dark:bg-slate-900 border border-amber-200 dark:border-amber-900/60 rounded-2xl shadow-xl p-6 text-center space-y-4">
              <div class="size-12 rounded-full bg-amber-50 dark:bg-amber-950/50 text-amber-600 dark:text-amber-400 flex items-center justify-center mx-auto border border-amber-200 dark:border-amber-800">
                <Building2 class="size-6" />
              </div>
              <h2 class="text-base font-bold text-slate-900 dark:text-slate-100">No Company Access Assigned</h2>
              <p class="text-xs text-slate-600 dark:text-slate-400 leading-relaxed">
                Your account has not been assigned to any authorized companies in the database. Access is restricted until an administrator configures your company assignments.
              </p>
              <div class="pt-2 flex justify-center">
                <button
                  type="button"
                  onclick={() => shell.signOut()}
                  class="px-4 py-2 text-xs font-semibold rounded-lg bg-slate-900 dark:bg-slate-100 text-white dark:text-slate-900 hover:opacity-90 transition-opacity cursor-pointer"
                >
                  Sign Out
                </button>
              </div>
            </div>
          </div>
        {:else}
          <main class="flex-1 overflow-y-auto flex flex-col bg-slate-50/60 dark:bg-slate-950/60 relative">
            {@render children?.()}
          </main>

          {#if !forceMobile}
            <FactBoxDrawer {factboxSnippet} />
          {/if}
        {/if}
      </div>
    </div>
  </div>

  <!-- Mobile Bottom Bar (< 768px) -->
  <MobileBottomNav
    {forceMobile}
    {onOpenSearch}
    {onOpenQuickCreate}
    onOpenTabs={() => {
      if (onOpenSearch) onOpenSearch();
      else shell.isSearchOpen = true;
    }}
  />

  <!-- Mobile Off-Canvas Navigation Drawer -->
  <DialogPrimitive.Root bind:open={shell.isMobileDrawerOpen}>
    <DialogPrimitive.Portal>
      <DialogPrimitive.Overlay class="fixed inset-0 bg-slate-950/60 backdrop-blur-xs z-50 md:hidden" />
      <DialogPrimitive.Content
        class="fixed inset-y-0 left-0 z-50 w-4/5 max-w-xs h-full bg-white dark:bg-slate-900 shadow-2xl flex flex-col focus:outline-hidden md:hidden"
      >
        <div class="p-4 border-b border-slate-200 dark:border-slate-800 flex items-center justify-between">
          <DialogPrimitive.Title class="font-bold text-sm">Navigation Modules</DialogPrimitive.Title>
          <DialogPrimitive.Close
            type="button"
            aria-label="Close navigation menu"
            class="p-1.5 rounded-lg text-slate-400 hover:text-slate-700 dark:hover:text-slate-200 cursor-pointer"
          >
            <X class="size-4" />
          </DialogPrimitive.Close>
        </div>
        <div class="flex-1 overflow-y-auto">
          <SidebarNav onNavigate={() => (shell.isMobileDrawerOpen = false)} menus={sidebarMenus || menus} />
        </div>
      </DialogPrimitive.Content>
    </DialogPrimitive.Portal>
  </DialogPrimitive.Root>

  <!-- Notifications Center Popover -->
  <DialogPrimitive.Root bind:open={shell.isNotificationsOpen}>
    <DialogPrimitive.Portal>
      <DialogPrimitive.Overlay class="fixed inset-0 bg-transparent z-50" />
      <DialogPrimitive.Content
        class="fixed top-12 right-3 sm:right-4 z-50 w-96 max-w-[calc(100vw-1.5rem)] max-h-[min(34rem,calc(100vh-4.5rem))] rounded-xl bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 shadow-2xl flex flex-col overflow-hidden focus:outline-hidden"
      >
        <div class="p-4 border-b border-slate-200 dark:border-slate-800 flex items-center justify-between">
          <div class="flex items-center gap-2">
            <DialogPrimitive.Title class="font-bold text-xs uppercase tracking-wider">Notifications Center</DialogPrimitive.Title>
            {#if notificationStore.isSseConnected}
              <span class="size-2 rounded-full bg-emerald-500" title="Connected to real-time notification stream"></span>
            {:else}
              <span class="size-2 rounded-full bg-amber-500" title="Reconnecting notification stream..."></span>
            {/if}
          </div>
          <div class="flex items-center gap-2">
            {#if notificationStore.history.length > 0}
              <button
                type="button"
                onclick={() => notificationStore.clearHistory()}
                class="text-[11px] font-medium text-[var(--bos-color-primary,#4f46e5)] hover:underline cursor-pointer"
              >
                Clear All
              </button>
            {/if}
            <DialogPrimitive.Close
              type="button"
              aria-label="Close notifications"
              class="p-1 rounded text-slate-400 hover:text-slate-700 dark:hover:text-slate-200 cursor-pointer"
            >
              <X class="size-4" />
            </DialogPrimitive.Close>
          </div>
        </div>
        <div class="flex-1 overflow-y-auto p-4 space-y-3 text-xs">
          {#if notificationStore.history.length === 0}
            <div class="py-12 text-center text-slate-400 space-y-1">
              <div class="font-semibold text-slate-600 dark:text-slate-300">No new notifications</div>
              <div class="text-[11px]">System alerts, background job updates, and validations appear here.</div>
            </div>
          {:else}
            {#each notificationStore.history as item (item.id)}
              <div
                class={cn(
                  "p-3 rounded-xl border transition-colors",
                  item.severity === "error"
                    ? "border-rose-200 dark:border-rose-900/50 bg-rose-50/50 dark:bg-rose-950/20"
                    : item.severity === "warning"
                    ? "border-amber-200 dark:border-amber-900/50 bg-amber-50/50 dark:bg-amber-950/20"
                    : item.severity === "success"
                    ? "border-emerald-200 dark:border-emerald-900/50 bg-emerald-50/50 dark:bg-emerald-950/20"
                    : "border-slate-200 dark:border-slate-800 bg-slate-50 dark:bg-slate-950/60"
                )}
              >
                <div class="flex items-center justify-between gap-2 mb-1">
                  <div class="font-bold text-slate-800 dark:text-slate-200 truncate">
                    {item.title || (item.severity.toUpperCase())}
                  </div>
                  <span
                    class={cn(
                      "px-1.5 py-0.2 rounded text-[9px] font-mono uppercase tracking-wider",
                      item.severity === "error"
                        ? "bg-rose-100 dark:bg-rose-900/50 text-rose-700 dark:text-rose-300"
                        : item.severity === "warning"
                        ? "bg-amber-100 dark:bg-amber-900/50 text-amber-700 dark:text-amber-300"
                        : item.severity === "success"
                        ? "bg-emerald-100 dark:bg-emerald-900/50 text-emerald-700 dark:text-emerald-300"
                        : "bg-indigo-100 dark:bg-indigo-900/50 text-indigo-700 dark:text-indigo-300"
                    )}
                  >
                    {item.target || item.severity}
                  </span>
                </div>
                {#if item.message}
                  <div class="text-slate-600 dark:text-slate-400 leading-relaxed break-words">{item.message}</div>
                {/if}
                <div class="text-[10px] text-slate-400 font-mono mt-2 flex items-center justify-between">
                  <span>{new Date(item.timestamp).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' })}</span>
                </div>
              </div>
            {/each}
          {/if}
        </div>
      </DialogPrimitive.Content>
    </DialogPrimitive.Portal>
  </DialogPrimitive.Root>
</div>
