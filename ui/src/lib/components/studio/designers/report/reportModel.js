/**
 * Enterprise Report Definition Model & DSL Code Generator.
 * Transforms database IR / jsonb definition into clean, valid BOS-Script DSL.
 */

export function generateReportBosScript(def) {
  if (!def || typeof def !== "object") return "";

  const name = def.name || "UntitledReport";
  const sourceTable = def.source_table ? ` for ${def.source_table}` : "";
  const lines = [];

  lines.push(`report ${name}${sourceTable} {`);

  // Report Properties
  if (def.caption) {
    lines.push(`    caption: "${escapeString(def.caption)}";`);
  }
  if (def.usage_category && def.usage_category !== "None") {
    lines.push(`    usageCategory: ${def.usage_category};`);
  }
  if (def.default_layout) {
    lines.push(`    defaultLayout: "${escapeString(def.default_layout)}";`);
  }
  if (def.processing_only) {
    lines.push(`    processingOnly: true;`);
  }

  // Parameters block
  const parameters = def.parameters || [];
  if (parameters.length > 0) {
    lines.push("");
    lines.push("    parameters {");
    for (const p of parameters) {
      const pName = p.name || "param";
      const pType = p.data_type || p.type || "Text";
      const attrs = [];
      if (p.caption) attrs.push(`caption: "${escapeString(p.caption)}"`);
      if (p.default_value !== undefined && p.default_value !== null && p.default_value !== "") {
        attrs.push(`default: ${formatParamValue(p.default_value, pType)}`);
      }
      if (p.required) attrs.push("required: true");
      const attrStr = attrs.length > 0 ? ` [${attrs.join(", ")}]` : "";
      lines.push(`        ${pName}: ${pType}${attrStr};`);
    }
    lines.push("    }");
  }

  // Dataset block
  const dataSources = def.data_sources || [];
  const dataItems = def.data_items || [];
  if (dataSources.length > 0 || dataItems.length > 0) {
    lines.push("");
    lines.push("    dataset {");

    // Data sources (single record masters / company info)
    for (const ds of dataSources) {
      const srcName = ds.source_name || ds.source || "Company";
      lines.push(`        datasource ${ds.name} from table ${srcName} {`);
      for (const col of ds.columns || []) {
        const colExpr = col.source_expr || col.expr || col.name;
        lines.push(`            column(${col.name}; ${colExpr}) {}`);
      }
      lines.push("        }");
    }

    // Data items hierarchy
    for (const di of dataItems) {
      emitDataItem(di, lines, "        ");
    }

    lines.push("    }");
  }

  // Request Page block
  if (def.request_page && typeof def.request_page === "object") {
    lines.push("");
    lines.push("    requestpage {");
    if (def.request_page.save_values) {
      lines.push("        saveValues: true;");
    }
    lines.push("        layout {");
    lines.push("            area(Content) {");
    lines.push("                group(Options) {");

    // Extract fields from request_page controls
    const fields = extractRequestFields(def.request_page);
    if (fields.length > 0) {
      for (const f of fields) {
        const cap = f.caption || f.source_expr || f.name;
        lines.push(`                    field(${f.name}; "${escapeString(cap)}") {}`);
      }
    } else if (parameters.length > 0) {
      for (const p of parameters) {
        lines.push(`                    field(${p.name}; "${escapeString(p.caption || p.name)}") {}`);
      }
    }

    lines.push("                }");
    lines.push("            }");
    lines.push("        }");
    lines.push("    }");
  }

  // Rendering Layouts block
  const layouts = def.rendering || def.layouts || [];
  if (layouts.length > 0) {
    lines.push("");
    lines.push("    rendering {");
    for (const lay of layouts) {
      const layName = lay.name || "Main";
      lines.push(`        layout(${layName}) {`);
      lines.push(`            type: ${lay.layout_type || lay.type || "BosLayout"};`);
      if (lay.caption) {
        lines.push(`            caption: "${escapeString(lay.caption)}";`);
      }

      const bands = lay.bands || [];
      if (bands.length > 0) {
        const allBandsEmpty = bands.every(b => !b.controls || b.controls.length === 0);
        lines.push("            bands {");
        for (const band of bands) {
          const bandToEmit = allBandsEmpty
            ? synthesizeBandControls(band, def)
            : band;
          emitBand(bandToEmit, lines, "                ");
        }
        lines.push("            }");
      }

      lines.push("        }");
    }
    lines.push("    }");
  }

  lines.push("}");
  lines.push("");
  return lines.join("\n");
}

