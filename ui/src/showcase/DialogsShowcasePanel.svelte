<script>
  import {
    HelpCircle,
    AlertTriangle,
    Trash2,
    CheckCircle2,
    Info,
    MessageSquare,
    Play,
    ShieldAlert,
    Terminal,
    Clock,
    Pause,
    Sparkles
  } from "lucide-svelte";
  import {
    Button,
    Badge,
    AskDialog,
    ask,
    AlertDialog,
    AlertDialogTrigger,
    AlertDialogContent,
    AlertDialogHeader,
    AlertDialogTitle,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogAction,
    AlertDialogCancel,
    toastStore,
    ToastViewport
  } from "$lib/bos-ui/index.js";
  import { notificationStore } from "$lib/components/notifications/index.js";

  // AskDialog states
  let confirmOpen = $state(false);
  let guardedDeleteOpen = $state(false);
  let promptOpen = $state(false);
  let complianceOpen = $state(false);
  let asyncActionOpen = $state(false);

  // Result log
  let lastResult = $state("None yet — trigger a dialog or toast below.");

  // Toast controls
  let toastDuration = $state(4000);
  let toastMessage = $state("Enterprise operational cluster synchronized successfully.");

  // Imperative ask runner
  async function runImperativeAsk() {
    lastResult = "Awaiting imperative user response...";
    const confirmed = await ask({
      title: "Imperative API Demo",
      description: "This prompt was invoked with a single 'const confirmed = await ask(...)' line without local state variables.",
      tone: "info",
      confirmLabel: "Understood",
      cancelLabel: "Dismiss"
    });
    lastResult = `Imperative ask resolved: ${confirmed ? "CONFIRMED (true)" : "CANCELLED (false)"}`;
  }

  async function runImperativeInputAsk() {
    lastResult = "Awaiting imperative input...";
    const reason = await ask({
      title: "Reason for Modification",
      description: "Please specify the audit reason for changing this accounting period.",
      tone: "warning",
      input: {
        label: "Audit explanation",
        placeholder: "e.g., Year-end adjustment per auditor instructions...",
        required: true,
        type: "textarea"
      },
      confirmLabel: "Submit Reason"
    });
    lastResult = reason ? `Audit reason entered: "${reason}"` : "Input prompt cancelled.";
  }

  function triggerBosUiToast(tone) {
    const titles = {
      info: "Information Telemetry",
      success: "Database Applied",
      warning: "Uncommitted Changes",
      danger: "Operation Failed"
    };

    const id = toastStore.push({
      tone,
      title: titles[tone] || "Notification",
      description: `${toastMessage} (${toastDuration}ms timer)`,
      timeout: toastDuration
    });
    lastResult = `Dispatched bos-ui toast [${tone}] with ID: ${id.slice(0, 8)}... (Hover over it to pause!)`;
  }

  function triggerAppNotification(severity) {
    const titles = {
      info: "SYSTEM INFO",
      success: "SIGNED IN",
      warning: "CAUTION REQUIRED",
      error: "CLUSTER ALERT"
    };

    const id = notificationStore.dispatch({
      target: "toast",
      severity,
      title: titles[severity] || "NOTICE",
      message: `${toastMessage} (reverse timer ${toastDuration}ms)`,
      duration_ms: toastDuration
    });
    lastResult = `Dispatched notificationStore toast [${severity}] with ID: ${id.slice(0, 12)}...`;
  }
</script>

<ToastViewport />

