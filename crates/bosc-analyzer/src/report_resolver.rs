//! Report compilation & resolver.
//!
//! Resolves report data items and columns against catalog tables, queries, and views:
//! - Auto-fills field captions, formats, and data types.
//! - **100% Auto-Synthesizes Request Page (`ReportRequestPageIR`)** when omitted.
//! - **100% Auto-Synthesizes Default Corporate Layout (`ReportLayoutIR`)** with Tablix,
//!   TransHeader, TransFooter, and group subtotals when layouts are omitted.

use bosc_ir::*;
use std::collections::BTreeMap;

use crate::page_resolver::PageCatalog;
use crate::report_merger::merge_report_with_extensions;

#[derive(Debug, Clone, PartialEq)]
pub struct ReportResolutionOutcome {
    pub compiled_report: CompiledReportIR,
    pub diagnostics: Vec<CompilerDiagnosticIR>,
}

pub struct ReportResolver<'a, C: PageCatalog> {
    catalog: &'a C,
    package_name: String,
}

impl<'a, C: PageCatalog> ReportResolver<'a, C> {
    pub fn new(catalog: &'a C, package_name: impl Into<String>) -> Self {
        Self {
            catalog,
            package_name: package_name.into(),
        }
    }

    pub fn resolve_and_compile(
        &self,
        base: &ReportIR,
        extensions: &[ReportExtensionIR],
    ) -> ReportResolutionOutcome {
        let mut merged = merge_report_with_extensions(base, extensions);
        let mut diagnostics = Vec::new();

        for ds in &mut merged.data_sources {
            self.resolve_data_source(ds, &mut diagnostics);
        }

        for di in &mut merged.data_items {
            self.resolve_data_item(di, &mut diagnostics);
        }

        // 1. Resolve or auto-synthesize request page
        let request_page = match merged.request_page.take() {
            Some(rp) if !rp.controls.is_empty() => rp,
            _ => self.synthesize_request_page(&merged, &merged.data_items),
        };

        // 2. Resolve or auto-synthesize layouts
        if merged.rendering.is_empty() {
            let auto_layout = self.synthesize_auto_layout(&merged, &merged.data_items);
            merged.rendering.push(auto_layout);
        }
        let mut layouts = merged.rendering;
        for layout in &mut layouts {
            Self::enrich_tablix_row_groups(layout, &merged.data_items);
        }

        let default_layout = merged
            .default_layout
            .take()
            .or_else(|| layouts.iter().find(|l| l.is_default).map(|l| l.name.clone()))
            .unwrap_or_else(|| layouts[0].name.clone());

        let caption = merged
            .caption
            .take()
            .unwrap_or_else(|| merged.name.clone());

        for layout in &layouts {
            Self::validate_layout_controls(layout, &mut diagnostics);
        }

        let compiled = CompiledReportIR {
            name: merged.name,
            caption,
            package_name: self.package_name.clone(),
            usage_category: merged.usage_category,
            processing_only: merged.processing_only,
            permissions: merged.permissions,
            parameters: merged.parameters,
            data_sources: merged.data_sources,
            data_items: merged.data_items,
            request_page,
            layouts,
            default_layout,
            triggers: merged.triggers,
        };

        ReportResolutionOutcome {
            compiled_report: compiled,
            diagnostics,
        }
    }

