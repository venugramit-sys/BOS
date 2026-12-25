<script>
  /**
   * Mounts one compiled page by name: manifest → dynamic import → `<Page {ctx} />`.
   * Dialog-type pages (and `openPage(..., { modal: true })`) open in a modal stack owned by the host;
   * other pages go to `openPage` of the embedding shell (a new workspace tab).
   */
  import { Dialog } from "$lib/bos-ui/dialog/index.js";
  import PageSkeleton from "./PageSkeleton.svelte";
  import { Banner } from "$lib/bos-ui/banner/index.js";
  import { Button } from "$lib/bos-ui/button/index.js";
  import { RotateCcw, ShieldAlert } from "lucide-svelte";
  import { loadPageComponent, pageManifest } from "./loader.svelte.js";
  import { shell } from "$lib/bos-ui/shell/shellStore.svelte.js";
  import { canAccessPage } from "$lib/services/routeGuard.js";
  import Self from "./PageHost.svelte";

  /**
   * @type {{
   *   page: string,
   *   params?: { recordId?: string, mode?: string, filters?: Record<string, any> },
   *   openPage?: (name: string, params: any) => void,
   *   closePage?: (result?: any) => void,
   *   navigate?: (url: string) => void,
   *   onRecordChange?: (id: string) => void,
   *   onActionComplete?: (actionName: string, res: any, p: any) => void,
   *   onActionError?: (actionName: string, err: any, p: any) => void,
   *   onHostError?: (err: string | null) => void,
   *   design?: boolean,
   *   embedded?: boolean,
   *   modal?: boolean,
   * }}
   */
  let {
    page,
    params = {},
    openPage = undefined,
    openReport = undefined,
    closePage = undefined,
    navigate = undefined,
    onRecordChange = undefined,
    onActionComplete = undefined,
    onActionError = undefined,
    onHostError = undefined,
    design = false,
    embedded = false,
    modal = false,
    onDirtyChange = undefined,
    onRegisterPage = undefined,
    onUnregisterPage = undefined
  } = $props();

  const DIALOG_TYPES = new Set(["StandardDialog", "ConfirmationDialog", "NavigatePage"]);

  let Component = $state(null);
  let error = $state("");
  let accessDenied = $state(false);
  let accessDeniedMessage = $state("");
  let modals = $state([]);
  let reloadKey = $state(0);

  $effect(() => {
    const name = page;
    pageManifest.version; // re-import after a republish
    reloadKey; // explicit retry trigger
    let alive = true;
    error = "";
    accessDenied = false;
    accessDeniedMessage = "";

    // 0. Immediate Centralized Route Guard
    const auth = canAccessPage(name, shell.currentUser);
    if (!auth.allowed) {
      if (alive) {
        accessDenied = true;
        accessDeniedMessage = auth.reason || `Access Denied: You do not possess the required privileges to view page "${name}".`;
        Component = null;
        onHostError?.(accessDeniedMessage);
      }
      return () => { alive = false; };
    }

    // 1. Dev Studio / Studio Page Security Gate
    const isStudioTarget = name.toLowerCase().includes("studio");
    if (isStudioTarget) {
      const isSuper = shell.currentUser?.role === "SUPER" || shell.currentUser?.roles?.includes("SUPER");
      if (!isSuper) {
        if (alive) {
          accessDenied = true;
          accessDeniedMessage = `Developer Studio is strictly restricted to Super Administrators (SUPER). Your role does not possess developer platform entitlements.`;
          Component = null;
          onHostError?.(accessDeniedMessage);
        }
        return () => { alive = false; };
      }
    }

    // 2. Deep Page-Level Permission Gate
    const entry = pageManifest.entry(name);
    const targetEntity = entry?.source_table || entry?.table;
    const isSuper = shell.currentUser?.role === "SUPER" || shell.currentUser?.roles?.includes("SUPER");

    const proceedWithLoad = () => {
      const ready = entry?.page_type === "RoleCenter"
        ? import("./api.js").then((api) => api.loadRoleCenterParts(name)).catch(() => null)
        : Promise.resolve();
      ready.then(() => loadPageComponent(name))
        .then(({ component }) => {
          if (alive) {
            Component = component;
            onHostError?.(null);
          }
        })
        .catch((e) => {
          if (alive) {
            Component = null;
            error = e?.message ?? String(e);
            onHostError?.(error);
          }
        });
    };

    if (isSuper || !targetEntity) {
      proceedWithLoad();
    } else {
      // Check user permissions against targetEntity
      shell.checkPermission(targetEntity, "read")
        .then((allowed) => {
          if (!alive) return;
          if (!allowed) {
            accessDenied = true;
            accessDeniedMessage = `Access Denied: You do not have Read (R) permission for entity "${targetEntity}" required to view page "${name}".`;
            Component = null;
            onHostError?.(accessDeniedMessage);
          } else {
            proceedWithLoad();
          }
        })
        .catch(() => {
          if (!alive) return;
          accessDenied = true;
          accessDeniedMessage = `Access Denied: Failed to verify security entitlement for page "${name}".`;
          Component = null;
          onHostError?.(accessDeniedMessage);
        });
    }

    return () => {
      alive = false;
    };
  });

  function open(name, opts = {}) {
    const entry = pageManifest.entry(name);
    const pageType = entry?.page_type;
    const isWide = opts.size === "xl" || opts.size === "2xl" || opts.size === "full" ||
                   opts.wide ||
                   pageType === "NavigatePage" || pageType === "Document" || pageType === "Worksheet" ||
                   entry?.controls?.some(c => c.kind === "split" || c.kind === "grid") ||
                   (entry?.controls?.filter(c => c.kind === "card").length ?? 0) > 1;
    const modalSize = opts.size || (isWide ? "xl" : "lg");
    if (opts.modal || (entry && DIALOG_TYPES.has(pageType)) || !openPage) {
      modals = [...modals, {
        key: `${name}-${Date.now()}`,
        page: entry?.name ?? name,
        caption: entry?.caption ?? name,
        params: opts,
        size: modalSize
      }];
    } else {
      openPage(entry?.name ?? name, opts);
    }
  }

  function closeModal(key) {
    modals = modals.filter((m) => m.key !== key);
  }

  const ctx = $derived({
    page,
    recordId: params.recordId ?? null,
    mode: params.mode ?? null,
    filters: params.filters ?? {},
    variables: params.variables ?? {},
    design,
    embedded,
    modal,
    openPage: open,
    openReport,
    closePage,
    navigate,
    onRecordChange,
    onActionComplete,
    onActionError,
    onDirtyChange,
    onRegisterPage,
    onUnregisterPage
  });
