<script>
  import { Search, X } from "lucide-svelte";
  import { cn } from "$lib/utils.js";

  let {
    ref = $bindable(null),
    value = $bindable(""),
    placeholder = "Search...",
    size = "md",
    autofocus = false,
    disabled = false,
    debounceMs = 0,
    onsearch,
    onclear,
    class: className = "",
    inputClass = "",
    id = "",
    ...restProps
  } = $props();

  let timer = null;

  $effect(() => {
    if (autofocus && ref) {
      ref.focus();
    }
  });

  function handleInput(e) {
    value = e.target.value;
    if (debounceMs > 0) {
      if (timer) clearTimeout(timer);
      timer = setTimeout(() => {
        onsearch?.(value);
      }, debounceMs);
    } else {
      onsearch?.(value);
    }
  }

  function handleKeyDown(e) {
    if (e.key === "Enter") {
      e.preventDefault();
      e.stopPropagation();
      if (timer) clearTimeout(timer);
      onsearch?.(value);
      return;
    }
    if (e.key === "Escape" && value) {
      e.stopPropagation();
      clear();
    }
  }

  function clear() {
    value = "";
    if (timer) clearTimeout(timer);
    onclear?.();
    onsearch?.("");
    ref?.focus();
  }

  const sizeClasses = {
    sm: "text-xs pl-7 pr-6 py-1",
    md: "text-xs pl-8 pr-7 py-1.5",
    lg: "text-sm pl-9 pr-8 py-2"
  };

  const iconSizeClasses = {
    sm: "size-3 left-2",
    md: "size-3.5 left-2.5",
    lg: "size-4 left-3"
  };

  const clearButtonClasses = {
    sm: "right-1.5 size-4",
    md: "right-2 size-4.5",
    lg: "right-2.5 size-5"
  };
</script>

<div class={cn("relative flex items-center w-full", className)}>
  <Search
    class={cn(
      "absolute top-1/2 -translate-y-1/2 text-slate-400 pointer-events-none select-none",
      iconSizeClasses[size] || iconSizeClasses.md
    )}
  />
  <input
    {id}
    bind:this={ref}
    type="search"
    {value}
    oninput={handleInput}
    onkeydown={handleKeyDown}
    {placeholder}
    {disabled}
    class={cn(
      "w-full rounded-lg border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 text-slate-900 dark:text-slate-100 placeholder-slate-400 focus:outline-none focus:ring-1.5 focus:ring-indigo-500 dark:focus:ring-indigo-400 shadow-2xs transition-all disabled:opacity-50 disabled:cursor-not-allowed [&::-webkit-search-cancel-button]:hidden [&::-webkit-search-decoration]:hidden",
      sizeClasses[size] || sizeClasses.md,
      inputClass
    )}
    {...restProps}
  />
  {#if value && !disabled}
    <button
      type="button"
      onclick={clear}
      class={cn(
        "absolute top-1/2 -translate-y-1/2 text-slate-400 hover:text-slate-600 dark:hover:text-slate-200 flex items-center justify-center rounded transition-colors cursor-pointer",
        clearButtonClasses[size] || clearButtonClasses.md
      )}
      aria-label="Clear search"
    >
      <X class="size-3" />
    </button>
  {/if}
</div>