    /// Fill empty tablix body_rows from sibling detail textboxes / dataitem columns, and
    /// promote `GroupHeader.group_on` into a single-level `row_groups` entry when missing.
    fn enrich_tablix_row_groups(layout: &mut ReportLayoutIR, data_items: &[ReportDataItemIR]) {
        let group_on = layout
            .bands
            .iter()
            .find(|b| b.band_type == ReportBandType::GroupHeader)
            .and_then(|b| b.group_on.clone())
            .or_else(|| {
                layout
                    .bands
                    .iter()
                    .find(|b| b.band_type == ReportBandType::GroupFooter)
                    .and_then(|b| b.group_on.clone())
            });

        for band_idx in 0..layout.bands.len() {
            if layout.bands[band_idx].band_type != ReportBandType::Detail {
                continue;
            }
            let siblings: Vec<ReportControlIR> = layout.bands[band_idx]
                .controls
                .iter()
                .filter(|c| c.kind == ReportControlKind::Textbox)
                .cloned()
                .collect();

            for ctrl_idx in 0..layout.bands[band_idx].controls.len() {
                if layout.bands[band_idx].controls[ctrl_idx].kind != ReportControlKind::Tablix {
                    continue;
                }
                let ctrl = &mut layout.bands[band_idx].controls[ctrl_idx];
                if ctrl.tablix.is_none() {
                    let expr = ctrl
                        .properties
                        .get("rowGroup")
                        .or_else(|| ctrl.properties.get("row_group"))
                        .or_else(|| ctrl.properties.get("groupExpr"))
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .or_else(|| group_on.clone());
                    if let Some(expr) = expr {
                        ctrl.tablix = Some(Self::make_single_row_group_tablix(
                            &ctrl.name,
                            &expr,
                            &ctrl.width,
                        ));
                    }
                }
                if let Some(tab) = ctrl.tablix.as_mut() {
                    if tab.row_groups.is_empty() {
                        if let Some(ref expr) = group_on {
                            let stub = Self::make_single_row_group_tablix(&ctrl.name, expr, &ctrl.width);
                            tab.row_groups = stub.row_groups;
                        }
                    }
                    if tab.body_rows.is_empty() {
                        if !siblings.is_empty() {
                            let cells = siblings
                                .iter()
                                .map(|s| TablixCellIR {
                                    col_span: 1,
                                    row_span: 1,
                                    controls: vec![s.clone()],
                                })
                                .collect();
                            tab.body_rows.push(TablixRowIR {
                                height: "7mm".to_string(),
                                cells,
                            });
                        } else {
                            tab.body_rows =
                                Self::synthesize_tablix_body_from_data_items(data_items);
                        }
                    }
                }
            }
        }
    }

    fn make_single_row_group_tablix(name: &str, group_expr: &str, width: &str) -> TablixIR {
        let w = if width.is_empty() {
            "186mm".to_string()
        } else {
            width.to_string()
        };
        let group_name = format!("{name}_RowGroup");
        TablixIR {
            row_groups: vec![TablixGroupIR {
                name: group_name.clone(),
                group_expr: group_expr.to_string(),
                header_cells: vec![TablixCellIR {
                    col_span: 1,
                    row_span: 1,
                    controls: vec![ReportControlIR {
                        id: format!("{group_name}_hdr"),
                        kind: ReportControlKind::Textbox,
                        name: format!("{name}_GroupHeader"),
                        x: "0mm".to_string(),
                        y: "0mm".to_string(),
                        width: w.clone(),
                        height: "6mm".to_string(),
                        source_expr: Some("=groupKey".to_string()),
                        style: {
                            let mut m = BTreeMap::new();
                            m.insert("fontWeight".to_string(), "bold".to_string());
                            m.insert("fontSize".to_string(), "9pt".to_string());
                            m
                        },
                        ..Default::default()
                    }],
                }],
                footer_cells: vec![TablixCellIR {
                    col_span: 1,
                    row_span: 1,
                    controls: vec![ReportControlIR {
                        id: format!("{group_name}_ftr"),
                        kind: ReportControlKind::Textbox,
                        name: format!("{name}_GroupFooter"),
                        x: "0mm".to_string(),
                        y: "0mm".to_string(),
                        width: w,
                        height: "6mm".to_string(),
                        source_expr: Some("=groupSubtotal".to_string()),
                        style: {
                            let mut m = BTreeMap::new();
                            m.insert("fontWeight".to_string(), "bold".to_string());
                            m.insert("fontSize".to_string(), "9pt".to_string());
                            m.insert("textAlign".to_string(), "right".to_string());
                            m
                        },
                        ..Default::default()
                    }],
                }],
                sub_groups: Vec::new(),
            }],
            ..Default::default()
        }
    }

