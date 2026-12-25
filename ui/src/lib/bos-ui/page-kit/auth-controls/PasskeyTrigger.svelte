<script>
  import { KeyRound, Loader2 } from "lucide-svelte";
  import { performPasskeyAssertion } from "./webauthn.js";

  let { p = null, c = null } = $props();

  let busy = $state(false);
  let supported = $derived(typeof window !== "undefined" && Boolean(window.PublicKeyCredential));
  let label = $derived(c?.caption || "Sign in with a Passkey");
  let hiddenBySso = $derived(!p?.design && Boolean(p?.vars?.ssoEnforced));
  let isRecommended = $derived(!p?.design && p?.vars?.recommendedAuth === "passkey");

  async function triggerPasskey() {
    if (p?.design || !supported || busy) return;
    busy = true;
    if (p) p.error = "";
    try {
      const targetUser = p?.vars?.identifier || p?.vars?.username || "";
      const data = await performPasskeyAssertion({ username: targetUser });
      window.dispatchEvent(new CustomEvent("bos:auth-complete", { detail: data }));
    } catch (err) {
      if (err?.name !== "NotAllowedError" && err?.name !== "AbortError") {
        if (p) p.error = err?.message || "Passkey sign-in failed.";
      }
    } finally {
      busy = false;
    }
  }
</script>

{#if !hiddenBySso}
  <div class="w-full py-1">
    <button
      type="button"
      disabled={!supported || busy}
      onclick={triggerPasskey}
      aria-label={label}
      class={"w-full h-10 px-4 rounded-lg border text-xs font-medium inline-flex items-center justify-center gap-2 transition-colors disabled:opacity-50 cursor-pointer " + (isRecommended
        ? "border-indigo-500 bg-indigo-50/60 dark:bg-indigo-950/40 text-indigo-900 dark:text-indigo-100 hover:bg-indigo-100/60 dark:hover:bg-indigo-900/40"
        : "border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 hover:bg-slate-50 dark:hover:bg-slate-800 text-slate-700 dark:text-slate-200")}
    >
      {#if busy}
        <Loader2 class="size-4 animate-spin text-indigo-600 dark:text-indigo-400" />
        <span>Verifying Passkey...</span>
      {:else}
        <KeyRound class="size-4 text-indigo-600 dark:text-indigo-400 shrink-0" />
        <span>{label}</span>
        {#if isRecommended}
          <span class="ml-auto px-1.5 py-0.5 rounded bg-indigo-600 text-white text-[10px] font-semibold">Recommended</span>
        {/if}
      {/if}
    </button>
  </div>
{/if}
