<script>
  /**
   * Module import / export dialog.
   * Export downloads PackageBundleIR JSON from GET /api/packages/{id}/export.
   * Import installs a JSON bundle via POST /api/packages/install, then refreshes the catalog.
   */
  import { Upload, Download, Package, AlertTriangle } from "lucide-svelte";
  import { Dialog, Button, Select, Checkbox } from "$lib/bos-ui/index.js";
  import { toastStore } from "$lib/bos-ui/toast/index.js";
  import { studioStore } from "./stores/studioStore.svelte.js";

  let busy = $state(false);
  let allowDestructive = $state(false);
  let selectedPackageId = $state("");
  let parsedBundle = $state(null);
  let parseError = $state("");
  let fileInputEl = $state(null);

  let isOpen = $derived(studioStore.isModuleTransferOpen);
  let mode = $derived(studioStore.moduleTransferMode);
  let packages = $derived(studioStore.packages || []);
  let packageOptions = $derived(
    packages.map((pkg) => {
      const id = pkg.package_id || pkg.id;
      return { id, name: `${id} · v${pkg.version || "—"}` };
    })
  );

  $effect(() => {
    if (isOpen) {
      selectedPackageId =
        studioStore.moduleTransferPackageId ||
        packages[0]?.package_id ||
        packages[0]?.id ||
        "bos.core";
      parsedBundle = null;
      parseError = "";
      allowDestructive = false;
    }
  });

  function close() {
    studioStore.closeModuleTransfer();
  }

  function normalizeBundle(raw) {
    if (!raw || typeof raw !== "object") throw new Error("File must contain a JSON object");
    // Accept either raw PackageBundleIR or a thin wrapper { format, bundle }
    const bundle = raw.manifest ? raw : raw.bundle;
    if (!bundle?.manifest?.package_id) {
      throw new Error("Invalid module file: missing manifest.package_id");
    }
    if (!Array.isArray(bundle.objects)) {
      throw new Error("Invalid module file: objects must be an array");
    }
    return {
      manifest: {
        package_id: String(bundle.manifest.package_id),
        name: String(bundle.manifest.name || bundle.manifest.package_id),
        version: String(bundle.manifest.version || "1.0.0"),
        publisher: String(bundle.manifest.publisher || "Unknown"),
        dependencies: Array.isArray(bundle.manifest.dependencies) ? bundle.manifest.dependencies : [],
        optional_features: Array.isArray(bundle.manifest.optional_features)
          ? bundle.manifest.optional_features
          : []
      },
      objects: bundle.objects,
      checksum: String(bundle.checksum || "")
    };
  }

  async function onFilePicked(e) {
    const file = e.target?.files?.[0];
    e.target.value = "";
    parsedBundle = null;
    parseError = "";
    if (!file) return;
    try {
      const text = await file.text();
      parsedBundle = normalizeBundle(JSON.parse(text));
    } catch (err) {
      parseError = err?.message || String(err);
    }
  }

  async function handleExport() {
    if (!selectedPackageId) return;
    busy = true;
    try {
      const { filename, bundle } = await studioStore.exportModule(selectedPackageId);
      toastStore.add({
        kind: "success",
        title: "Module Exported",
        message: `Downloaded ${filename} (${bundle.objects?.length ?? 0} object(s)).`
      });
      close();
    } catch (err) {
      toastStore.add({
        kind: "error",
        title: "Export Failed",
        message: err?.message || String(err)
      });
    } finally {
      busy = false;
    }
  }

  async function handleImport() {
    if (!parsedBundle) return;
    busy = true;
    try {
      const result = await studioStore.importModule(parsedBundle, { allowDestructive });
      toastStore.add({
        kind: "success",
        title: "Module Imported",
        message:
          result?.message ||
          `Installed ${parsedBundle.manifest.package_id} v${parsedBundle.manifest.version}. Catalog refreshed.`
      });
      close();
    } catch (err) {
      const blocked = err?.status === 409;
      toastStore.add({
        kind: blocked ? "warning" : "error",
        title: blocked ? "Install Blocked" : "Import Failed",
        message: blocked
          ? `${err.message} Enable “Allow destructive schema changes” only if you accept data loss, then retry.`
          : err?.message || String(err)
      });
    } finally {
      busy = false;
    }
  }
</script>

