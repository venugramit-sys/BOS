<script>
  /**
   * Outer frame of every compiled page: header (caption, record caption, status), action bar,
   * error / concurrency banners, body (content + FactBoxes), dialog footers and the confirm prompt.
   */
  import { onMount } from "svelte";
  import { Banner } from "$lib/bos-ui/banner/index.js";
  import { Button } from "$lib/bos-ui/button/index.js";
  import { Dialog } from "$lib/bos-ui/dialog/index.js";
  import { AskDialog } from "$lib/bos-ui/alert-dialog/index.js";
  import { Spinner } from "$lib/bos-ui/spinner/index.js";
  import { themeStore } from "$lib/bos-ui/theme/index.js";
  import { ChevronLeft, ChevronRight } from "lucide-svelte";
  import Icon from "./Icon.svelte";
  import ActionBar from "./ActionBar.svelte";
  import { styleVars } from "./style.js";
  import { focusFirstEditable, focusFieldError, handleEnterpriseFormKeyDown } from "./focus.js";

  let { p, actions = [], children } = $props();
  const density = $derived(themeStore.density || "md");
  let conflictDismissed = $state(false);
  $effect(() => {
    if (p.conflict) conflictDismissed = false;
  });
  const conflictOpen = $derived(Boolean(p.conflict) && !conflictDismissed);
  const conflictKeys = $derived(
    typeof p.conflict === "object" && Array.isArray(p.conflict?.keys) ? p.conflict.keys : []
  );
  const conflictYours = $derived(
    typeof p.conflict === "object" && p.conflict?.yours ? p.conflict.yours : {}
  );
  const conflictServer = $derived(
    typeof p.conflict === "object" && p.conflict?.server ? p.conflict.server : null
  );

  function fmtConflictVal(v) {
    if (v == null || v === "") return "—";
    if (typeof v === "object") {
      try {
        return JSON.stringify(v);
      } catch {
        return String(v);
      }
    }
    return String(v);
  }

  let frameEl = $state(null);

  const DIALOGS = new Set(["StandardDialog", "ConfirmationDialog", "NavigatePage"]);
  const dialog = $derived(DIALOGS.has(p.meta.page_type));
  const byName = $derived(new Map(actions.map((a) => [a.name.toLowerCase(), a])));
  const targetOf = (a) => (a.target ? (byName.get(a.target.toLowerCase()) ?? a) : a);

  const footer = $derived(actions.filter((a) => a.in_footer_bar && p.actionVisible(targetOf(a))));
  const mainFooter = $derived(
    footer.filter(
      (a) =>
        a.primary ||
        (!a.promoted &&
          a.properties?.fullWidth !== "true" &&
          a.name !== "SignInWithPasskey")
    )
  );
  const secondaryFooter = $derived(footer.filter((a) => !mainFooter.includes(a)));
  const lastStep = $derived(p.meta.page_type !== "NavigatePage" || p.stepCount === 0 || p.step >= p.stepCount - 1);
  const pageStyle = $derived(styleVars(p.meta.style));
  const pageThemeClass = $derived((p.meta.style?.theme || p.meta.properties?.theme) ? `bos-theme-${p.meta.style?.theme || p.meta.properties?.theme}` : "");
  const isWorkspacePage = $derived(
    Boolean(p.ctx?.onRegisterPage) && !dialog && !p.embedded
  );
  const status = $derived(dialog ? "" : p.mode === "create" ? "New" : p.dirty ? "Unsaved changes" : "");
  const showHeader = $derived(
    !isWorkspacePage &&
    !p.isList &&
    (!p.embedded || p.meta.properties?.showHeader === "true") &&
    p.meta.properties?.showHeader !== "false" &&
    p.meta.properties?.show_header !== "false"
  );
  const showActionBar = $derived(
    !isWorkspacePage &&
    !dialog &&
    p.meta.properties?.showActionBar !== "false" &&
    p.meta.properties?.show_action_bar !== "false"
  );
  // `showFooter = false` means the layout draws its own buttons (auth cards). Skip Cancel/OK.
  const showDialogFooter = $derived(
    dialog &&
    !p.embedded &&
    p.meta.properties?.showFooter !== "false" &&
    p.meta.properties?.show_footer !== "false"
  );

  // Register once per mount. An $effect that re-registers on every reactive read of
  // `actions` / `p.meta` caused effect_update_depth_exceeded (register ↔ unregister loop).
  // Layout `action(Name)` buttons run the page action of the same name.
  $effect(() => {
    p.boundActions = actions;
  });

  function isFrameActive() {
    return Boolean(frameEl && !frameEl.closest("[inert], .hidden"));
  }

  function resetPageScrollTop() {
    const scrollParent = frameEl?.closest?.(".overflow-y-auto, .overflow-auto, main");
    if (scrollParent && typeof scrollParent.scrollTo === "function") {
      scrollParent.scrollTo({ top: 0, behavior: "auto" });
    }
  }

  onMount(() => {
    if (p.ctx?.onRegisterPage && !p.embedded && !dialog) {
      p.ctx.onRegisterPage({
        controller: p,
        actions,
        meta: p.meta
      });
    }
    if (p.embedded && p.ctx?.onRegisterPart) p.ctx.onRegisterPart(p);
    return () => {
      if (p.ctx?.onUnregisterPage && !p.embedded && !dialog) {
        p.ctx.onUnregisterPage();
      }
      if (p.embedded && p.ctx?.onUnregisterPart) p.ctx.onUnregisterPart(p);
    };
  });

  // Focus side-effects must not re-enter when DOM focus itself changes tracked state.
  let focusedAfterLoad = false;
  $effect(() => {
    const loaded = p.loaded;
    const design = p.design;
    if (design || !loaded || !isFrameActive()) {
      focusedAfterLoad = false;
      return;
    }
    if (focusedAfterLoad) return;
    focusedAfterLoad = true;
    const active = document.activeElement;
    if (!active || !frameEl.contains(active) || active === document.body) {
      focusFirstEditable(frameEl, { preventScroll: true });
      resetPageScrollTop();
    }
  });

  let lastFocusedErrorKey = "";
  $effect(() => {
    // When field validation errors occur, auto-focus the first invalid field once per key.
    const errKeys = Object.keys(p.fieldErrors || {});
    const key = errKeys[0] || "";
    if (!key || p.design || !isFrameActive()) {
      if (!key) lastFocusedErrorKey = "";
      return;
    }
    if (key === lastFocusedErrorKey) return;
    lastFocusedErrorKey = key;
    focusFieldError(frameEl, key);
  });

  function onKey(e) {
    if (p.design || !isFrameActive()) return;
    if (e.key === "Escape" && dialog && !p.saving) {
      e.preventDefault();
      e.stopPropagation();
      p.ctx.closePage?.();
      return;
    }
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
      e.preventDefault();
      e.stopPropagation();
      p.save();
      return;
    }

    if (e.key === "PageUp" && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      e.stopPropagation();
      p.prevRecord();
      return;
    }

    if (e.key === "PageDown" && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      e.stopPropagation();
      p.nextRecord();
      return;
    }

    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "n") {
      if (p.meta?.insert_allowed && !dialog) {
        e.preventDefault();
        e.stopPropagation();
        p.newRecord();
        return;
      }
    }

    if (e.key === "F5") {
      e.preventDefault();
      e.stopPropagation();
      p.reload();
      return;
    }

    handleEnterpriseFormKeyDown(e, frameEl, {
      onPrimary: () => {
        const primaryAction = footer.find((a) => a.primary) || actions.find((a) => a.primary);
        if (primaryAction) {
          runFooter(primaryAction);
        } else if (dialog && p.meta.page_type === "StandardDialog") {
          confirmDialog();
        }
      }
    });
  }

  async function runFooter(a) {
    await p.runAction(a, actions);
  }

  async function confirmDialog() {
    const primary = footer.find((a) => a.primary) || actions.find((a) => a.primary);
    if (primary) {
      await runFooter(primary);
      return;
    }
    if (await p.save()) p.ctx.closePage?.({ result: "ok" });
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  bind:this={frameEl}
  class={["bos-page", `bos-page-${p.meta.page_type}`, p.embedded ? "is-embedded" : "", dialog ? "is-dialog" : "", pageStyle ? "bos-styled" : "", pageThemeClass].filter(Boolean).join(" ")}
  style={pageStyle}
  data-page={p.meta.name}
  data-bos-page={p.meta.name}
  data-bos-pagetype={p.meta.page_type}
  data-bos-density={density}
  role="region"
  aria-label={p.caption}
  aria-busy={p.loading}
  onkeydown={onKey}
  {...p.design ? { "data-bos-node": "page", "data-bos-kind": "page" } : {}}
>
  {#if showHeader}
    <header class="bos-page-header" {...p.design ? { "data-bos-node": "header", "data-bos-kind": "header" } : {}}>
      {#if !p.embedded && (!p.ctx.modal || p.design)}
        <div class="flex items-center justify-between gap-3 min-w-0 flex-1" {...p.design ? { "data-bos-node": "header", "data-bos-kind": "header" } : {}}>
          <div class="min-w-0">
            <h1 class="bos-page-title" style={pageStyle} {...p.design ? { "data-bos-node": "header:title", "data-bos-kind": "headline", title: "Click to select Page Title & Typography" } : {}}>
              {#if p.meta.style?.icon}
                <Icon
                  name={p.meta.style.icon}
                  class="shrink-0"
                  size={p.meta.style.iconSize ?? "md"}
                  color={p.meta.style.iconColor}
                  background={p.meta.style.iconBackground}
                  radius={p.meta.style.iconRadius}
                />
              {/if}
              <span class="truncate">{p.caption}</span>
              {#if p.dataCaption}<span class="bos-page-subtitle">{p.dataCaption}</span>{/if}
            </h1>
            {#if p.meta.instructional_text}
              <p class="bos-hint" {...p.design ? { "data-bos-node": "header:instruction", "data-bos-kind": "label", title: "Click to select Subtitle / Instructional Text" } : {}}>{p.meta.instructional_text}</p>
            {/if}
          </div>

          <div class="flex items-center gap-2 shrink-0">
            {#if p.canNavigateRecords}
              <div class="bos-record-stepper inline-flex items-center rounded-md border border-[var(--bos-color-border)] bg-[var(--bos-color-surface)] shadow-2xs select-none">
                <button
                  type="button"
                  class="p-1.5 rounded-l-md hover:bg-[var(--bos-color-surfaceMuted)] disabled:opacity-30 disabled:pointer-events-none cursor-pointer text-slate-600 dark:text-slate-300 transition-colors"
                  disabled={!p.hasPrevRecord || p.stepping}
                  onclick={() => p.prevRecord()}
                  title="Previous record (Ctrl+PageUp)"
                  aria-label="Previous record"
                >
                  <ChevronLeft class="size-3.5" />
                </button>
                <span class="text-[11px] font-medium text-slate-500 dark:text-slate-400 px-2 min-w-[3.5rem] text-center font-mono">
                  {#if p.stepping}
                    <Spinner size="xs" />
                  {:else}
                    {p.recordPositionText}
                  {/if}
                </span>
                <button
                  type="button"
                  class="p-1.5 rounded-r-md hover:bg-[var(--bos-color-surfaceMuted)] disabled:opacity-30 disabled:pointer-events-none cursor-pointer text-slate-600 dark:text-slate-300 transition-colors"
                  disabled={!p.hasNextRecord || p.stepping}
                  onclick={() => p.nextRecord()}
                  title="Next record (Ctrl+PageDown)"
                  aria-label="Next record"
                >
                  <ChevronRight class="size-3.5" />
                </button>
              </div>
            {/if}
            {#if status}<span class="bos-status">{status}</span>{/if}
          </div>
        </div>
      {/if}
      {#if showActionBar}<ActionBar {p} {actions} />{/if}
    </header>
  {/if}

  {#if p.conflict}
    <Banner tone="warning" title="This record was changed by someone else">
      <p class="text-xs">{p.conflictMessage || (typeof p.conflict === "string" ? p.conflict : p.conflict?.message)}</p>
      <div class="mt-2 flex flex-wrap gap-2">
        <Button size="sm" variant="secondary" onclick={() => p.resolveConflictUseServer?.()}>Use server version</Button>
        <Button size="sm" variant="primary" onclick={() => p.resolveConflictOverwrite?.()}>Overwrite with mine</Button>
      </div>
    </Banner>
    <Dialog
      open={conflictOpen}
      title="Concurrency conflict"
      description="Your changes vs server version — choose discard (server), overwrite (yours), or keep editing."
      size="lg"
      onClose={() => {
        conflictDismissed = true;
      }}
    >
      {#snippet body()}
        <p class="text-xs text-slate-500 dark:text-slate-400 mb-3">
          {p.conflictMessage || (typeof p.conflict === "string" ? p.conflict : p.conflict?.message)}
        </p>
        {#if conflictKeys.length === 0}
          <p class="text-xs text-slate-500">No field-level diff available. Reload or overwrite to continue.</p>
        {:else}
          <div class="grid grid-cols-1 sm:grid-cols-2 gap-3 text-xs">
            <div class="rounded-lg border border-amber-200 dark:border-amber-900/50 p-3 bg-amber-50/50 dark:bg-amber-950/20">
              <div class="font-semibold text-amber-900 dark:text-amber-200 mb-2">Your changes</div>
              <dl class="space-y-1.5">
                {#each conflictKeys as key (key)}
                  <div>
                    <dt class="text-[10px] uppercase tracking-wide text-slate-500">{key}</dt>
                    <dd class="font-mono break-all text-slate-800 dark:text-slate-200">{fmtConflictVal(conflictYours[key])}</dd>
                  </div>
                {/each}
              </dl>
            </div>
            <div class="rounded-lg border border-slate-200 dark:border-slate-700 p-3 bg-slate-50 dark:bg-slate-950/40">
              <div class="font-semibold text-slate-800 dark:text-slate-200 mb-2">Server version</div>
              {#if !conflictServer}
                <p class="text-slate-400">Loading server record…</p>
              {:else}
                <dl class="space-y-1.5">
                  {#each conflictKeys as key (key)}
                    <div>
                      <dt class="text-[10px] uppercase tracking-wide text-slate-500">{key}</dt>
                      <dd class="font-mono break-all text-slate-800 dark:text-slate-200">{fmtConflictVal(conflictServer[key])}</dd>
                    </div>
                  {/each}
                </dl>
              {/if}
            </div>
          </div>
        {/if}
      {/snippet}
      {#snippet footer()}
        <Button size="sm" variant="secondary" onclick={() => p.resolveConflictUseServer?.()}>Discard mine (use server)</Button>
        <Button size="sm" variant="primary" onclick={() => p.resolveConflictOverwrite?.()}>Overwrite server</Button>
      {/snippet}
    </Dialog>
  {:else if p.error}
    <Banner
      tone="danger"
      title={p.errorTitle || ""}
      dismissible
      onDismiss={() => { p.error = ""; p.errorTitle = ""; p.errorHint = ""; }}
    >
      <span>{p.error}</span>
    </Banner>
  {:else if p.warning}
    <Banner
      tone="warning"
      title={p.warningTitle || ""}
      dismissible
      onDismiss={() => { p.warning = ""; p.warningTitle = ""; }}
    >
      <span>{p.warning}</span>
    </Banner>
  {:else if p.info && !(isWorkspacePage && p.infoTitle === "Success")}
    <Banner
      tone="success"
      title={p.infoTitle || ""}
      dismissible
      onDismiss={() => { p.info = ""; p.infoTitle = ""; }}
    >
      <span>{p.info}</span>
    </Banner>
  {/if}

  <div class="bos-page-body">
    {#if p.loading && !p.loaded}
      <div class="flex justify-center py-12"><Spinner label="Loading page" /></div>
    {:else}
      {@render children?.()}
    {/if}
  </div>

  {#if showDialogFooter}
    <footer class="bos-page-footer">
      {#if p.meta.page_type === "StandardDialog" && footer.length === 0}
        <Button variant="secondary" onclick={() => p.ctx.closePage?.({ result: "cancel" })}>Cancel</Button>
        <Button onclick={confirmDialog} loading={p.saving}>OK</Button>
      {:else if p.meta.page_type === "ConfirmationDialog" && footer.length === 0}
        <Button variant="secondary" onclick={() => p.ctx.closePage?.({ result: "no" })}>No</Button>
        <Button onclick={() => p.ctx.closePage?.({ result: "yes" })}>Yes</Button>
      {:else}
        {#if p.ctx.closePage}
          <Button variant="secondary" onclick={() => p.ctx.closePage({ result: "cancel" })}>Cancel</Button>
        {/if}
        {#if lastStep}
          {#each mainFooter as a (a.name)}
            {@const target = targetOf(a)}
            {@const iconName = a.icon || target.icon || a.properties?.icon || target.properties?.icon}
            {@const actionTarget = target.name}
            <Button
              variant={a.primary ? "primary" : "secondary"}
              disabled={!p.design && !p.actionEnabled(target)}
              loading={p.busyAction === target.name}
              onclick={() => { if (!p.design) runFooter(a); }}
              {...p.design ? { "data-bos-node": "action:" + actionTarget, "data-bos-kind": "action" } : {}}
            >
              {#if iconName && p.busyAction !== target.name}
                <Icon name={iconName} class="mr-1.5 size-4" />
              {/if}
              <span>{a.caption}</span>
            </Button>
          {/each}
        {/if}
      {/if}
    </footer>
    {#if secondaryFooter.length > 0 && lastStep}
      <div class="bos-page-footer-secondary mt-3 pt-3 border-t border-slate-100 dark:border-slate-800 flex flex-col gap-2">
        {#each secondaryFooter as a (a.name)}
          {@const target = targetOf(a)}
          {@const iconName = a.icon || target.icon || a.properties?.icon || target.properties?.icon}
          {@const actionTarget = target.name}
          <Button
            variant="secondary"
            class="w-full justify-center h-9 rounded-lg border-slate-200 dark:border-slate-700 hover:bg-slate-50 dark:hover:bg-slate-800 text-slate-700 dark:text-slate-300 font-medium text-xs shadow-2xs"
            disabled={!p.design && !p.actionEnabled(target)}
            loading={p.busyAction === target.name}
            onclick={() => { if (!p.design) runFooter(a); }}
            {...p.design ? { "data-bos-node": "action:" + actionTarget, "data-bos-kind": "action" } : {}}
          >
            {#if iconName && p.busyAction !== target.name}
              <Icon name={iconName} class="mr-1.5 size-4 text-indigo-600 dark:text-indigo-400" />
            {/if}
            <span>{a.caption}</span>
          </Button>
        {/each}
      </div>
    {/if}
  {/if}
</div>

<AskDialog
  open={p.prompt !== null}
  title="Please Confirm"
  description={p.prompt?.question ?? ""}
  confirmLabel="Yes"
  cancelLabel="No"
  tone="warning"
  onConfirm={() => p.prompt?.resolve(true)}
  onCancel={() => p.prompt?.resolve(false)}
/>