function emitDataItem(di, lines, indent) {
  const srcName = di.source_name || di.source || di.name;
  lines.push(`${indent}dataitem ${di.name} from table ${srcName} {`);

  const innerIndent = indent + "    ";

  if (di.link) {
    lines.push(`${innerIndent}link: ${di.link};`);
  }

  if (Array.isArray(di.sorting) && di.sorting.length > 0) {
    const sortStr = di.sorting.map(s => `${s.column} ${s.ascending !== false ? "asc" : "desc"}`).join(", ");
    lines.push(`${innerIndent}sorting: ${sortStr};`);
  }

  if (Array.isArray(di.request_filter_fields) && di.request_filter_fields.length > 0) {
    lines.push(`${innerIndent}requestFilterFields: ${di.request_filter_fields.join(", ")};`);
  }

  for (const col of di.columns || []) {
    const colExpr = col.source_expr || col.expr || col.name;
    const incCap = col.include_caption ? " { includeCaption: true; }" : " {}";
    lines.push(`${innerIndent}column(${col.name}; ${colExpr})${incCap}`);
  }

  for (const child of di.data_items || []) {
    emitDataItem(child, lines, innerIndent);
  }

  lines.push(`${indent}}`);
}

function emitBand(band, lines, indent) {
  const rawType = band.band_type || band.type || band.kind || "Detail";
  const bandKeyword = normalizeBandKeyword(rawType);
  const height = band.height || getProp(band.props, "height") || "10mm";
  const attrs = [];

  if (band.data_item) {
    attrs.push(`dataItem: "${escapeString(band.data_item)}"`);
  }
  attrs.push(`height: "${height}"`);

  const controls = band.controls || [];
  if (controls.length === 0) {
    lines.push(`${indent}${bandKeyword}(${attrs.join(", ")}) {}`);
  } else {
    lines.push(`${indent}${bandKeyword}(${attrs.join(", ")}) {`);
    const ctrlIndent = indent + "    ";
    for (const ctrl of controls) {
      emitControl(ctrl, lines, ctrlIndent);
    }
    lines.push(`${indent}}`);
  }
}

function emitControl(ctrl, lines, indent) {
  const type = ctrl.control_type || ctrl.kind?.toLowerCase() || ctrl.type || "textbox";
  const name = sanitizeIdent(ctrl.name || "ctrl");
  const x = ctrl.x || getProp(ctrl.props, "x") || "10mm";
  const y = ctrl.y || getProp(ctrl.props, "y") || "2mm";
  const w = ctrl.width || getProp(ctrl.props, "width") || "35mm";
  const h = ctrl.height || getProp(ctrl.props, "height") || "6mm";

  const attrs = [`x: "${x}"`, `y: "${y}"`, `width: "${w}"`, `height: "${h}"`];

  const caption = ctrl.caption || getProp(ctrl.props, "caption");
  if (caption) attrs.push(`caption: "${escapeString(caption)}"`);

  const expr = ctrl.source_expr || ctrl.sourceExpr || getProp(ctrl.props, "sourceExpr");
  if (expr) attrs.push(`sourceExpr: "${escapeString(expr)}"`);

  const fontSize = ctrl.style?.fontSize || getProp(ctrl.props, "fontSize");
  if (fontSize) attrs.push(`fontSize: "${escapeString(fontSize)}"`);

  const fontWeight = ctrl.style?.fontWeight || getProp(ctrl.props, "fontWeight");
  if (fontWeight) attrs.push(`fontWeight: "${escapeString(fontWeight)}"`);

  const textAlign = ctrl.style?.textAlign || getProp(ctrl.props, "textAlign");
  if (textAlign) attrs.push(`textAlign: "${escapeString(textAlign)}"`);

  lines.push(`${indent}${type}(${name}) { ${attrs.join("; ")}; }`);
}

function sanitizeIdent(raw) {
  const cleaned = String(raw || "ctrl").replace(/[^a-zA-Z0-9_]/g, "_");
  return /^[a-zA-Z_]/.test(cleaned) ? cleaned : `c_${cleaned}`;
}

function findDataItemRecursive(items, targetName) {
  if (!Array.isArray(items)) return null;
  for (const di of items) {
    if (di.name?.toLowerCase() === targetName?.toLowerCase()) {
      return { item: di, isChild: false };
    }
    const subItems = di.data_items || di.items || [];
    for (const sub of subItems) {
      if (sub.name?.toLowerCase() === targetName?.toLowerCase()) {
        return { item: sub, isChild: true };
      }
    }
  }
  return null;
}

function formatColumnTitle(raw) {
  if (!raw) return "Field";
  return String(raw)
    .replace(/_/g, " ")
    .replace(/([a-z])([A-Z])/g, "$1 $2")
    .replace(/\b\w/g, c => c.toUpperCase());
}