{#if isOpen}
  <Dialog
    open={isOpen}
    onclose={close}
    title={mode === "export" ? "Export Module" : "Import Module"}
    description={mode === "export"
      ? "Download a portable JSON bundle of the selected module and its meta-objects."
      : "Install a previously exported module bundle (.bos-module.json) into this database."}
    size="md"
  >
    {#snippet children()}
      <input
        bind:this={fileInputEl}
        type="file"
        accept=".json,.bos-module.json,application/json"
        class="hidden"
        onchange={onFilePicked}
      />

      {#if mode === "export"}
        <div class="space-y-3">
          <div class="space-y-1.5">
            <label class="text-[11px] font-semibold uppercase tracking-wider text-slate-500" for="mod-export-id">
              Module
            </label>
            <Select
              bind:value={selectedPackageId}
              options={packageOptions}
            />
          </div>
          <div class="flex items-start gap-2 p-3 rounded-lg border border-slate-200 dark:border-slate-800 bg-slate-50 dark:bg-slate-950/40 text-xs text-slate-600 dark:text-slate-300">
            <Package class="size-4 shrink-0 text-indigo-500 mt-0.5" />
            <p>
              Exports a <code class="font-mono text-[11px]">PackageBundleIR</code> JSON file you can
              re-import on another BOS node. Binary <code class="font-mono text-[11px]">.bospkg</code>
              archives remain a CLI concern (<code class="font-mono text-[11px]">bosc package build</code>).
            </p>
          </div>
        </div>
      {:else}
        <div class="space-y-3">
          <button
            type="button"
            class="w-full flex flex-col items-center justify-center gap-2 px-4 py-8 rounded-xl border border-dashed border-slate-300 dark:border-slate-700 hover:border-indigo-400 hover:bg-indigo-50/40 dark:hover:bg-indigo-950/20 transition-colors cursor-pointer"
            onclick={() => fileInputEl?.click()}
          >
            <Upload class="size-6 text-indigo-500" />
            <span class="text-sm font-semibold text-slate-800 dark:text-slate-100">Choose module JSON file</span>
            <span class="text-[11px] text-slate-500">Accepts exported .bos-module.json / PackageBundleIR</span>
          </button>

          {#if parseError}
            <div class="flex items-start gap-2 p-2.5 rounded-lg border border-rose-200 bg-rose-50 dark:border-rose-900 dark:bg-rose-950/40 text-xs text-rose-700 dark:text-rose-300">
              <AlertTriangle class="size-3.5 shrink-0 mt-0.5" />
              <span>{parseError}</span>
            </div>
          {/if}

          {#if parsedBundle}
            <div class="p-3 rounded-lg border border-emerald-200 dark:border-emerald-900 bg-emerald-50/70 dark:bg-emerald-950/30 space-y-1">
              <div class="text-xs font-bold font-mono text-emerald-800 dark:text-emerald-200">
                {parsedBundle.manifest.package_id}
                <span class="font-normal text-emerald-700/80 dark:text-emerald-300/80">
                  v{parsedBundle.manifest.version}
                </span>
              </div>
              <div class="text-[11px] text-emerald-800/80 dark:text-emerald-300/80">
                {parsedBundle.manifest.name} · {parsedBundle.objects.length} object(s) ·
                {parsedBundle.manifest.publisher}
              </div>
            </div>
          {/if}

          <div class="flex items-start gap-2 text-xs text-slate-600 dark:text-slate-300">
            <Checkbox bind:checked={allowDestructive} />
            <div class="space-y-0.5">
              <span class="font-medium text-slate-800 dark:text-slate-200">Allow destructive schema changes</span>
              <span class="block text-[10px] text-slate-400">
                Required only when install would drop or truncate data (HTTP 409).
              </span>
            </div>
          </div>
        </div>
      {/if}
    {/snippet}

    {#snippet footer()}
      <div class="flex items-center justify-end gap-2 w-full">
        <Button variant="ghost" size="sm" onclick={close} disabled={busy}>Cancel</Button>
        {#if mode === "export"}
          <Button size="sm" icon={Download} loading={busy} disabled={!selectedPackageId} onclick={handleExport}>
            Export Module
          </Button>
        {:else}
          <Button size="sm" icon={Upload} loading={busy} disabled={!parsedBundle} onclick={handleImport}>
            Install Module
          </Button>
        {/if}
      </div>
    {/snippet}
  </Dialog>
{/if}