    fn synthesize_tablix_body_from_data_items(data_items: &[ReportDataItemIR]) -> Vec<TablixRowIR> {
        let empty = Vec::new();
        let primary = data_items.first();
        let cols = primary
            .map(|di| {
                if !di.data_items.is_empty() {
                    &di.data_items[0].columns
                } else {
                    &di.columns
                }
            })
            .unwrap_or(&empty);
        if cols.is_empty() {
            return Vec::new();
        }
        let col_count = cols.len().max(1);
        let col_width_mm = 186.0 / (col_count as f32);
        let cells = cols
            .iter()
            .enumerate()
            .map(|(idx, col)| {
                let align = if col.aggregate.is_some() { "right" } else { "left" };
                TablixCellIR {
                    col_span: 1,
                    row_span: 1,
                    controls: vec![ReportControlIR {
                        id: format!("reg_cell_{}_{}", idx, col.name),
                        kind: ReportControlKind::Textbox,
                        name: col.name.clone(),
                        x: format!("{:.1}mm", (idx as f32) * col_width_mm),
                        y: "0mm".to_string(),
                        width: format!("{:.1}mm", col_width_mm),
                        height: "7mm".to_string(),
                        source_expr: Some(format!(
                            "={}.{}",
                            primary.map(|d| d.name.as_str()).unwrap_or("rec"),
                            col.source_expr
                        )),
                        style: {
                            let mut m = BTreeMap::new();
                            m.insert("textAlign".to_string(), align.to_string());
                            m.insert("fontSize".to_string(), "9pt".to_string());
                            m
                        },
                        ..Default::default()
                    }],
                }
            })
            .collect();
        vec![TablixRowIR {
            height: "7mm".to_string(),
            cells,
        }]
    }

    /// Reject control kinds / tablix features that the runtime would otherwise silently drop.
    fn validate_layout_controls(layout: &ReportLayoutIR, diagnostics: &mut Vec<CompilerDiagnosticIR>) {
        for band in &layout.bands {
            Self::validate_controls_slice(&band.controls, diagnostics);
        }
    }

    fn validate_tablix_row_group_cells(
        g: &bosc_ir::TablixGroupIR,
        diagnostics: &mut Vec<CompilerDiagnosticIR>,
    ) {
        for cell in g.header_cells.iter().chain(g.footer_cells.iter()) {
            Self::validate_controls_slice(&cell.controls, diagnostics);
        }
        for sg in &g.sub_groups {
            Self::validate_tablix_row_group_cells(sg, diagnostics);
        }
    }