<div class="space-y-8">
  <!-- Header -->
  <div>
    <div class="flex items-center gap-2">
      <h2 class="text-xl font-bold text-slate-900 dark:text-slate-100">
        Ask Dialogs & Toast Notifications
      </h2>
      <Badge tone="success" variant="subtle">Production Ready</Badge>
    </div>
    <p class="text-sm text-slate-500 dark:text-slate-400 mt-1 max-w-3xl leading-relaxed">
      Full-featured enterprise <code class="font-mono bg-slate-100 dark:bg-slate-800 px-1 py-0.5 rounded text-xs">AskDialog</code> extending shadcn-svelte Alert Dialog primitives, alongside real-time reverse timer loader toasts with hover pause/resume capabilities.
    </p>
  </div>

  <!-- Live Output Console Banner -->
  <div class="rounded-xl border border-slate-200 dark:border-slate-800 bg-slate-50/70 dark:bg-slate-950/60 p-4 flex items-center justify-between gap-4">
    <div class="flex items-center gap-2 text-xs text-slate-600 dark:text-slate-300 min-w-0">
      <Terminal class="size-4 shrink-0 text-indigo-500" />
      <span class="font-semibold text-slate-900 dark:text-slate-100 shrink-0">Latest Action:</span>
      <span class="font-mono truncate">{lastResult}</span>
    </div>
    <Button size="xs" variant="ghost" onclick={() => (lastResult = "Cleared.")}>Clear</Button>
  </div>

  <!-- Section 1: Full-Featured AskDialog Suite -->
  <div class="space-y-4">
    <div>
      <h3 class="text-base font-semibold text-slate-900 dark:text-slate-100 flex items-center gap-2">
        <HelpCircle class="size-5 text-indigo-500" />
        <span>Enterprise Ask Dialog Patterns</span>
      </h3>
      <p class="text-xs text-slate-500 dark:text-slate-400 mt-0.5">
        Select a configuration pattern to test declarative and imperative interaction modes.
      </p>
    </div>

    <div class="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-4">
      <!-- Card 1: Standard Confirmation -->
      <div class="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-5 shadow-xs flex flex-col justify-between gap-4">
        <div class="space-y-1.5">
          <div class="flex items-center justify-between">
            <span class="text-xs font-semibold text-slate-900 dark:text-slate-100">Standard Confirmation</span>
            <Badge tone="info" size="xs">Info Tone</Badge>
          </div>
          <p class="text-xs text-slate-500 dark:text-slate-400 leading-relaxed">
            Standard user confirmation asking whether to proceed with post or release operations.
          </p>
        </div>
        <Button size="sm" variant="secondary" onclick={() => (confirmOpen = true)}>
          Open Confirmation
        </Button>
      </div>

      <!-- Card 2: Destructive with Require Match -->
      <div class="rounded-xl border border-rose-200/60 dark:border-rose-900/40 bg-white dark:bg-slate-900 p-5 shadow-xs flex flex-col justify-between gap-4">
        <div class="space-y-1.5">
          <div class="flex items-center justify-between">
            <span class="text-xs font-semibold text-rose-950 dark:text-rose-200">Guarded Destructive Delete</span>
            <Badge tone="danger" size="xs">Safety Guard</Badge>
          </div>
          <p class="text-xs text-slate-500 dark:text-slate-400 leading-relaxed">
            Requires the user to type the word <code class="font-bold text-rose-600 font-mono">DELETE</code> before the confirm action is enabled.
          </p>
        </div>
        <Button size="sm" variant="destructive" onclick={() => (guardedDeleteOpen = true)}>
          Delete Ledger (Guarded)
        </Button>
      </div>

      <!-- Card 3: Interactive Prompt -->
      <div class="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-5 shadow-xs flex flex-col justify-between gap-4">
        <div class="space-y-1.5">
          <div class="flex items-center justify-between">
            <span class="text-xs font-semibold text-slate-900 dark:text-slate-100">Interactive Prompt</span>
            <Badge tone="warning" size="xs">Input Mode</Badge>
          </div>
          <p class="text-xs text-slate-500 dark:text-slate-400 leading-relaxed">
            Asks the user for input (e.g. rejection reason) with automatic validation and autofocus.
          </p>
        </div>
        <Button size="sm" variant="secondary" onclick={() => (promptOpen = true)}>
          Prompt for Reason
        </Button>
      </div>

      <!-- Card 4: Compliance Checkbox Guard -->
      <div class="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-5 shadow-xs flex flex-col justify-between gap-4">
        <div class="space-y-1.5">
          <div class="flex items-center justify-between">
            <span class="text-xs font-semibold text-slate-900 dark:text-slate-100">Audit Agreement Guard</span>
            <Badge tone="info" size="xs">Checkbox</Badge>
          </div>
          <p class="text-xs text-slate-500 dark:text-slate-400 leading-relaxed">
            Disables confirm button until an explicit compliance checkbox agreement is marked.
          </p>
        </div>
        <Button size="sm" variant="secondary" onclick={() => (complianceOpen = true)}>
          Compliance Approval
        </Button>
      </div>

      <!-- Card 5: Async Spinner Execution -->
      <div class="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-5 shadow-xs flex flex-col justify-between gap-4">
        <div class="space-y-1.5">
          <div class="flex items-center justify-between">
            <span class="text-xs font-semibold text-slate-900 dark:text-slate-100">Async Execution Loading</span>
            <Badge tone="success" size="xs">Spinner</Badge>
          </div>
          <p class="text-xs text-slate-500 dark:text-slate-400 leading-relaxed">
            Automatically surfaces a spinner inside the action button while awaiting async promise resolution.
          </p>
        </div>
        <Button size="sm" variant="secondary" onclick={() => (asyncActionOpen = true)}>
          Trigger Async Operation
        </Button>
      </div>

      <!-- Card 6: Imperative ask() One-Liners -->
      <div class="rounded-xl border border-indigo-200/60 dark:border-indigo-900/40 bg-indigo-50/20 dark:bg-indigo-950/20 p-5 shadow-xs flex flex-col justify-between gap-4">
        <div class="space-y-1.5">
          <div class="flex items-center justify-between">
            <span class="text-xs font-semibold text-indigo-950 dark:text-indigo-200">Imperative ask() Promise</span>
            <Badge tone="primary" size="xs">No Boilerplate</Badge>
          </div>
          <p class="text-xs text-slate-500 dark:text-slate-400 leading-relaxed">
            Call <code class="font-mono text-xs">await ask(...)</code> anywhere without creating local boolean open state variables.
          </p>
        </div>
        <div class="flex gap-2">
          <Button size="xs" variant="primary" onclick={runImperativeAsk}>Confirm</Button>
          <Button size="xs" variant="secondary" onclick={runImperativeInputAsk}>With Input</Button>
        </div>
      </div>
    </div>
  </div>

  <!-- Declarative Dialog Instances -->
  <AskDialog
    bind:open={confirmOpen}
    tone="info"
    title="Post General Journal Batch?"
    description="This batch contains 14 ledger entries totaling $48,250.00. Posting will commit these records to the general ledger."
    confirmLabel="Post Entries"
    cancelLabel="Cancel"
    onConfirm={() => (lastResult = "General journal batch posted successfully.")}
    onCancel={() => (lastResult = "Posting cancelled by user.")}
  />

  <AskDialog
    bind:open={guardedDeleteOpen}
    tone="danger"
    title="Permanently Delete Ledger Archive?"
    description="This will purge historical records and cannot be undone. To prevent accidental loss, type DELETE below."
    requireMatch="DELETE"
    confirmLabel="Delete Archive"
    onConfirm={() => (lastResult = "Ledger archive permanently deleted.")}
    onCancel={() => (lastResult = "Archive deletion cancelled.")}
  />

  <AskDialog
    bind:open={promptOpen}
    tone="warning"
    title="Reject Purchase Requisition"
    description="Please provide a clear justification for rejecting requisition REQ-2026-091."
    input={{
      label: "Rejection explanation",
      placeholder: "e.g. Budget ceiling exceeded for Q4...",
      required: true,
      type: "textarea",
      rows: 3
    }}
    confirmLabel="Reject Requisition"
    onConfirm={(reason) => (lastResult = `Requisition rejected with reason: "${reason}"`)}
    onCancel={() => (lastResult = "Rejection cancelled.")}
  />

  <AskDialog
    bind:open={complianceOpen}
    tone="default"
    title="Fiscal Period Year-End Close"
    description="Closing fiscal year 2026 locks ledger posting and generates retained earnings entries."
    checkboxLabel="I certify that all reconciling items and year-end audits are verified"
    confirmLabel="Close Fiscal Year"
    onConfirm={() => (lastResult = "Fiscal year 2026 successfully closed.")}
  />

  <AskDialog
    bind:open={asyncActionOpen}
    tone="success"
    title="Deploy Catalog Schema to Database"
    description="Synchronizes 4 modified table definitions and 2 new flowfields to PostgreSQL."
    confirmLabel="Start Deployment"
    onConfirm={async () => {
      lastResult = "Applying database schema migration...";
      await new Promise((r) => setTimeout(r, 2000));
      lastResult = "Database schema migration applied successfully in 2.0s.";
    }}
  />

  <!-- Section 2: Direct shadcn-svelte Alert Dialog Primitives -->
  <div class="space-y-4">
    <div>
      <h3 class="text-base font-semibold text-slate-900 dark:text-slate-100 flex items-center gap-2">
        <Sparkles class="size-5 text-amber-500" />
        <span>shadcn-svelte Alert Dialog Atomic Primitives</span>
      </h3>
      <p class="text-xs text-slate-500 dark:text-slate-400 mt-0.5">
        Custom composable components directly using <code class="font-mono text-xs">AlertDialog.Root</code>, <code class="font-mono text-xs">Trigger</code>, <code class="font-mono text-xs">Content</code>, <code class="font-mono text-xs">Action</code>, and <code class="font-mono text-xs">Cancel</code>.
      </p>
    </div>

    <div class="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-6 shadow-xs space-y-4">
      <div class="flex items-center justify-between">
        <div class="text-xs text-slate-600 dark:text-slate-400">
          Composed alert dialog triggered via an inline trigger button without binding <code class="font-mono text-xs">open</code> state manually:
        </div>
        <AlertDialog.Root>
          <AlertDialogTrigger>
            <Button size="sm" variant="secondary">Composable Primitive Dialog</Button>
          </AlertDialogTrigger>
          <AlertDialogContent>
            <AlertDialogHeader>
              <AlertDialogTitle>Composed Primitive Dialog</AlertDialogTitle>
              <AlertDialogDescription>
                This dialog is composed using the atomic shadcn-svelte alert-dialog primitives wrapped around bits-ui.
              </AlertDialogDescription>
            </AlertDialogHeader>
            <AlertDialogFooter>
              <AlertDialogCancel>Dismiss</AlertDialogCancel>
              <AlertDialogAction onclick={() => (lastResult = "Composable primitive action clicked.")}>
                Accept
              </AlertDialogAction>
            </AlertDialogFooter>
          </AlertDialogContent>
        </AlertDialog.Root>
      </div>
    </div>
  </div>

  <!-- Section 3: Reverse Timer Loader Toast Notifications -->
  <div class="space-y-4">
    <div>
      <h3 class="text-base font-semibold text-slate-900 dark:text-slate-100 flex items-center gap-2">
        <Clock class="size-5 text-emerald-500" />
        <span>Toast Notifications with Reverse Timer Loader</span>
      </h3>
      <p class="text-xs text-slate-500 dark:text-slate-400 mt-0.5">
        All toasts render a bottom color strip draining from 100% to 0% width in reverse direction. Hover over any toast to freeze the countdown.
      </p>
    </div>

    <div class="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-6 shadow-xs space-y-6">
      <!-- Duration Slider & Message Controls -->
      <div class="grid grid-cols-1 sm:grid-cols-2 gap-4">
        <div class="space-y-1.5">
          <div class="flex items-center justify-between text-xs">
            <label for="toast-duration-input" class="font-medium text-slate-700 dark:text-slate-300">
              Display Duration: <span class="font-mono font-bold text-indigo-600 dark:text-indigo-400">{toastDuration}ms</span>
            </label>
            <span class="text-[11px] text-slate-400">Hover pauses timer</span>
          </div>
          <input
            id="toast-duration-input"
            type="range"
            min="1000"
            max="12000"
            step="500"
            bind:value={toastDuration}
            class="w-full accent-indigo-600 cursor-pointer"
          />
        </div>

        <div class="space-y-1.5">
          <label for="toast-message-input" class="block text-xs font-medium text-slate-700 dark:text-slate-300">
            Toast Message Preview
          </label>
          <input
            id="toast-message-input"
            type="text"
            bind:value={toastMessage}
            class="w-full h-8 px-2.5 rounded-md border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 text-xs text-slate-900 dark:text-slate-100"
          />
        </div>
      </div>

      <!-- Trigger Buttons Grid -->
      <div class="space-y-3 pt-2 border-t border-slate-100 dark:border-slate-800">
        <div class="text-xs font-semibold text-slate-700 dark:text-slate-300">
          Trigger bos-ui Toast Viewport (<code class="font-mono text-xs">toastStore.push</code>)
        </div>
        <div class="flex flex-wrap gap-2.5">
          <Button size="xs" variant="secondary" onclick={() => triggerBosUiToast("info")}>
            <span class="size-2 rounded-full bg-sky-500 mr-1.5"></span>
            Info Toast
          </Button>
          <Button size="xs" variant="secondary" onclick={() => triggerBosUiToast("success")}>
            <span class="size-2 rounded-full bg-emerald-500 mr-1.5"></span>
            Success Toast
          </Button>
          <Button size="xs" variant="secondary" onclick={() => triggerBosUiToast("warning")}>
            <span class="size-2 rounded-full bg-amber-500 mr-1.5"></span>
            Warning Toast
          </Button>
          <Button size="xs" variant="secondary" onclick={() => triggerBosUiToast("danger")}>
            <span class="size-2 rounded-full bg-rose-500 mr-1.5"></span>
            Danger Toast
          </Button>
        </div>
      </div>

      <div class="space-y-3 pt-2 border-t border-slate-100 dark:border-slate-800">
        <div class="text-xs font-semibold text-slate-700 dark:text-slate-300">
          Trigger System App Notification (<code class="font-mono text-xs">notificationStore.dispatch</code>)
        </div>
        <div class="flex flex-wrap gap-2.5">
          <Button size="xs" variant="secondary" onclick={() => triggerAppNotification("info")}>
            <span class="size-2 rounded-full bg-indigo-500 mr-1.5"></span>
            Info Notification
          </Button>
          <Button size="xs" variant="secondary" onclick={() => triggerAppNotification("success")}>
            <span class="size-2 rounded-full bg-emerald-500 mr-1.5"></span>
            Success Notification
          </Button>
          <Button size="xs" variant="secondary" onclick={() => triggerAppNotification("warning")}>
            <span class="size-2 rounded-full bg-amber-500 mr-1.5"></span>
            Warning Notification
          </Button>
          <Button size="xs" variant="secondary" onclick={() => triggerAppNotification("error")}>
            <span class="size-2 rounded-full bg-rose-500 mr-1.5"></span>
            Error Notification
          </Button>
        </div>
      </div>
    </div>
  </div>
</div>
