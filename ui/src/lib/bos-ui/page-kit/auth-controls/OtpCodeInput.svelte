<script>
  import { onMount } from "svelte";

  let {
    p = null,
    c = null,
    value = $bindable(""),
    disabled = false,
    length: propLength = 6,
    caption = "",
    onComplete = null
  } = $props();

  let length = $derived(Number(c?.properties?.length || propLength || 6));
  let labelText = $derived(c?.caption || caption || "");
  let isDisabled = $derived(Boolean(disabled || p?.design));
  let digits = $state(Array(6).fill(""));
  let inputs = $state([]);
  let lastCompleted = "";

  onMount(() => {
    if (!isDisabled) {
      inputs[0]?.focus();
    }
  });

  $effect(() => {
    const external = String(value || p?.vars?.otpCode || p?.vars?.otp || "").replace(/\D/g, "");
    const cur = digits.join("");
    if (!external && cur) {
      digits = Array(length).fill("");
      lastCompleted = "";
      return;
    }
    if (external && external !== cur) {
      const next = Array(length).fill("");
      for (let i = 0; i < Math.min(length, external.length); i++) {
        next[i] = external[i];
      }
      digits = next;
    }
  });

  function syncCode() {
    const joined = digits.slice(0, length).join("");
    value = joined;
    if (p?.vars) {
      p.vars.otpCode = joined;
    }
    if (joined.length === length && joined !== lastCompleted) {
      lastCompleted = joined;
      onComplete?.(joined);
    } else if (joined.length < length) {
      lastCompleted = "";
    }
  }

  function handleInput(idx, e) {
    const val = String(e.currentTarget.value || "").replace(/\D/g, "");
    if (!val) {
      digits[idx] = "";
      syncCode();
      return;
    }
    if (val.length > 1) {
      const chars = val.slice(0, length).split("");
      const next = Array(length).fill("");
      for (let i = 0; i < length; i++) {
        next[i] = chars[i] || "";
      }
      digits = next;
      syncCode();
      const focusIdx = Math.min(chars.length, length - 1);
      inputs[focusIdx]?.focus();
      return;
    }
    digits[idx] = val;
    syncCode();
    if (idx < length - 1) {
      inputs[idx + 1]?.focus();
    }
  }

  function handleKeydown(idx, e) {
    if (e.key === "Backspace" && !digits[idx] && idx > 0) {
      inputs[idx - 1]?.focus();
    } else if (e.key === "ArrowLeft" && idx > 0) {
      inputs[idx - 1]?.focus();
    } else if (e.key === "ArrowRight" && idx < length - 1) {
      inputs[idx + 1]?.focus();
    }
  }
</script>

<div class="w-full space-y-1.5 py-1" role="group" aria-label={labelText || "Verification Code"}>
  {#if labelText}
    <div class="text-xs font-medium text-slate-700 dark:text-slate-300">{labelText}</div>
  {/if}
  <div class="flex items-center gap-2 justify-between">
    {#each Array.from({ length }) as _, idx}
      <input
        bind:this={inputs[idx]}
        type="text"
        inputmode="numeric"
        maxlength={length}
        autocomplete={idx === 0 ? "one-time-code" : "off"}
        aria-label={`Digit ${idx + 1} of ${length}`}
        value={digits[idx] || ""}
        oninput={(e) => handleInput(idx, e)}
        onkeydown={(e) => handleKeydown(idx, e)}
        disabled={isDisabled}
        class="w-10 h-11 text-center font-mono text-base font-semibold rounded-lg border border-slate-200 dark:border-slate-700 bg-slate-50/70 dark:bg-slate-950/70 text-slate-900 dark:text-slate-100 focus:ring-2 focus:ring-indigo-500 focus:outline-hidden disabled:opacity-50"
      />
    {/each}
  </div>
</div>
