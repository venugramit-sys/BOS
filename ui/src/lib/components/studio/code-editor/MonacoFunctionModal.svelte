<script>
  /**
   * MonacoFunctionModal.svelte (Svelte 5 Runes)
   * High-Productivity Monaco Editor Modal for BOS-Script Functions.
   * Allows writing full valid BOS-Script functions (arrow functions, export functions, etc.)
   * and automatically detects & extracts Codeunit.Method references.
   */
  import { onMount, onDestroy, untrack } from "svelte";
  import * as monaco from "monaco-editor";
  import editorWorker from "monaco-editor/editor/editor.worker.js?worker";
  import tsWorker from "monaco-editor/language/typescript/ts.worker.js?worker";
  import jsonWorker from "monaco-editor/language/json/json.worker.js?worker";
  import { setupMonacoEnvironment } from "./monacoLspProvider.js";
  import {
    Code2,
    Play,
    CheckCircle2,
    AlertCircle,
    RotateCw,
    Sparkles,
    Zap,
    Sliders,
    Save,
    X,
    FileCode,
  } from "lucide-svelte";
  import { Dialog, Button, Badge } from "$lib/bos-ui/index.js";

  let {
    open = $bindable(false),
    title = "BOS-Script Function Editor",
    description = "Write full valid BOS-Script function with live QuickJS execution and integer verification.",
    functionType = "badge", // "badge" | "action"
    initialCode = "",
    onSave = null,
  } = $props();

  let editorContainer = $state(null);
  let editorInstance = null;
  let code = $state("");
  let detectedCodeunit = $state(null);
  let detectedMethod = $state(null);

  // Live test state
  let isTesting = $state(false);
  let testResult = $state(null);

  function getBoilerplate(type) {
    if (type === "badge") {
      return [
        "/**",
        " * Dynamic Navigation Badge Counter",
        " * Must return an integer to be rendered as a badge on this menu item.",
        " */",
        "export function getBadgeCount(ctx: Context): number {",
        "    // Example 1: Direct calculation",
        "    return 2 * 16;",
        "",
        "    // Example 2: Call any Codeunit procedure",
        "    // return AuthManager.getActiveCount();",
        "",
        "    // Example 3: Table record count",
        "    // return Table.get(\"User\").count();",
        "}",
      ].join("\n");
    } else {
      return [
        "/**",
        " * Navigation Menu Click Action",
        " * Executed when the user clicks this menu item.",
        " */",
        "export function onAction(ctx: Context) {",
        "    ctx.ui.notify(\"Action executed successfully\");",
        "",
        "    // Call any Codeunit procedure:",
        "    // AuthManager.runDiagnostic();",
        "}",
      ].join("\n");
    }
  }

  function analyzeCode(src) {
    if (!src) return { codeunit: null, method: null };

    // 1. ctx.call("AuthManager", "method")
    const ctxMatch = src.match(/ctx\.call\(\s*["']([A-Za-z0-9_]+)["']\s*,\s*["']([A-Za-z0-9_]+)["']/);
    if (ctxMatch) {
      return { codeunit: ctxMatch[1], method: ctxMatch[2] };
    }

    // 2. AuthManager.method(...)
    const dotMatch = src.match(/\b([A-Z][A-Za-z0-9_]+)\.([a-zA-Z0-9_]+)\s*\(/);
    if (dotMatch && !["Table", "Math", "JSON", "Object", "Array", "String", "Number", "Boolean"].includes(dotMatch[1])) {
      return { codeunit: dotMatch[1], method: dotMatch[2] };
    }

    // 3. Mentioned as "AuthManager.method" without paren
    const propMatch = src.match(/\b([A-Z][A-Za-z0-9_]+)\.([a-zA-Z0-9_]+)\b/);
    if (propMatch && !["Table", "Math", "JSON", "Object", "Array"].includes(propMatch[1])) {
      return { codeunit: propMatch[1], method: propMatch[2] };
    }

    return { codeunit: null, method: null };
  }

  function handleCodeChange(newCode) {
    code = newCode;
    const res = analyzeCode(newCode);
    detectedCodeunit = res.codeunit;
    detectedMethod = res.method;
  }

  function configureWorkerEnvironment() {
    if (typeof self !== "undefined" && !self.MonacoEnvironment) {
      self.MonacoEnvironment = {
        getWorker(_, label) {
          if (label === "typescript" || label === "javascript") {
            return new tsWorker();
          }
          if (label === "json") {
            return new jsonWorker();
          }
          return new editorWorker();
        },
      };
    }
  }

  function initMonaco() {
    if (!editorContainer || editorInstance) return;

    configureWorkerEnvironment();
    setupMonacoEnvironment(monaco);

    const val = initialCode && initialCode.trim() ? initialCode : getBoilerplate(functionType);
    code = val;
    handleCodeChange(val);

    editorInstance = monaco.editor.create(editorContainer, {
      value: val,
      language: "typescript",
      theme: "vs-dark",
      automaticLayout: true,
      minimap: { enabled: false },
      fontFamily: "'Fira Code', 'JetBrains Mono', Consolas, monospace",
      fontSize: 13,
      lineHeight: 20,
      scrollBeyondLastLine: false,
      wordWrap: "on",
      tabSize: 4,
      insertSpaces: true,
      suggestOnTriggerCharacters: true,
      bracketPairColorization: { enabled: true },
      quickSuggestions: true,
    });

    editorInstance.onDidChangeModelContent(() => {
      const current = editorInstance.getValue();
      handleCodeChange(current);
    });
  }

  $effect(() => {
    if (open) {
      untrack(() => {
        testResult = null;
        setTimeout(() => {
          if (!editorInstance && editorContainer) {
            initMonaco();
          } else if (editorInstance) {
            const val = initialCode && initialCode.trim() ? initialCode : getBoilerplate(functionType);
            editorInstance.setValue(val);
            handleCodeChange(val);
          }
        }, 50);
      });
    }
  });

  onDestroy(() => {
    if (editorInstance) {
      editorInstance.dispose();
      editorInstance = null;
    }
  });

  function insertSnippet(snippet) {
    if (!editorInstance) return;
    const selection = editorInstance.getSelection();
    editorInstance.executeEdits("snippet-insert", [
      {
        range: selection,
        text: snippet,
        forceMoveMarkers: true,
      },
    ]);
    editorInstance.focus();
  }

  function getAuthHeaders() {
    return { "Content-Type": "application/json" };
  }

  async function handleTestLive() {
    isTesting = true;
    testResult = null;
    const currentCode = editorInstance ? editorInstance.getValue() : code;

    try {
      if (functionType === "badge") {
        const res = await fetch("/api/navmenu/eval-badge", {
          method: "POST",
          headers: getAuthHeaders(),
          body: JSON.stringify({
            badge_type: "script",
            script: currentCode,
          }),
        });
        const data = await res.json();
        if (data.success && typeof data.count === "number") {
          testResult = {
            success: true,
            message: `Valid Integer Returned: ${data.count}`,
          };
        } else {
          testResult = {
            success: false,
            message: data.error || data.message || "Failed to return an integer.",
          };
        }
      } else {
        const res = await fetch("/api/navmenu/execute", {
          method: "POST",
          headers: getAuthHeaders(),
          body: JSON.stringify({
            target_type: "script",
            script: currentCode,
            params: {},
          }),
        });
        const data = await res.json();
        if (data.success) {
          const notif = (data.notifications && data.notifications[0]) || (data.messages && data.messages[0]);
          const notifMsg = notif?.message || notif?.text;
          testResult = {
            success: true,
            message: notifMsg ? `Notification emitted: "${notifMsg}"` : "Action Executed Successfully in QuickJS sandbox.",
          };
        } else {
          testResult = {
            success: false,
            message: data.error || data.message || "Execution error.",
          };
        }
      }
    } catch (err) {
      testResult = {
        success: false,
        message: err.message || "Runtime communication error.",
      };
    } finally {
      isTesting = false;
    }
  }

  function handleSaveAndApply() {
    const finalCode = editorInstance ? editorInstance.getValue() : code;
    const { codeunit, method } = analyzeCode(finalCode);
    if (onSave) {
      onSave({
        code: finalCode,
        codeunit,
        method,
      });
    }
    open = false;
  }
</script>

<Dialog
  bind:open
  title={title}
  description={description}
  size="xl"
  class="max-w-4xl h-[85vh] flex flex-col"
>
  {#snippet children()}
    <div class="flex-1 flex flex-col min-h-0 space-y-3">
      <!-- Toolbar & Snippet Bar -->
      <div class="flex items-center justify-between gap-2 p-2 bg-slate-50 dark:bg-slate-800/80 rounded-lg border border-slate-200 dark:border-slate-700 shrink-0">
        <div class="flex items-center gap-1.5 flex-wrap">
          <span class="text-[11px] font-semibold text-slate-500 uppercase tracking-wider mr-1">Insert:</span>

          {#if functionType === "badge"}
            <button
              type="button"
              onclick={() => insertSnippet("return 2 * 16;")}
              class="px-2 py-1 text-xs rounded bg-white dark:bg-slate-700 border border-slate-200 dark:border-slate-600 hover:border-sky-400 font-mono text-slate-700 dark:text-slate-200"
            >
              Integer (2 * 16)
            </button>
            <button
              type="button"
              onclick={() => insertSnippet("return AuthManager.getActiveCount();")}
              class="px-2 py-1 text-xs rounded bg-white dark:bg-slate-700 border border-slate-200 dark:border-slate-600 hover:border-purple-400 font-mono text-slate-700 dark:text-slate-200"
            >
              AuthManager.getActiveCount()
            </button>
            <button
              type="button"
              onclick={() => insertSnippet("() => { return 2 * 16; }")}
              class="px-2 py-1 text-xs rounded bg-white dark:bg-slate-700 border border-slate-200 dark:border-slate-600 hover:border-emerald-400 font-mono text-slate-700 dark:text-slate-200"
            >
              Arrow Function
            </button>
          {:else}
            <button
              type="button"
              onclick={() => insertSnippet('ctx.ui.notify("Action executed successfully");')}
              class="px-2 py-1 text-xs rounded bg-white dark:bg-slate-700 border border-slate-200 dark:border-slate-600 hover:border-sky-400 font-mono text-slate-700 dark:text-slate-200"
            >
              ctx.ui.notify(...)
            </button>
            <button
              type="button"
              onclick={() => insertSnippet("AuthManager.runDiagnostic();")}
              class="px-2 py-1 text-xs rounded bg-white dark:bg-slate-700 border border-slate-200 dark:border-slate-600 hover:border-purple-400 font-mono text-slate-700 dark:text-slate-200"
            >
              AuthManager.runDiagnostic()
            </button>
          {/if}
        </div>

        <!-- Live Codeunit Detection Indicator -->
        <div class="flex items-center gap-2">
          {#if detectedCodeunit}
            <Badge variant="outline" class="text-[10px] font-mono bg-purple-50 text-purple-700 dark:bg-purple-950 dark:text-purple-300 border-purple-300">
              Codeunit: {detectedCodeunit}{detectedMethod ? `.${detectedMethod}()` : ""}
            </Badge>
          {/if}
        </div>
      </div>

      <!-- Main Monaco Editor Container -->
      <div
        bind:this={editorContainer}
        class="flex-1 w-full rounded-lg overflow-hidden border border-slate-200 dark:border-slate-800 shadow-inner min-h-[350px]"
      ></div>

      <!-- Feedback Banner if tested -->
      {#if testResult}
        <div
          class={"px-3 py-2 rounded-lg text-xs flex items-center justify-between shrink-0 " +
            (testResult.success
              ? "bg-emerald-50 dark:bg-emerald-950/80 text-emerald-800 dark:text-emerald-200 border border-emerald-300"
              : "bg-rose-50 dark:bg-rose-950/80 text-rose-800 dark:text-rose-200 border border-rose-300")}
        >
          <div class="flex items-center gap-2">
            {#if testResult.success}
              <CheckCircle2 class="w-4 h-4 text-emerald-600 shrink-0" />
            {:else}
              <AlertCircle class="w-4 h-4 text-rose-600 shrink-0" />
            {/if}
            <span class="font-medium">{testResult.message}</span>
          </div>
        </div>
      {/if}
    </div>
  {/snippet}

  {#snippet footer()}
    <div class="flex items-center justify-between w-full pt-2">
      <!-- Test Execution Button -->
      <button
        type="button"
        onclick={handleTestLive}
        disabled={isTesting}
        class="px-3 py-1.5 text-xs font-semibold rounded-md bg-slate-100 hover:bg-slate-200 text-slate-800 dark:bg-slate-800 dark:hover:bg-slate-700 dark:text-slate-200 border border-slate-300 dark:border-slate-600 flex items-center gap-1.5 disabled:opacity-50"
      >
        {#if isTesting}
          <RotateCw class="w-3.5 h-3.5 animate-spin" />
          <span>Testing...</span>
        {:else}
          <Play class="w-3.5 h-3.5 text-emerald-600" />
          <span>Test Live Function</span>
        {/if}
      </button>

      <!-- Action Buttons -->
      <div class="flex items-center gap-2">
        <Button size="sm" variant="secondary" onclick={() => (open = false)}>
          Cancel
        </Button>
        <Button
          size="sm"
          icon={Save}
          class="bg-emerald-600 hover:bg-emerald-500 text-white font-medium"
          onclick={handleSaveAndApply}
        >
          Save & Apply Code
        </Button>
      </div>
    </div>
  {/snippet}
</Dialog>