function synthesizeBandControls(band, def) {
  const rawType = (band.band_type || band.type || band.kind || "Detail").toLowerCase();
  const dataItems = def.data_items || [];
  const primaryDi = dataItems[0];
  const controls = [];

  if (rawType === "pageheader") {
    controls.push({
      control_type: "label",
      name: "Lbl_ReportTitle",
      x: "4mm",
      y: "2mm",
      width: "120mm",
      height: "7mm",
      caption: def.caption || def.name || "Enterprise Report",
      style: { fontSize: "13pt", fontWeight: "bold" }
    });
    controls.push({
      control_type: "textbox",
      name: "Txt_ExecutedAt",
      x: "132mm",
      y: "2mm",
      width: "54mm",
      height: "5mm",
      sourceExpr: "=ctx.report.executionTime",
      style: { fontSize: "8pt", textAlign: "right" }
    });

    const cols = (primaryDi?.columns || []).slice(0, 6);
    if (cols.length > 0) {
      const usableW = 182;
      const colW = Math.floor(usableW / cols.length);
      cols.forEach((col, idx) => {
        controls.push({
          control_type: "label",
          name: `Hdr_${sanitizeIdent(col.name)}`,
          x: `${4 + idx * colW}mm`,
          y: "14mm",
          width: `${colW - 2}mm`,
          height: "6mm",
          caption: col.caption || formatColumnTitle(col.name),
          style: { fontSize: "9pt", fontWeight: "bold" }
        });
      });
    }
  } else if (rawType === "detail") {
    const found = band.data_item
      ? findDataItemRecursive(dataItems, band.data_item)
      : (primaryDi ? { item: primaryDi, isChild: false } : null);
    const targetDi = found?.item || primaryDi;
    const isChild = Boolean(found?.isChild);
    const cols = (targetDi?.columns || []).slice(0, 6);

    if (cols.length > 0) {
      const startX = isChild ? 12 : 4;
      const usableW = isChild ? 174 : 182;
      const colW = Math.floor(usableW / cols.length);
      cols.forEach((col, idx) => {
        const exprField = col.name || col.source_expr || col.expr;
        controls.push({
          control_type: "textbox",
          name: `Txt_${sanitizeIdent(targetDi.name)}_${sanitizeIdent(col.name)}`,
          x: `${startX + idx * colW}mm`,
          y: "1mm",
          width: `${colW - 2}mm`,
          height: "6mm",
          sourceExpr: `${targetDi.name}.${exprField}`,
          style: { fontSize: isChild ? "8.5pt" : "9pt" }
        });
      });
    }
  } else if (rawType === "pagefooter") {
    controls.push({
      control_type: "label",
      name: "Lbl_FooterEngine",
      x: "4mm",
      y: "2mm",
      width: "100mm",
      height: "5mm",
      caption: `BOS Enterprise Reporting • ${def.name || ""}`,
      style: { fontSize: "8pt" }
    });
    controls.push({
      control_type: "textbox",
      name: "Txt_PageOf",
      x: "132mm",
      y: "2mm",
      width: "54mm",
      height: "5mm",
      sourceExpr: "Globals.PageOf",
      style: { fontSize: "8pt", textAlign: "right" }
    });
  }

  return { ...band, controls };
}

/**
 * Generates batch ReportEditOp list to auto-layout controls across PageHeader, Detail, and PageFooter bands.
 */