</script>

{#if accessDenied}
  <div class="flex items-center justify-center p-8 select-none">
    <div class="w-full max-w-lg p-6 rounded-2xl border border-red-200 dark:border-red-900/60 bg-red-50/50 dark:bg-red-950/20 shadow-lg text-left space-y-4">
      <div class="flex items-start gap-3.5">
        <div class="size-10 rounded-xl bg-red-100 dark:bg-red-900/50 text-red-600 dark:text-red-400 flex items-center justify-center shrink-0 shadow-2xs">
          <ShieldAlert class="size-5" />
        </div>
        <div class="space-y-1 flex-1 min-w-0">
          <div class="flex items-center gap-2">
            <h3 class="text-sm font-bold text-red-900 dark:text-red-200">
              403 · Access Denied
            </h3>
            <span class="px-1.5 py-0.5 rounded text-[10px] font-mono font-semibold bg-red-200/60 dark:bg-red-900/60 text-red-800 dark:text-red-300">
              SECURITY GATE
            </span>
          </div>
          <p class="text-xs text-red-700 dark:text-red-300 leading-relaxed break-words">
            {accessDeniedMessage}
          </p>
        </div>
      </div>
      <div class="pt-2 border-t border-red-200/60 dark:border-red-900/40 flex items-center justify-between">
        <span class="text-[11px] text-red-600/80 dark:text-red-400/80">
          Page access restricted by active security policy.
        </span>
        {#if closePage}
          <Button size="sm" variant="secondary" onclick={() => closePage()}>
            Close Document
          </Button>
        {/if}
      </div>
    </div>
  </div>
{:else if error}
  <div class="flex items-center justify-center p-8">
    <div class="w-full max-w-lg">
      <Banner tone="danger" title="This page cannot be opened">
        <p class="text-xs break-all">{error}</p>
        <div class="mt-3 flex items-center gap-2">
          <Button
            size="sm"
            variant="secondary"
            onclick={() => {
              error = "";
              pageManifest.refresh();
              reloadKey += 1;
            }}
          >
            <RotateCcw class="size-3.5 mr-1.5" />
            Retry
          </Button>
        </div>
      </Banner>
    </div>
  </div>
{:else if Component}
  <Component {ctx} />
{:else}
  <PageSkeleton variant="card" label="Loading page" />
{/if}

{#each modals as m (m.key)}
  <Dialog open title={m.caption} size={m.size || "lg"} onClose={() => closeModal(m.key)}>
    <Self page={m.page} params={m.params} modal {navigate} closePage={() => closeModal(m.key)} openPage={(name, opts) => open(name, opts)} />
  </Dialog>
{/each}
