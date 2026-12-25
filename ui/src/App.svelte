<script>
  import { onMount, untrack } from "svelte";
  import { AppShell, UserProfilePage, SignIn, PageSurface, EnvironmentDialog, DatabaseManagerDialog, InitialSetupWizard, shell } from "$lib/bos-ui/shell/index.js";
  import ReportViewer from "$lib/components/reports/ReportViewer.svelte";
  import { AlertModal } from "$lib/components/notifications/index.js";
  import { MenuHelpers } from "$lib/bos-ui/menu/index.js";
  import { cn } from "$lib/utils.js";
  import {
    Search,
    Layers,
    Table,
    ShieldAlert,
    ArrowRight,
    Layout,
  } from "lucide-svelte";
  import { CommandPalette, Kbd, ToastViewport, AskDialogHost, pageManifest } from "$lib/bos-ui/index.js";
  import { isSuperUser as checkSuperUser, canAccessPage, filterAuthorizedPages } from "$lib/services/routeGuard.js";

  // URL Path State for Superuser Dev-Studio vs Business User Workspace
  let currentPath = $state(
    typeof window !== "undefined"
      ? (window.location.pathname.replace(/\/$/, "") || "/")
      : "/"
  );
  let currentHash = $state(
    typeof window !== "undefined" ? window.location.hash : ""
  );

  let setupToken = $state("");
  let claimToken = $state("");
  let setupStatus = $state(null);
  let setupLoading = $state(true);

  let forceCurrentPassword = $state("");
  let forceNewPassword = $state("");
  let forceConfirmPassword = $state("");
  let forcePwdBusy = $state(false);
  let forcePwdError = $state("");

  let isSuperUser = $derived(checkSuperUser(shell.currentUser));

  // Keep recently active workspace page tabs mounted in an LRU cache (instant tab switches)
  const MAX_MOUNTED_TABS = 6;
  let mountedPageTabIds = $state([]);

  $effect(() => {
    const activeId = shell.activeTabId;
    const openPageIds = new Set(
      shell.openTabs.filter((t) => t.type === "page").map((t) => t.id)
    );
    untrack(() => {
      const next = mountedPageTabIds.filter((id) => openPageIds.has(id) && id !== activeId);
      if (activeId && openPageIds.has(activeId)) {
        next.unshift(activeId);
      }
      const sliced = next.slice(0, MAX_MOUNTED_TABS);
      if (
        sliced.length !== mountedPageTabIds.length ||
        sliced.some((id, idx) => id !== mountedPageTabIds[idx])
      ) {
        mountedPageTabIds = sliced;
      }
    });
  });

  const mountedPageTabs = $derived(
    mountedPageTabIds
      .map((id) => shell.openTabs.find((t) => t.id === id))
      .filter(Boolean)
  );

  $effect(() => {
    if (isDevStudio && isSuperUser) {
      if (typeof window !== "undefined" && window.location.pathname !== "/dev-studio" && window.location.pathname !== "/dev-studio.html") {
        window.location.assign("/dev-studio");
      }
    }
  });

  let isDevStudio = $derived(
    currentPath === "/studio" ||
    currentPath.startsWith("/studio") ||
    currentPath === "/dev-studio" ||
    currentPath.startsWith("/dev-studio") ||
    currentPath.includes("dev-studio") ||
    currentHash.startsWith("#/studio") ||
    currentHash.startsWith("#/dev-studio")
  );

  let authorizedPages = $derived.by(() => {
    const seenNames = new Set();
    return filterAuthorizedPages(
      (shell.metaObjects || []).filter((o) => o.object_type === "page"),
      shell.currentUser
    ).filter((o) => {
      const name = String(o.object_name || o.name || "").trim();
      const key = name.toLowerCase();
      if (!key || seenNames.has(key)) return false;
      seenNames.add(key);
      return true;
    });
  });

  /** Role-home start-work queues (empty Workspace). */
  let roleHomeQueues = $derived(
    authorizedPages.slice(0, 8).map((o) => {
      const name = o.object_name || o.name;
      const caption = o.caption || name;
      return { name, caption, package: o.package_name || "" };
    })
  );

  let workspaceCommands = $derived.by(() => {
    if (isDevStudio || !shell.isSearchOpen) return [];
    const captionCounts = new Map();
    for (const o of authorizedPages) {
      const cap = String(o.caption || o.object_name || o.name || "").trim().toLowerCase();
      captionCounts.set(cap, (captionCounts.get(cap) || 0) + 1);
    }
    return [
      {
        heading: "Pages",
        items: authorizedPages.slice(0, 400).map((o) => {
          const name = o.object_name || o.name;
          const rawCaption = o.caption || name;
          const dupCap = (captionCounts.get(String(rawCaption).trim().toLowerCase()) || 0) > 1;
          const caption = dupCap ? `${rawCaption} (${name})` : rawCaption;
          return {
            id: `page-${name}`,
            label: caption,
            keywords: [name, rawCaption, o.package_name || "", "page"].filter(Boolean),
            icon: Layout,
            action: () => {
              shell.openPage(name, rawCaption);
              shell.isSearchOpen = false;
            },
          };
        }),
      },
      {
        heading: "Commands",
        items: [
          {
            id: "switch-env",
            label: "Switch Company / Tenant...",
            icon: Search,
            action: () => {
              shell.isSearchOpen = false;
              shell.openEnvironmentDialog();
            },
          },
          ...(isSuperUser
            ? [
                {
                  id: "open-studio",
                  label: "Open Developer Studio",
                  icon: Layers,
                  action: () => {
                    shell.isSearchOpen = false;
                    window.location.assign("/studio");
                  },
                },
              ]
            : []),
        ],
      },
    ];
  });

  function syncHashToActiveTab() {
    if (typeof window === "undefined") return;
    const active = shell.activeTab;
    const page = active?.page || (active?.type === "page" ? active?.id : null);
    if (page) {
      const recId = active.params?.recordId || active.recordId;
      const expectedHash = `#/${page}${recId && recId !== "new" ? `:${recId}` : ""}`;
      if (window.location.hash !== expectedHash) {
        window.history.replaceState(null, "", expectedHash);
        currentHash = expectedHash;
      }
      return;
    }
    if (window.location.hash && !window.location.hash.includes("studio")) {
      window.history.replaceState(null, "", window.location.pathname + window.location.search);
      currentHash = "";
    }
  }

  function resolveUrlDeepLink() {
    if (typeof window === "undefined" || !shell.currentUser) return;
    const rawHash = (window.location.hash || "").replace(/^#\/?/, "").trim();
    const searchParams = new URLSearchParams(window.location.search);
    const target = searchParams.get("page") || rawHash;
    if (target && !target.toLowerCase().includes("studio")) {
      const parts = target.split(":");
      const pageName = parts[0];
      const recordId = parts[1] || undefined;
      if (pageName && pageName !== "/") {
        const auth = canAccessPage(pageName, shell.currentUser);
        if (!auth.allowed) {
          shell.addNotification({
            title: "Access Restricted",
            message: auth.reason || `Access Denied: You do not have permission to view ${pageName}.`
          });
          syncHashToActiveTab();
          return;
        }
        shell.openPage(pageName, pageName, { recordId });
      }
    }
  }

  async function checkSetupStatus(tok = "") {
    setupLoading = true;
    try {
      const headers = {};
      if (tok) headers["x-bos-setup-token"] = tok;
      const res = await fetch("/api/setup/status", { headers });
      if (res.ok) {
        setupStatus = await res.json();
      } else {
        // Fail closed: never assume the workspace is already initialized.
        setupStatus = {
          initialized: false,
          needsSetup: true,
          statusError: `Setup status check failed (HTTP ${res.status}).`
        };
      }
    } catch (e) {
      setupStatus = {
        initialized: false,
        needsSetup: true,
        statusError: e?.message || "Setup status check failed."
      };
    } finally {
      setupLoading = false;
    }
  }

  function handleSetupComplete(data) {
    setupStatus = { ...(setupStatus || {}), initialized: true, needsSetup: false };
    setupToken = "";
    if (data?.user?.id) {
      shell.signIn(data);
      shell.refreshSystem();
      pageManifest.refresh();
    } else if (data?.session?.user?.id) {
      shell.signIn(data.session);
      shell.refreshSystem();
      pageManifest.refresh();
    }
  }

  async function handleForcedPasswordChange(e) {
    e?.preventDefault();
    forcePwdError = "";
    if (forceNewPassword.length < 10) {
      forcePwdError = "New password must be at least 10 characters long.";
      return;
    }
    if (forceNewPassword !== forceConfirmPassword) {
      forcePwdError = "New passwords do not match.";
      return;
    }
    forcePwdBusy = true;
    try {
      const res = await fetch("/api/auth/change-password", {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          ...shell.getAuthHeaders()
        },
        body: JSON.stringify({
          current_password: forceCurrentPassword || undefined,
          new_password: forceNewPassword
        })
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) {
        forcePwdError = data?.message || data?.error || "Unable to update password.";
        return;
      }
      shell.mustChangePassword = false;
      try {
        const cached = JSON.parse(sessionStorage.getItem("bos_session") || "{}");
        cached.mustChangePassword = false;
        sessionStorage.setItem("bos_session", JSON.stringify(cached));
      } catch {}
      forceCurrentPassword = "";
      forceNewPassword = "";
      forceConfirmPassword = "";
      await shell.refreshSystem();
      await pageManifest.refresh();
    } catch (err) {
      forcePwdError = err?.message || "Network error updating password.";
    } finally {
      forcePwdBusy = false;
    }
  }

  onMount(() => {
    let initialSetupTok = "";
    if (typeof window !== "undefined") {
      try {
        const params = new URLSearchParams(window.location.search);
        const sTok = params.get("setup_token");
        const cTok = params.get("claim_token");
        let mutated = false;
        if (sTok) {
          setupToken = sTok;
          initialSetupTok = sTok;
          params.delete("setup_token");
          mutated = true;
        }
        if (cTok) {
          claimToken = cTok;
          params.delete("claim_token");
          mutated = true;
        }
        if (mutated) {
          const qs = params.toString();
          const cleanUrl = `${window.location.pathname}${qs ? `?${qs}` : ""}${window.location.hash || ""}`;
          window.history.replaceState(null, "", cleanUrl);
        }
      } catch {}
    }
    void checkSetupStatus(initialSetupTok);

    const handleUrlChange = () => {
      currentPath = window.location.pathname.replace(/\/$/, "") || "/";
      currentHash = window.location.hash;
      resolveUrlDeepLink();
    };
    window.addEventListener("popstate", handleUrlChange);
    window.addEventListener("hashchange", handleUrlChange);
    resolveUrlDeepLink();
    return () => {
      window.removeEventListener("popstate", handleUrlChange);
      window.removeEventListener("hashchange", handleUrlChange);
    };
  });

  $effect(() => {
    if (shell.currentUser) {
      pageManifest.refresh().finally(() => {
        resolveUrlDeepLink();
      });
    }
  });

  $effect(() => {
    if (typeof window !== "undefined" && !isDevStudio) {
      const active = shell.activeTab;
      const page = active?.page || (active?.type === "page" ? active?.id : null);
      if (page) {
        const recId = active.params?.recordId || active.recordId;
        const expectedHash = `#/${page}${recId && recId !== "new" ? `:${recId}` : ""}`;
        if (window.location.hash !== expectedHash) {
          window.history.replaceState(null, "", expectedHash);
          currentHash = expectedHash;
        }
      } else if (shell.openTabs.length === 0 && window.location.hash && !window.location.hash.includes("studio")) {
        window.history.replaceState(null, "", "/");
        currentHash = "";
      }
    }
  });

  // Clean End-User Menubar Actions (Zero Developer Clutter on '/')
  let liveMenus = $derived([
    {
      id: "file",
      label: "File",
      items: [
        {
          id: "search",
          label: "Command Palette...",
          icon: Search,
          shortcut: "Ctrl+K",
          action: () => (shell.isSearchOpen = true)
        },
        MenuHelpers.separator(),
        {
          id: "env-selector",
          label: "Switch Company / Tenant...",
          action: () => shell.openEnvironmentDialog()
        },
        MenuHelpers.separator(),
        {
          id: "close-tab",
          label: "Close Current Tab",
          shortcut: "Ctrl+W",
          disabled: shell.openTabs.length === 0,
          action: () => {
            if (shell.activeTabId) shell.closeTab(shell.activeTabId);
          }
        }
      ]
    },
    {
      id: "view",
      label: "View",
      items: [
        {
          id: "toggle-sidebar",
          label: shell.isSidebarCollapsed ? "Expand Sidebar" : "Collapse Sidebar",
          shortcut: "Ctrl+B",
          action: () => shell.toggleSidebar()
        },
        {
          id: "toggle-theme",
          label: shell.theme === "dark" ? "Switch to Light Mode" : "Switch to Dark Mode",
          action: () => shell.toggleTheme()
        },
        ...(isSuperUser ? [
          MenuHelpers.separator(),
          {
            id: "open-dev-studio",
            label: "Open Developer Studio (/studio)",
            icon: Table,
            action: () => {
              shell.navigate("/studio");
            }
          }
        ] : [])
      ]
    },
    {
      id: "help",
      label: "Help",
      items: [
        {
          id: "refresh-sys",
          label: "Refresh System Health",
          action: () => shell.refreshSystem()
        }
      ]
    }
  ]);
</script>

<svelte:head>
  <title>
    {isDevStudio
      ? "BOS Developer Studio · Superuser Meta-Objects & Monaco IDE"
      : !shell.currentUser
      ? "Sign in · BOS"
      : shell.activeTab
      ? `${shell.activeTab.title} · BOS`
      : `${shell.companyDisplayName} · Workspace`}
  </title>
</svelte:head>

{#if setupLoading && !shell.currentUser}
  <div class="min-h-screen flex items-center justify-center bg-slate-50 dark:bg-slate-950 text-slate-500 text-xs">
    Checking workspace status...
  </div>
{:else if setupStatus?.needsSetup && !shell.currentUser}
  <InitialSetupWizard
    {setupStatus}
    initialSetupToken={setupToken}
    onComplete={handleSetupComplete}
    onGoToSignIn={() => {
      setupStatus = { ...(setupStatus || {}), needsSetup: false };
    }}
  />
{:else if !shell.currentUser}
  <SignIn initialClaimToken={claimToken} />
{:else if shell.mustChangePassword}
  <div class="min-h-screen flex items-center justify-center bg-slate-50 dark:bg-slate-950 p-4">
    <form onsubmit={handleForcedPasswordChange} class="w-full max-w-md bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 rounded-2xl shadow-xl p-6 space-y-4">
      <div class="space-y-1">
        <h1 class="text-lg font-bold text-slate-900 dark:text-slate-100">Password Change Required</h1>
        <p class="text-xs text-slate-500 dark:text-slate-400">
          Your temporary password must be replaced before accessing the workspace.
        </p>
      </div>
      {#if forcePwdError}
        <div class="p-3 rounded-lg bg-rose-50 dark:bg-rose-950/50 border border-rose-200 dark:border-rose-900 text-xs text-rose-700 dark:text-rose-300" role="alert">
          {forcePwdError}
        </div>
      {/if}
      <div class="space-y-1">
        <label for="force-new-pwd" class="block text-xs font-semibold text-slate-700 dark:text-slate-300">New Password (min 10 chars)</label>
        <input id="force-new-pwd" type="password" required minlength="10" bind:value={forceNewPassword} class="w-full h-9 px-3 rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 text-sm" />
      </div>
      <div class="space-y-1">
        <label for="force-confirm-pwd" class="block text-xs font-semibold text-slate-700 dark:text-slate-300">Confirm New Password</label>
        <input id="force-confirm-pwd" type="password" required minlength="10" bind:value={forceConfirmPassword} class="w-full h-9 px-3 rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 text-sm" />
      </div>
      <div class="flex items-center justify-between pt-2">
        <button type="button" onclick={() => shell.signOut()} class="text-xs text-slate-500 hover:underline cursor-pointer">
          Sign Out
        </button>
        <button type="submit" disabled={forcePwdBusy} class="h-9 px-4 rounded-lg bg-indigo-600 hover:bg-indigo-700 text-white text-xs font-semibold cursor-pointer disabled:opacity-50">
          {forcePwdBusy ? "Saving..." : "Update Password"}
        </button>
      </div>
    </form>
  </div>
{:else}
  {#if shell.isEmergencySession || shell.maintenanceMode}
    <div class="w-full bg-amber-500 text-amber-950 px-4 py-2 text-xs font-medium flex items-center justify-between shrink-0 shadow-sm z-50">
      <div class="flex items-center gap-2">
        <ShieldAlert class="size-4 shrink-0 text-amber-900" />
        <span>
          <strong>Emergency Super Admin Mode:</strong>
          {shell.emergencyWarning || (shell.maintenanceMode ? "Node is running in Maintenance Mode." : "Primary auth fallback active.")}
        </span>
      </div>
      {#if !isDevStudio}
        <button
          type="button"
          onclick={() => shell.navigate("/studio")}
          class="inline-flex items-center gap-1.5 px-3 py-1 rounded-md bg-amber-900 text-amber-100 hover:bg-amber-950 text-xs font-semibold cursor-pointer transition-colors shadow-xs"
        >
          <span>Open Dev Studio to Repair .BOS Scripts</span>
          <ArrowRight class="size-3.5" />
        </button>
      {/if}
    </div>
  {/if}

  {#if isDevStudio}
    <!-- DEDICATED SUPERUSER ROUTE: /dev-studio -->
    {#if isSuperUser}
      <div class="w-screen h-screen overflow-hidden flex flex-col">
        <div class="flex items-center justify-center flex-1">
            <span class="text-xs text-slate-500 animate-pulse">Redirecting to Developer Studio...</span>
          </div>
      </div>
    {:else}
      <div class="w-screen h-screen flex flex-col items-center justify-center bg-slate-50 dark:bg-slate-950 p-6 select-none">
        <div class="max-w-md w-full p-8 rounded-2xl bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 shadow-xl text-center space-y-4">
          <div class="size-14 mx-auto rounded-2xl bg-red-100 dark:bg-red-950/60 text-red-600 dark:text-red-400 flex items-center justify-center shadow-xs">
            <ShieldAlert class="size-7 stroke-[2]" />
          </div>
          <div class="space-y-1">
            <h2 class="text-lg font-bold tracking-tight text-slate-900 dark:text-slate-100">
              403 · Developer Studio Access Denied
            </h2>
            <p class="text-xs text-slate-500 dark:text-slate-400 leading-relaxed">
              BOS Developer Studio is strictly restricted to Super Administrators (<code>SUPER</code>). Your current account does not have platform-level developer privileges.
            </p>
          </div>
          <div class="pt-2 flex flex-col sm:flex-row gap-2 justify-center">
            <button
              type="button"
              onclick={() => {
                if (typeof window !== "undefined") {
                  window.location.hash = "";
                  window.history.pushState({}, "", "/");
                  currentPath = "/";
                  currentHash = "";
                }
              }}
              class="px-4 py-2 rounded-lg bg-indigo-600 text-white font-medium text-xs hover:bg-indigo-700 transition cursor-pointer shadow-xs"
            >
              Return to Workspace
            </button>
          </div>
        </div>
      </div>
    {/if}
  {:else}
    <!-- CLEAN BUSINESS USER APPLICATION: '/' -->
    <AppShell menus={liveMenus} sidebarMenus={[]}>
    <div class={cn(
      "flex-1 flex flex-col w-full",
      shell.openTabs.length > 0 && shell.activeTab
        ? "p-2 sm:p-3 w-full"
        : "p-4 sm:p-6 lg:p-8 max-w-6xl mx-auto justify-center"
    )}>
      {#if shell.openTabs.length > 0 && shell.activeTab}
        <!-- Active & Kept-Alive Open Document Views (Business Records / Profile) -->
        {#each mountedPageTabs as tab (tab.id)}
          {@const isActiveTab = tab.id === shell.activeTabId}
          <div
            class={isActiveTab ? "flex-1 flex flex-col min-h-0" : "hidden"}
            inert={!isActiveTab || undefined}
            aria-hidden={!isActiveTab ? "true" : undefined}
          >
            <PageSurface {tab} />
          </div>
        {/each}

        {#if shell.activeTab && (shell.activeTab.type === "profile" || shell.activeTab.id === "user-profile")}
          <UserProfilePage />
        {:else if shell.activeTab?.type === "report"}
          <ReportViewer
            reportName={shell.activeTab.report || shell.activeTab.name || shell.activeTab.title}
            payload={shell.activeTab.params?.payload || { filters: shell.activeTab.params?.filters, options: shell.activeTab.params?.options }}
            onClose={() => shell.closeTab(shell.activeTab.id)}
            onNavigate={(nav) => {
              const pageName = nav?.page;
              if (!pageName) return;
              const params = nav.filter ? { filter: nav.filter, text: nav.text } : { text: nav.text };
              shell.openTab({ id: `${pageName}:${Date.now()}`, title: pageName, type: "page", page: pageName, params });
            }}
          />
        {:else if shell.activeTab && shell.activeTab.type !== "page"}
          <div class="space-y-4">
            <div class="flex items-center justify-between pb-3 border-b border-slate-200 dark:border-slate-800">
              <div>
                <h2 class="text-xl font-bold tracking-tight text-slate-900 dark:text-slate-100">
                  {shell.activeTab.title}
                </h2>
                <p class="text-xs text-slate-500 dark:text-slate-400 mt-0.5 font-mono">
                  id: {shell.activeTab.id}
                </p>
              </div>
              <button
                onclick={() => shell.closeTab(shell.activeTab.id)}
                class="px-2.5 py-1 rounded-md text-xs font-medium text-slate-500 hover:bg-slate-100 dark:hover:bg-slate-800 cursor-pointer"
              >
                Close Document
              </button>
            </div>

            <div class="p-8 rounded-xl border border-dashed border-slate-200 dark:border-slate-800 text-center text-xs text-slate-400">
              Document workspace ready for real records.
            </div>
          </div>
        {/if}
      {:else}
        <!-- Role home: start-work queues (not empty marketing tile) -->
        <div class="flex flex-col py-10 px-4 space-y-6 max-w-3xl mx-auto w-full select-none">
          <div class="flex flex-col sm:flex-row sm:items-end sm:justify-between gap-3">
            <div class="space-y-1 min-w-0">
              <h1 class="text-2xl font-bold tracking-tight text-slate-900 dark:text-slate-100">
                {shell.companyDisplayName}
              </h1>
              <p class="text-xs text-slate-500">
                {#if shell.isOnline}
                  Connected to <span class="font-mono font-medium text-slate-700 dark:text-slate-300">{shell.activeDatabase}</span>
                  · {shell.runtimeStatus}
                {:else}
                  Connecting to backend runtime…
                {/if}
              </p>
            </div>
            <button
              type="button"
              class="inline-flex items-center gap-2 self-start rounded-lg border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 px-3 py-2 text-xs font-medium text-slate-700 dark:text-slate-200 hover:border-[var(--bos-color-accent,#0891b2)] cursor-pointer"
              onclick={() => (shell.isSearchOpen = true)}
            >
              <Search class="size-3.5" />
              Search pages
              <Kbd>Ctrl+K</Kbd>
            </button>
          </div>

          <div>
            <h2 class="text-[11px] font-semibold uppercase tracking-wider text-slate-500 mb-2">Start work</h2>
            {#if roleHomeQueues.length === 0}
              <p class="text-xs text-slate-400 leading-relaxed">
                No authorized pages yet. Use the left navigation when menus load, or press <Kbd>Ctrl+K</Kbd>.
              </p>
            {:else}
              <ul class="grid grid-cols-1 sm:grid-cols-2 gap-2">
                {#each roleHomeQueues as item (item.name)}
                  <li>
                    <button
                      type="button"
                      class="w-full text-left rounded-lg border border-slate-200 dark:border-slate-800 bg-slate-50/80 dark:bg-slate-950/50 px-3 py-2.5 hover:border-[var(--bos-color-accent,#0891b2)] hover:bg-white dark:hover:bg-slate-900 transition-colors cursor-pointer"
                      onclick={() => shell.openPage(item.name, item.caption)}
                    >
                      <div class="text-sm font-medium text-slate-900 dark:text-slate-100 truncate">{item.caption}</div>
                      <div class="text-[10px] font-mono text-slate-400 truncate mt-0.5">{item.name}{item.package ? ` · ${item.package}` : ""}</div>
                    </button>
                  </li>
                {/each}
              </ul>
            {/if}
          </div>
        </div>
      {/if}
    </div>
  </AppShell>
  {/if}
{/if}

<!-- Global toasts: single bos-ui viewport (Milestone 8 UX3). SSE history stays in notificationStore. -->
<div class="fixed bottom-4 right-4 z-[70] flex w-full max-w-sm flex-col items-end gap-2.5 pointer-events-none px-3 sm:px-0">
  <ToastViewport embedded />
</div>
<AskDialogHost />
<AlertModal />
<EnvironmentDialog />
<DatabaseManagerDialog />
{#if !isDevStudio}
  <CommandPalette
    bind:open={shell.isSearchOpen}
    groups={workspaceCommands}
    recentKey="bos.workspace.recent"
    placeholder="Search pages and commands..."
  />
{/if}