export function buildAutoLayoutOps(layoutName, bands, datasetItems, reportCaption, reportName) {
  const ops = [];
  const dataItems = (datasetItems || []).filter(d => (d.kind || "dataitem") !== "datasource");
  const primaryDi = dataItems[0] || datasetItems?.[0];

  for (const band of bands || []) {
    const rawType = (band.band_type || band.type || band.name || "").toLowerCase();
    const bandTarget = band.name || band.band_type;
    const isAutoTarget = rawType.includes("pageheader") || rawType.includes("detail") || rawType.includes("pagefooter");
    if (!isAutoTarget) continue;

    const dataItemProp = band.data_item || getProp(band.props, "dataItem");

    ops.push({
      op: "clearBandControls",
      layout: layoutName,
      band: bandTarget
    });

    if (rawType.includes("pageheader")) {
      ops.push({
        op: "addControl",
        layout: layoutName,
        band: bandTarget,
        control_type: "label",
        name: "Lbl_ReportTitle",
        props: [
          ["x", "4mm"],
          ["y", "2mm"],
          ["width", "120mm"],
          ["height", "7mm"],
          ["caption", reportCaption || reportName || "Enterprise Report"],
          ["fontSize", "13pt"],
          ["fontWeight", "bold"]
        ]
      });
      ops.push({
        op: "addControl",
        layout: layoutName,
        band: bandTarget,
        control_type: "textbox",
        name: "Txt_ExecutedAt",
        props: [
          ["x", "132mm"],
          ["y", "2mm"],
          ["width", "54mm"],
          ["height", "5mm"],
          ["sourceExpr", "=ctx.report.executionTime"],
          ["fontSize", "8pt"],
          ["textAlign", "right"]
        ]
      });

      const cols = (primaryDi?.columns || []).slice(0, 6);
      if (cols.length > 0) {
        const colW = Math.floor(182 / cols.length);
        cols.forEach((col, idx) => {
          ops.push({
            op: "addControl",
            layout: layoutName,
            band: bandTarget,
            control_type: "label",
            name: `Hdr_${sanitizeIdent(col.name)}`,
            props: [
              ["x", `${4 + idx * colW}mm`],
              ["y", "14mm"],
              ["width", `${colW - 2}mm`],
              ["height", "6mm"],
              ["caption", col.caption || formatColumnTitle(col.name)],
              ["fontSize", "9pt"],
              ["fontWeight", "bold"]
            ]
          });
        });
      }
    } else if (rawType.includes("detail")) {
      const found = dataItemProp
        ? findDataItemRecursive(dataItems, dataItemProp)
        : (primaryDi ? { item: primaryDi, isChild: false } : null);
      const targetDi = found?.item || primaryDi;
      const isChild = Boolean(found?.isChild);
      const cols = (targetDi?.columns || []).slice(0, 6);

      if (cols.length > 0) {
        const startX = isChild ? 12 : 4;
        const usableW = isChild ? 174 : 182;
        const colW = Math.floor(usableW / cols.length);
        cols.forEach((col, idx) => {
          const exprField = col.name || col.source_expr || col.expr;
          ops.push({
            op: "addControl",
            layout: layoutName,
            band: bandTarget,
            control_type: "textbox",
            name: `Txt_${sanitizeIdent(targetDi.name)}_${sanitizeIdent(col.name)}`,
            props: [
              ["x", `${startX + idx * colW}mm`],
              ["y", "1mm"],
              ["width", `${colW - 2}mm`],
              ["height", "6mm"],
              ["sourceExpr", `=${targetDi.name}.${exprField}`]
            ]
          });
        });
      }
    } else if (rawType.includes("pagefooter")) {
      ops.push({
        op: "addControl",
        layout: layoutName,
        band: bandTarget,
        control_type: "label",
        name: "Lbl_FooterEngine",
        props: [
          ["x", "4mm"],
          ["y", "2mm"],
          ["width", "100mm"],
          ["height", "5mm"],
          ["caption", `BOS Enterprise Reporting • ${reportName || ""}`]
        ]
      });
      ops.push({
        op: "addControl",
        layout: layoutName,
        band: bandTarget,
        control_type: "textbox",
        name: "Txt_PageOf",
        props: [
          ["x", "132mm"],
          ["y", "2mm"],
          ["width", "54mm"],
          ["height", "5mm"],
          ["sourceExpr", "Globals.PageOf"],
          ["textAlign", "right"]
        ]
      });
    }
  }

  return ops;
}

function normalizeBandKeyword(bandType) {
  const lower = String(bandType).toLowerCase();
  switch (lower) {
    case "pageheader": return "pageHeader";
    case "detail": return "detail";
    case "pagefooter": return "pageFooter";
    case "transheader": return "transHeader";
    case "transfooter": return "transFooter";
    case "groupheader": return "groupHeader";
    case "groupfooter": return "groupFooter";
    case "reportheader": return "reportHeader";
    case "reportsummary": return "reportSummary";
    default: return bandType;
  }
}

function extractRequestFields(requestPage) {
  const fields = [];
  function walk(node) {
    if (!node) return;
    if (node.kind === "field" || node.type === "field") {
      fields.push(node);
    }
    if (Array.isArray(node.children)) {
      for (const child of node.children) walk(child);
    }
  }
  walk(requestPage);
  return fields;
}

function getProp(props, name) {
  if (!Array.isArray(props)) return null;
  const match = props.find(p => p.name?.toLowerCase() === name.toLowerCase());
  return match ? match.value : null;
}

function escapeString(str) {
  return String(str).replace(/"/g, '\\"');
}

function formatParamValue(val, type) {
  if (typeof val === "boolean" || type === "Boolean") {
    return String(val).toLowerCase() === "true" ? "true" : "false";
  }
  if (typeof val === "number" || type === "Integer" || type === "Decimal") {
    return String(val);
  }
  return `"${escapeString(val)}"`;
}
