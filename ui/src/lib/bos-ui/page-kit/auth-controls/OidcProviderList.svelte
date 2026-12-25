<script>
  import { onMount } from "svelte";
  import { Globe, ShieldCheck, ArrowRight } from "lucide-svelte";
  import { discoverAccount } from "./hrd.svelte.js";

  let { p = null, c = null } = $props();

  let providers = $state([]);
  let loading = $state(true);
  let matchedSso = $state(null);
  let ssoEnforced = $state(false);

  onMount(async () => {
    if (p?.design) {
      loading = false;
      return;
    }
    try {
      const res = await fetch("/api/auth/config");
      if (res.ok) {
        const cfg = await res.json();
        providers = Array.isArray(cfg?.oidcProviders) ? cfg.oidcProviders : [];
      }
    } catch {
      providers = [];
    } finally {
      loading = false;
    }
  });

  function applyDiscoveryVars(res) {
    matchedSso = res?.ssoProvider || null;
    ssoEnforced = Boolean(res?.ssoEnforced);
    if (!p?.vars) return;
    p.vars.ssoEnforced = ssoEnforced;
    p.vars.recommendedAuth = res?.recommendedMethod || "";
    p.vars.ssoProviderId = res?.ssoProvider?.providerId || "";
    p.vars.ssoProviderName = res?.ssoProvider?.name || "";
  }

  $effect(() => {
    if (p?.design) return;
    const ident = String(p?.vars?.identifier || p?.vars?.username || "").trim();
    if (ident.length < 3) {
      applyDiscoveryVars(null);
      return;
    }
    const ac = new AbortController();
    const timer = setTimeout(async () => {
      try {
        const res = await discoverAccount(ident, { signal: ac.signal });
        if (!ac.signal.aborted) applyDiscoveryVars(res);
      } catch {}
    }, 350);
    return () => {
      clearTimeout(timer);
      ac.abort();
    };
  });

  function resetIdentifier() {
    if (p?.vars) {
      p.vars.identifier = "";
      p.vars.password = "";
    }
    applyDiscoveryVars(null);
  }

  function launchOidc(providerId) {
    if (p?.design) return;
    const hint = encodeURIComponent(String(p?.vars?.identifier || p?.vars?.username || "").trim());
    const qs = hint ? `?login_hint=${hint}` : "";
    window.location.href = `/api/auth/oidc/${encodeURIComponent(providerId)}/authorize${qs}`;
  }
</script>

{#if p?.design}
  <div class="w-full py-2 px-3 rounded-lg border border-dashed border-slate-300 dark:border-slate-700 text-[11px] text-slate-500 dark:text-slate-400 flex items-center justify-center gap-2">
    <ShieldCheck class="size-4 text-indigo-500" />
    <span>Configured OIDC / Single Sign-On Providers (Dynamic Runtime List)</span>
  </div>
{:else if !loading && (providers.length > 0 || (ssoEnforced && matchedSso))}
  <div class="w-full space-y-2 py-1">
    {#if ssoEnforced && matchedSso}
      <div class="p-3 rounded-xl bg-indigo-50/70 dark:bg-indigo-950/40 border border-indigo-200 dark:border-indigo-800 space-y-2.5">
        <div class="flex items-start gap-2 text-xs text-indigo-900 dark:text-indigo-200">
          <ShieldCheck class="size-4 text-indigo-600 dark:text-indigo-400 shrink-0 mt-0.5" />
          <span>Your organization requires signing in with <strong>{matchedSso.name}</strong>.</span>
        </div>
        <button
          type="button"
          onclick={() => launchOidc(matchedSso.providerId || matchedSso.id)}
          class="w-full h-10 px-4 rounded-lg bg-[var(--bos-color-primary,#4f46e5)] hover:brightness-95 text-white text-xs font-semibold inline-flex items-center justify-center gap-2 shadow-xs transition-all cursor-pointer"
        >
          <Globe class="size-4" />
          <span>Continue with {matchedSso.name}</span>
          <ArrowRight class="size-4" />
        </button>
        <button
          type="button"
          onclick={resetIdentifier}
          class="w-full text-center text-[11px] text-slate-600 dark:text-slate-400 hover:underline cursor-pointer"
        >
          Use a different email
        </button>
      </div>
    {:else if providers.length > 0}
      <div class="flex flex-col gap-2">
        {#each providers as prov}
          {@const isRecommended = matchedSso && (matchedSso.providerId || matchedSso.id) === (prov.providerId || prov.id)}
          <button
            type="button"
            onclick={() => launchOidc(prov.providerId || prov.id)}
            class={"w-full h-10 px-4 rounded-lg border text-xs font-medium inline-flex items-center justify-center gap-2 transition-colors cursor-pointer " + (isRecommended
              ? "border-indigo-500 bg-indigo-50/60 dark:bg-indigo-950/40 text-indigo-900 dark:text-indigo-100 hover:bg-indigo-100/60 dark:hover:bg-indigo-900/40"
              : "border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 hover:bg-slate-50 dark:hover:bg-slate-800 text-slate-700 dark:text-slate-200")}
          >
            <Globe class="size-4 text-indigo-600 dark:text-indigo-400 shrink-0" />
            <span>Continue with {prov.name}</span>
            {#if isRecommended}
              <span class="ml-auto px-1.5 py-0.5 rounded bg-indigo-600 text-white text-[10px] font-semibold">Recommended</span>
            {/if}
          </button>
        {/each}
      </div>
    {/if}
  </div>
{/if}
