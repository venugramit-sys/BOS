<script>
  /**
   * MonacoCodeStudio.svelte (Svelte 5 Runes)
   * Full-fledged Enterprise IDE Code Studio for BOS Meta-Objects, BOS-Script, and TypeScript.
   * Features:
   * - Context-aware IntelliSense (all 14 Meta-Objects, live Catalog Tables/Fields/Enums, ctx, models, Rec/xRec)
   * - Real-time Grammar, Semantic & Embedded TypeScript checking (Rust `bosc` + Monaco TypeScript Shadow Worker)
   * - Editor markers for compile diagnostics. Problems lives on the studio command bar.
   * - Live Symbol Outline Navigation, Code Formatting (Shift+Alt+F), and Snippet Insertion
   * - Side-by-side PostgreSQL 18.4 DDL, Intermediate Representation (IR), and Live Ambient .d.ts inspection
   */
  import { onDestroy, onMount } from "svelte";
  import { scaffoldBos } from "../scaffoldBos.js";
  import * as monaco from "monaco-editor";
  import editorWorker from "monaco-editor/editor/editor.worker.js?worker";
  import tsWorker from "monaco-editor/language/typescript/ts.worker.js?worker";
  import jsonWorker from "monaco-editor/language/json/json.worker.js?worker";
  import {
    Play,
    Terminal,
    Code2,
    Search,
    Wand2,
    ListTree,
    RefreshCw,
    WrapText,
    Map as MapIcon,
  } from "lucide-svelte";
  import { Button, Tabs, Toolbar, Banner, StatusBar } from "$lib/bos-ui/index.js";
  import {
    setupMonacoEnvironment,
    setupLiveDiagnosticMarkers,
    syncAmbientDts,
    getLastAmbientDts,
  } from "./monacoLspProvider.js";
  import { ICON_NAMES } from "$lib/bos-ui/page-kit/icons.js";
  import { liveWorkspaceCatalog } from "./bosScriptContext.js";
  import {
    updateBosScriptCatalogContext,
    registerTableSchemaForIntelliSense,
    parseDocumentSymbolsAndContext,
    formatBosScriptSource,
    formatTypeScriptSource,
    setBosScriptOpenObjectHandler,
    setAvailableIconsForIntelliSense,
  } from "./monacoBosScript.js";
  import { studioStore } from "../stores/studioStore.svelte.js";
  import { StudioApi } from "../stores/studioApi.js";
  import CodeunitRunnerPanel from "./CodeunitRunnerPanel.svelte";

  let {
    content = $bindable(""),
    objectName = "",
    objectType = "table",
    packageName = "bos.app",
    theme = "dark",
    focusLine = 0,
    detailsLoaded = true,
    onApplySuccess = null,
    onDesign = null,
    onChange = null,
  } = $props();

  let editorContainer = $state(null);
  let editorInstance = null;
  let validatorController = null;
  let isInternalEdit = false;
  let isFormattingSilent = false;

  let activeTab = $state("source"); // 'source' | 'ddl' | 'ir' | 'dts'
  let isRunnerOpen = $state(false);
  let selectedLanguage = $state("bos-script"); // 'bos-script' | 'typescript'
  let wordWrapEnabled = $state(false);
  let minimapEnabled = $state(true);

  // Cursor & Outline state
  let cursorLine = $state(1);
  let cursorColumn = $state(1);
  let selectionLength = $state(0);
  let documentSymbols = $state([]);
  let selectedOutlineLine = $state("");
  let selectedSnippetId = $state("");

  // Compilation & Diagnostics state
  let isCompiling = $state(false);
  let actionNotice = $state(null);
  let compileStatus = $state("idle"); // 'idle' | 'compiling' | 'success' | 'error'
  let compileMessage = $state("");
  let compiledDdl = $state("");
  let schemaSteps = $state([]);
  let blockedSteps = $state([]);
  let compiledIr = $state(null);
  let diagnostics = $state([]);
  let ambientDtsText = $state("");
  let ambientTableCount = $state(0);

  let errorCount = $derived(diagnostics.filter((d) => d.severity === "error").length);
  let warningCount = $derived(diagnostics.filter((d) => d.severity === "warning").length);

  const statusLeading = $derived([
    {
      id: "problems",
      label: `${errorCount} Errors, ${warningCount} Warnings`,
      tone: errorCount > 0 ? "danger" : warningCount > 0 ? "warning" : "success",
    },
    {
      id: "package",
      label: `pkg: ${packageName}`,
      tone: "neutral"
    },
    {
      id: "intellisense",
      label: `IntelliSense: ${ambientTableCount > 0 ? `${ambientTableCount} Models` : "Active"}`,
      tone: "info",
      onClick: handleRefreshAmbientDts
    }
  ]);

  const statusTrailing = $derived([
    {
      id: "cursor",
      label: `Ln ${cursorLine}, Col ${cursorColumn}${selectionLength > 0 ? ` (${selectionLength} selected)` : ""}`,
      tone: "neutral"
    },
    {
      id: "wrap",
      label: wordWrapEnabled ? "Wrap: On" : "Wrap: Off",
      tone: wordWrapEnabled ? "info" : "neutral",
      onClick: toggleWordWrap
    },
    {
      id: "minimap",
      label: minimapEnabled ? "Minimap: On" : "Minimap: Off",
      tone: minimapEnabled ? "info" : "neutral",
      onClick: toggleMinimap
    },
    {
      id: "lang",
      label: selectedLanguage === "bos-script" ? "BOS-Script (+TS)" : "TypeScript",
      tone: "info",
      onClick: () => handleLanguageSwitch(selectedLanguage === "bos-script" ? "typescript" : "bos-script")
    }
  ]);

  const QUICK_SNIPPETS = [
    {
      id: "kind-scaffold",
      label: "Scaffold for this object kind",
      code: "",
    },
    {
      id: "page-group",
      label: "Page Group (Card Section)",
      code: '        group(Details) {\n            caption = "Details";\n            field(code) { caption = "Code"; }\n            field(name) { caption = "Name"; }\n        }\n',
    },
    {
      id: "page-field",
      label: "Page Field",
      code: '            field(status) {\n                caption = "Status";\n                editable = true;\n            }\n',
    },
    {
      id: "page-repeater",
      label: "Page Repeater (Grid Lines)",
      code: '        repeater(Lines) {\n            caption = "Lines";\n            field(line_no) { caption = "Line No"; }\n            field(description) { caption = "Description"; }\n            field(amount) { caption = "Amount"; }\n        }\n',
    },
    {
      id: "page-part",
      label: "Page Part / Factbox",
      code: '        part(FactBox, CustomerFactbox) {\n            caption = "Customer Details";\n            subPageLink {\n                customer_id = rec.id;\n            }\n        }\n',
    },
    {
      id: "page-action",
      label: "Page Action",
      code: '        action(Post) {\n            caption = "Post Document";\n            onAction(rec, ctx) {\n                ctx.ui.toast("Posted", "success");\n            }\n        }\n',
    },
    {
      id: "ext-addlast",
      label: "Page Extension addLast",
      code: '        addLast(Content) {\n            group(CustomDetails) {\n                caption = "Custom Details";\n                field(custom_tag) { caption = "Custom Tag"; }\n            }\n        }\n',
    },
    {
      id: "ext-addafter",
      label: "Page Extension addAfter",
      code: '        addAfter(General) {\n            group(Audit) {\n                caption = "Audit Trail";\n                field(audit_note) { caption = "Audit Note"; }\n            }\n        }\n',
    },
    {
      id: "ext-modify",
      label: "Page Extension modify",
      code: '        modify(name) {\n            caption = "Legal Name";\n            editable = false;\n        }\n',
    },
    {
      id: "field",
      label: "Table Field (Column)",
      code: '    new_field: String(100) notNull default("");\n',
    },
    {
      id: "flowfield",
      label: "FlowField (Calculated Subquery)",
      code: "    total_amount: Decimal(18, 2) flowField(sum(SalesLine.line_amount where (document_id == this.id)));\n",
    },
    {
      id: "validate",
      label: "Logic companion field validation",
      code: '    validate amount(val) {\n        if (val < 0) {\n            error("Amount cannot be negative");\n        }\n    }\n',
    },
    {
      id: "triggers",
      label: "Logic companion triggers (onInsert / onModify)",
      code: '    onInsert(rec, ctx) {\n        ctx.ui.toast("Inserting record", "info");\n    }\n\n    onModify(rec, xRec, ctx) {\n        // Compare rec vs xRec\n    }\n',
    },
    {
      id: "procedure",
      label: "Codeunit Procedure",
      code: '    procedure processDocument(rec: any): boolean {\n        ctx.ui.toast("Processing " + rec.id, "info");\n        return true;\n    }\n',
    },
    {
      id: "businessevent",
      label: "@businessEvent Procedure",
      code: '    @businessEvent\n    procedure onAfterPost(rec: any) {\n        ctx.events.publish("document.posted", { id: rec.id });\n    }\n',
    },
    {
      id: "pushdown",
      label: "@pushdown AMDP Procedure (PL/pgSQL)",
      code: "    @pushdown\n    procedure recalculateTotals(customerId: UUID) {\n        UPDATE customer SET updated_at = NOW() WHERE id = customerId;\n    }\n",
    },
    {
      id: "transition",
      label: "State Machine Transition",
      code: "    transition release from Draft to Released {\n        guard(rec) {\n            return true;\n        }\n    }\n",
    },
    {
      id: "navmenu",
      label: "NavMenu (Navigation Menu)",
      code: 'navmenu AppNavigation {\n    caption = "Main Workspace";\n    role = "SUPER";\n\n    group(GeneralOperations) {\n        caption = "Operations";\n        item(OverviewItem) {\n            caption = "Overview";\n            page = "UserList";\n            icon = "Layout";\n        }\n    }\n}\n',
    },
  ];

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

  function collectNestedNames(nodes, out) {
    if (!Array.isArray(nodes)) return;
    for (const node of nodes) {
      if (!node) continue;
      if (typeof node === "string") {
        out.push(node);
        continue;
      }
      if (node.name) out.push(node.name);
      if (Array.isArray(node.children)) collectNestedNames(node.children, out);
      if (Array.isArray(node.controls)) collectNestedNames(node.controls, out);
      if (Array.isArray(node.items)) collectNestedNames(node.items, out);
      if (Array.isArray(node.actions)) collectNestedNames(node.actions, out);
    }
  }

  async function hydrateCatalogIntelliSense() {
    try {
      const cat = studioStore.catalog || [];
      const tables = [];
      const enums = [];
      const codeunits = [];
      const interfaces = [];
      const pages = [];
      const views = [];
      const queries = [];
      const reports = [];
      const statemachines = [];
      const permissionsets = [];
      const navmenus = [];

      for (const o of cat) {
        if (!o) continue;
        const name = o.name || o.object_name;
        const type = (o.object_type || "").toLowerCase();
        const def = o.definition && typeof o.definition === "object" ? o.definition : {};
        if (!name) continue;

        if (type === "table") {
          const pkSet = new Set((def.primary_key || []).map((k) => String(k).toLowerCase()));
          const colFields = Array.isArray(def.columns)
            ? def.columns.map((c) => ({
                name: c.name || c.column_name,
                data_type: c.data_type || c.sql_type || c.type || "any",
                is_primary_key: Boolean(c.is_primary_key || pkSet.has(String(c.name || c.column_name || "").toLowerCase())),
                is_flow_field: false,
              }))
            : [];
          const flowFields = Array.isArray(def.flow_fields)
            ? def.flow_fields.map((ff) => ({
                name: ff.name,
                data_type: ff.data_type || "Decimal",
                is_primary_key: false,
                is_flow_field: true,
              }))
            : [];
          const fields = Array.isArray(o.fields) && o.fields.length > 0 ? o.fields : [...colFields, ...flowFields];
          tables.push({ name, fields });
        } else if (type === "enum") {
          const vals = Array.isArray(o.values) && o.values.length > 0
            ? o.values
            : (Array.isArray(def.members) ? def.members.map((m) => (typeof m === "string" ? m : m?.name)).filter(Boolean) : []);
          enums.push({ name, values: vals });
        } else if (type === "codeunit") {
          const rawMethods = Array.isArray(o.methods) && o.methods.length > 0 ? o.methods : (def.methods || []);
          const methods = rawMethods
            .filter((m) => m && m.name && m.is_public !== false)
            .map((m) => ({
              name: m.name,
              params: Array.isArray(m.params)
                ? m.params.map((p) => (Array.isArray(p) ? `${p[0]}: ${p[1] || "any"}` : `${p.name || p}: ${p.type || p.sql_type || "any"}`)).join(", ")
                : (m.params || ""),
              return_type: m.return_type || "any",
            }));
          codeunits.push({ name, methods });
        } else if (type === "interface") {
          interfaces.push({ name, methods: o.methods || def.methods || [] });
        } else if (type === "page") {
          const controls = [];
          const actions = [];
          collectNestedNames(def.layout || def.areas || def.controls || [], controls);
          collectNestedNames(def.actions || [], actions);
          pages.push({
            name,
            source_table: o.source_table || def.source_table || def.sourceTable || null,
            page_type: o.page_type || def.page_type || def.pageType || "Card",
            controls: Array.from(new Set(controls)),
            actions: Array.from(new Set(actions)),
          });
        } else if (type === "view") {
          views.push({
            name,
            source_table: def.from || def.source_table || null,
            fields: def.select || o.fields || [],
          });
        } else if (type === "query") {
          queries.push({
            name,
            source_table: def.source_table || def.sourceTable || null,
            columns: def.columns || [],
          });
        } else if (type === "report") {
          reports.push({
            name,
            source_table: def.source_table || def.dataset || def.sourceTable || null,
            dataitems: def.dataitems || def.data_items || [],
            parameters: def.parameters || [],
          });
        } else if (type === "statemachine") {
          const states = Array.isArray(def.states)
            ? def.states.map((s) => (typeof s === "string" ? s : s?.name)).filter(Boolean)
            : [];
          const transitions = Array.isArray(def.transitions)
            ? def.transitions.map((t) => (typeof t === "string" ? t : t?.name)).filter(Boolean)
            : [];
          statemachines.push({
            name,
            target_table: def.table || def.target_table || null,
            field_name: def.field || def.field_name || null,
            states,
            transitions,
          });
        } else if (type === "permissionset") {
          permissionsets.push({ name, permissions: def.permissions || [] });
        } else if (type === "navmenu" || type === "menu") {
          navmenus.push({ name, role: def.role || null, items: def.items || def.groups || [] });
        }
      }

      updateBosScriptCatalogContext({
        tables,
        enums,
        codeunits,
        interfaces,
        pages,
        views,
        queries,
        reports,
        statemachines,
        permissionsets,
        navmenus,
        replace: true,
      });

      // Ensure ambient.d.ts is hydrated first, then fetch schema only for targetTable or tables missing fields
      await syncAmbientDts(monaco);
      const docCtx = parseDocumentSymbolsAndContext(content || "");
      const targetTbl = docCtx.targetTable || (objectType === "table" ? objectName : null);
      const tableNamesToHydrate = new Set([
        ...tables
          .map((t) => t.name)
          .filter((n) => n && !(liveWorkspaceCatalog.tables.get(n)?.fields?.length > 0)),
        ...(targetTbl ? [targetTbl] : []),
      ]);

      await Promise.all(
        Array.from(tableNamesToHydrate).map(async (tblName) => {
          try {
            const schema = await StudioApi.getTableSchema(tblName);
            if (schema && Array.isArray(schema.fields || schema.columns)) {
              registerTableSchemaForIntelliSense(tblName, schema.fields || schema.columns);
            }
          } catch {
            // Table may be a new unsaved draft
          }
        })
      );
    } catch {
      // Non-fatal
    }
  }

  function refreshOutline(sourceText) {
    const parsed = parseDocumentSymbolsAndContext(sourceText || "");
    // Live cross-tab schema sync: when editing a `table` or `tableextension`, immediately register its fields
    // into `liveWorkspaceCatalog` so switching to a `tablelogic` or `codeunit` tab has instant field completions!
    if (
      parsed.targetTable &&
      parsed.localFields.length > 0 &&
      parsed.currentMetaObject &&
      ["table", "tableextension"].includes(parsed.currentMetaObject.kind)
    ) {
      registerTableSchemaForIntelliSense(parsed.targetTable, parsed.localFields);
    }

    const flat = [];
    for (const sym of parsed.symbols) {
      flat.push({
        label: `${sym.kind}: ${sym.name}`,
        line: sym.line,
      });
      for (const ch of sym.children || []) {
        flat.push({
          label: `  ↳ ${ch.name} (${ch.detail || ch.kind})`,
          line: ch.line,
        });
      }
    }
    documentSymbols = flat;
  }

  onMount(() => {
    configureWorkerEnvironment();
    setupMonacoEnvironment(monaco);
    setAvailableIconsForIntelliSense(ICON_NAMES);
    setBosScriptOpenObjectHandler((name, mode, type) => {
      studioStore.openObject(name, mode, type);
    });

    const selectedTheme = theme === "dark" ? "bos-dark" : "bos-light";
    // Never invent a wrong-target stub while meta details are still loading.
    // Boilerplate is only for brand-new drafts after detailsLoaded confirms no saved source.
    let initialValue = content || "";
    if (!initialValue.trim() && detailsLoaded) {
      initialValue = getBoilerplate(objectType, objectName);
      content = initialValue;
    }

    if (!editorContainer || !editorContainer.isConnected) {
      return;
    }

    editorInstance = monaco.editor.create(editorContainer, {
      value: initialValue,
      language: selectedLanguage,
      theme: selectedTheme,
      automaticLayout: true,
      minimap: { enabled: minimapEnabled },
      wordWrap: wordWrapEnabled ? "on" : "off",
      fontFamily: "'Fira Code', 'JetBrains Mono', Consolas, monospace",
      fontSize: 13,
      lineHeight: 21,
      renderWhitespace: "selection",
      scrollBeyondLastLine: false,
      tabSize: 4,
      insertSpaces: true,
      bracketPairColorization: { enabled: true },
      guides: {
        bracketPairs: true,
        indentation: true,
      },
      wordBasedSuggestions: "off",
      suggest: {
        showWords: false,
        showSnippets: true,
        showMethods: true,
        showFields: true,
        showClasses: true,
        preview: true,
      },
      quickSuggestions: {
        other: true,
        comments: false,
        strings: true,
      },
      parameterHints: {
        enabled: true,
      },
      formatOnPaste: true,
      lightbulb: {
        enabled: "on",
      },
    });

    refreshOutline(initialValue);
    void hydrateCatalogIntelliSense();
    // Ensure initial loaded script is cleanly formatted without marking the tab dirty
    void handleFormatDocument({ silent: true });

    // Sync ambient .d.ts and record table count
    syncAmbientDts(monaco).then(() => {
      ambientDtsText = getLastAmbientDts() || "";
      const matches = ambientDtsText.match(/declare interface \w+Record/g);
      ambientTableCount = matches ? matches.length : 0;
    });

    // Set up live compiler & shadow TypeScript diagnostics
    validatorController = setupLiveDiagnosticMarkers(
      monaco,
      editorInstance,
      packageName,
      (stateUpdate) => {
        if (stateUpdate.isCompiling) {
          isCompiling = true;
          compileStatus = "compiling";
          return;
        }
        isCompiling = false;
        diagnostics = Array.isArray(stateUpdate.diagnostics) ? stateUpdate.diagnostics : [];
        compiledDdl = stateUpdate.ddl ?? compiledDdl;
        compiledIr = stateUpdate.ir ?? compiledIr;
        if (stateUpdate.schemaSync) {
          schemaSteps = stateUpdate.schemaSync.steps || [];
          blockedSteps = stateUpdate.schemaSync.blocked || [];
        }

        if (stateUpdate.isValid) {
          compileStatus = "success";
          compileMessage =
            warningCount > 0
              ? `Compiled with ${warningCount} warning(s).`
              : "Zero compilation errors. AST & PostgreSQL DDL synchronized.";
        } else {
          compileStatus = "error";
          compileMessage = stateUpdate.error || "Compilation failed with syntax or semantic errors.";
        }
      }
    );

    // Content change listener
    editorInstance.onDidChangeModelContent(() => {
      const nextVal = editorInstance.getValue();
      const suppressDirty = isFormattingSilent;
      isInternalEdit = true;
      content = nextVal;
      if (onChange && !suppressDirty) onChange(nextVal);
      refreshOutline(nextVal);
      queueMicrotask(() => {
        isInternalEdit = false;
      });
    });

    // Cursor & selection listener
    editorInstance.onDidChangeCursorPosition((e) => {
      cursorLine = e.position.lineNumber;
      cursorColumn = e.position.column;
    });

    editorInstance.onDidChangeCursorSelection((e) => {
      const model = editorInstance.getModel();
      if (model) {
        selectionLength = model.getValueInRange(e.selection).length;
      }
    });

    // Apply stays on the studio command bar. Format remains a code-studio action.

    editorInstance.addCommand(
      monaco.KeyMod.Shift | monaco.KeyMod.Alt | monaco.KeyCode.KeyF,
      () => {
        handleFormatDocument();
      }
    );

    if (focusLine > 0) {
      jumpToLine(focusLine);
    }
  });

  onDestroy(() => {
    if (validatorController) {
      validatorController.dispose();
      validatorController = null;
    }
    if (editorInstance) {
      editorInstance.dispose();
      editorInstance = null;
    }
  });

  // Re-hydrate catalog IntelliSense whenever the studio catalog finishes loading or changes
  $effect(() => {
    const _catLen = studioStore.catalog?.length || 0;
    if (editorInstance) {
      void hydrateCatalogIntelliSense();
    }
  });

  // Sync external `content` updates (e.g. when async `loadObjectDetails` finishes or TableDesigner updates sourceCode)
  $effect(() => {
    const incoming = content;
    const loaded = detailsLoaded;
    if (!editorInstance || isInternalEdit) return;
    if (typeof incoming === "string" && incoming.trim().length > 0) {
      const currentVal = editorInstance.getValue();
      if (incoming !== currentVal) {
        const pos = editorInstance.getPosition();
        isFormattingSilent = true;
        editorInstance.setValue(incoming);
        isFormattingSilent = false;
        if (pos) editorInstance.setPosition(pos);
        refreshOutline(incoming);
        void handleFormatDocument({ silent: true });
        if (validatorController) {
          validatorController.triggerValidation();
        }
      }
      return;
    }
    // Details finished loading with empty source: only then seed boilerplate for new drafts.
    if (loaded && !String(incoming || "").trim() && !String(editorInstance.getValue() || "").trim()) {
      const stub = getBoilerplate(objectType, objectName);
      isFormattingSilent = true;
      editorInstance.setValue(stub);
      isFormattingSilent = false;
      content = stub;
      refreshOutline(stub);
    }
  });

  // Theme reactive effect
  $effect(() => {
    if (editorInstance) {
      monaco.editor.setTheme(theme === "dark" ? "bos-dark" : "bos-light");
    }
  });

  // Refresh ambient tab when opened so it never sticks on "Loading..."
  $effect(() => {
    if (activeTab !== "dts") return;
    void (async () => {
      await syncAmbientDts(monaco, !ambientDtsText);
      ambientDtsText = getLastAmbientDts() || ambientDtsText || "// Ambient declarations unavailable.";
      const matches = ambientDtsText.match(/declare interface \w+Record/g);
      ambientTableCount = matches ? matches.length : 0;
    })();
  });

  // Focus line reactive effect
  $effect(() => {
    if (editorInstance && focusLine > 0) {
      jumpToLine(focusLine);
    }
  });

  function getDefaultCatalogTable(fallback = "Record", pkg = packageName) {
    const cat = studioStore.catalog || [];
    const pkgTbl = cat.find((o) => o.object_type === "table" && (o.package_name === pkg || o.package === pkg));
    if (pkgTbl) return pkgTbl.name || pkgTbl.object_name;
    const firstTbl = cat.find((o) => o.object_type === "table");
    return firstTbl?.name || firstTbl?.object_name || fallback;
  }

  function getDefaultCatalogPage(fallback = "CustomerCard", pkg = packageName) {
    const cat = studioStore.catalog || [];
    const pkgPage = cat.find((o) => o.object_type === "page" && (o.package_name === pkg || o.package === pkg));
    if (pkgPage) return pkgPage.name || pkgPage.object_name;
    const firstPage = cat.find((o) => o.object_type === "page");
    return firstPage?.name || firstPage?.object_name || fallback;
  }

  function getDefaultCatalogEnum(fallback = "OrderStatus", pkg = packageName) {
    const cat = studioStore.catalog || [];
    const pkgEnum = cat.find((o) => o.object_type === "enum" && (o.package_name === pkg || o.package === pkg));
    if (pkgEnum) return pkgEnum.name || pkgEnum.object_name;
    const firstEnum = cat.find((o) => o.object_type === "enum");
    return firstEnum?.name || firstEnum?.object_name || fallback;
  }

  function getBoilerplate(type, name) {
    const safeName = (name || "NewObject").replace(/[^A-Za-z0-9_]/g, "");
    return scaffoldBos(type, safeName, {
      table: getDefaultCatalogTable(safeName),
      page: getDefaultCatalogPage("CustomerCard"),
      enumName: getDefaultCatalogEnum("OrderStatus"),
    });
  }

  async function triggerCompileImmediately() {
    await handleFormatDocument();
    if (validatorController) {
      validatorController.triggerValidation();
    }
    actionNotice = {
      tone: "info",
      title: "Checked, not saved",
      message: "Compile only checks this script. The event stays in the editor until you Apply.",
    };
  }

  function serverMessage(data, fallback) {
    if (typeof data?.message === "string" && data.message.trim()) return data.message;
    if (typeof data?.error === "string" && data.error.trim()) return data.error;
    return fallback;
  }

  async function handleFormatDocument(options = {}) {
    if (!editorInstance) return "";
    const model = editorInstance.getModel();
    if (!model) return "";
    const language = model.getLanguageId();
    const original = model.getValue();
    const formatted = language === "bos-script"
      ? await formatBosScriptSource(original)
      : await formatTypeScriptSource(original, language === "javascript" ? "babel" : "typescript");
    if (formatted === original) return original;
    const position = editorInstance.getPosition();
    if (options.silent) isFormattingSilent = true;
    try {
      editorInstance.executeEdits("prettier", [
        {
          range: model.getFullModelRange(),
          text: formatted,
          forceMoveMarkers: true,
        },
      ]);
      if (position) editorInstance.setPosition(position);
      editorInstance.pushUndoStop();
    } finally {
      if (options.silent) isFormattingSilent = false;
    }
    return formatted;
  }

  function handleFindReplace() {
    if (!editorInstance) return;
    editorInstance.focus();
    editorInstance.trigger("toolbar", "actions.find", null);
  }

  function handleLanguageSwitch(newLang) {
    selectedLanguage = newLang;
    if (editorInstance) {
      const model = editorInstance.getModel();
      if (model) {
        monaco.editor.setModelLanguage(model, newLang);
      }
    }
  }

  function toggleWordWrap() {
    wordWrapEnabled = !wordWrapEnabled;
    if (editorInstance) {
      editorInstance.updateOptions({ wordWrap: wordWrapEnabled ? "on" : "off" });
    }
  }

  function toggleMinimap() {
    minimapEnabled = !minimapEnabled;
    if (editorInstance) {
      editorInstance.updateOptions({ minimap: { enabled: minimapEnabled } });
    }
  }

  function handleInsertSnippet(snippetId) {
    if (!snippetId || !editorInstance) return;
    const snip = QUICK_SNIPPETS.find((s) => s.id === snippetId);
    if (snip?.id === "kind-scaffold") {
      snip.code = scaffoldBos(objectType, objectName || "NewObject");
    }
    selectedSnippetId = "";
    if (!snip) return;

    const pos = editorInstance.getPosition() || { lineNumber: 2, column: 1 };
    editorInstance.executeEdits("snippet-insert", [
      {
        range: new monaco.Range(pos.lineNumber, pos.column, pos.lineNumber, pos.column),
        text: snip.code,
        forceMoveMarkers: true,
      },
    ]);
    editorInstance.focus();
  }

  async function handleRefreshAmbientDts() {
    await syncAmbientDts(monaco, true);
    ambientDtsText = getLastAmbientDts();
    const matches = ambientDtsText.match(/declare interface \w+Record/g);
    ambientTableCount = matches ? matches.length : 0;
    if (validatorController) validatorController.triggerValidation();
  }

  export function jumpToLine(lineNumber, column = 1) {
    if (!editorInstance || !lineNumber) return;
    activeTab = "source";
    const model = editorInstance.getModel();
    const safeLine = model ? Math.min(Math.max(1, lineNumber), model.getLineCount()) : lineNumber;
    const lineText = model?.getLineContent(safeLine) || "";
    const brace = lineText.indexOf("{");
    const targetCol = column > 1 ? column : brace >= 0 ? brace + 2 : 1;

    editorInstance.setPosition({ lineNumber: safeLine, column: targetCol });
    editorInstance.revealLineInCenter(safeLine);
    editorInstance.focus();
  }
