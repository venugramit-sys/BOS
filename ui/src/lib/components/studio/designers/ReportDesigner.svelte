<script>
  /**
   * Enterprise Visual Report Designer (Svelte 5 runes).
   * Production-grade WYSIWYG report designer with 4 modes:
   * - [Layout Design]: Interactive banded canvas with mm rulers, auto-layout, dataset field quick-insert, drag & resize, and live Property Inspector.
   * - [Dataset & Joins]: Tree hierarchy of DataSources & nested DataItems, parent links, catalog table schema picker, and column mapping.
   * - [Request Page]: Interactive parameter builder, requestFilterFields configurator, and live prompt preview.
   * - [Split Code]: True side-by-side WYSIWYG Canvas + Bidirectional Monaco code editor.
   */
  import { onMount } from "svelte";
  import {
    Layout, Database, Sliders, Code2, Play, Save, Plus, Trash2,
    Eye, Download, Upload, Check, ZoomIn, ZoomOut,
    Layers, Tag, QrCode, Sparkles,
    ChevronRight, ChevronDown, ArrowDownRight, Type, Wand2, Columns, Link2, Filter,
    Image as ImageIcon, BarChart3, Table2, SquareCheck, Box
  } from "lucide-svelte";
  import { Badge } from "$lib/bos-ui/index.js";
  import MonacoCodeStudio from "../code-editor/MonacoCodeStudio.svelte";
  import ReportViewer from "../../../components/reports/ReportViewer.svelte";
  import ReportPropertyPanel from "./report/ReportPropertyPanel.svelte";
  import AddDataItemModal from "./report/AddDataItemModal.svelte";
  import AddColumnModal from "./report/AddColumnModal.svelte";
  import AddBandModal from "./report/AddBandModal.svelte";
  import ExpressionBuilder from "./report/ExpressionBuilder.svelte";
  import { generateReportBosScript, buildAutoLayoutOps } from "./report/reportModel.js";
  import { studioStore } from "../stores/studioStore.svelte.js";
  import { StudioApi } from "../stores/studioApi.js";

  let {
    reportName = "",
    sourceCode = "",
    packageName = "bos.app",
    details = null,
    onSourceChange = null,
    onJumpToCode = null,
    isDirty = $bindable(false),
    mode = $bindable("design"),
    theme = "light",
  } = $props();

  let activeTab = $state("layout"); // "layout" | "dataset" | "requestpage" | "code"
  let splitCodeView = $state(true); // true = Side-by-Side Canvas + Code, false = Full Code
  let showSampleData = $state(false); // Toggle between [=Series.code] and realistic sample preview
  let loading = $state(false);
  let isSaving = $state(false);
  let error = $state(null);
  let statusNotice = $state(null);
  let outline = $state(null);
  let compiledReport = $state(null);
  let propertySchema = $state(null);
  let lastParsedSource = $state("");

  // Selection state
  let selectedNode = $state(null); // { type: 'control' | 'band' | 'report', control, band, report, bandName, layoutName }
  let selectedBandName = $state("Detail");
  let zoomLevel = $state(1.0);
  let isPreviewModalOpen = $state(false);
  $effect(() => {
    if (mode === "preview") isPreviewModalOpen = true;
  });

  // Modals state
  let isAddDataItemModalOpen = $state(false);
  let isAddColumnModalOpen = $state(false);
  let isAddBandModalOpen = $state(false);
  let targetDataItemForColumn = $state(null);
  let targetDataItemTableFields = $state([]);

  // Request Page Parameter Builder state
  let newParamName = $state("");
  let newParamType = $state("String");
  let newParamCaption = $state("");
  let newParamDefault = $state("");
  let filterFieldsDraft = $state({});

  let historyStack = $state([]);
  let redoStack = $state([]);
  let fileInputRef = $state(null);

  // Dragging / Resizing interaction state
  let draggingControl = $state(null);
  let dragOffset = $state({ x: 0, y: 0, w: 0, h: 0 });
  let showPropertyPanel = $state(typeof window === "undefined" || window.innerWidth >= 1280);

  const MM_TO_PX = 3.7795; // 1mm ≈ 3.78px at 96 DPI

  function showNotice(title, tone = "success") {
    statusNotice = { title, tone };
    setTimeout(() => {
      if (statusNotice?.title === title) statusNotice = null;
    }, 3500);
  }

  function pushHistory(source) {
    if (!source) return;
    historyStack = [...historyStack, source].slice(-30);
    redoStack = [];
  }

  function handleUndo() {
    if (historyStack.length === 0) return;
    const prev = historyStack[historyStack.length - 1];
    historyStack = historyStack.slice(0, -1);
    redoStack = [...redoStack, sourceCode];
    sourceCode = prev;
    onSourceChange?.(prev);
    isDirty = true;
    parseSource();
  }

  function handleRedo() {
    if (redoStack.length === 0) return;
    const next = redoStack[redoStack.length - 1];
    redoStack = redoStack.slice(0, -1);
    historyStack = [...historyStack, sourceCode];
    sourceCode = next;
    onSourceChange?.(next);
    isDirty = true;
    parseSource();
  }

  // Active Report Outline & Layout
  let currentReportOutline = $derived(
    outline?.reports?.find((r) => r.name.toLowerCase() === reportName.toLowerCase()) ||
    outline?.reports?.[0] || null
  );

  let activeLayout = $derived(
    currentReportOutline?.layouts?.[0] ||
    compiledReport?.rendering?.[0] ||
    compiledReport?.layouts?.[0] ||
    details?.definition?.rendering?.[0] ||
    details?.definition?.layouts?.[0] ||
    null
  );

  let activeLayoutName = $derived(
    activeLayout?.name || "Main"
  );

  let activeBands = $derived(
    activeLayout?.bands || []
  );

  let totalControlsCount = $derived(
    activeBands.reduce((acc, b) => acc + ((b.controls || []).length), 0)
  );

  // Flatten all DataItems (including nested child items) for sidebar & modals
  function flattenDataItems(items, depth = 0, parentName = null) {
    const result = [];
    for (const di of items || []) {
      result.push({ ...di, depth, parentName });
      const children = di.items || di.data_items || [];
      if (children.length > 0) {
        result.push(...flattenDataItems(children, depth + 1, di.name));
      }
    }
    return result;
  }

  let rawDataset = $derived(
    (currentReportOutline?.dataset?.length ? currentReportOutline.dataset : null) ||
    compiledReport?.data_items ||
    details?.definition?.data_items ||
    []
  );

  let flatDataset = $derived(flattenDataItems(rawDataset));

  let reportParameters = $derived(
    (currentReportOutline?.parameters?.length ? currentReportOutline.parameters : null) ||
    compiledReport?.parameters ||
    details?.definition?.parameters ||
    []
  );

  let reportCaption = $derived(
    currentReportOutline?.props?.find((p) => p.name === "caption")?.value?.replace(/^"|"$/g, "") ||
    compiledReport?.caption ||
    details?.definition?.caption ||
    reportName
  );

  // Initialize and ensure source code exists
  onMount(() => {
    loadPropertySchema();
    initReportState();
    const undo = () => handleUndo();
    const redo = () => handleRedo();
    window.addEventListener("bos:studio-undo", undo);
    window.addEventListener("bos:studio-redo", redo);
    return () => {
      window.removeEventListener("bos:studio-undo", undo);
      window.removeEventListener("bos:studio-redo", redo);
    };
  });

  function createDefaultReportSource(name, pkg) {
    const safeName = name || "NewReport";
    return `report ${safeName} {\n    caption: "${humanizeLabel(safeName)}";\n    usageCategory: ReportsAndAnalysis;\n\n    dataset {\n    }\n\n    rendering {\n        layout(Default; BosLayout) {\n            pageHeader(height: "20mm") {\n            }\n            detail(height: "15mm") {\n            }\n            pageFooter(height: "12mm") {\n            }\n        }\n    }\n}\n`;
  }

  $effect(() => {
    if (activeBands.length > 0) {
      const exists = activeBands.some(b => (b.name || "").toLowerCase() === selectedBandName.toLowerCase());
      if (!exists) {
        const detailBand = activeBands.find(b => (b.band_type || b.type || b.name || '').toLowerCase().includes('detail'));
        selectedBandName = detailBand ? detailBand.name : activeBands[0].name;
      }
    }
  });

  $effect(() => {
    if (sourceCode && sourceCode !== lastParsedSource) {
      lastParsedSource = sourceCode;
      parseSource();
    } else if (!sourceCode && details?.definition) {
      const generated = generateReportBosScript(details.definition);
      if (generated) {
        sourceCode = generated;
        lastParsedSource = generated;
        onSourceChange?.(generated);
        parseSource();
      }
    }
  });

  async function initReportState() {
    if (sourceCode) {
      parseSource();
      return;
    }

    if (details?.definition) {
      const generated = generateReportBosScript(details.definition);
      if (generated) {
        sourceCode = generated;
        lastParsedSource = generated;
        onSourceChange?.(generated);
        parseSource();
        return;
      }
    }

    if (reportName) {
      await loadDefinitionFromServer();
    }
  }

  async function loadDefinitionFromServer() {
    loading = true;
    try {
      const res = await fetch(`/api/v1/reports/${encodeURIComponent(reportName)}/definition`);
      if (res.ok) {
        const data = await res.json();
        const def = data.report || data;
        compiledReport = def;
        if (!sourceCode) {
          const generated = generateReportBosScript(def);
          if (generated) {
            sourceCode = generated;
            lastParsedSource = generated;
            onSourceChange?.(generated);
            parseSource();
          }
        }
      }
    } catch (_) {
    } finally {
      if (!sourceCode) {
        const fallback = createDefaultReportSource(reportName, packageName);
        sourceCode = fallback;
        lastParsedSource = fallback;
        onSourceChange?.(fallback);
        parseSource();
      }
      loading = false;
    }
  }

  async function loadPropertySchema() {
    try {
      const res = await fetch("/api/v1/reports/property-schema");
      if (res.ok) {
        propertySchema = await res.json();
      }
    } catch (_) {}
  }

  async function parseSource() {
    if (!sourceCode) return;
    loading = true;
    error = null;
    try {
      const res = await fetch("/api/v1/reports/parse", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ source: sourceCode, package_name: packageName }),
      });
      if (!res.ok) throw new Error("Failed to parse report source");
      const data = await res.json();
      outline = data.outline;
      compiledReport = data.report;
      if (data.error) error = data.error;

      if (selectedNode) {
        syncSelectedNode();
      }
    } catch (e) {
      error = e.message;
    } finally {
      loading = false;
    }
  }

  function syncSelectedNode() {
    if (!selectedNode || !activeLayout) return;
    if (selectedNode.type === "control") {
      const band = activeLayout.bands?.find(b => b.name?.toLowerCase() === selectedNode.bandName?.toLowerCase());
      const ctrl = band?.controls?.find(c => c.name?.toLowerCase() === selectedNode.control?.name?.toLowerCase());
      if (ctrl && band) {
        selectedNode = {
          type: "control",
          control: ctrl,
          band,
          bandName: band.name,
          layoutName: activeLayout.name
        };
      }
    } else if (selectedNode.type === "band") {
      const band = activeLayout.bands?.find(b => b.name?.toLowerCase() === selectedNode.band?.name?.toLowerCase());
      if (band) {
        selectedNode = {
          type: "band",
          band,
          layoutName: activeLayout.name
        };
      }
    }
  }

  async function applyEditOps(opOrOps) {
    const ops = Array.isArray(opOrOps) ? opOrOps : [opOrOps];
    if (ops.length === 0) return;
    loading = true;
    error = null;
    try {
      const res = await fetch("/api/v1/reports/edit", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          source: sourceCode,
          report: reportName,
          ops,
          package_name: packageName,
        }),
      });
      if (!res.ok) {
        const errData = await res.json().catch(() => ({}));
        throw new Error(errData.error || errData.message || "Edit operation rejected");
      }
      const data = await res.json();
      pushHistory(sourceCode);
      sourceCode = data.source;
      lastParsedSource = data.source;
      outline = data.outline;
      compiledReport = data.report;
      if (data.error) error = data.error;
      isDirty = true;
      onSourceChange?.(sourceCode);
      syncSelectedNode();
    } catch (e) {
      error = e.message;
      showNotice(`Edit failed: ${e.message}`, "danger");
    } finally {
      loading = false;
    }
  }

  async function applyEditOp(op) {
    return applyEditOps([op]);
  }


  // Initialize Layout for reports without a layout block
  async function handleScaffoldLayout() {
    await applyEditOp({
      op: "addLayout",
      name: "Main",
      layout_type: "BosLayout",
      caption: `${reportName} Layout`
    });
    // Also auto-populate visual controls from dataset
    handleAutoLayout();
  }

  // 1-Click Auto-Layout from Dataset
  function handleAutoLayout() {
    const ops = buildAutoLayoutOps(
      activeLayoutName,
      activeBands,
      rawDataset,
      reportCaption,
      reportName
    );
    if (ops.length > 0) {
      applyEditOps(ops);
      showNotice("Auto-Layout generated from dataset columns", "success");
    }
  }

  // Compute smart non-overlapping coordinates for a new control in a band
  function computeNextControlPosition(bandObj, controlType) {
    const controls = bandObj?.controls || [];
    const defaultW =
      controlType === "line" ? 190
      : controlType === "barcode" || controlType === "image" ? 45
      : controlType === "pagebreak" ? 10
      : 38;
    const defaultH =
      controlType === "line" ? 1
      : controlType === "barcode" || controlType === "image" ? 14
      : controlType === "pagebreak" ? 2
      : 6;

    if (controls.length === 0) {
      return { x: 10, y: 3, w: defaultW, h: defaultH };
    }

    if (controlType === "line") {
      let maxBottom = 2;
      for (const c of controls) {
        const cy = parseDimensionMm(c.props?.find(p => p.name === "y")?.value || c.y, 2);
        const ch = parseDimensionMm(c.props?.find(p => p.name === "height")?.value || c.height, 6);
        maxBottom = Math.max(maxBottom, cy + ch);
      }
      return { x: 10, y: Math.round(maxBottom + 2), w: 190, h: 1 };
    }

    // Find bottom-most row of non-line controls
    let maxRowY = 2;
    for (const c of controls) {
      const cType = (c.control_type || c.type || "").toLowerCase();
      if (cType === "line") continue;
      const cy = parseDimensionMm(c.props?.find(p => p.name === "y")?.value || c.y, 2);
      if (cy > maxRowY) maxRowY = cy;
    }

    // Find right-most edge on that row (within 4mm vertical tolerance)
    let maxRightOnRow = 6;
    let maxBottomOverall = maxRowY + 6;
    for (const c of controls) {
      const cx = parseDimensionMm(c.props?.find(p => p.name === "x")?.value || c.x, 10);
      const cy = parseDimensionMm(c.props?.find(p => p.name === "y")?.value || c.y, 2);
      const cw = parseDimensionMm(c.props?.find(p => p.name === "width")?.value || c.width, 35);
      const ch = parseDimensionMm(c.props?.find(p => p.name === "height")?.value || c.height, 6);
      maxBottomOverall = Math.max(maxBottomOverall, cy + ch);
      if (Math.abs(cy - maxRowY) <= 4 && cw < 150) {
        maxRightOnRow = Math.max(maxRightOnRow, cx + cw);
      }
    }

    if (maxRightOnRow + 4 + defaultW <= 200) {
      return { x: Math.round(maxRightOnRow + 4), y: Math.round(maxRowY), w: defaultW, h: defaultH };
    }
    return { x: 10, y: Math.round(maxBottomOverall + 2), w: defaultW, h: defaultH };
  }

  // Insert Control Into Target Band
  function handleAddControl(bandName, controlType) {
    const targetBand = bandName || selectedBandName || activeBands[0]?.name || "Detail";
    const bandObj = activeBands.find(b => b.name?.toLowerCase() === targetBand.toLowerCase()) || activeBands[0];
    const pos = computeNextControlPosition(bandObj, controlType);
    const ctrlName = `${controlType}_${Date.now().toString().slice(-4)}`;
    const props = [
      ["x", `${pos.x}mm`],
      ["y", `${pos.y}mm`],
      ["width", `${pos.w}mm`],
      ["height", `${pos.h}mm`],
    ];
    if (controlType === "textbox") {
      props.push(["sourceExpr", `=${ctrlName}`]);
    } else if (controlType === "label") {
      props.push(["caption", ctrlName]);
    } else if (controlType === "barcode") {
      props.push(["sourceExpr", `=${ctrlName}`]);
      props.push(["barcodeFormat", "QRCode"]);
    } else if (controlType === "image") {
      props.push(["source", "logoUrl"]);
    } else if (controlType === "tablix") {
      props.push(["rowGroup", ""]);
    } else if (controlType === "chart") {
      props.push(["chartType", "bar"]);
      props.push(["seriesFields", "amount"]);
    } else if (controlType === "checkbox") {
      props.push(["sourceExpr", "=false"]);
    } else if (controlType === "subreport") {
      props.push(["reportName", "ChildReport"]);
    } else if (controlType === "box") {
      props.push(["caption", ""]);
    }
    applyEditOp({
      op: "addControl",
      layout: activeLayoutName,
      band: bandObj?.name || targetBand,
      control_type: controlType,
      name: ctrlName,
      props,
    });
  }

  // Delete Current Node
  function handleDeleteSelected() {
    if (!selectedNode) return;
    if (selectedNode.type === "control") {
      applyEditOp({
        op: "removeControl",
        layout: selectedNode.layoutName || activeLayoutName,
        band: selectedNode.bandName,
        name: selectedNode.control.name
      });
      selectedNode = null;
    } else if (selectedNode.type === "band") {
      applyEditOp({
        op: "removeBand",
        layout: selectedNode.layoutName || activeLayoutName,
        name: selectedNode.band.name
      });
      selectedNode = null;
    }
  }

  // Live Property Change from Inspector Sheet
  function handlePropertyChange(propName, propValue) {
    if (!selectedNode) return;
    if (selectedNode.type === "control") {
      applyEditOp({
        op: "setControlProperty",
        layout: selectedNode.layoutName || activeLayoutName,
        band: selectedNode.bandName,
        control: selectedNode.control.name,
        prop: propName,
        value: propValue
      });
    } else if (selectedNode.type === "band") {
      applyEditOp({
        op: "setBandProperty",
        layout: selectedNode.layoutName || activeLayoutName,
        band: selectedNode.band.name,
        prop: propName,
        value: propValue
      });
    } else if (selectedNode.type === "report") {
      applyEditOp({
        op: "setReportProperty",
        name: propName,
        value: propValue
      });
    }
  }

  function humanizeLabel(str) {
    return String(str || "")
      .replace(/([a-z0-9])([A-Z])/g, "$1 $2")
      .replace(/[_-]+/g, " ")
      .replace(/\b\w/g, (c) => c.toUpperCase())
      .trim();
  }

  // 1-Click Quick Add Column To Canvas (Non-overlapping horizontal column slot)
  function handleAddColumnToCanvas(col, diName = null) {
    const headerBand = activeBands.find(b => (b.band_type || b.type || "").toLowerCase().includes("pageheader")) ||
      activeBands.find(b => (b.band_type || b.type || "").toLowerCase().includes("header")) ||
      activeBands[0];

    const detailBand = (diName && activeBands.find(b => b.name?.toLowerCase() === `detail_${diName.toLowerCase()}`)) ||
      activeBands.find(b => (b.band_type || b.type || "").toLowerCase() === "detail") ||
      activeBands[0];

    const pos = computeNextControlPosition(detailBand, "textbox");
    const exprRaw = diName ? `${diName}.${col.name}` : (col.expr || col.source_expr || col.name);
    const expr = String(exprRaw).startsWith("=") ? exprRaw : `=${exprRaw}`;
    const safeSuffix = `${diName ? diName + "_" : ""}${col.name}`.replace(/[^a-zA-Z0-9_]/g, "");

    const ops = [];
    if (headerBand) {
      const hHeight = parseDimensionMm(headerBand.props?.find(p => p.name === "height")?.value || headerBand.height, 25);
      const headerY = Math.max(2, hHeight - 7);
      ops.push({
        op: "addControl",
        layout: activeLayoutName,
        band: headerBand.name,
        control_type: "label",
        name: `Lbl_${safeSuffix}`,
        props: [
          ["x", `${pos.x}mm`],
          ["y", `${headerY}mm`],
          ["width", "35mm"],
          ["height", "5mm"],
          ["caption", col.caption || humanizeLabel(col.name)],
          ["fontSize", "9pt"],
          ["fontWeight", "bold"],
        ]
      });
    }

    if (detailBand) {
      ops.push({
        op: "addControl",
        layout: activeLayoutName,
        band: detailBand.name,
        control_type: "textbox",
        name: `Txt_${safeSuffix}`,
        props: [
          ["x", `${pos.x}mm`],
          ["y", `${pos.y}mm`],
          ["width", "35mm"],
          ["height", "5mm"],
          ["sourceExpr", expr],
          ["fontSize", "9pt"],
        ]
      });
    }

    if (ops.length > 0) {
      applyEditOps(ops);
      showNotice(`Added '${col.name}' to canvas`, "success");
    }
  }

  async function openAddColumnModalForDataItem(di) {
    targetDataItemForColumn = di;
    targetDataItemTableFields = [];
    isAddColumnModalOpen = true;
    const tableName = di.source || di.source_name;
    if (tableName) {
      try {
        const details = await StudioApi.getMetaObject(tableName);
        const cols = details?.definition?.columns || details?.fields || details?.definition?.fields || [];
        if (Array.isArray(cols)) {
          targetDataItemTableFields = cols.map((c) => ({
            name: c.name || c.field_name,
            caption: c.caption || c.name || c.field_name,
            data_type: c.data_type || c.field_type || c.sql_type,
          }));
        }
      } catch (_) {}
    }
  }

  // Request Page Parameter Handlers
  function handleAddParameter() {
    if (!newParamName.trim()) return;
    applyEditOp({
      op: "addParameter",
      name: newParamName.trim(),
      data_type: newParamType,
      caption: newParamCaption.trim() || null,
      default_value: newParamDefault.trim() || null,
      required: false,
    });
    newParamName = "";
    newParamCaption = "";
    newParamDefault = "";
    showNotice("Added parameter to Request Page", "success");
  }

  function handleRemoveParameter(name) {
    applyEditOp({
      op: "removeParameter",
      name,
    });
  }

  function handleSaveFilterFields(diName, val) {
    if (!val || !val.trim()) return;
    const formatted = val.trim().startsWith("(") ? val.trim() : `(${val.trim()})`;
    applyEditOp({
      op: "setDataItemProperty",
      data_item: diName,
      prop: "requestFilterFields",
      value: formatted,
    });
    showNotice(`Updated requestFilterFields for ${diName}`, "success");
  }

  // Upload Custom Word/Excel Layout Template
  async function handleUploadTemplate(e) {
    const file = e.target.files?.[0];
    if (!file) return;
    const ext = file.name.toLowerCase().endsWith(".xlsx") ? "excel" : "word";
    try {
      const buf = await file.arrayBuffer();
      const res = await fetch(`/api/v1/reports/${encodeURIComponent(reportName)}/layouts/upload?format=${ext}`, {
        method: "POST",
        headers: { "Content-Type": "application/octet-stream" },
        body: buf,
      });
      if (!res.ok) throw new Error("Upload rejected by server");
      showNotice(`Uploaded ${file.name} (${ext.toUpperCase()} layout)`, "success");
    } catch (err) {
      showNotice(`Template upload failed: ${err.message}`, "danger");
    } finally {
      e.target.value = "";
    }
  }

  // Sample value formatter for Live Sample Data Preview mode
  function formatSamplePreview(exprOrCaption, ctrlName) {
    const raw = String(exprOrCaption || ctrlName || "").replace(/^"|"$/g, "").replace(/^=/, "");
    const lower = raw.toLowerCase();
    if (lower.includes("pageof")) return "Page 1 of 1";
    if (lower.includes("date")) return "2026-11-03";
    if (lower.includes("amount") || lower.includes("balance") || lower.includes("price") || lower.includes("total")) return "12,450.00";
    if (lower.includes("qty") || lower.includes("quantity") || lower.includes("count") || lower.includes("increment")) return "10";
    if (lower.includes("code") || lower.includes("no")) return "NS-0010";
    if (lower.includes("email")) return "finance@enterprise.io";
    if (lower.includes("name") || lower.includes("description")) return "Standard Enterprise Series";
    return raw;
  }

  // Select Control
  function handleSelectControl(e, ctrl, band) {
    e.stopPropagation();
    selectedNode = {
      type: "control",
      control: ctrl,
      band,
      bandName: band.name,
      layoutName: activeLayoutName
    };
  }

  // Select Band
  function handleSelectBand(e, band) {
    e.stopPropagation();
    selectedBandName = band.name;
    selectedNode = {
      type: "band",
      band,
      layoutName: activeLayoutName
    };
  }

  // Select Report Root
  function handleSelectReport(e) {
    e.stopPropagation();
    selectedNode = {
      type: "report",
      report: currentReportOutline || { name: reportName, props: [] },
      layoutName: activeLayoutName
    };
  }

  function parseDimensionMm(val, defaultMm = 10) {
    if (!val) return defaultMm;
    const str = String(val).trim().replace(/^"|"$/g, "").toLowerCase();
    if (str.endsWith("mm")) return parseFloat(str) || defaultMm;
    if (str.endsWith("cm")) return (parseFloat(str) || 0) * 10 || defaultMm;
    if (str.endsWith("in")) return (parseFloat(str) || 0) * 25.4 || defaultMm;
    if (str.endsWith("pt")) return (parseFloat(str) || 0) * 0.3527 || defaultMm;
    if (str.endsWith("px")) return (parseFloat(str) || 0) / MM_TO_PX || defaultMm;
    return parseFloat(str) || defaultMm;
  }

  function cleanPropStr(val, fallback = "") {
    if (val === undefined || val === null) return fallback;
    return String(val).replace(/^"|"$/g, "");
  }

  // Mouse Drag Handler (Move Control)
  function handleControlMouseDown(e, ctrl, band) {
    e.stopPropagation();
    handleSelectControl(e, ctrl, band);

    const initialX = parseDimensionMm(ctrl.props?.find(p => p.name === "x")?.value || ctrl.x, 10);
    const initialY = parseDimensionMm(ctrl.props?.find(p => p.name === "y")?.value || ctrl.y, 2);
    const initialW = parseDimensionMm(ctrl.props?.find(p => p.name === "width")?.value || ctrl.width, 35);
    const initialH = parseDimensionMm(ctrl.props?.find(p => p.name === "height")?.value || ctrl.height, 6);

    draggingControl = {
      ctrlName: ctrl.name,
      bandName: band.name,
      initialX,
      initialY,
      initialW,
      initialH,
      mouseStartX: e.clientX,
      mouseStartY: e.clientY,
      isResize: false,
      handle: null
    };
    dragOffset = { x: 0, y: 0, w: 0, h: 0 };

    window.addEventListener("mousemove", handleWindowMouseMove);
    window.addEventListener("mouseup", handleWindowMouseUp);
  }

  // Mouse Resize Handler
  function handleResizeMouseDown(e, ctrl, band, handle) {
    e.stopPropagation();
    handleSelectControl(e, ctrl, band);

    const initialX = parseDimensionMm(ctrl.props?.find(p => p.name === "x")?.value || ctrl.x, 10);
    const initialY = parseDimensionMm(ctrl.props?.find(p => p.name === "y")?.value || ctrl.y, 2);
    const initialW = parseDimensionMm(ctrl.props?.find(p => p.name === "width")?.value || ctrl.width, 35);
    const initialH = parseDimensionMm(ctrl.props?.find(p => p.name === "height")?.value || ctrl.height, 6);

    draggingControl = {
      ctrlName: ctrl.name,
      bandName: band.name,
      initialX,
      initialY,
      initialW,
      initialH,
      mouseStartX: e.clientX,
      mouseStartY: e.clientY,
      isResize: true,
      handle
    };
    dragOffset = { x: 0, y: 0, w: 0, h: 0 };

    window.addEventListener("mousemove", handleWindowMouseMove);
    window.addEventListener("mouseup", handleWindowMouseUp);
  }

  function handleWindowMouseMove(e) {
    if (!draggingControl) return;

    const deltaX = (e.clientX - draggingControl.mouseStartX) / (MM_TO_PX * zoomLevel);
    const deltaY = (e.clientY - draggingControl.mouseStartY) / (MM_TO_PX * zoomLevel);

    // Grid Snap (1mm)
    const snappedDeltaX = Math.round(deltaX);
    const snappedDeltaY = Math.round(deltaY);

    if (draggingControl.isResize) {
      dragOffset = {
        x: 0,
        y: 0,
        w: snappedDeltaX,
        h: snappedDeltaY
      };
    } else {
      dragOffset = {
        x: snappedDeltaX,
        y: snappedDeltaY,
        w: 0,
        h: 0
      };
    }
  }

  function handleWindowMouseUp() {
    window.removeEventListener("mousemove", handleWindowMouseMove);
    window.removeEventListener("mouseup", handleWindowMouseUp);

    if (!draggingControl) return;

    const { ctrlName, bandName, initialX, initialY, initialW, initialH, isResize } = draggingControl;
    const moved = dragOffset.x !== 0 || dragOffset.y !== 0 || dragOffset.w !== 0 || dragOffset.h !== 0;
    const finalX = Math.max(0, initialX + dragOffset.x);
    const finalY = Math.max(0, initialY + dragOffset.y);
    const finalW = Math.max(5, initialW + dragOffset.w);
    const finalH = Math.max(3, initialH + dragOffset.h);

    draggingControl = null;
    dragOffset = { x: 0, y: 0, w: 0, h: 0 };

    if (!moved) return;

    if (isResize) {
      applyEditOps([
        {
          op: "setControlProperty",
          layout: activeLayoutName,
          band: bandName,
          control: ctrlName,
          prop: "width",
          value: `${finalW}mm`
        },
        {
          op: "setControlProperty",
          layout: activeLayoutName,
          band: bandName,
          control: ctrlName,
          prop: "height",
          value: `${finalH}mm`
        }
      ]);
    } else {
      applyEditOps([
        {
          op: "setControlProperty",
          layout: activeLayoutName,
          band: bandName,
          control: ctrlName,
          prop: "x",
          value: `${finalX}mm`
        },
        {
          op: "setControlProperty",
          layout: activeLayoutName,
          band: bandName,
          control: ctrlName,
          prop: "y",
          value: `${finalY}mm`
        }
      ]);
    }
  }

  let canvasEl = $state(null);

  // Keyboard shortcut listener for Delete & Save
  function handleKeyDown(e) {
    if (!canvasEl || canvasEl.offsetParent === null) return;
    if (e.key === "Delete" || e.key === "Backspace") {
      const activeEl = document.activeElement;
      if (activeEl && (activeEl.tagName === "INPUT" || activeEl.tagName === "TEXTAREA" || activeEl.tagName === "SELECT")) {
        return;
      }
      if (selectedNode) {
        e.preventDefault();
        handleDeleteSelected();
      }
    }
  }

  async function handleDownloadStarter(format) {
    try {
      const res = await fetch(`/api/v1/reports/${encodeURIComponent(reportName)}/starter-template?format=${format}`);
      if (!res.ok) throw new Error("Starter download failed");
      const blob = await res.blob();
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = `${reportName}_starter.${format}`;
      a.click();
      URL.revokeObjectURL(url);
      showNotice(`Downloaded ${reportName}_starter.${format}`, "success");
    } catch (e) {
      showNotice(`Download starter template: ${e.message}`, "danger");
    }
  }