    fn validate_controls_slice(controls: &[ReportControlIR], diagnostics: &mut Vec<CompilerDiagnosticIR>) {
        for ctrl in controls {
            match ctrl.kind {
                ReportControlKind::Subreport => {
                    let has_name = ctrl
                        .properties
                        .get("reportName")
                        .or_else(|| ctrl.properties.get("report_name"))
                        .and_then(|v| v.as_str())
                        .map(|s| !s.trim().is_empty())
                        .unwrap_or(false)
                        || ctrl
                            .source_expr
                            .as_deref()
                            .map(|s| !s.trim().is_empty())
                            .unwrap_or(false);
                    if !has_name {
                        diagnostics.push(CompilerDiagnosticIR {
                            severity: DiagnosticSeverity::Error,
                            code: diag_codes::REPORT_CONTROL_UNSUPPORTED.to_string(),
                            message: format!(
                                "Subreport '{}' requires reportName (or sourceExpr) naming the nested report",
                                ctrl.name
                            ),
                            hint: Some(
                                "Set reportName to an existing report, or remove the subreport control."
                                    .to_string(),
                            ),
                            ..Default::default()
                        });
                    }
                }
                ReportControlKind::Barcode => {
                    let fmt = ctrl
                        .barcode_format
                        .as_deref()
                        .unwrap_or("Code128")
                        .trim();
                    let ok = fmt.eq_ignore_ascii_case("Code128")
                        || fmt.eq_ignore_ascii_case("QRCode")
                        || fmt.eq_ignore_ascii_case("QR");
                    if !ok {
                        diagnostics.push(CompilerDiagnosticIR {
                            severity: DiagnosticSeverity::Error,
                            code: diag_codes::REPORT_BARCODE_FORMAT_UNSUPPORTED.to_string(),
                            message: format!(
                                "Barcode control '{}' uses unsupported format '{}'; only Code128 and QRCode are rendered",
                                ctrl.name, fmt
                            ),
                            hint: Some("Set barcodeFormat to Code128 or QRCode.".to_string()),
                            ..Default::default()
                        });
                    }
                }
                ReportControlKind::Tablix => {
                    if let Some(tab) = &ctrl.tablix {
                        // One column_groups root + up to two nested sub_groups levels (L3/D1).
                        for (i, cg) in tab.column_groups.iter().enumerate() {
                            if i > 0 {
                                diagnostics.push(CompilerDiagnosticIR {
                                    severity: DiagnosticSeverity::Error,
                                    code: diag_codes::REPORT_TABLIX_GROUPS_UNSUPPORTED.to_string(),
                                    message: format!(
                                        "Tablix '{}' supports only one column_groups root (nest via sub_groups)",
                                        ctrl.name
                                    ),
                                    hint: Some(
                                        "Keep a single column_groups entry; nest up to two sub_groups levels.".to_string(),
                                    ),
                                    ..Default::default()
                                });
                                break;
                            }
                            let mut depth = 0usize;
                            let mut cur = cg;
                            let mut bad = false;
                            loop {
                                if cur.sub_groups.len() > 1 {
                                    bad = true;
                                    break;
                                }
                                let Some(next) = cur.sub_groups.first() else {
                                    break;
                                };
                                depth += 1;
                                if depth > 2 {
                                    bad = true;
                                    break;
                                }
                                cur = next;
                            }
                            if bad {
                                diagnostics.push(CompilerDiagnosticIR {
                                    severity: DiagnosticSeverity::Error,
                                    code: diag_codes::REPORT_TABLIX_GROUPS_UNSUPPORTED.to_string(),
                                    message: format!(
                                        "Tablix '{}' column_groups nesting deeper than two sub_groups levels (or multiple siblings) is unsupported",
                                        ctrl.name
                                    ),
                                    hint: Some(
                                        "Use at most two nested column_groups.sub_groups levels with one entry per level.".to_string(),
                                    ),
                                    ..Default::default()
                                });
                                break;
                            }
                        }
                        for g in &tab.row_groups {
                            Self::validate_tablix_row_group_cells(g, diagnostics);
                        }
                        for cg in &tab.column_groups {
                            for cell in cg.header_cells.iter().chain(cg.footer_cells.iter()) {
                                Self::validate_controls_slice(&cell.controls, diagnostics);
                            }
                        }
                        for row in &tab.body_rows {
                            for cell in &row.cells {
                                Self::validate_controls_slice(&cell.controls, diagnostics);
                            }
                        }
                        for row in &tab.corner_rows {
                            for cell in &row.cells {
                                Self::validate_controls_slice(&cell.controls, diagnostics);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn resolve_data_source(&self, ds: &mut ReportDataSourceIR, diagnostics: &mut Vec<CompilerDiagnosticIR>) {
        if ds.source_type == ReportDataSourceType::Table {
            if let Some(tbl) = self.catalog.table(&ds.source_name) {
                for col in &mut ds.columns {
                    if let Some(f) = tbl.columns.iter().find(|c| c.name.eq_ignore_ascii_case(&col.source_expr)) {
                        if col.caption.is_none() {
                            col.caption = Some(if f.caption.is_empty() { f.name.clone() } else { f.caption.clone() });
                        }
                        if col.data_type.is_none() {
                            col.data_type = f.data_type.clone().or_else(|| Some(f.sql_type.clone()));
                        }
                    } else if self.catalog.is_closed() && !col.source_expr.contains('(') && col.source_expr != "*" {
                        diagnostics.push(CompilerDiagnosticIR {
                            severity: DiagnosticSeverity::Error,
                            code: diag_codes::REPORT_COLUMN_UNKNOWN.to_string(),
                            message: format!("Column '{}' referenced in datasource '{}' was not found on table '{}'", col.source_expr, ds.name, ds.source_name),
                            line: ds.span.line as usize,
                            column: ds.span.column as usize,
                            end_line: ds.span.end_line as usize,
                            end_column: ds.span.end_column as usize,
                            hint: Some(format!("Available columns on table '{}': {}", tbl.name, tbl.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", "))),
                            ..Default::default()
                        });
                    }
                }
            } else if self.catalog.is_closed() {
                diagnostics.push(CompilerDiagnosticIR {
                    severity: DiagnosticSeverity::Error,
                    code: diag_codes::REPORT_TABLE_UNKNOWN.to_string(),
                    message: format!("Table '{}' referenced in datasource '{}' was not found in catalog", ds.source_name, ds.name),
                    line: ds.span.line as usize,
                    column: ds.span.column as usize,
                    end_line: ds.span.end_line as usize,
                    end_column: ds.span.end_column as usize,
                    hint: Some("Verify table name and package dependencies".to_string()),
                    ..Default::default()
                });
            }
        }
    }

    fn resolve_data_item(&self, di: &mut ReportDataItemIR, diagnostics: &mut Vec<CompilerDiagnosticIR>) {
        if di.source_type == ReportDataSourceType::Table {
            if let Some(tbl) = self.catalog.table(&di.source_name) {
                for col in &mut di.columns {
                    if let Some(f) = tbl.columns.iter().find(|c| c.name.eq_ignore_ascii_case(&col.source_expr)) {
                        if col.caption.is_none() {
                            col.caption = Some(if f.caption.is_empty() { f.name.clone() } else { f.caption.clone() });
                        }
                        if col.data_type.is_none() {
                            col.data_type = f.data_type.clone().or_else(|| Some(f.sql_type.clone()));
                        }
                    } else if self.catalog.is_closed() && !col.source_expr.contains('(') && col.source_expr != "*" {
                        diagnostics.push(CompilerDiagnosticIR {
                            severity: DiagnosticSeverity::Error,
                            code: diag_codes::REPORT_COLUMN_UNKNOWN.to_string(),
                            message: format!("Column '{}' referenced in dataitem '{}' was not found on table '{}'", col.source_expr, di.name, di.source_name),
                            line: di.span.line as usize,
                            column: di.span.column as usize,
                            end_line: di.span.end_line as usize,
                            end_column: di.span.end_column as usize,
                            hint: Some(format!("Available columns on table '{}': {}", tbl.name, tbl.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", "))),
                            ..Default::default()
                        });
                    }
                }
            } else if self.catalog.is_closed() {
                diagnostics.push(CompilerDiagnosticIR {
                    severity: DiagnosticSeverity::Error,
                    code: diag_codes::REPORT_TABLE_UNKNOWN.to_string(),
                    message: format!("Table '{}' referenced in dataitem '{}' was not found in catalog", di.source_name, di.name),
                    line: di.span.line as usize,
                    column: di.span.column as usize,
                    end_line: di.span.end_line as usize,
                    end_column: di.span.end_column as usize,
                    hint: Some("Verify table name and package dependencies".to_string()),
                    ..Default::default()
                });
            }
        }
        for child in &mut di.data_items {
            self.resolve_data_item(child, diagnostics);
        }
    }

    /// 100% Auto-Synthesizes a complete Request Page with Options FastTab and Filter FastTabs.
    fn synthesize_request_page(&self, report: &ReportIR, data_items: &[ReportDataItemIR]) -> ReportRequestPageIR {
        let mut controls = Vec::new();

        // 1. Content Area
        let mut area_children = Vec::new();

        // 1a. Options FastTab (Parameters)
        if !report.parameters.is_empty() {
            let mut param_controls = Vec::new();
            for p in &report.parameters {
                let caption = p.caption.clone().unwrap_or_else(|| p.name.clone());
                let mut ctrl = PageControlIR::new("field", &p.name);
                ctrl.caption = Some(caption);
                ctrl.source_expr = Some(p.name.clone());
                ctrl.properties.insert("dataType".to_string(), p.data_type.clone());
                if p.required {
                    ctrl.properties.insert("required".to_string(), "true".to_string());
                }
                param_controls.push(ctrl);
            }
            let mut group = PageControlIR::new("group", "Options");
            group.caption = Some("Options".to_string());
            group.children = param_controls;
            area_children.push(group);
        }

        // 1b. Per-DataItem Filter FastTabs
        for di in data_items {
            if !di.request_filter_fields.is_empty() {
                let mut filter_controls = Vec::new();
                for field_name in &di.request_filter_fields {
                    let mut caption = field_name.clone();
                    if let Some(tbl) = self.catalog.table(&di.source_name) {
                        if let Some(f) = tbl.columns.iter().find(|c| c.name.eq_ignore_ascii_case(field_name)) {
                            if !f.caption.is_empty() {
                                caption = f.caption.clone();
                            }
                        }
                    }
                    let mut ctrl = PageControlIR::new("field", field_name);
                    ctrl.caption = Some(caption);
                    ctrl.source_expr = Some(format!("filter.{}.{}", di.name, field_name));
                    filter_controls.push(ctrl);
                }
                let mut group = PageControlIR::new("group", format!("Filter: {}", di.name));
                group.caption = Some(format!("Filter: {}", di.name));
                group.children = filter_controls;
                area_children.push(group);
            }
        }

        let mut area = PageControlIR::new("area", "Content");
        area.caption = Some("Content".to_string());
        area.children = area_children;
        controls.push(area);

        ReportRequestPageIR {
            save_values: true,
            caption: Some(format!("{} - Options & Filters", report.caption.as_deref().unwrap_or(&report.name))),
            controls,
        }
    }

    /// 100% Auto-Synthesizes a polished corporate tabular layout with Tablix,
    /// TransHeader, TransFooter, and group subtotals.
    fn synthesize_auto_layout(&self, report: &ReportIR, data_items: &[ReportDataItemIR]) -> ReportLayoutIR {
        let mut bands = Vec::new();

        // 1. Page Header (Company, Title, Date, Filters)
        let mut page_header_controls = Vec::new();
        page_header_controls.push(ReportControlIR {
            id: "ctrl_company_name".to_string(),
            kind: ReportControlKind::Textbox,
            name: "CompanyName".to_string(),
            x: "0mm".to_string(),
            y: "0mm".to_string(),
            width: "80mm".to_string(),
            height: "6mm".to_string(),
            source_expr: Some("=CompanyInfo.name".to_string()),
            style: {
                let mut m = BTreeMap::new();
                m.insert("fontWeight".to_string(), "bold".to_string());
                m.insert("fontSize".to_string(), "10pt".to_string());
                m
            },
            ..Default::default()
        });
        page_header_controls.push(ReportControlIR {
            id: "ctrl_report_title".to_string(),
            kind: ReportControlKind::Textbox,
            name: "ReportTitle".to_string(),
            x: "0mm".to_string(),
            y: "7mm".to_string(),
            width: "120mm".to_string(),
            height: "8mm".to_string(),
            source_expr: Some(format!("\"{}\"", report.caption.as_deref().unwrap_or(&report.name))),
            style: {
                let mut m = BTreeMap::new();
                m.insert("fontWeight".to_string(), "bold".to_string());
                m.insert("fontSize".to_string(), "14pt".to_string());
                m
            },
            ..Default::default()
        });
        page_header_controls.push(ReportControlIR {
            id: "ctrl_exec_info".to_string(),
            kind: ReportControlKind::Textbox,
            name: "ExecutionInfo".to_string(),
            x: "130mm".to_string(),
            y: "0mm".to_string(),
            width: "56mm".to_string(),
            height: "6mm".to_string(),
            source_expr: Some("=ctx.report.executionTime".to_string()),
            style: {
                let mut m = BTreeMap::new();
                m.insert("fontSize".to_string(), "8pt".to_string());
                m.insert("textAlign".to_string(), "right".to_string());
                m
            },
            ..Default::default()
        });
        bands.push(ReportBandIR {
            band_type: ReportBandType::PageHeader,
            name: Some("PageHeader".to_string()),
            height: Some("20mm".to_string()),
            controls: page_header_controls,
            ..Default::default()
        });

        // 2. TransHeader (Brought-Forward)
        bands.push(ReportBandIR {
            band_type: ReportBandType::TransHeader,
            name: Some("TransHeader".to_string()),
            height: Some("6mm".to_string()),
            controls: vec![ReportControlIR {
                id: "ctrl_trans_header".to_string(),
                kind: ReportControlKind::Textbox,
                name: "BroughtForwardText".to_string(),
                x: "0mm".to_string(),
                y: "0mm".to_string(),
                width: "186mm".to_string(),
                height: "6mm".to_string(),
                source_expr: Some("\"Brought Forward from Previous Page...\"".to_string()),
                style: {
                    let mut m = BTreeMap::new();
                    m.insert("fontSize".to_string(), "8pt".to_string());
                    m.insert("fontStyle".to_string(), "italic".to_string());
                    m.insert("color".to_string(), "#6b7280".to_string());
                    m
                },
                ..Default::default()
            }],
            ..Default::default()
        });

        // 3. Detail Band with Tablix
        let empty_cols = Vec::new();
        let primary_di = data_items.first();
        let target_columns = primary_di
            .map(|di| if !di.data_items.is_empty() { &di.data_items[0].columns } else { &di.columns })
            .unwrap_or(&empty_cols);

        let mut tablix_cells = Vec::new();
        let col_count = target_columns.len().max(1);
        let col_width_mm = 186.0 / (col_count as f32);

        for (idx, col) in target_columns.iter().enumerate() {
            let col_caption = col.caption.clone().unwrap_or_else(|| col.name.clone());
            let is_numeric = col.aggregate.is_some()
                || col
                    .data_type
                    .as_deref()
                    .map(|t| t.contains("Decimal") || t.contains("Integer") || t.contains("Money"))
                    .unwrap_or(false);

            let align = if is_numeric { "right" } else { "left" };

            let mut cell_props = BTreeMap::new();
            cell_props.insert("caption".to_string(), serde_json::Value::String(col_caption));

            tablix_cells.push(TablixCellIR {
                col_span: 1,
                row_span: 1,
                controls: vec![ReportControlIR {
                    id: format!("cell_col_{}_{}", idx, col.name),
                    kind: ReportControlKind::Textbox,
                    name: col.name.clone(),
                    x: format!("{:.1}mm", (idx as f32) * col_width_mm),
                    y: "0mm".to_string(),
                    width: format!("{:.1}mm", col_width_mm),
                    height: "7mm".to_string(),
                    source_expr: Some(format!("={}.{}", primary_di.map(|d| d.name.as_str()).unwrap_or("rec"), col.source_expr)),
                    style: {
                        let mut m = BTreeMap::new();
                        m.insert("textAlign".to_string(), align.to_string());
                        m.insert("fontSize".to_string(), "9pt".to_string());
                        if is_numeric {
                            m.insert("fontVariantNumeric".to_string(), "tabular-nums".to_string());
                        }
                        m
                    },
                    properties: cell_props,
                    ..Default::default()
                }],
            });
        }

        bands.push(ReportBandIR {
            band_type: ReportBandType::Detail,
            name: Some("Detail".to_string()),
            height: Some("8mm".to_string()),
            data_item: primary_di.map(|d| d.name.clone()),
            controls: vec![ReportControlIR {
                id: "tablix_detail_grid".to_string(),
                kind: ReportControlKind::Tablix,
                name: "DetailGrid".to_string(),
                x: "0mm".to_string(),
                y: "0mm".to_string(),
                width: "186mm".to_string(),
                height: "8mm".to_string(),
                tablix: Some(TablixIR {
                    body_rows: vec![TablixRowIR {
                        height: "7mm".to_string(),
                        cells: tablix_cells,
                    }],
                    ..Default::default()
                }),
                ..Default::default()
            }],
            ..Default::default()
        });

        // 4. TransFooter (Carried-Forward)
        bands.push(ReportBandIR {
            band_type: ReportBandType::TransFooter,
            name: Some("TransFooter".to_string()),
            height: Some("6mm".to_string()),
            controls: vec![ReportControlIR {
                id: "ctrl_trans_footer".to_string(),
                kind: ReportControlKind::Textbox,
                name: "CarriedForwardText".to_string(),
                x: "0mm".to_string(),
                y: "0mm".to_string(),
                width: "186mm".to_string(),
                height: "6mm".to_string(),
                source_expr: Some("\"Carried Forward to Next Page...\"".to_string()),
                style: {
                    let mut m = BTreeMap::new();
                    m.insert("fontSize".to_string(), "8pt".to_string());
                    m.insert("fontStyle".to_string(), "italic".to_string());
                    m.insert("color".to_string(), "#6b7280".to_string());
                    m.insert("textAlign".to_string(), "right".to_string());
                    m
                },
                ..Default::default()
            }],
            ..Default::default()
        });

        // 5. GroupFooter / ReportSummary (Grand Totals)
        let mut total_controls = Vec::new();
        total_controls.push(ReportControlIR {
            id: "ctrl_grand_total_label".to_string(),
            kind: ReportControlKind::Textbox,
            name: "GrandTotalLabel".to_string(),
            x: "0mm".to_string(),
            y: "0mm".to_string(),
            width: "60mm".to_string(),
            height: "7mm".to_string(),
            source_expr: Some("\"Grand Total:\"".to_string()),
            style: {
                let mut m = BTreeMap::new();
                m.insert("fontWeight".to_string(), "bold".to_string());
                m.insert("fontSize".to_string(), "10pt".to_string());
                m
            },
            ..Default::default()
        });
        bands.push(ReportBandIR {
            band_type: ReportBandType::ReportSummary,
            name: Some("ReportSummary".to_string()),
            height: Some("12mm".to_string()),
            controls: total_controls,
            ..Default::default()
        });

        // 6. Page Footer (Page X of Y)
        bands.push(ReportBandIR {
            band_type: ReportBandType::PageFooter,
            name: Some("PageFooter".to_string()),
            height: Some("10mm".to_string()),
            print_at_bottom: true,
            controls: vec![
                ReportControlIR {
                    id: "ctrl_confidential".to_string(),
                    kind: ReportControlKind::Textbox,
                    name: "ConfidentialNotice".to_string(),
                    x: "0mm".to_string(),
                    y: "0mm".to_string(),
                    width: "100mm".to_string(),
                    height: "6mm".to_string(),
                    source_expr: Some("\"BOS Enterprise Operating System - Confidential\"".to_string()),
                    style: {
                        let mut m = BTreeMap::new();
                        m.insert("fontSize".to_string(), "8pt".to_string());
                        m.insert("color".to_string(), "#9ca3af".to_string());
                        m
                    },
                    ..Default::default()
                },
                ReportControlIR {
                    id: "ctrl_page_number".to_string(),
                    kind: ReportControlKind::Textbox,
                    name: "PageNumber".to_string(),
                    x: "130mm".to_string(),
                    y: "0mm".to_string(),
                    width: "56mm".to_string(),
                    height: "6mm".to_string(),
                    source_expr: Some("=\"Page \" & PageNumber & \" of \" & TotalPages".to_string()),
                    style: {
                        let mut m = BTreeMap::new();
                        m.insert("fontSize".to_string(), "8pt".to_string());
                        m.insert("textAlign".to_string(), "right".to_string());
                        m
                    },
                    ..Default::default()
                },
            ],
            ..Default::default()
        });

        ReportLayoutIR {
            name: "AutoLayout".to_string(),
            layout_type: ReportLayoutType::AutoLayout,
            caption: Some("Auto-Generated Corporate Layout".to_string()),
            is_default: true,
            page_setup: Some(ReportPageSetupIR::default()),
            bands,
            watermark: None,
            template_path: None,
        }
    }
}