</script>

<div class="h-full w-full flex-1 min-w-0 flex flex-col bg-white dark:bg-slate-950 border border-slate-200 dark:border-slate-800 rounded-xl overflow-hidden">
  <!-- Primary IDE Toolbar -->
  <Toolbar label="Code studio" class="flex-wrap gap-y-1.5 h-auto min-h-10 py-1.5">
    <Tabs
      bind:value={activeTab}
      variant="segmented"
      items={[
        { id: "source", label: "Source (.bos)" },
        { id: "ddl", label: "SQL DDL" },
        { id: "ir", label: "AST / IR" },
        { id: "dts", label: "Ambient .d.ts" },
      ]}
    />

    <!-- Symbol Outline Quick-Jumper -->
    {#if documentSymbols.length > 0 && activeTab === "source"}
      <div class="relative flex items-center">
        <ListTree class="w-3.5 h-3.5 text-slate-400 absolute left-2 pointer-events-none" />
        <select
          aria-label="Symbol Outline"
          bind:value={selectedOutlineLine}
          onchange={(e) => {
            const ln = parseInt(e.currentTarget.value, 10);
            selectedOutlineLine = "";
            if (!isNaN(ln)) jumpToLine(ln, 1);
          }}
          class="h-7 pl-7 pr-6 max-w-[9.5rem] truncate text-xs rounded-md bg-slate-100 dark:bg-slate-900 border border-slate-200 dark:border-slate-800 text-slate-700 dark:text-slate-200 focus:outline-none focus:ring-1 focus:ring-sky-500"
        >
          <option value="">Outline ({documentSymbols.length})</option>
          {#each documentSymbols as sym}
            <option value={sym.line}>{sym.label} (Ln {sym.line})</option>
          {/each}
        </select>
      </div>
    {/if}

    <!-- Insert Snippet Dropdown -->
    {#if activeTab === "source"}
      <select
        aria-label="Insert BOS Snippet"
        bind:value={selectedSnippetId}
        onchange={(e) => handleInsertSnippet(e.currentTarget.value)}
        class="h-7 px-2 max-w-[8.5rem] truncate text-xs rounded-md bg-slate-100 dark:bg-slate-900 border border-slate-200 dark:border-slate-800 text-slate-700 dark:text-slate-200 focus:outline-none focus:ring-1 focus:ring-sky-500"
      >
        <option value="">+ Snippet</option>
        {#each QUICK_SNIPPETS as snip}
          <option value={snip.id}>{snip.label}</option>
        {/each}
      </select>

      <Button size="xs" variant="ghost" icon={Wand2} title="Format with Prettier (Shift+Alt+F)" onclick={handleFormatDocument}>
        Format
      </Button>
      <Button size="xs" variant="ghost" icon={Search} title="Find & Replace (Ctrl+F)" onclick={handleFindReplace}>
        Find
      </Button>
    {/if}

    <span class="flex-1"></span>

  </Toolbar>

  {#if actionNotice}
    <div class="px-3 pt-2">
      <Banner
        tone={actionNotice.tone}
        title={actionNotice.title}
        dismissible
        onDismiss={() => (actionNotice = null)}
      >
        {actionNotice.message}
      </Banner>
    </div>
  {/if}

  <!-- Main Editor & Inspection Viewport -->
  <div class="flex-1 relative min-h-0 flex flex-col">
    <div class="flex-1 relative min-h-0">
      <!-- Monaco Editor Container -->
      <div
        bind:this={editorContainer}
        class="w-full h-full {activeTab === 'source' ? 'block' : 'hidden'}"
      ></div>

      <!-- PostgreSQL DDL Tab -->
      {#if activeTab === "ddl"}
        <div class="w-full h-full p-4 overflow-auto bg-slate-950 text-slate-200 font-mono text-xs">
          <div class="flex items-center justify-between pb-2 mb-3 border-b border-slate-800 text-slate-400">
            <span>Target Database: PostgreSQL 18.4 (Compiled via bosc-codegen-db)</span>
            <span class="text-[10px] text-slate-500">Idempotent Atomic DDL Migration</span>
          </div>
          {#if compiledDdl}
            <pre class="whitespace-pre-wrap text-emerald-400 leading-relaxed">{compiledDdl}</pre>
          {:else}
            <p class="text-slate-500 italic">Compile the script to generate DDL.</p>
          {/if}
          {#if schemaSteps.length || blockedSteps.length}
            <div class="mt-4 space-y-2">
              {#each schemaSteps as step}
                <p class="text-[11px]"><span class="text-emerald-300">{step.risk}</span> {step.action}: {step.description}</p>
              {/each}
              {#each blockedSteps as step}
                <p class="text-[11px] text-rose-300">blocked {step.action}: {step.description}</p>
              {/each}
            </div>
          {/if}
        </div>
      {/if}

      <!-- Compiled IR AST Tab -->
      {#if activeTab === "ir"}
        <div class="w-full h-full p-4 overflow-auto bg-slate-950 text-slate-200 font-mono text-xs">
          <div class="flex items-center justify-between pb-2 mb-3 border-b border-slate-800 text-slate-400">
            <span>Intermediate Representation (JSONB definition_ir)</span>
            <span class="text-[10px] text-slate-500">bosc-ir schema</span>
          </div>
          {#if compiledIr}
            <pre class="whitespace-pre-wrap text-sky-400 leading-relaxed">{JSON.stringify(compiledIr, null, 2)}</pre>
          {:else}
            <p class="text-slate-500 italic">No IR AST generated yet.</p>
          {/if}
        </div>
      {/if}

      <!-- Live Ambient TypeScript Declarations (.d.ts) Tab -->
      {#if activeTab === "dts"}
        <div class="w-full h-full p-4 overflow-auto bg-slate-950 text-slate-200 font-mono text-xs">
          <div class="flex items-center justify-between pb-2 mb-3 border-b border-slate-800 text-slate-400">
            <span>Live Catalog Ambient TypeScript Declarations (`/api/meta/ambient.d.ts`)</span>
            <Button size="xs" variant="secondary" icon={RefreshCw} onclick={handleRefreshAmbientDts}>
              Refresh .d.ts
            </Button>
          </div>
          {#if ambientDtsText}
            <pre class="whitespace-pre-wrap text-amber-300 leading-relaxed">{ambientDtsText}</pre>
          {:else}
            <p class="text-slate-500 italic">Loading ambient TypeScript declarations...</p>
          {/if}
        </div>
      {/if}
    </div>

  </div>

  <!-- Embedded QuickJS Live Runner -->
  <CodeunitRunnerPanel
    codeunitName={objectName}
    sourceCode={content}
    bind:isOpen={isRunnerOpen}
    onJumpToLine={(ln) => jumpToLine(ln, 1)}
  />

  <!-- IDE Status Footer Bar -->
  <StatusBar leading={statusLeading} trailing={statusTrailing} />
</div>