</script>

<svelte:window onkeydown={handleKeyDown} />

{#snippet wysiwygCanvas()}
  <div bind:this={canvasEl} class="flex-1 bg-slate-100/70 dark:bg-slate-950 overflow-auto p-6 flex flex-col items-center select-none relative" onclick={() => selectedNode = null}>
    <!-- Canvas Sub-Toolbar: Sample Data Toggle & Auto-Layout -->
    {#if activeLayout}
      <div class="mb-3 flex items-center gap-2 bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 rounded-lg px-3 py-1.5 shadow-xs text-xs" onclick={(e) => e.stopPropagation()}>
        <span class="text-[11px] font-medium text-slate-500 dark:text-slate-400">Layout: <strong class="text-slate-800 dark:text-slate-200">{activeLayoutName}</strong> (A4 &bull; 210mm &times; 297mm)</span>
        <div class="h-3.5 w-px bg-slate-200 dark:bg-slate-700 mx-1"></div>
        <button
          onclick={() => showSampleData = !showSampleData}
          class="px-2 py-0.5 rounded text-[11px] font-medium flex items-center gap-1 transition cursor-pointer {showSampleData ? 'bg-indigo-600 text-white' : 'bg-slate-100 dark:bg-slate-800 text-slate-700 dark:text-slate-300 hover:bg-slate-200'}"
          title="Toggle between expression tokens and realistic sample data on canvas"
        >
          <Eye class="w-3 h-3" />
          {showSampleData ? "Sample Data: ON" : "Expressions View"}
        </button>
        <button
          onclick={handleAutoLayout}
          class="px-2.5 py-0.5 rounded text-[11px] font-medium bg-indigo-50 dark:bg-indigo-950/60 text-indigo-700 dark:text-indigo-300 border border-indigo-200 dark:border-indigo-800 hover:bg-indigo-100 flex items-center gap-1 transition cursor-pointer"
          title="Automatically populate clean non-overlapping Header, Detail columns, and Footer from dataset"
        >
          <Wand2 class="w-3 h-3" />
          Auto-Layout from Dataset
        </button>
      </div>
    {/if}

    {#if !activeLayout}
      <!-- Scaffold Layout Prompt -->
      <div class="my-auto max-w-md bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 rounded-xl p-6 text-center space-y-4 shadow-xl">
        <div class="p-3 bg-indigo-50 dark:bg-indigo-950/50 text-indigo-600 dark:text-indigo-400 rounded-full w-12 h-12 mx-auto flex items-center justify-center border border-indigo-200 dark:border-indigo-800">
          <Sparkles class="w-6 h-6" />
        </div>
        <div>
          <h3 class="text-sm font-semibold text-slate-900 dark:text-slate-100">Initialize Visual RDLC Layout</h3>
          <p class="text-xs text-slate-500 dark:text-slate-400 mt-1 leading-relaxed">
            This report meta-object does not have a visual layout block yet. Scaffold standard PageHeader, Detail, and PageFooter bands with 1 click.
          </p>
        </div>
        <button
          onclick={handleScaffoldLayout}
          class="w-full text-xs py-2 bg-indigo-600 hover:bg-indigo-500 text-white font-medium rounded-md shadow-xs transition cursor-pointer"
        >
          Scaffold Standard Layout
        </button>
      </div>
    {:else}
      <!-- Physical Page Representation (A4 Width: 210mm) -->
      <div
        style="width: {210 * MM_TO_PX * zoomLevel}px; min-height: {297 * MM_TO_PX * zoomLevel}px;"
        class="bg-white text-slate-900 shadow-xl relative border border-slate-300 rounded-xs overflow-hidden select-none transition-all"
        onclick={(e) => { e.stopPropagation(); selectedNode = null; }}
      >
        <!-- Top Horizontal Millimeter Ruler -->
        <div class="h-5 bg-slate-50 border-b border-slate-200 flex items-center px-3 text-[9px] font-mono text-slate-500 justify-between">
          <span>0mm</span>
          <span>25mm</span>
          <span>50mm</span>
          <span>75mm</span>
          <span>100mm</span>
          <span>125mm</span>
          <span>150mm</span>
          <span>175mm</span>
          <span>200mm</span>
        </div>

        {#if totalControlsCount === 0 && rawDataset.length > 0}
          <div class="mx-4 mt-3 px-4 py-2.5 bg-indigo-50 border border-indigo-200 rounded-lg flex items-center justify-between">
            <div class="flex items-center gap-2 text-xs text-indigo-900">
              <Sparkles class="w-4 h-4 text-indigo-600 shrink-0" />
              <span>Bands are currently empty. Generate column headers and detail bindings from your dataset with 1 click:</span>
            </div>
            <button
              onclick={(e) => { e.stopPropagation(); handleAutoLayout(); }}
              class="px-3 py-1 bg-indigo-600 hover:bg-indigo-500 text-white text-xs font-medium rounded-md shadow-xs flex items-center gap-1.5 cursor-pointer shrink-0"
            >
              <Wand2 class="w-3.5 h-3.5" />
              Auto-Populate Layout
            </button>
          </div>
        {/if}

        <!-- Dynamic Bands Stack -->
        <div class="p-4 space-y-5">
          {#each activeBands as band}
            {@const isBandSelected = selectedNode?.type === 'band' && selectedNode?.band?.name === band.name}
            {@const rawBandType = band.band_type || band.type || band.kind || 'Detail'}
            {@const bandHeightMm = parseDimensionMm(band.props?.find(p => p.name === 'height')?.value || band.height, 20)}
            {@const bandHeightPx = bandHeightMm * MM_TO_PX * zoomLevel}
            {@const bandDataItem = cleanPropStr(band.props?.find(p => p.name === 'dataItem')?.value || band.data_item)}

            <div
              style="min-height: {bandHeightPx}px;"
              class="relative rounded border-2 border-dashed transition-all {isBandSelected ? 'border-indigo-600 bg-indigo-50/40 shadow-xs ring-2 ring-indigo-500/20' : (rawBandType === 'Detail' ? 'border-emerald-400 bg-emerald-50/20' : (rawBandType.includes('Trans') ? 'border-amber-400 bg-amber-50/20' : 'border-indigo-300 bg-indigo-50/20'))}"
              onclick={(e) => handleSelectBand(e, band)}
            >
              <!-- Band Header Badge -->
              <div class="absolute -top-3 left-2 px-2 py-0.5 text-white text-[9px] font-semibold uppercase tracking-wider rounded flex items-center gap-1.5 shadow-xs z-10 {rawBandType === 'Detail' ? 'bg-emerald-600' : (rawBandType.includes('Trans') ? 'bg-amber-600' : (rawBandType.includes('Footer') ? 'bg-slate-700' : 'bg-indigo-600'))}">
                <span>{rawBandType} &bull; {band.name} ({bandHeightMm}mm){bandDataItem ? ` [${bandDataItem}]` : ''}</span>
              </div>

              <!-- Quick Add Control Button in Band Corner -->
              <div class="absolute -top-3 right-2 flex items-center gap-1 z-10">
                <button
                  onclick={(e) => { e.stopPropagation(); handleAddControl(band.name, "textbox"); }}
                  class="px-1.5 py-0.5 bg-slate-800 hover:bg-slate-900 text-[9px] text-white rounded font-mono shadow-xs transition cursor-pointer"
                  title="Add Textbox to next available slot in this band"
                >
                  + Textbox
                </button>
                <button
                  onclick={(e) => { e.stopPropagation(); handleAddControl(band.name, "label"); }}
                  class="px-1.5 py-0.5 bg-slate-800 hover:bg-slate-900 text-[9px] text-white rounded font-mono shadow-xs transition cursor-pointer"
                  title="Add Label to next available slot in this band"
                >
                  + Label
                </button>
              </div>

              <!-- Controls Canvas Inside This Band -->
              <div class="relative w-full h-full min-h-[42px] pt-3">
                {#each band.controls || [] as ctrl}
                  {@const isCtrlSelected = selectedNode?.type === 'control' && selectedNode?.control?.name === ctrl.name && selectedNode?.bandName === band.name}
                  {@const isCtrlDragging = draggingControl?.ctrlName === ctrl.name && draggingControl?.bandName === band.name}

                  {@const baseXMm = parseDimensionMm(ctrl.props?.find(p => p.name === 'x')?.value || ctrl.x, 10)}
                  {@const baseYMm = parseDimensionMm(ctrl.props?.find(p => p.name === 'y')?.value || ctrl.y, 2)}
                  {@const baseWMm = parseDimensionMm(ctrl.props?.find(p => p.name === 'width')?.value || ctrl.width, 35)}
                  {@const baseHMm = parseDimensionMm(ctrl.props?.find(p => p.name === 'height')?.value || ctrl.height, 6)}

                  {@const curXMm = isCtrlDragging && !draggingControl.isResize ? Math.max(0, baseXMm + dragOffset.x) : baseXMm}
                  {@const curYMm = isCtrlDragging && !draggingControl.isResize ? Math.max(0, baseYMm + dragOffset.y) : baseYMm}
                  {@const curWMm = isCtrlDragging && draggingControl.isResize ? Math.max(5, baseWMm + dragOffset.w) : baseWMm}
                  {@const curHMm = isCtrlDragging && draggingControl.isResize ? Math.max(3, baseHMm + dragOffset.h) : baseHMm}

                  {@const caption = cleanPropStr(ctrl.props?.find(p => p.name === 'caption')?.value || ctrl.caption)}
                  {@const sourceExpr = cleanPropStr(ctrl.props?.find(p => p.name === 'sourceExpr')?.value || ctrl.source_expr || ctrl.sourceExpr)}
                  {@const fontSize = cleanPropStr(ctrl.props?.find(p => p.name === 'fontSize')?.value || ctrl.fontSize || ctrl.style?.font_size, '9pt')}
                  {@const fontWeight = cleanPropStr(ctrl.props?.find(p => p.name === 'fontWeight')?.value || ctrl.fontWeight || ctrl.style?.font_weight, 'normal')}
                  {@const textAlign = cleanPropStr(ctrl.props?.find(p => p.name === 'textAlign')?.value || ctrl.textAlign || ctrl.style?.text_align, 'left')}
                  {@const color = cleanPropStr(ctrl.props?.find(p => p.name === 'color')?.value || ctrl.color || ctrl.style?.color, '#0f172a')}
                  {@const ctrlType = (ctrl.control_type || ctrl.type || 'textbox').toLowerCase()}

                  <div
                    style="left: {curXMm * MM_TO_PX * zoomLevel}px; top: {curYMm * MM_TO_PX * zoomLevel}px; width: {curWMm * MM_TO_PX * zoomLevel}px; height: {curHMm * MM_TO_PX * zoomLevel}px;"
                    class="absolute transition-none cursor-move select-none flex items-center {isCtrlSelected ? 'ring-2 ring-indigo-600 bg-indigo-50/80 shadow-md z-20' : 'hover:ring-1 hover:ring-indigo-400 bg-white/95 border border-slate-200/90 rounded-[2px]'}"
                    onmousedown={(e) => handleControlMouseDown(e, ctrl, band)}
                    onclick={(e) => { e.stopPropagation(); handleSelectControl(e, ctrl, band); }}
                  >
                    {#if ctrlType === 'textbox'}
                      <div
                        style="font-size: {fontSize}; font-weight: {fontWeight}; text-align: {textAlign}; color: {color};"
                        class="w-full px-1.5 truncate font-mono"
                      >
                        {#if showSampleData && sourceExpr && sourceExpr.startsWith('=')}
                          <span class="text-slate-900">{formatSamplePreview(sourceExpr, ctrl.name)}</span>
                        {:else if sourceExpr}
                          <span class="text-indigo-700 font-semibold">[{sourceExpr}]</span>
                        {:else}
                          <span>{caption || ctrl.name}</span>
                        {/if}
                      </div>
                    {:else if ctrlType === 'label'}
                      <div
                        style="font-size: {fontSize}; font-weight: {fontWeight}; text-align: {textAlign}; color: {color};"
                        class="w-full px-1.5 truncate"
                      >
                        {caption || ctrl.name}
                      </div>
                    {:else if ctrlType === 'barcode'}
                      <div class="w-full h-full p-1 flex flex-col items-center justify-center bg-slate-50 border border-dashed border-purple-400">
                        <div class="w-full h-3/4 flex items-center justify-around gap-0.5">
                          {#each [2, 1, 3, 1, 2, 4, 1, 3, 2, 1, 4, 2] as barW}
                            <div style="width: {barW}px;" class="h-full bg-black"></div>
                          {/each}
                        </div>
                        <span class="text-[8px] font-mono text-slate-600 truncate mt-0.5">*{sourceExpr || ctrl.name}*</span>
                      </div>
                    {:else if ctrlType === 'line'}
                      <div class="w-full h-0.5 bg-slate-800"></div>
                    {:else if ctrlType === 'image'}
                      <div class="w-full h-full flex items-center justify-center bg-slate-50 border border-dashed border-emerald-400 text-[9px] text-emerald-700 font-mono">IMG {sourceExpr || caption || ctrl.name}</div>
                    {:else if ctrlType === 'tablix'}
                      <div class="w-full h-full p-1 bg-blue-50/80 border border-dashed border-blue-400">
                        <div class="text-[9px] font-bold text-blue-800 mb-0.5">Tablix {ctrl.name}</div>
                        <div class="grid grid-cols-3 gap-px h-[calc(100%-12px)]">
                          {#each [1,2,3,4,5,6] as _}
                            <div class="bg-white/90 border border-blue-200"></div>
                          {/each}
                        </div>
                      </div>
                    {:else if ctrlType === 'chart'}
                      {@const ct = cleanPropStr(ctrl.props?.find(p => p.name === 'chartType')?.value || 'bar')}
                      <div class="w-full h-full p-1 bg-amber-50/80 border border-dashed border-amber-400 flex flex-col">
                        <div class="text-[9px] font-bold text-amber-800">Chart ({ct})</div>
                        <div class="flex-1 flex items-end gap-0.5 px-1">
                          {#each [40,70,55,85,50] as h}
                            <div class="flex-1 bg-amber-500/80 rounded-t-sm" style="height: {h}%"></div>
                          {/each}
                        </div>
                      </div>
                    {:else if ctrlType === 'checkbox'}
                      <div class="w-full h-full flex items-center gap-1 px-1 text-xs font-mono text-teal-800 bg-teal-50/50 border border-dashed border-teal-400">[ ] {sourceExpr || ctrl.name}</div>
                    {:else if ctrlType === 'subreport'}
                      {@const rn = cleanPropStr(ctrl.props?.find(p => p.name === 'reportName')?.value || 'ChildReport')}
                      <div class="w-full h-full p-1 bg-fuchsia-50/80 border border-dashed border-fuchsia-400">
                        <div class="text-[9px] font-bold text-fuchsia-800">Subreport</div>
                        <div class="text-[9px] font-mono text-fuchsia-700 truncate">{rn}</div>
                      </div>
                    {:else if ctrlType === 'box'}
                      <div class="w-full h-full border-2 border-slate-400 bg-slate-50/40"></div>
                    {:else}
                      <div class="w-full px-1.5 truncate text-xs text-slate-600 font-mono">
                        [{ctrlType}: {ctrl.name}]
                      </div>
                    {/if}

                    {#if isCtrlSelected}
                      <div
                        class="absolute -bottom-1 -right-1 w-2.5 h-2.5 bg-indigo-600 rounded-full border border-white cursor-se-resize shadow-xs"
                        onmousedown={(e) => handleResizeMouseDown(e, ctrl, band, "se")}
                      ></div>
                      <div
                        class="absolute top-1/2 -right-1 -translate-y-1/2 w-2 h-2 bg-indigo-600 rounded-full border border-white cursor-e-resize shadow-xs"
                        onmousedown={(e) => handleResizeMouseDown(e, ctrl, band, "e")}
                      ></div>
                      <div
                        class="absolute -bottom-1 left-1/2 -translate-x-1/2 w-2 h-2 bg-indigo-600 rounded-full border border-white cursor-s-resize shadow-xs"
                        onmousedown={(e) => handleResizeMouseDown(e, ctrl, band, "s")}
                      ></div>
                    {/if}
                  </div>
                {/each}

                {#if (band.controls || []).length === 0}
                  <div class="w-full py-4 text-center text-slate-400 text-[11px] font-mono italic">
                    Empty Band &mdash; Click '+ Textbox', '+ Label', or 'Auto-Layout' to populate controls
                  </div>
                {/if}
              </div>
            </div>
          {/each}
        </div>
      </div>
    {/if}
  </div>
{/snippet}

<div class="flex flex-col h-full w-full bg-slate-50 dark:bg-slate-950 text-slate-800 dark:text-slate-100 select-none overflow-hidden font-sans">
  <!-- Designer Top Header -->
  <header class="min-h-12 h-auto py-1.5 bg-white dark:bg-slate-900 border-b border-slate-200 dark:border-slate-800 px-3 flex flex-wrap items-center justify-between gap-2 shrink-0 shadow-xs z-10 text-slate-800 dark:text-slate-100">
    <div class="flex items-center gap-3 min-w-0">
      <button
        onclick={handleSelectReport}
        class="p-1.5 rounded-lg bg-indigo-50 dark:bg-indigo-950/50 text-indigo-600 dark:text-indigo-400 border border-indigo-200 dark:border-indigo-800 hover:bg-indigo-100 dark:hover:bg-indigo-900/60 transition cursor-pointer shrink-0"
        title="Inspect Report Root Properties"
      >
        <Layout class="w-4 h-4" />
      </button>
      <div class="flex flex-col justify-center min-w-0">
        <h1 class="text-xs font-semibold text-slate-900 dark:text-slate-100 tracking-wide flex items-center gap-2 leading-none mb-1 truncate">
          {reportName}
          {#if isDirty}
            <span class="w-2 h-2 rounded-full bg-amber-500 animate-pulse shrink-0" title="Unsaved changes"></span>
          {/if}
        </h1>
        <span class="text-[10px] text-slate-500 dark:text-slate-400 leading-none truncate">Report Meta-Object Designer &bull; {packageName}</span>
      </div>
    </div>

    <!-- Mode Tabs -->
    <div class="inline-flex items-center bg-slate-100 dark:bg-slate-800 p-0.5 rounded-lg border border-slate-200 dark:border-slate-700/60 shrink-0">
      <button
        class="px-3 py-1 text-xs rounded-md flex items-center gap-1.5 transition cursor-pointer {activeTab === 'layout' ? 'bg-white dark:bg-slate-900 text-indigo-600 dark:text-indigo-400 shadow-xs font-semibold' : 'text-slate-600 dark:text-slate-400 hover:text-slate-900 dark:hover:text-slate-100 font-medium'}"
        onclick={() => activeTab = 'layout'}
      >
        <Layout class="w-3.5 h-3.5" />
        Layout Design
      </button>
      <button
        class="px-3 py-1 text-xs rounded-md flex items-center gap-1.5 transition cursor-pointer {activeTab === 'dataset' ? 'bg-white dark:bg-slate-900 text-indigo-600 dark:text-indigo-400 shadow-xs font-semibold' : 'text-slate-600 dark:text-slate-400 hover:text-slate-900 dark:hover:text-slate-100 font-medium'}"
        onclick={() => activeTab = 'dataset'}
      >
        <Database class="w-3.5 h-3.5" />
        Dataset & Joins
      </button>
      <button
        class="px-3 py-1 text-xs rounded-md flex items-center gap-1.5 transition cursor-pointer {activeTab === 'requestpage' ? 'bg-white dark:bg-slate-900 text-indigo-600 dark:text-indigo-400 shadow-xs font-semibold' : 'text-slate-600 dark:text-slate-400 hover:text-slate-900 dark:hover:text-slate-100 font-medium'}"
        onclick={() => activeTab = 'requestpage'}
      >
        <Sliders class="w-3.5 h-3.5" />
        Request Page
      </button>
    </div>

    <!-- Actions & Starters -->
    <div class="flex items-center gap-1.5 shrink-0">
      {#if statusNotice}
        <span class="px-2.5 py-1 rounded-md text-[11px] font-medium flex items-center gap-1 {statusNotice.tone === 'danger' ? 'bg-rose-50 text-rose-700 border border-rose-200 dark:bg-rose-950/60 dark:text-rose-300' : 'bg-emerald-50 text-emerald-700 border border-emerald-200 dark:bg-emerald-950/60 dark:text-emerald-300'}">
          <Check class="w-3 h-3" />
          {statusNotice.title}
        </span>
      {/if}

      <!-- Zoom Controls -->
      <div class="flex items-center bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 rounded-md px-1 text-slate-600 dark:text-slate-300">
        <button
          onclick={() => zoomLevel = Math.max(0.6, zoomLevel - 0.1)}
          class="p-1 hover:text-slate-900 dark:hover:text-white transition"
          title="Zoom Out"
        >
          <ZoomOut class="w-3 h-3" />
        </button>
        <span class="text-[10px] font-mono px-1.5 text-slate-700 dark:text-slate-300">{Math.round(zoomLevel * 100)}%</span>
        <button
          onclick={() => zoomLevel = Math.min(1.5, zoomLevel + 0.1)}
          class="p-1 hover:text-slate-900 dark:hover:text-white transition"
          title="Zoom In"
        >
          <ZoomIn class="w-3 h-3" />
        </button>
      </div>

      <!-- Upload Custom Template -->
      <input
        type="file"
        accept=".docx,.xlsx"
        class="hidden"
        bind:this={fileInputRef}
        onchange={handleUploadTemplate}
      />
      <button
        onclick={() => fileInputRef?.click()}
        class="px-2 py-1 text-[11px] text-slate-700 dark:text-slate-200 hover:bg-slate-50 dark:hover:bg-slate-800 bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-700 rounded-md flex items-center gap-1 transition cursor-pointer font-medium shrink-0"
        title="Upload custom Word .docx or Excel .xlsx template"
      >
        <Upload class="w-3 h-3 text-emerald-600 dark:text-emerald-400 shrink-0" />
        <span class="hidden xl:inline">Upload </span>Template
      </button>

      <!-- Starter Template Downloads -->
      <button
        onclick={() => handleDownloadStarter("docx")}
        class="px-2 py-1 text-[11px] text-slate-700 dark:text-slate-200 hover:bg-slate-50 dark:hover:bg-slate-800 bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-700 rounded-md flex items-center gap-1 transition cursor-pointer font-medium shrink-0"
        title="Download Word .docx template with merge bookmarks"
      >
        <Download class="w-3 h-3 text-indigo-600 dark:text-indigo-400 shrink-0" />
        <span class="hidden 2xl:inline">Starter </span>.docx
      </button>
      <button
        onclick={() => handleDownloadStarter("xlsx")}
        class="px-2 py-1 text-[11px] text-slate-700 dark:text-slate-200 hover:bg-slate-50 dark:hover:bg-slate-800 bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-700 rounded-md flex items-center gap-1 transition cursor-pointer font-medium shrink-0"
        title="Download Excel .xlsx template with formula bindings"
      >
        <Download class="w-3 h-3 text-emerald-600 dark:text-emerald-400 shrink-0" />
        <span class="hidden 2xl:inline">Starter </span>.xlsx
      </button>

      <!-- Properties Inspector Toggle -->
      <button
        type="button"
        onclick={() => showPropertyPanel = !showPropertyPanel}
        class="px-2 py-1 text-[11px] rounded-md border flex items-center gap-1 cursor-pointer transition shrink-0 {showPropertyPanel ? 'bg-indigo-50 dark:bg-indigo-950/60 border-indigo-200 dark:border-indigo-800 text-indigo-700 dark:text-indigo-300' : 'bg-white dark:bg-slate-900 border-slate-200 dark:border-slate-700 text-slate-700 dark:text-slate-200 hover:bg-slate-50 dark:hover:bg-slate-800'}"
        title="Toggle Properties Inspector"
      >
        <Sliders class="w-3 h-3 shrink-0" />
        <span class="hidden md:inline">Properties</span>
      </button>
    </div>
  </header>

  <!-- Main Designer Body -->
  <div class="flex-1 flex overflow-hidden relative">
    {#if activeTab === 'layout'}
      <!-- 1. Left Toolbox: Controls, Bands & Dataset Quick-Insert Tree -->
      <aside class="w-52 bg-white dark:bg-slate-900 border-r border-slate-200 dark:border-slate-800 p-2.5 flex flex-col gap-3 shrink-0 overflow-y-auto z-10 text-slate-700 dark:text-slate-200">
        <!-- Section: Insert Controls -->
        <div class="space-y-2">
          <div class="flex items-center justify-between">
            <span class="text-[11px] font-semibold uppercase tracking-wider text-slate-500 dark:text-slate-400">Insert Controls</span>
            <span class="text-[10px] text-indigo-600 dark:text-indigo-400 font-mono">into {selectedBandName}</span>
          </div>
          <div class="grid grid-cols-2 gap-1.5">
            <button
              onclick={() => handleAddControl(selectedBandName, "textbox")}
              class="px-2.5 py-2 text-xs bg-slate-50 hover:bg-slate-100 dark:bg-slate-800/60 dark:hover:bg-slate-800 border border-slate-200 dark:border-slate-700/60 rounded-md text-left text-slate-700 dark:text-slate-200 transition flex items-center gap-1.5 cursor-pointer font-medium"
            >
              <Type class="w-3.5 h-3.5 text-indigo-600 dark:text-indigo-400" />
              + Textbox
            </button>
            <button
              onclick={() => handleAddControl(selectedBandName, "label")}
              class="px-2.5 py-2 text-xs bg-slate-50 hover:bg-slate-100 dark:bg-slate-800/60 dark:hover:bg-slate-800 border border-slate-200 dark:border-slate-700/60 rounded-md text-left text-slate-700 dark:text-slate-200 transition flex items-center gap-1.5 cursor-pointer font-medium"
            >
              <Tag class="w-3.5 h-3.5 text-cyan-600 dark:text-cyan-400" />
              + Label
            </button>
            <button
              onclick={() => handleAddControl(selectedBandName, "barcode")}
              class="px-2.5 py-2 text-xs bg-slate-50 hover:bg-slate-100 dark:bg-slate-800/60 dark:hover:bg-slate-800 border border-slate-200 dark:border-slate-700/60 rounded-md text-left text-slate-700 dark:text-slate-200 transition flex items-center gap-1.5 cursor-pointer font-medium"
            >
              <QrCode class="w-3.5 h-3.5 text-purple-600 dark:text-purple-400" />
              + Barcode
            </button>
            <button
              onclick={() => handleAddControl(selectedBandName, "image")}
              class="px-2.5 py-2 text-xs bg-slate-50 hover:bg-slate-100 dark:bg-slate-800/60 dark:hover:bg-slate-800 border border-slate-200 dark:border-slate-700/60 rounded-md text-left text-slate-700 dark:text-slate-200 transition flex items-center gap-1.5 cursor-pointer font-medium"
            >
              <ImageIcon class="w-3.5 h-3.5 text-emerald-600 dark:text-emerald-400" />
              + Image
            </button>
            <button
              onclick={() => handleAddControl(selectedBandName, "line")}
              class="px-2.5 py-2 text-xs bg-slate-50 hover:bg-slate-100 dark:bg-slate-800/60 dark:hover:bg-slate-800 border border-slate-200 dark:border-slate-700/60 rounded-md text-left text-slate-700 dark:text-slate-200 transition flex items-center gap-1.5 cursor-pointer font-medium"
            >
              <span class="font-mono text-slate-500 font-bold">&mdash;</span>
              + Line
            </button>
            <button
              onclick={() => handleAddControl(selectedBandName, "tablix")}
              class="px-2.5 py-2 text-xs bg-slate-50 hover:bg-slate-100 dark:bg-slate-800/60 dark:hover:bg-slate-800 border border-slate-200 dark:border-slate-700/60 rounded-md text-left text-slate-700 dark:text-slate-200 transition flex items-center gap-1.5 cursor-pointer font-medium"
            >
              <Table2 class="w-3.5 h-3.5 text-blue-600" />
              + Tablix
            </button>
            <button
              onclick={() => handleAddControl(selectedBandName, "chart")}
              class="px-2.5 py-2 text-xs bg-slate-50 hover:bg-slate-100 dark:bg-slate-800/60 dark:hover:bg-slate-800 border border-slate-200 dark:border-slate-700/60 rounded-md text-left text-slate-700 dark:text-slate-200 transition flex items-center gap-1.5 cursor-pointer font-medium"
            >
              <BarChart3 class="w-3.5 h-3.5 text-amber-600" />
              + Chart
            </button>
            <button
              onclick={() => handleAddControl(selectedBandName, "checkbox")}
              class="px-2.5 py-2 text-xs bg-slate-50 hover:bg-slate-100 dark:bg-slate-800/60 dark:hover:bg-slate-800 border border-slate-200 dark:border-slate-700/60 rounded-md text-left text-slate-700 dark:text-slate-200 transition flex items-center gap-1.5 cursor-pointer font-medium"
            >
              <SquareCheck class="w-3.5 h-3.5 text-teal-600" />
              + Checkbox
            </button>
            <button
              onclick={() => handleAddControl(selectedBandName, "subreport")}
              class="px-2.5 py-2 text-xs bg-slate-50 hover:bg-slate-100 dark:bg-slate-800/60 dark:hover:bg-slate-800 border border-slate-200 dark:border-slate-700/60 rounded-md text-left text-slate-700 dark:text-slate-200 transition flex items-center gap-1.5 cursor-pointer font-medium"
            >
              <Layers class="w-3.5 h-3.5 text-fuchsia-600" />
              + Subreport
            </button>
            <button
              onclick={() => handleAddControl(selectedBandName, "box")}
              class="px-2.5 py-2 text-xs bg-slate-50 hover:bg-slate-100 dark:bg-slate-800/60 dark:hover:bg-slate-800 border border-slate-200 dark:border-slate-700/60 rounded-md text-left text-slate-700 dark:text-slate-200 transition flex items-center gap-1.5 cursor-pointer font-medium"
            >
              <Box class="w-3.5 h-3.5 text-slate-600" />
              + Box
            </button>
          </div>
        </div>

        <!-- Section: Bands in Layout Navigator -->
        <div class="space-y-2 pt-2 border-t border-slate-200 dark:border-slate-800">
          <div class="flex items-center justify-between">
            <span class="text-[11px] font-semibold uppercase tracking-wider text-slate-500 dark:text-slate-400 block">Bands in Layout</span>
            <button
              onclick={() => isAddBandModalOpen = true}
              class="p-1 text-indigo-600 dark:text-indigo-400 hover:text-indigo-800 dark:hover:text-white rounded hover:bg-slate-100 dark:hover:bg-slate-800 transition cursor-pointer"
              title="Add Band to Layout"
            >
              <Plus class="w-3.5 h-3.5" />
            </button>
          </div>

          <div class="space-y-1">
            {#each activeBands as band}
              {@const rawType = band.band_type || band.type || band.kind || "Detail"}
              <button
                class="w-full px-2.5 py-1.5 text-xs text-left rounded-md transition flex items-center justify-between cursor-pointer {selectedBandName === band.name ? 'bg-indigo-50 dark:bg-indigo-950/40 text-indigo-700 dark:text-indigo-300 border border-indigo-200 dark:border-indigo-800 font-medium' : 'text-slate-600 dark:text-slate-400 hover:bg-slate-100 dark:hover:bg-slate-800/60'}"
                onclick={(e) => handleSelectBand(e, band)}
              >
                <div class="flex items-center gap-1.5 truncate">
                  <Layers class="w-3.5 h-3.5 shrink-0 opacity-70" />
                  <span class="truncate">{band.name}</span>
                </div>
                <span class="text-[9px] px-1.5 py-0.5 bg-slate-100 dark:bg-slate-800 text-slate-600 dark:text-slate-400 rounded font-mono shrink-0">
                  {(band.controls || []).length}
                </span>
              </button>
            {/each}

            {#if activeBands.length === 0}
              <div class="py-3 text-center text-slate-400 text-[11px]">
                No bands in layout.
              </div>
            {/if}
          </div>
        </div>

        <!-- Section: Dataset Fields Quick-Insert Tree -->
        <div class="space-y-2 pt-2 border-t border-slate-200 dark:border-slate-800 flex-1">
          <div class="flex items-center justify-between">
            <span class="text-[11px] font-semibold uppercase tracking-wider text-slate-500 dark:text-slate-400 block">Dataset Fields</span>
            <button
              onclick={() => activeTab = 'dataset'}
              class="text-[10px] text-indigo-600 dark:text-indigo-400 hover:underline cursor-pointer"
            >
              Manage
            </button>
          </div>
          <p class="text-[10px] text-slate-400 leading-tight">Click any field to insert Header + Detail column onto canvas:</p>

          <div class="space-y-2 mt-1">
            {#each flatDataset as di}
              <div class="space-y-1" style="padding-left: {di.depth * 10}px;">
                <div class="flex items-center justify-between text-[11px] font-semibold text-slate-700 dark:text-slate-300 bg-slate-50 dark:bg-slate-800/50 px-2 py-1 rounded">
                  <span class="flex items-center gap-1 truncate">
                    <Database class="w-3 h-3 text-indigo-500 shrink-0" />
                    {di.name}
                  </span>
                  <span class="text-[9px] font-mono text-slate-400">{di.source || di.source_name}</span>
                </div>
                <div class="space-y-0.5 pl-2">
                  {#each di.columns || [] as col}
                    <button
                      onclick={() => handleAddColumnToCanvas(col, di.name)}
                      class="w-full px-2 py-1 text-[11px] text-left rounded hover:bg-indigo-50 dark:hover:bg-indigo-950/40 text-slate-600 dark:text-slate-300 hover:text-indigo-700 dark:hover:text-indigo-300 flex items-center justify-between group transition cursor-pointer"
                      title="Click to insert '{col.name}' column onto canvas"
                    >
                      <span class="truncate font-mono">{col.name}</span>
                      <Plus class="w-3 h-3 opacity-0 group-hover:opacity-100 text-indigo-600 shrink-0" />
                    </button>
                  {/each}
                </div>
              </div>
            {/each}
          </div>
        </div>
      </aside>

      <!-- 2. Center WYSIWYG Canvas with Millimeter Rulers -->
      {@render wysiwygCanvas()}

      <!-- 3. Right Property Inspector Panel -->
      {#if showPropertyPanel}
        <ReportPropertyPanel
          {selectedNode}
          dataset={flatDataset}
          reportParameters={(reportParameters || []).map((p) => p.name || p)}
          onPropertyChange={handlePropertyChange}
          onDelete={handleDeleteSelected}
          onAddControl={(type) => handleAddControl(selectedBandName, type)}
          onClose={() => (showPropertyPanel = false)}
        />
      {/if}

    {:else if activeTab === 'dataset'}
      <!-- Dataset & Joins Visual Tree (Supports Nested DataItems & DataSources) -->
      <main class="flex-1 bg-slate-50 dark:bg-slate-950 p-6 overflow-auto">
        <div class="max-w-4xl mx-auto space-y-6">
          <div class="flex items-center justify-between">
            <div>
              <h2 class="text-sm font-semibold text-slate-900 dark:text-slate-100 tracking-wide">Report DataItem Hierarchy & Joins</h2>
              <p class="text-xs text-slate-500 dark:text-slate-400">Tree of DataSources, nested DataItems, parent join links, sorting, and published columns</p>
            </div>
            <button
              class="text-xs px-3 py-1.5 bg-indigo-600 hover:bg-indigo-500 cursor-pointer text-white font-medium flex items-center gap-1.5 rounded-md shadow-xs transition"
              onclick={() => isAddDataItemModalOpen = true}
            >
              <Plus class="w-3.5 h-3.5" />
              Add DataItem
            </button>
          </div>

          <div class="space-y-4">
            {#each flatDataset as di}
              {@const linkProp = di.props?.find(p => p.name === 'link' || p.name === 'dataItemLink')?.value}
              {@const sortingProp = di.props?.find(p => p.name === 'sorting')?.value}
              {@const filterProp = di.props?.find(p => p.name === 'requestFilterFields')?.value}
              <div
                style="margin-left: {di.depth * 28}px;"
                class="bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 rounded-xl p-5 space-y-4 shadow-xs relative"
              >
                <div class="flex items-center justify-between flex-wrap gap-2">
                  <div class="flex items-center gap-3">
                    <div class="p-2 rounded-lg bg-indigo-50 dark:bg-indigo-950/40 text-indigo-600 dark:text-indigo-400 border border-indigo-200 dark:border-indigo-800">
                      <Database class="w-5 h-5" />
                    </div>
                    <div>
                      <div class="text-sm font-semibold text-slate-900 dark:text-slate-100 flex items-center gap-2 flex-wrap">
                        {di.name}
                        <Badge variant="outline" class="text-[10px] bg-slate-100 dark:bg-slate-800 text-slate-700 dark:text-slate-300">
                          Table: {di.source || di.source_name}
                        </Badge>
                        {#if di.parentName}
                          <Badge variant="outline" class="text-[10px] bg-indigo-50 dark:bg-indigo-950/50 text-indigo-700 dark:text-indigo-300 border-indigo-200">
                            Child of {di.parentName}
                          </Badge>
                        {/if}
                      </div>
                      <div class="text-xs text-slate-500 dark:text-slate-400 mt-1 flex items-center gap-3 flex-wrap">
                        {#if linkProp}
                          <span class="inline-flex items-center gap-1 text-[11px] font-mono text-indigo-600 dark:text-indigo-400">
                            <Link2 class="w-3 h-3" /> Link: {linkProp}
                          </span>
                        {/if}
                        {#if sortingProp}
                          <span class="text-[11px] font-mono text-slate-500">Sorting: {sortingProp}</span>
                        {/if}
                        {#if filterProp}
                          <span class="text-[11px] font-mono text-emerald-600 dark:text-emerald-400">Filters: {filterProp}</span>
                        {/if}
                      </div>
                    </div>
                  </div>

                  <div class="flex items-center gap-2">
                    <button
                      onclick={() => openAddColumnModalForDataItem(di)}
                      class="px-2.5 py-1 text-xs bg-slate-100 dark:bg-slate-800 hover:bg-slate-200 dark:hover:bg-slate-700 text-slate-700 dark:text-slate-200 rounded-md transition flex items-center gap-1 cursor-pointer font-medium"
                    >
                      <Plus class="w-3.5 h-3.5" />
                      Add Column
                    </button>
                    <button
                      onclick={() => applyEditOp({ op: "removeDataItem", name: di.name })}
                      class="p-1.5 text-rose-600 dark:text-rose-400 hover:bg-rose-50 dark:hover:bg-rose-950/40 rounded-md transition cursor-pointer"
                      title="Remove DataItem"
                    >
                      <Trash2 class="w-4 h-4" />
                    </button>
                  </div>
                </div>

                <!-- Columns List -->
                <div class="space-y-2 pt-2 border-t border-slate-200 dark:border-slate-800">
                  <span class="text-[11px] font-semibold text-slate-500 dark:text-slate-400 uppercase tracking-wider block">
                    Exported Columns ({(di.columns || []).length})
                  </span>
                  <div class="grid grid-cols-3 gap-2">
                    {#each di.columns || [] as col}
                      <div class="px-3 py-2 bg-slate-50 dark:bg-slate-800/50 border border-slate-200 dark:border-slate-700 rounded-md flex items-center justify-between text-xs hover:border-slate-300 dark:hover:border-slate-600 transition group">
                        <div class="truncate mr-2">
                          <span class="font-medium text-slate-800 dark:text-slate-200 block truncate">{col.name}</span>
                          <span class="text-[10px] text-slate-500 font-mono block truncate">{col.expr || col.source_expr}</span>
                        </div>
                        <div class="flex items-center gap-1 opacity-0 group-hover:opacity-100 transition">
                          <button
                            onclick={() => handleAddColumnToCanvas(col, di.name)}
                            class="p-1 text-indigo-600 hover:text-indigo-800 dark:text-indigo-400 dark:hover:text-white rounded hover:bg-indigo-50 dark:hover:bg-slate-700 cursor-pointer"
                            title="Add Label & Textbox to Layout Canvas"
                          >
                            <ArrowDownRight class="w-3 h-3" />
                          </button>
                          <button
                            onclick={() => applyEditOp({ op: "removeColumn", data_item: di.name, name: col.name })}
                            class="p-1 text-rose-600 hover:text-rose-800 dark:text-rose-400 dark:hover:text-white rounded hover:bg-rose-50 dark:hover:bg-rose-950/50 cursor-pointer"
                            title="Remove Column"
                          >
                            <Trash2 class="w-3 h-3" />
                          </button>
                        </div>
                      </div>
                    {/each}
                  </div>
                </div>
              </div>
            {/each}

            {#if flatDataset.length === 0}
              <div class="py-12 text-center text-slate-400 bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 rounded-xl space-y-3">
                <Database class="w-8 h-8 mx-auto opacity-30 text-slate-400" />
                <p class="text-xs text-slate-600 dark:text-slate-400 font-medium">No DataItems declared in report</p>
                <button
                  onclick={() => isAddDataItemModalOpen = true}
                  class="text-xs px-3 py-1.5 bg-indigo-600 hover:bg-indigo-500 text-white font-medium rounded-md shadow-xs transition cursor-pointer"
                >
                  Add First DataItem
                </button>
              </div>
            {/if}
          </div>
        </div>
      </main>

    {:else if activeTab === 'requestpage'}
      <!-- Interactive Request Page Builder & Live Preview -->
      <main class="flex-1 bg-slate-100/70 dark:bg-slate-950 p-6 overflow-auto">
        <div class="max-w-5xl mx-auto grid grid-cols-1 lg:grid-cols-2 gap-6">
          <!-- Left Column: Parameter & Filter Field Builder -->
          <div class="space-y-6">
            <!-- Add Parameter Card -->
            <div class="bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 rounded-xl p-5 shadow-xs space-y-4">
              <div class="border-b border-slate-200 dark:border-slate-800 pb-3">
                <h3 class="text-sm font-semibold text-slate-900 dark:text-slate-100">Add Request Parameter</h3>
                <p class="text-xs text-slate-500 dark:text-slate-400">Define runtime options (e.g., showDetails, asOfDate, copies) for the Request Page</p>
              </div>

              <div class="grid grid-cols-2 gap-3 text-xs">
                <div>
                  <label for="new-param-name" class="block text-slate-600 dark:text-slate-400 font-medium mb-1">Parameter Name</label>
                  <input
                    id="new-param-name"
                    type="text"
                    placeholder="e.g. includeInactive"
                    bind:value={newParamName}
                    class="w-full px-2.5 py-1.5 bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100"
                  />
                </div>
                <div>
                  <label for="new-param-type" class="block text-slate-600 dark:text-slate-400 font-medium mb-1">Data Type</label>
                  <select
                    id="new-param-type"
                    bind:value={newParamType}
                    class="w-full px-2.5 py-1.5 bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100"
                  >
                    <option value="String">String</option>
                    <option value="Boolean">Boolean</option>
                    <option value="Date">Date</option>
                    <option value="Integer">Integer</option>
                    <option value="Decimal">Decimal</option>
                  </select>
                </div>
                <div>
                  <label for="new-param-caption" class="block text-slate-600 dark:text-slate-400 font-medium mb-1">Caption Label</label>
                  <input
                    id="new-param-caption"
                    type="text"
                    placeholder="e.g. Include Inactive"
                    bind:value={newParamCaption}
                    class="w-full px-2.5 py-1.5 bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100"
                  />
                </div>
                <div>
                  <label for="new-param-default" class="block text-slate-600 dark:text-slate-400 font-medium mb-1">Default Value</label>
                  <input
                    id="new-param-default"
                    type="text"
                    placeholder="e.g. false"
                    bind:value={newParamDefault}
                    class="w-full px-2.5 py-1.5 bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100"
                  />
                </div>
              </div>

              <button
                onclick={handleAddParameter}
                disabled={!newParamName.trim()}
                class="w-full py-2 bg-indigo-600 hover:bg-indigo-500 disabled:opacity-40 text-white text-xs font-medium rounded-md shadow-xs transition cursor-pointer flex items-center justify-center gap-1.5"
              >
                <Plus class="w-3.5 h-3.5" />
                Add Parameter to Report
              </button>
            </div>

            <!-- Request Filter Fields Per DataItem -->
            <div class="bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 rounded-xl p-5 shadow-xs space-y-4">
              <div class="border-b border-slate-200 dark:border-slate-800 pb-3">
                <h3 class="text-sm font-semibold text-slate-900 dark:text-slate-100 flex items-center gap-1.5">
                  <Filter class="w-4 h-4 text-indigo-600" />
                  DataItem Request Filter Fields
                </h3>
                <p class="text-xs text-slate-500 dark:text-slate-400">Specify comma-separated fields users can filter on before running the report</p>
              </div>

              <div class="space-y-3">
                {#each flatDataset as di}
                  {@const currentFilters = cleanPropStr(di.props?.find(p => p.name === 'requestFilterFields')?.value, '').replace(/^\(|\)$/g, '')}
                  <div class="space-y-1 text-xs">
                    <label for={`filter-di-${di.name}`} class="font-medium text-slate-700 dark:text-slate-300 flex items-center justify-between">
                      <span>{di.name} <span class="text-slate-400 font-mono">({di.source || di.source_name})</span></span>
                    </label>
                    <div class="flex items-center gap-2">
                      <input
                        id={`filter-di-${di.name}`}
                        type="text"
                        value={filterFieldsDraft[di.name] ?? currentFilters}
                        oninput={(e) => filterFieldsDraft[di.name] = e.target.value}
                        placeholder="e.g. code, is_active"
                        class="flex-1 px-2.5 py-1.5 bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100 font-mono text-xs"
                      />
                      <button
                        onclick={() => handleSaveFilterFields(di.name, filterFieldsDraft[di.name] ?? currentFilters)}
                        class="px-3 py-1.5 bg-slate-100 hover:bg-slate-200 dark:bg-slate-800 dark:hover:bg-slate-700 text-slate-700 dark:text-slate-200 rounded font-medium cursor-pointer transition"
                      >
                        Set filters
                      </button>
                    </div>
                  </div>
                {/each}
              </div>
            </div>
          </div>

          <!-- Right Column: Live Request Page Preview -->
          <div class="bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 rounded-xl p-6 shadow-xl space-y-6 h-fit">
            <div class="border-b border-slate-200 dark:border-slate-800 pb-3 flex items-center justify-between">
              <div>
                <h3 class="text-sm font-semibold text-slate-900 dark:text-slate-100">Request Page &bull; Live Dialog Preview</h3>
                <p class="text-xs text-slate-500 dark:text-slate-400">Users see this prompt before generating {reportCaption}</p>
              </div>
              <Badge variant="outline" class="text-[10px] bg-indigo-50 text-indigo-700 border-indigo-200">
                {reportParameters.length} Params
              </Badge>
            </div>

            <!-- Dynamic Parameters / Options -->
            <div class="space-y-4">
              {#each reportParameters as param}
                {@const pType = cleanPropStr(param.param_type || param.data_type || param.props?.find(p => p.name === 'dataType')?.value, 'String')}
                {@const pCaption = cleanPropStr(param.caption || param.props?.find(p => p.name === 'caption')?.value, param.name)}
                {@const pDefault = cleanPropStr(param.default_value || param.props?.find(p => p.name === 'default' || p.name === 'defaultValue')?.value, '')}
                <div class="p-3 rounded-lg bg-slate-50 dark:bg-slate-800/50 border border-slate-200 dark:border-slate-700 space-y-1.5">
                  <div class="flex items-center justify-between">
                    <label for={`req-param-${param.name}`} class="text-xs text-slate-800 dark:text-slate-200 font-semibold">
                      {pCaption}
                    </label>
                    <div class="flex items-center gap-2">
                      <span class="text-[10px] text-slate-400 font-mono">{pType}</span>
                      <button
                        onclick={() => handleRemoveParameter(param.name)}
                        class="text-rose-500 hover:text-rose-700 p-0.5 rounded cursor-pointer"
                        title="Remove Parameter"
                      >
                        <Trash2 class="w-3.5 h-3.5" />
                      </button>
                    </div>
                  </div>
                  {#if pType.toLowerCase() === 'boolean'}
                    <div class="flex items-center gap-2">
                      <input id={`req-param-${param.name}`} type="checkbox" checked={pDefault === 'true'} class="rounded border-slate-300 text-indigo-600 focus:ring-indigo-500" />
                      <span class="text-xs text-slate-500 dark:text-slate-400">{param.name} (default: {pDefault || 'false'})</span>
                    </div>
                  {:else if pType.toLowerCase() === 'date'}
                    <input id={`req-param-${param.name}`} type="date" value={pDefault} class="w-full px-3 py-1.5 text-xs bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100" />
                  {:else}
                    <input id={`req-param-${param.name}`} type="text" value={pDefault} placeholder={`Enter ${pCaption}...`} class="w-full px-3 py-1.5 text-xs bg-white dark:bg-slate-800 border border-slate-300 dark:border-slate-700 rounded text-slate-900 dark:text-slate-100" />
                  {/if}
                </div>
              {/each}

              {#if reportParameters.length === 0}
                <div class="py-6 text-center text-slate-400 text-xs italic border border-dashed border-slate-200 dark:border-slate-800 rounded-lg">
                  No runtime parameters declared yet. Use the form on the left to add options.
                </div>
              {/if}

              <!-- DataItem Filter Fields Section -->
              {#if rawDataset.some(di => (di.request_filter_fields || []).length > 0 || di.props?.find(p => p.name === 'requestFilterFields')?.value)}
                <div class="border-t border-slate-200 dark:border-slate-800 pt-4 space-y-3">
                  <div class="flex items-center justify-between">
                    <h4 class="text-xs font-semibold text-slate-800 dark:text-slate-200">DataItem Filter Criteria</h4>
                    <span class="text-[10px] text-slate-400">Request filters</span>
                  </div>
                  {#each rawDataset as di}
                    {@const filterFields = di.request_filter_fields || (di.props?.find(p => p.name === 'requestFilterFields')?.value || '').replace(/[\[\]"]/g, '').split(',').map(s => s.trim()).filter(Boolean)}
                    {#if filterFields.length > 0}
                      <div class="p-2.5 rounded bg-slate-50 dark:bg-slate-800/40 border border-slate-200 dark:border-slate-700/80 space-y-1.5">
                        <div class="text-[11px] font-semibold text-indigo-700 dark:text-indigo-400">{di.name} ({di.source_name || di.name})</div>
                        <div class="flex flex-wrap gap-1.5">
                          {#each filterFields as f}
                            <span class="px-2 py-0.5 rounded text-[10px] font-mono bg-white dark:bg-slate-900 border border-slate-300 dark:border-slate-700 text-slate-700 dark:text-slate-300">
                              {f}
                            </span>
                          {/each}
                        </div>
                      </div>
                    {/if}
                  {/each}
                </div>
              {/if}
            </div>
          </div>
        </div>
      </main>

    {:else}
      <!-- Split Code Mode: Side-by-Side Visual Canvas + Monaco Code Studio -->
      <main class="flex-1 flex flex-col overflow-hidden">
        <div class="h-8 bg-slate-100 dark:bg-slate-900 border-b border-slate-200 dark:border-slate-800 px-4 flex items-center justify-between text-xs shrink-0">
          <span class="text-slate-500 dark:text-slate-400 font-medium">Bidirectional BOS-Script Report Source &amp; Live Visual Canvas</span>
          <button
            onclick={() => splitCodeView = !splitCodeView}
            class="px-2.5 py-0.5 rounded text-[11px] font-medium flex items-center gap-1.5 cursor-pointer transition {splitCodeView ? 'bg-indigo-600 text-white' : 'bg-white dark:bg-slate-800 text-slate-700 dark:text-slate-300 border border-slate-300 dark:border-slate-700'}"
          >
            <Columns class="w-3 h-3" />
            {splitCodeView ? "Side-by-Side Split: ON" : "Full Code Editor"}
          </button>
        </div>

        <div class="flex-1 flex min-h-0 min-w-0 overflow-hidden">
          {#if splitCodeView}
            <div class="w-1/2 h-full min-w-0 border-r border-slate-200 dark:border-slate-800 flex flex-col overflow-hidden">
              {@render wysiwygCanvas()}
            </div>
          {/if}
          <div class="{splitCodeView ? 'w-1/2' : 'w-full'} h-full min-w-0 flex flex-col overflow-hidden">
            <MonacoCodeStudio
              objectName={reportName}
              objectType="report"
              packageName={packageName}
              bind:content={sourceCode}
              {theme}
              onChange={() => {
                isDirty = true;
                onSourceChange?.(sourceCode);
              }}
              onApplySuccess={() => (isDirty = false)}
            />
          </div>
        </div>
      </main>
    {/if}
  </div>

  <!-- Test Run Modal -->
  {#if isPreviewModalOpen}
    <div class="fixed inset-0 z-50 flex flex-col bg-slate-950/60 backdrop-blur-xs">
      <ReportViewer
        {reportName}
        reportDef={compiledReport}
        onClose={() => isPreviewModalOpen = false}
        onNavigate={(nav) => {
          if (!nav?.page) return;
          console.info("Report designer drill-through", nav);
        }}
      />
    </div>
  {/if}

  <!-- Modals -->
  <AddDataItemModal
    isOpen={isAddDataItemModalOpen}
    existingDataItems={flatDataset}
    onClose={() => isAddDataItemModalOpen = false}
    onAdd={(item) => {
      applyEditOp({
        op: "addDataItem",
        name: item.name,
        source: item.source,
        parent_item: item.parent_item,
        props: item.props
      });
      isAddDataItemModalOpen = false;
    }}
  />

  <AddColumnModal
    isOpen={isAddColumnModalOpen}
    dataItem={targetDataItemForColumn}
    tableFields={targetDataItemTableFields}
    onClose={() => {
      isAddColumnModalOpen = false;
      targetDataItemForColumn = null;
    }}
    onAdd={(col) => {
      if (targetDataItemForColumn) {
        applyEditOp({
          op: "addColumn",
          data_item: targetDataItemForColumn.name,
          name: col.name,
          expr: col.expr,
          props: col.props
        });
      }
      isAddColumnModalOpen = false;
      targetDataItemForColumn = null;
    }}
  />

  <AddBandModal
    isOpen={isAddBandModalOpen}
    existingBands={activeBands}
    onClose={() => isAddBandModalOpen = false}
    onAdd={(band) => {
      applyEditOp({
        op: "addBand",
        layout: activeLayoutName,
        band_type: band.band_type,
        name: band.name,
        height: band.height,
        data_item: band.data_item,
        props: band.props || [["height", `${band.height || 10}mm`]]
      });
      isAddBandModalOpen = false;
    }}
  />
</div>
