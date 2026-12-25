<script>
  import { AlertDialog as AlertDialogPrimitive } from "bits-ui";
  import {
    AlertTriangle,
    AlertCircle,
    CheckCircle2,
    Info,
    HelpCircle,
    X
  } from "lucide-svelte";
  import { cn } from "$lib/utils.js";
  import Spinner from "../spinner/Spinner.svelte";
  import AlertDialogRoot from "./alert-dialog.svelte";
  import AlertDialogPortal from "./alert-dialog-portal.svelte";
  import AlertDialogOverlay from "./alert-dialog-overlay.svelte";
  import AlertDialogTitle from "./alert-dialog-title.svelte";
  import AlertDialogDescription from "./alert-dialog-description.svelte";

  let {
    open = $bindable(false),
    title = "Confirm",
    description = "",
    tone = "default",
    size = "md",
    icon = null,
    confirmLabel = "Confirm",
    cancelLabel = "Cancel",
    confirmVariant = null,
    showCancel = true,
    showClose = false,
    loading = false,
    input = null,
    requireMatch = "",
    checkboxLabel = "",
    actions = [],
    onConfirm = null,
    onCancel = null,
    onAction = null,
    class: className = "",
    children,
    body,
    footer
  } = $props();

  // Internal reactive state
  let inputValue = $state("");
  let matchValue = $state("");
  let isCheckboxChecked = $state(false);
  let validationError = $state("");
  let isSubmitting = $state(false);
  let inputElement = $state(null);

  // Synchronize state when opened
  $effect(() => {
    if (open) {
      inputValue = input?.defaultValue ?? "";
      matchValue = "";
      isCheckboxChecked = false;
      validationError = "";
      isSubmitting = false;

      // Focus input on open if available
      queueMicrotask(() => {
        if (inputElement?.focus) {
          inputElement.focus();
        }
      });
    }
  });

  // Tone configurations
  const toneConfigs = {
    info: {
      icon: Info,
      iconColor: "text-sky-600 dark:text-sky-400",
      iconBg: "bg-sky-50 border-sky-200 dark:bg-sky-950/40 dark:border-sky-800",
      defaultVariant: "primary"
    },
    warning: {
      icon: AlertTriangle,
      iconColor: "text-amber-600 dark:text-amber-400",
      iconBg: "bg-amber-50 border-amber-200 dark:bg-amber-950/40 dark:border-amber-800",
      defaultVariant: "primary"
    },
    danger: {
      icon: AlertCircle,
      iconColor: "text-rose-600 dark:text-rose-400",
      iconBg: "bg-rose-50 border-rose-200 dark:bg-rose-950/40 dark:border-rose-800",
      defaultVariant: "destructive"
    },
    destructive: {
      icon: AlertCircle,
      iconColor: "text-rose-600 dark:text-rose-400",
      iconBg: "bg-rose-50 border-rose-200 dark:bg-rose-950/40 dark:border-rose-800",
      defaultVariant: "destructive"
    },
    success: {
      icon: CheckCircle2,
      iconColor: "text-emerald-600 dark:text-emerald-400",
      iconBg: "bg-emerald-50 border-emerald-200 dark:bg-emerald-950/40 dark:border-emerald-800",
      defaultVariant: "primary"
    },
    default: {
      icon: HelpCircle,
      iconColor: "text-indigo-600 dark:text-indigo-400",
      iconBg: "bg-indigo-50 border-indigo-200 dark:bg-indigo-950/40 dark:border-indigo-800",
      defaultVariant: "primary"
    }
  };

  const resolvedTone = $derived(toneConfigs[tone] || toneConfigs.default);
  const ToneIcon = $derived(icon || resolvedTone.icon);

  // Sizing
  const sizeClasses = {
    sm: "max-w-md",
    md: "max-w-lg",
    lg: "max-w-2xl",
    xl: "max-w-4xl"
  };

  // Button variants
  const buttonVariants = {
    primary: "bg-indigo-600 hover:bg-indigo-700 text-white shadow-xs focus-visible:ring-indigo-500/40",
    destructive: "bg-rose-600 hover:bg-rose-700 text-white shadow-xs focus-visible:ring-rose-500/40",
    secondary: "bg-slate-100 hover:bg-slate-200 text-slate-900 dark:bg-slate-800 dark:hover:bg-slate-700 dark:text-slate-100 focus-visible:ring-slate-500/40",
    ghost: "bg-transparent text-slate-600 hover:text-slate-900 hover:bg-slate-100 dark:text-slate-400 dark:hover:text-slate-100 dark:hover:bg-slate-800"
  };

  const resolvedActionVariant = $derived(
    confirmVariant || resolvedTone.defaultVariant
  );

  // Determine if confirm is disabled
  const isBusy = $derived(loading || isSubmitting);

  const isMatchValid = $derived(
    !requireMatch || matchValue.trim() === requireMatch.trim()
  );

  const isCheckboxValid = $derived(
    !checkboxLabel || isCheckboxChecked
  );

  const isInputValid = $derived(
    !input?.required || String(inputValue).trim().length > 0
  );

  const canConfirm = $derived(
    !isBusy && isMatchValid && isCheckboxValid && isInputValid
  );

  // Handlers
  async function handleConfirm() {
    if (!canConfirm) return;
    validationError = "";

    // Validate input if validator provided
    if (input?.validate) {
      const err = input.validate(inputValue);
      if (typeof err === "string" && err.length > 0) {
        validationError = err;
        return;
      }
    }

    const payload = input ? inputValue : true;

    if (onConfirm) {
      try {
        const result = onConfirm(payload);
        if (result instanceof Promise) {
          isSubmitting = true;
          await result;
        }
        open = false;
      } catch (err) {
        validationError = err?.message || "An unexpected error occurred.";
      } finally {
        isSubmitting = false;
      }
    } else {
      open = false;
    }
  }

  function handleCancel() {
    if (isBusy) return;
    open = false;
    onCancel?.();
  }

  async function handleCustomAction(act) {
    if (isBusy) return;
    if (onAction) {
      try {
        const result = onAction(act.value ?? act.id ?? act.label, input ? inputValue : null);
        if (result instanceof Promise) {
          isSubmitting = true;
          await result;
        }
        open = false;
      } catch (err) {
        validationError = err?.message || "Action failed.";
      } finally {
        isSubmitting = false;
      }
    } else if (act.onClick) {
      act.onClick();
      open = false;
    }
  }

  function handleKeyDown(e) {
    if (e.key === "Enter" && !e.shiftKey && input?.type !== "textarea") {
      if (canConfirm) {
        e.preventDefault();
        handleConfirm();
      }
    }
  }
</script>

<AlertDialogRoot bind:open onOpenChange={(next) => { if (!next && !isBusy) handleCancel(); }}>
  <AlertDialogPortal>
    <AlertDialogOverlay />
    <AlertDialogPrimitive.Content
      class={cn(
        "fixed left-1/2 top-1/2 z-50 grid w-[calc(100%-2rem)] -translate-x-1/2 -translate-y-1/2 gap-4 rounded-xl border border-slate-200 bg-white p-6 shadow-xl transition-all duration-200 dark:border-slate-800 dark:bg-slate-900",
        "data-[state=open]:animate-in data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=open]:fade-in-0 data-[state=closed]:zoom-out-95 data-[state=open]:zoom-in-95",
        sizeClasses[size] || sizeClasses.md,
        className
      )}
    >
      <!-- Header row with Tone Icon Badge & Title -->
      <div class="flex items-start gap-3.5">
        <div class={cn("flex size-9 shrink-0 items-center justify-center rounded-lg border", resolvedTone.iconBg)}>
          <ToneIcon class={cn("size-5", resolvedTone.iconColor)} />
        </div>

        <div class="min-w-0 flex-1">
          <AlertDialogTitle class="text-base font-semibold text-slate-900 dark:text-slate-100">
            {title}
          </AlertDialogTitle>

          {#if description}
            <AlertDialogDescription class="mt-1 text-xs leading-relaxed text-slate-500 dark:text-slate-400">
              {description}
            </AlertDialogDescription>
          {/if}
        </div>

        {#if showClose}
          <button
            type="button"
            disabled={isBusy}
            onclick={handleCancel}
            aria-label="Close dialog"
            class="p-1 rounded-md text-slate-400 hover:text-slate-600 hover:bg-slate-100 dark:hover:text-slate-300 dark:hover:bg-slate-800 transition-colors cursor-pointer disabled:opacity-50"
          >
            <X class="size-4" />
          </button>
        {/if}
      </div>

      <!-- Main Body / Interactive Prompts -->
      <div class="space-y-3.5 text-xs">
        {#if body}
          {@render body()}
        {:else if children}
          {@render children()}
        {/if}

        <!-- Interactive Input Prompt -->
        {#if input}
          <div class="space-y-1.5 pt-1">
            {#if input.label}
              <label for="ask-dialog-input" class="block font-medium text-slate-700 dark:text-slate-300">
                {input.label}
                {#if input.required}
                  <span class="text-rose-500 font-bold ml-0.5">*</span>
                {/if}
              </label>
            {/if}

            {#if input.type === "textarea"}
              <textarea
                id="ask-dialog-input"
                bind:this={inputElement}
                bind:value={inputValue}
                rows={input.rows ?? 3}
                placeholder={input.placeholder ?? ""}
                disabled={isBusy}
                onkeydown={handleKeyDown}
                class="w-full rounded-md border border-slate-300 bg-white px-3 py-2 text-xs text-slate-900 placeholder:text-slate-400 focus:border-indigo-500 focus:outline-none focus:ring-1 focus:ring-indigo-500 dark:border-slate-700 dark:bg-slate-950 dark:text-slate-100 dark:placeholder:text-slate-500 disabled:opacity-50"
              ></textarea>
            {:else}
              <input
                id="ask-dialog-input"
                bind:this={inputElement}
                type={input.type || "text"}
                bind:value={inputValue}
                placeholder={input.placeholder ?? ""}
                disabled={isBusy}
                onkeydown={handleKeyDown}
                class="w-full h-9 rounded-md border border-slate-300 bg-white px-3 text-xs text-slate-900 placeholder:text-slate-400 focus:border-indigo-500 focus:outline-none focus:ring-1 focus:ring-indigo-500 dark:border-slate-700 dark:bg-slate-950 dark:text-slate-100 dark:placeholder:text-slate-500 disabled:opacity-50"
              />
            {/if}
          </div>
        {/if}

        <!-- Typed confirmation guard (requireMatch) -->
        {#if requireMatch}
          <div class="space-y-1.5 rounded-lg border border-rose-200 bg-rose-50/60 p-3 dark:border-rose-900/60 dark:bg-rose-950/30">
            <p class="text-slate-700 dark:text-slate-300">
              To proceed, please type <span class="font-mono font-bold text-rose-600 dark:text-rose-400 select-all">{requireMatch}</span> below to confirm:
            </p>
            <input
              type="text"
              bind:value={matchValue}
              placeholder={requireMatch}
              disabled={isBusy}
              onkeydown={handleKeyDown}
              class="w-full h-8 rounded-md border border-rose-300 bg-white px-2.5 font-mono text-xs text-slate-900 placeholder:text-slate-400 focus:border-rose-500 focus:outline-none focus:ring-1 focus:ring-rose-500 dark:border-rose-800 dark:bg-slate-950 dark:text-slate-100"
            />
          </div>
        {/if}

        <!-- Acknowledgment Checkbox -->
        {#if checkboxLabel}
          <label class="flex items-center gap-2 cursor-pointer select-none pt-1">
            <input
              type="checkbox"
              bind:checked={isCheckboxChecked}
              disabled={isBusy}
              class="size-4 rounded border-slate-300 text-indigo-600 focus:ring-indigo-500 dark:border-slate-700 dark:bg-slate-950 cursor-pointer"
            />
            <span class="text-slate-700 dark:text-slate-300">{checkboxLabel}</span>
          </label>
        {/if}

        <!-- Validation / Submission error display -->
        {#if validationError}
          <div class="rounded-md border border-rose-200 bg-rose-50 px-3 py-2 text-xs text-rose-700 dark:border-rose-900 dark:bg-rose-950/40 dark:text-rose-300">
            {validationError}
          </div>
        {/if}
      </div>

      <!-- Action Footer -->
      {#if footer}
        {@render footer()}
      {:else}
        <div class="flex flex-col-reverse sm:flex-row sm:items-center sm:justify-end gap-2 pt-2 border-t border-slate-100 dark:border-slate-800/80">
          <!-- Cancel Button -->
          {#if showCancel}
            <button
              type="button"
              disabled={isBusy}
              onclick={handleCancel}
              class="inline-flex h-9 items-center justify-center rounded-md border border-slate-200 bg-white px-3.5 text-xs font-medium text-slate-700 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-900 dark:text-slate-200 dark:hover:bg-slate-800 cursor-pointer transition-colors disabled:opacity-50"
            >
              {cancelLabel}
            </button>
          {/if}

          <!-- Custom Additional Actions -->
          {#each actions as act}
            <button
              type="button"
              disabled={isBusy}
              onclick={() => handleCustomAction(act)}
              class={cn(
                "inline-flex h-9 items-center justify-center rounded-md px-3.5 text-xs font-medium cursor-pointer transition-colors disabled:opacity-50",
                buttonVariants[act.variant || "secondary"]
              )}
            >
              {#if act.icon}
                {@const ActIcon = act.icon}
                <ActIcon class="size-3.5 mr-1.5" />
              {/if}
              {act.label}
            </button>
          {/each}

          <!-- Primary Confirm Action Button -->
          <button
            type="button"
            disabled={!canConfirm}
            onclick={handleConfirm}
            class={cn(
              "inline-flex h-9 items-center justify-center gap-1.5 rounded-md px-4 text-xs font-semibold cursor-pointer transition-colors disabled:opacity-50 disabled:pointer-events-none focus-visible:outline-none focus-visible:ring-2",
              buttonVariants[resolvedActionVariant] || buttonVariants.primary
            )}
          >
            {#if isBusy}
              <Spinner size="xs" label="Processing..." />
            {/if}
            {isBusy ? "Processing..." : confirmLabel}
          </button>
        </div>
      {/if}
    </AlertDialogPrimitive.Content>
  </AlertDialogPortal>
</AlertDialogRoot>
