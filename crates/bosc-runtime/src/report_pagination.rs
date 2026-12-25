//! Two-Pass Report Pagination Engine.
//!
//! Solves physical page layout with exact millimeter/point coordinates:
//! - Multi-page flow with A4, Letter, Legal, and custom paper dimensions.
//! - Bands: ReportHeader, PageHeader, TransHeader, GroupHeader, Detail, ChildBand,
//!   GroupFooter, TransFooter, ReportSummary, PageFooter, Watermark.
//! - TransHeader / TransFooter: Brought-forward and carried-forward running subtotals
//!   across page breaks.
//! - PrintAtBottom: Anchors footers to the physical bottom of the page.
//! - Pass 1: Computes heights, page breaks, running subtotals, and total page count $M$.
//! - Pass 2: Resolves dynamic expressions (Globals.PageNumber, Globals.TotalPages, "Page N of M")
//!   and emits absolute placed vector elements ready for PDF, HTML canvas, and print.

use bosc_ir::*;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::str::FromStr;

use crate::report_engine::ReportDataset;
use crate::report_expr::{eval_report_expr, ExprContext};

/// Conversion factor: 1 mm = 2.834645669291339 pt (72 pt / 25.4 mm)
pub const MM_TO_PT: f64 = 2.834645669291339;
pub const IN_TO_PT: f64 = 72.0;

pub fn parse_dimension_pt(s: &str, default_mm: f64) -> f64 {
    let trimmed = s.trim().to_ascii_lowercase();
    if let Some(num_str) = trimmed.strip_suffix("mm") {
        num_str.trim().parse::<f64>().unwrap_or(default_mm) * MM_TO_PT
    } else if let Some(num_str) = trimmed.strip_suffix("cm") {
        num_str.trim().parse::<f64>().unwrap_or(default_mm / 10.0) * 10.0 * MM_TO_PT
    } else if let Some(num_str) = trimmed.strip_suffix("in") {
        num_str.trim().parse::<f64>().unwrap_or(default_mm / 25.4) * IN_TO_PT
    } else if let Some(num_str) = trimmed.strip_suffix("pt") {
        num_str.trim().parse::<f64>().unwrap_or(default_mm * MM_TO_PT)
    } else {
        trimmed.parse::<f64>().unwrap_or(default_mm) * MM_TO_PT
    }
}

const DEFAULT_AMOUNT_COLUMNS: &[&str] = &[
    "amount",
    "line_amount",
    "lineamount",
    "total_amount",
    "totalamount",
    "total",
    "net_amount",
    "netamount",
    "gross_amount",
    "grossamount",
    "balance",
    "debit",
    "credit",
    "extended_price",
    "extendedprice",
    "subtotal",
];

fn normalize_field_key(key: &str) -> String {
    key.rsplit('.')
        .next()
        .unwrap_or(key)
        .replace('_', "")
        .to_ascii_lowercase()
}

fn is_known_amount_column(col: &str) -> bool {
    let norm = normalize_field_key(col);
    DEFAULT_AMOUNT_COLUMNS
        .iter()
        .any(|candidate| normalize_field_key(candidate) == norm)
}

fn collect_total_columns(data_items: &[ReportDataItemIR]) -> Vec<String> {
    let mut cols = Vec::new();
    for di in data_items {
        for col in &di.columns {
            if matches!(
                col.aggregate,
                Some(ReportAggregateFunc::Sum | ReportAggregateFunc::RunningSum)
            ) && !cols.iter().any(|c: &String| c.eq_ignore_ascii_case(&col.name))
            {
                cols.push(col.name.clone());
            }
        }
        for child_col in collect_total_columns(&di.data_items) {
            if !cols.iter().any(|c| c.eq_ignore_ascii_case(&child_col)) {
                cols.push(child_col);
            }
        }
    }
    cols
}

fn find_row_value<'a>(
    map: &'a HashMap<String, serde_json::Value>,
    target_key: &str,
) -> Option<&'a serde_json::Value> {
    let short = target_key.rsplit('.').next().unwrap_or(target_key);
    let norm = normalize_field_key(target_key);
    map.get(target_key)
        .or_else(|| map.get(short))
        .or_else(|| {
            map.iter()
                .find(|(k, _)| normalize_field_key(k) == norm)
                .map(|(_, v)| v)
        })
}

fn value_as_group_string(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn resolve_row_group_key(
    map: &HashMap<String, serde_json::Value>,
    configured_group_col: Option<&str>,
) -> Option<String> {
    if let Some(col) = configured_group_col {
        if let Some(v) = find_row_value(map, col).and_then(value_as_group_string) {
            return Some(v);
        }
    }
    map.get("group_key")
        .or_else(|| map.get("groupKey"))
        .and_then(value_as_group_string)
}

fn parse_decimal_value(v: &serde_json::Value) -> Option<Decimal> {
    match v {
        serde_json::Value::String(s) => Decimal::from_str(s.trim()).ok(),
        serde_json::Value::Number(n) => Decimal::from_str(&n.to_string()).ok(),
        _ => None,
    }
}

fn extract_row_decimal_total(
    map: &HashMap<String, serde_json::Value>,
    total_columns: &[String],
) -> Decimal {
    if !total_columns.is_empty() {
        let mut sum = Decimal::ZERO;
        let mut matched = false;
        for col in total_columns {
            if let Some(val) = find_row_value(map, col).and_then(parse_decimal_value) {
                sum += val;
                matched = true;
            }
        }
        if matched {
            return sum;
        }
    }

    for candidate in DEFAULT_AMOUNT_COLUMNS {
        if let Some(val) = find_row_value(map, candidate).and_then(parse_decimal_value) {
            return val;
        }
    }

    Decimal::ZERO
}

const MATRIX_MAX_COLUMNS: usize = 48;
fn shift_placed_element(elem: &PlacedElement, dx: f64, dy: f64) -> PlacedElement {
    match elem {
        PlacedElement::Text(t) => {
            let mut n = t.clone();
            n.x += dx;
            n.y += dy;
            PlacedElement::Text(n)
        }
        PlacedElement::Rect(r) => {
            let mut n = r.clone();
            n.x += dx;
            n.y += dy;
            PlacedElement::Rect(n)
        }
        PlacedElement::Line(l) => {
            let mut n = l.clone();
            n.x1 += dx;
            n.x2 += dx;
            n.y1 += dy;
            n.y2 += dy;
            PlacedElement::Line(n)
        }
        PlacedElement::Barcode(b) => {
            let mut n = b.clone();
            n.x += dx;
            n.y += dy;
            PlacedElement::Barcode(n)
        }
        PlacedElement::Image(i) => {
            let mut n = i.clone();
            n.x += dx;
            n.y += dy;
            PlacedElement::Image(n)
        }
        PlacedElement::PageBreak => PlacedElement::PageBreak,
    }
}

fn placed_element_bottom(elem: &PlacedElement) -> f64 {
    match elem {
        PlacedElement::Text(t) => t.y + t.height.max(t.font_size),
        PlacedElement::Rect(r) => r.y + r.height,
        PlacedElement::Line(l) => l.y1.max(l.y2),
        PlacedElement::Barcode(b) => b.y + b.height,
        PlacedElement::Image(i) => i.y + i.height,
        PlacedElement::PageBreak => 0.0,
    }
}

fn placed_element_top(elem: &PlacedElement) -> f64 {
    match elem {
        PlacedElement::Text(t) => t.y,
        PlacedElement::Rect(r) => r.y,
        PlacedElement::Line(l) => l.y1.min(l.y2),
        PlacedElement::Barcode(b) => b.y,
        PlacedElement::Image(i) => i.y,
        PlacedElement::PageBreak => 0.0,
    }
}

#[derive(Debug, Clone, Default)]
struct ChartSeriesData {
    /// Category labels (x-axis / pie slices).
    categories: Vec<String>,
    /// One or more named series of values aligned to `categories`.
    series: Vec<(String, Vec<f64>)>,
}

fn parse_numeric_cell(v: &serde_json::Value) -> f64 {
    v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(0.0)
        .max(0.0)
}

fn collect_chart_series(
    ctrl: &ReportControlIR,
    record: Option<&HashMap<String, serde_json::Value>>,
    all_rows: Option<&[serde_json::Value]>,
) -> ChartSeriesData {
    let mut out = ChartSeriesData::default();
    if let Some(raw) = ctrl
        .properties
        .get("chartValues")
        .or_else(|| ctrl.properties.get("chart_values"))
        .and_then(|v| v.as_str())
    {
        let mut values = Vec::new();
        for part in raw.split(|c| c == ',' || c == ';') {
            if let Ok(n) = part.trim().parse::<f64>() {
                values.push(n.max(0.0));
            }
        }
        if !values.is_empty() {
            out.categories = (1..=values.len()).map(|i| format!("C{i}")).collect();
            out.series.push(("Series1".into(), values));
            return out;
        }
    }

    let series_fields: Vec<String> = ctrl
        .properties
        .get("seriesFields")
        .or_else(|| ctrl.properties.get("series_fields"))
        .and_then(|v| v.as_str())
        .map(|s| {
            s.split(|c| c == ',' || c == ';')
                .map(|f| f.trim().trim_start_matches('=').to_string())
                .filter(|f| !f.is_empty())
                .collect()
        })
        .unwrap_or_default();

    let category_field = ctrl
        .properties
        .get("categoryField")
        .or_else(|| ctrl.properties.get("category_field"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().trim_start_matches('=').to_string())
        .filter(|s| !s.is_empty());

    if let Some(rows) = all_rows {
        if !series_fields.is_empty() {
            let mut cat_order: Vec<String> = Vec::new();
            let mut buckets: HashMap<String, Vec<&serde_json::Value>> = HashMap::new();
            for row in rows {
                let map = row.as_object();
                let cat = if let Some(cf) = category_field.as_ref() {
                    map.and_then(|o| o.get(cf))
                        .map(|v| match v {
                            serde_json::Value::String(s) => s.clone(),
                            other => other.to_string(),
                        })
                        .unwrap_or_else(|| "(blank)".into())
                } else {
                    format!("R{}", cat_order.len() + 1)
                };
                if !buckets.contains_key(&cat) {
                    cat_order.push(cat.clone());
                }
                buckets.entry(cat).or_default().push(row);
            }
            out.categories = cat_order.clone();
            for field in &series_fields {
                let mut vals = Vec::with_capacity(cat_order.len());
                for cat in &cat_order {
                    let mut sum = 0.0_f64;
                    for row in buckets.get(cat).into_iter().flatten() {
                        if let Some(obj) = row.as_object() {
                            if let Some(v) = obj.get(field) {
                                sum += parse_numeric_cell(v);
                            }
                        }
                    }
                    vals.push(sum);
                }
                out.series.push((field.clone(), vals));
            }
            if !out.series.is_empty() {
                return out;
            }
        }
    }

    if let Some(map) = record {
        if !series_fields.is_empty() {
            let mut values = Vec::new();
            for key in &series_fields {
                if let Some(v) = map.get(key) {
                    values.push(parse_numeric_cell(v));
                }
            }
            if !values.is_empty() {
                out.categories = series_fields.clone();
                out.series.push(("Values".into(), values));
                return out;
            }
        }
        let mut values = Vec::new();
        let mut cats = Vec::new();
        for (k, v) in map {
            if k.eq_ignore_ascii_case("groupKey") || k.eq_ignore_ascii_case("groupSubtotal") {
                continue;
            }
            let n = parse_numeric_cell(v);
            if n > 0.0 {
                cats.push(k.clone());
                values.push(n);
            }
        }
        if !values.is_empty() {
            out.categories = cats;
            out.series.push(("Series1".into(), values));
        }
    }
    out
}

fn tablix_needs_grouped_emit(tab: &TablixIR) -> bool {
    !tab.row_groups.is_empty() || !tab.column_groups.is_empty()
}

/// Walk column_groups root → sub → sub.sub (max depth 2 nests = 3 chain entries).
fn column_group_chain(root: &TablixGroupIR) -> Result<Vec<&TablixGroupIR>, String> {
    let mut chain: Vec<&TablixGroupIR> = vec![root];
    if root.sub_groups.len() > 1 {
        return Err("only one column_groups.sub_groups entry is supported per level".into());
    }
    if let Some(mid) = root.sub_groups.first() {
        chain.push(mid);
        if mid.sub_groups.len() > 1 {
            return Err("only one column_groups.sub_groups entry is supported per level".into());
        }
        if let Some(inner) = mid.sub_groups.first() {
            chain.push(inner);
            if !inner.sub_groups.is_empty() {
                return Err(
                    "column_groups nesting deeper than two sub_groups levels is not supported (BOS3504)"
                        .into(),
                );
            }
        }
    }
    Ok(chain)
}

fn matrix_leaf_key(map: &HashMap<String, serde_json::Value>, chain: &[&TablixGroupIR]) -> String {
    chain
        .iter()
        .map(|g| resolve_group_key_from_expr(map, &g.group_expr))
        .collect::<Vec<_>>()
        .join("|")
}

fn column_groups_supported(tab: &TablixIR) -> Result<(), String> {
    if tab.column_groups.is_empty() {
        return Ok(());
    }
    if tab.column_groups.len() > 1 {
        return Err(
            "only one column_groups root is supported (nest via sub_groups, up to two levels)".into(),
        );
    }
    let Some(root) = tab.column_groups.first() else {
        return Ok(());
    };
    column_group_chain(root).map(|_| ())
}

fn resolve_group_key_from_expr(
    map: &HashMap<String, serde_json::Value>,
    group_expr: &str,
) -> String {
    let clean = group_expr
        .trim()
        .trim_start_matches('=')
        .trim_matches(|c| c == '[' || c == ']')
        .trim();
    let short = clean.rsplit('.').next().unwrap_or(clean);
    find_row_value(map, short)
        .and_then(value_as_group_string)
        .unwrap_or_default()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlacedText {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub font_family: String,
    pub font_size: f64,
    pub font_weight: String, // "normal", "bold"
    pub font_style: String,  // "normal", "italic"
    pub color: String,
    pub align: String, // "left", "center", "right"
    /// Optional drill-through target page name (ReportViewer → onNavigate).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drill_page: Option<String>,
    /// Optional filter expression / field for the drill target (e.g. `customerNo=ACME`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drill_filter: Option<String>,
}

impl PlacedText {
    fn with_drill(mut self, ctrl: &ReportControlIR, record: Option<&HashMap<String, serde_json::Value>>) -> Self {
        self.drill_page = ctrl
            .properties
            .get("drillPage")
            .or_else(|| ctrl.properties.get("drill_page"))
            .or_else(|| ctrl.properties.get("drillThrough"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        if self.drill_page.is_some() {
            let filter_field = ctrl
                .properties
                .get("drillFilterField")
                .or_else(|| ctrl.properties.get("drill_filter_field"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .or_else(|| {
                    ctrl.source_expr
                        .as_ref()
                        .map(|s| s.trim_start_matches('=').rsplit('.').next().unwrap_or(s).to_string())
                });
            if let Some(field) = filter_field {
                let val = record
                    .and_then(|m| m.get(&field).or_else(|| m.get(field.rsplit('.').next().unwrap_or(&field))))
                    .map(|v| match v {
                        serde_json::Value::String(s) => s.clone(),
                        other => other.to_string(),
                    })
                    .unwrap_or_else(|| self.text.clone());
                self.drill_filter = Some(format!("{field}={val}"));
            }
        }
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlacedRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub fill_color: Option<String>,
    pub border_color: Option<String>,
    pub border_width: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlacedLine {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
    pub color: String,
    pub line_width: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlacedBarcode {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub barcode_type: String, // "Code128", "QRCode"
    pub data: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlacedImage {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// Raw image bytes (PNG or JPEG). Empty means draw a bordered placeholder.
    #[serde(with = "serde_bytes_opt")]
    pub data: Vec<u8>,
    pub mime: String, // "image/png" | "image/jpeg" | ""
    pub source_hint: String,
}

mod serde_bytes_opt {
    use serde::de::Deserializer;
    use serde::ser::Serializer;
    use serde::Deserialize;

    pub fn serialize<S: Serializer>(bytes: &Vec<u8>, serializer: S) -> Result<S::Ok, S::Error> {
        // Avoid huge JSON payloads in layout-debug mode: emit length only via base64 for small logos.
        if bytes.is_empty() {
            return serializer.serialize_str("");
        }
        use base64::Engine;
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        serializer.serialize_str(&encoded)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let s = String::deserialize(deserializer)?;
        if s.is_empty() {
            return Ok(Vec::new());
        }
        use base64::Engine;
        base64::engine::general_purpose::STANDARD
            .decode(s.as_bytes())
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PlacedElement {
    Text(PlacedText),
    Rect(PlacedRect),
    Line(PlacedLine),
    Barcode(PlacedBarcode),
    Image(PlacedImage),
    /// Forces a page break after preceding elements on the current page (Pass 1 marker).
    PageBreak,
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum ReportPaginationError {
    #[error("{0}")]
    Unsupported(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaginatedPage {
    pub page_number: usize,
    pub total_pages: usize,
    pub width_pt: f64,
    pub height_pt: f64,
    pub elements: Vec<PlacedElement>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaginatedDocument {
    pub report_name: String,
    pub total_pages: usize,
    pub pages: Vec<PaginatedPage>,
    /// Optional brand/Unicode TTF bytes (from layout `embedFontPath` or `BOS_REPORT_FONT_TTF`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub embedded_font_ttf: Vec<u8>,
}

pub struct ReportPaginator;

impl ReportPaginator {
    /// Paginates the report dataset according to the layout definition.
    pub fn paginate(
        report: &CompiledReportIR,
        dataset: &ReportDataset,
        layout_name: Option<&str>,
    ) -> Result<PaginatedDocument, ReportPaginationError> {
        if let Some(layout) = layout_name
            .and_then(|name| report.layouts.iter().find(|l| l.name.eq_ignore_ascii_case(name)))
            .or_else(|| report.layouts.first())
        {
            Self::validate_layout(layout)?;
        }

        let layout = layout_name
            .and_then(|name| report.layouts.iter().find(|l| l.name.eq_ignore_ascii_case(name)))
            .or_else(|| report.layouts.first());

        let (paper_w_pt, paper_h_pt, margin_left_pt, margin_right_pt, margin_top_pt, margin_bottom_pt) = match layout {
            Some(l) => {
                let setup = l.page_setup.as_ref();
                let (w_mm, h_mm) = match setup.map(|s| s.paper_size.to_ascii_uppercase()).as_deref() {
                    Some("LETTER") => (215.9, 279.4),
                    Some("LEGAL") => (215.9, 355.6),
                    _ => (210.0, 297.0), // A4 default
                };
                let ml = setup.map(|s| parse_dimension_pt(&s.margins.left, 10.0)).unwrap_or(10.0 * MM_TO_PT);
                let mr = setup.map(|s| parse_dimension_pt(&s.margins.right, 10.0)).unwrap_or(10.0 * MM_TO_PT);
                let mt = setup.map(|s| parse_dimension_pt(&s.margins.top, 10.0)).unwrap_or(10.0 * MM_TO_PT);
                let mb = setup.map(|s| parse_dimension_pt(&s.margins.bottom, 10.0)).unwrap_or(10.0 * MM_TO_PT);
                (w_mm * MM_TO_PT, h_mm * MM_TO_PT, ml, mr, mt, mb)
            }
            None => (210.0 * MM_TO_PT, 297.0 * MM_TO_PT, 10.0 * MM_TO_PT, 10.0 * MM_TO_PT, 10.0 * MM_TO_PT, 10.0 * MM_TO_PT),
        };

        let printable_w = paper_w_pt - margin_left_pt - margin_right_pt;

        // Collect bands by kind
        let bands = layout.map(|l| &l.bands[..]).unwrap_or(&[]);
        let report_header_band = bands.iter().find(|b| b.band_type == ReportBandType::ReportHeader);
        let page_header_band = bands.iter().find(|b| b.band_type == ReportBandType::PageHeader);
        let group_header_band = bands.iter().find(|b| b.band_type == ReportBandType::GroupHeader);
        let trans_header_band = bands.iter().find(|b| b.band_type == ReportBandType::TransHeader);
        let detail_band = bands.iter().find(|b| b.band_type == ReportBandType::Detail);
        let trans_footer_band = bands.iter().find(|b| b.band_type == ReportBandType::TransFooter);
        let group_footer_band = bands.iter().find(|b| b.band_type == ReportBandType::GroupFooter);
        let report_summary_band = bands.iter().find(|b| b.band_type == ReportBandType::ReportSummary);
        let page_footer_band = bands.iter().find(|b| b.band_type == ReportBandType::PageFooter);

        let page_header_h = page_header_band.and_then(|b| b.height.as_deref()).map(|h| parse_dimension_pt(h, 15.0)).unwrap_or(15.0 * MM_TO_PT);
        let group_header_h = group_header_band.and_then(|b| b.height.as_deref()).map(|h| parse_dimension_pt(h, 10.0)).unwrap_or(10.0 * MM_TO_PT);
        let trans_header_h = trans_header_band.and_then(|b| b.height.as_deref()).map(|h| parse_dimension_pt(h, 8.0)).unwrap_or(8.0 * MM_TO_PT);
        let trans_footer_h = trans_footer_band.and_then(|b| b.height.as_deref()).map(|h| parse_dimension_pt(h, 8.0)).unwrap_or(8.0 * MM_TO_PT);
        let group_footer_h = group_footer_band.and_then(|b| b.height.as_deref()).map(|h| parse_dimension_pt(h, 10.0)).unwrap_or(10.0 * MM_TO_PT);
        let page_footer_h = page_footer_band.and_then(|b| b.height.as_deref()).map(|h| parse_dimension_pt(h, 12.0)).unwrap_or(12.0 * MM_TO_PT);
        let detail_row_h = detail_band.and_then(|b| b.height.as_deref()).map(|h| parse_dimension_pt(h, 8.0)).unwrap_or(8.0 * MM_TO_PT);

        let rows = &dataset.flattened_rows;
        let mut pages_data: Vec<Vec<PlacedElement>> = Vec::new();
        let mut current_elements: Vec<PlacedElement> = Vec::new();

        // Collect fallback tabular columns if detail_band has no explicit controls
        let mut auto_columns: Vec<(String, String)> = Vec::new();
        for di in &report.data_items {
            for col in &di.columns {
                auto_columns.push((
                    col.name.clone(),
                    col.caption.clone().unwrap_or_else(|| col.name.clone()),
                ));
            }
            for child in &di.data_items {
                for col in &child.columns {
                    if auto_columns.len() < 8 {
                        auto_columns.push((
                            col.name.clone(),
                            col.caption.clone().unwrap_or_else(|| col.name.clone()),
                        ));
                    }
                }
            }
        }
        if auto_columns.is_empty() {
            if let Some(first_obj) = rows.first().and_then(|r| r.as_object()) {
                for k in first_obj.keys().take(7) {
                    auto_columns.push((k.clone(), k.clone()));
                }
            }
        }
        if auto_columns.len() > 7 {
            auto_columns.truncate(7);
        }

        let configured_group_col = group_header_band
            .and_then(|b| b.group_on.as_deref())
            .or_else(|| group_footer_band.and_then(|b| b.group_on.as_deref()))
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let mut total_columns = collect_total_columns(&report.data_items);
        if total_columns.is_empty() {
            if let Some(db) = detail_band {
                for ctrl in &db.controls {
                    if let Some(expr) = ctrl.source_expr.as_deref() {
                        let col_key = expr
                            .trim()
                            .trim_start_matches('=')
                            .trim_matches(|c| c == '[' || c == ']')
                            .trim();
                        let short = col_key.rsplit('.').next().unwrap_or(col_key);
                        if is_known_amount_column(short)
                            && !total_columns.iter().any(|c| c.eq_ignore_ascii_case(short))
                        {
                            total_columns.push(short.to_string());
                        }
                    }
                }
            }
        }

        let mut current_y = margin_top_pt;
        let mut page_no = 1;
        let mut running_total = Decimal::ZERO;

        let mut header_ctx: HashMap<String, serde_json::Value> = HashMap::new();
        header_ctx.insert(
            "executionTime".to_string(),
            serde_json::Value::String(dataset.execution_time_utc.chars().take(19).collect::<String>().replace('T', " ")),
        );
        for (ds_name, rows) in &dataset.root_items {
            if let Some(rec) = rows.first() {
                for (k, v) in &rec.fields {
                    header_ctx.insert(k.clone(), v.clone());
                    header_ctx.insert(format!("{}.{}", ds_name, k), v.clone());
                }
            }
        }
        if let Some(serde_json::Value::Object(first_row)) = dataset.flattened_rows.first() {
            for (k, v) in first_row {
                header_ctx.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }

        // Helper to place page header
        let emit_page_header = |elements: &mut Vec<PlacedElement>, p_no: usize, y: &mut f64| {
            if let Some(b) = page_header_band {
                if !b.controls.is_empty() {
                    let _ = Self::render_band_controls(b, elements, margin_left_pt, *y, printable_w, Some(&header_ctx), p_no, None, None);
                    *y += page_header_h;
                    return;
                }
            }
            // Synthesize rich corporate header & column header row when PageHeader has no controls
            elements.push(PlacedElement::Text(PlacedText {
                text: report.caption.clone(),
                x: margin_left_pt,
                y: *y,
                width: printable_w * 0.65,
                height: 16.0,
                font_family: "Helvetica".to_string(),
                font_size: 13.0,
                font_weight: "bold".to_string(),
                font_style: "normal".to_string(),
                color: "#0F172A".to_string(),
                align: "left".to_string(),
                        drill_page: None,
                        drill_filter: None,
            }));
            elements.push(PlacedElement::Text(PlacedText {
                text: format!("Executed: {}", dataset.execution_time_utc.chars().take(19).collect::<String>().replace('T', " ")),
                x: margin_left_pt + printable_w * 0.65,
                y: *y + 2.0,
                width: printable_w * 0.35,
                height: 12.0,
                font_family: "Helvetica".to_string(),
                font_size: 8.0,
                font_weight: "normal".to_string(),
                font_style: "normal".to_string(),
                color: "#64748B".to_string(),
                align: "right".to_string(),
                        drill_page: None,
                        drill_filter: None,
            }));

            let col_y = *y + 22.0;
            if !auto_columns.is_empty() {
                let col_w = printable_w / (auto_columns.len() as f64);
                elements.push(PlacedElement::Rect(PlacedRect {
                    x: margin_left_pt,
                    y: col_y - 2.0,
                    width: printable_w,
                    height: 16.0,
                    fill_color: Some("#F1F5F9".to_string()),
                    border_color: Some("#CBD5E1".to_string()),
                    border_width: 0.5,
                }));
                for (idx, (_key, cap)) in auto_columns.iter().enumerate() {
                    elements.push(PlacedElement::Text(PlacedText {
                        text: cap.clone(),
                        x: margin_left_pt + (idx as f64) * col_w + 4.0,
                        y: col_y + 1.0,
                        width: col_w - 8.0,
                        height: 12.0,
                        font_family: "Helvetica".to_string(),
                        font_size: 8.5,
                        font_weight: "bold".to_string(),
                        font_style: "normal".to_string(),
                        color: "#334155".to_string(),
                        align: "left".to_string(),
                        drill_page: None,
                        drill_filter: None,
                    }));
                }
            }
            *y += page_header_h.max(42.0);
        };

        // Helper to place TransHeader (brought-forward subtotal on continued pages)
        let emit_trans_header = |elements: &mut Vec<PlacedElement>, subtotal: Decimal, p_no: usize, y: &mut f64| {
            if let Some(b) = trans_header_band {
                let mut ctx_map = HashMap::new();
                let sub_str = subtotal.to_string();
                ctx_map.insert("broughtForwardAmount".to_string(), serde_json::json!(sub_str));
                ctx_map.insert("subtotal".to_string(), serde_json::json!(sub_str));
                let _ = Self::render_band_controls(b, elements, margin_left_pt, *y, printable_w, Some(&ctx_map), p_no, None, None);
                *y += trans_header_h;
            }
        };

        // Helper to place TransFooter (carried-forward subtotal at page break)
        let emit_trans_footer = |elements: &mut Vec<PlacedElement>, subtotal: Decimal, p_no: usize| {
            if let Some(b) = trans_footer_band {
                let footer_y = paper_h_pt - margin_bottom_pt - page_footer_h - trans_footer_h;
                let mut ctx_map = HashMap::new();
                let sub_str = subtotal.to_string();
                ctx_map.insert("carriedForwardAmount".to_string(), serde_json::json!(sub_str));
                ctx_map.insert("subtotal".to_string(), serde_json::json!(sub_str));
                let _ = Self::render_band_controls(b, elements, margin_left_pt, footer_y, printable_w, Some(&ctx_map), p_no, None, None);
            }
        };

        // Helper to place PageFooter
        let emit_page_footer = |elements: &mut Vec<PlacedElement>, p_no: usize| {
            let footer_y = paper_h_pt - margin_bottom_pt - page_footer_h;
            if let Some(b) = page_footer_band {
                if !b.controls.is_empty() {
                    let _ = Self::render_band_controls(b, elements, margin_left_pt, footer_y, printable_w, None, p_no, None, None);
                    return;
                }
            }
            elements.push(PlacedElement::Line(PlacedLine {
                x1: margin_left_pt,
                y1: footer_y,
                x2: margin_left_pt + printable_w,
                y2: footer_y,
                color: "#E2E8F0".to_string(),
                line_width: 0.75,
            }));
            elements.push(PlacedElement::Text(PlacedText {
                text: format!("BOS Enterprise Engine • {}", report.name),
                x: margin_left_pt,
                y: footer_y + 4.0,
                width: printable_w * 0.6,
                height: 10.0,
                font_family: "Helvetica".to_string(),
                font_size: 8.0,
                font_weight: "normal".to_string(),
                font_style: "normal".to_string(),
                color: "#94A3B8".to_string(),
                align: "left".to_string(),
                        drill_page: None,
                        drill_filter: None,
            }));
            elements.push(PlacedElement::Text(PlacedText {
                text: "{PageOf}".to_string(),
                x: margin_left_pt + printable_w * 0.6,
                y: footer_y + 4.0,
                width: printable_w * 0.4,
                height: 10.0,
                font_family: "Helvetica".to_string(),
                font_size: 8.0,
                font_weight: "bold".to_string(),
                font_style: "normal".to_string(),
                color: "#64748B".to_string(),
                align: "right".to_string(),
                        drill_page: None,
                        drill_filter: None,
            }));
        };

        // 1. Initial page setup
        emit_page_header(&mut current_elements, page_no, &mut current_y);

        // ReportHeader on first page
        if let Some(rh) = report_header_band {
            let rh_h = rh.height.as_deref().map(|h| parse_dimension_pt(h, 20.0)).unwrap_or(20.0 * MM_TO_PT);
            Self::render_band_controls(
                rh,
                &mut current_elements,
                margin_left_pt,
                current_y,
                printable_w,
                None,
                page_no,
                Some(rows),
                Some(&dataset.nested_docs),
            )?;
            current_y += rh_h;
        }

        let detail_is_grouped_tablix = detail_band
            .map(|db| {
                db.controls.iter().any(|c| {
                    c.kind == ReportControlKind::Tablix
                        && c.tablix
                            .as_ref()
                            .map(tablix_needs_grouped_emit)
                            .unwrap_or(false)
                })
            })
            .unwrap_or(false);

        let mut current_group: Option<String> = None;
        let mut group_subtotal = Decimal::ZERO;

        let emit_group_footer = |elements: &mut Vec<PlacedElement>, grp_key: String, sub: Decimal, y: &mut f64, p_no: usize| {
            if let Some(gf) = group_footer_band {
                let mut gf_map = HashMap::new();
                gf_map.insert("groupKey".to_string(), serde_json::json!(grp_key));
                gf_map.insert("groupSubtotal".to_string(), serde_json::json!(sub.to_string()));
                let _ = Self::render_band_controls(gf, elements, margin_left_pt, *y, printable_w, Some(&gf_map), p_no, None, None);
                *y += group_footer_h;
            }
        };

        // 2. Detail records (Pass 1) — grouped tablix emits once; else per-row
        if detail_is_grouped_tablix {
            for row in rows {
                if let Some(obj) = row.as_object() {
                    let map: HashMap<_, _> =
                        obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                    running_total += extract_row_decimal_total(&map, &total_columns);
                }
            }

            let space_needed = detail_row_h + trans_footer_h + page_footer_h;
            if current_y + space_needed > (paper_h_pt - margin_bottom_pt) {
                emit_trans_footer(&mut current_elements, running_total, page_no);
                emit_page_footer(&mut current_elements, page_no);
                pages_data.push(std::mem::take(&mut current_elements));
                page_no += 1;
                current_y = margin_top_pt;
                emit_page_header(&mut current_elements, page_no, &mut current_y);
                emit_trans_header(&mut current_elements, running_total, page_no, &mut current_y);
            }

            if let Some(db) = detail_band {
                for ctrl in &db.controls {
                    if let Some(ref tab) = ctrl.tablix {
                        if tablix_needs_grouped_emit(tab) {
                            let left_pt = parse_dimension_pt(&ctrl.x, 0.0);
                            let top_pt = parse_dimension_pt(&ctrl.y, 0.0);
                            let h = Self::emit_grouped_tablix(
                                tab,
                                &mut current_elements,
                                margin_left_pt + left_pt,
                                current_y + top_pt,
                                printable_w,
                                rows,
                                page_no,
                                detail_row_h,
                            )?;
                            current_y += top_pt + h;
                        }
                    }
                }
            }

            if current_y + page_footer_h > (paper_h_pt - margin_bottom_pt) {
                emit_page_footer(&mut current_elements, page_no);
                pages_data.push(std::mem::take(&mut current_elements));
                page_no += 1;
                current_y = margin_top_pt;
                emit_page_header(&mut current_elements, page_no, &mut current_y);
            }
        }

        if !detail_is_grouped_tablix {
        for row in rows {
            // Extract row map and accumulate running totals
            let row_map = row.as_object().map(|obj| {
                obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect::<HashMap<_, _>>()
            });

            // GroupHeader / GroupFooter evaluation using layout metadata (`group_on`) or generic `group_key`
            if let Some(ref map) = row_map {
                let row_group = resolve_row_group_key(map, configured_group_col);

                if let Some(ref grp) = row_group {
                    if current_group.as_ref() != Some(grp) {
                        if let Some(prev) = current_group.take() {
                            emit_group_footer(&mut current_elements, prev, group_subtotal, &mut current_y, page_no);
                        }

                        // Emit group header for new group
                        if let Some(gh) = group_header_band {
                            let mut gh_map = HashMap::new();
                            gh_map.insert("groupKey".to_string(), serde_json::json!(grp));
                            Self::render_band_controls(
                                gh,
                                &mut current_elements,
                                margin_left_pt,
                                current_y,
                                printable_w,
                                Some(&gh_map),
                                page_no,
                                Some(rows),
                                Some(&dataset.nested_docs),
                            )?;
                            current_y += group_header_h;
                        }

                        current_group = Some(grp.clone());
                        group_subtotal = Decimal::ZERO;
                    }
                }
            }

            // Dynamic detail row auto-grow (CanGrow) based on text length
            let mut dynamic_row_h = detail_row_h;
            if let Some(ref map) = row_map {
                for (_k, v) in map {
                    if let Some(s) = v.as_str() {
                        let approx_lines = (s.len() as f64 / 40.0).ceil();
                        if approx_lines > 1.0 {
                            let needed = approx_lines * 11.0;
                            if needed > dynamic_row_h {
                                dynamic_row_h = needed;
                            }
                        }
                    }
                }
            }

            let space_needed = dynamic_row_h + trans_footer_h + page_footer_h;
            if current_y + space_needed > (paper_h_pt - margin_bottom_pt) {
                // Page break!
                emit_trans_footer(&mut current_elements, running_total, page_no);
                emit_page_footer(&mut current_elements, page_no);

                pages_data.push(std::mem::take(&mut current_elements));
                page_no += 1;
                current_y = margin_top_pt;

                // Start next page
                emit_page_header(&mut current_elements, page_no, &mut current_y);
                emit_trans_header(&mut current_elements, running_total, page_no, &mut current_y);
            }

            if let Some(ref map) = row_map {
                let row_val = extract_row_decimal_total(map, &total_columns);
                running_total += row_val;
                group_subtotal += row_val;
            }

            // Render detail band for this record
            if let Some(db) = detail_band {
                if !db.controls.is_empty() {
                    Self::render_band_controls(
                        db,
                        &mut current_elements,
                        margin_left_pt,
                        current_y,
                        printable_w,
                        row_map.as_ref(),
                        page_no,
                        Some(rows),
                        Some(&dataset.nested_docs),
                    )?;
                } else if !auto_columns.is_empty() {
                    let col_w = printable_w / (auto_columns.len() as f64);
                    for (idx, (key, _cap)) in auto_columns.iter().enumerate() {
                        let val_str = row_map
                            .as_ref()
                            .and_then(|m| {
                                m.get(key)
                                    .or_else(|| {
                                        let short = key.rsplit('.').next().unwrap_or(key);
                                        m.get(short)
                                    })
                                    .or_else(|| {
                                        m.iter()
                                            .find(|(rk, _)| rk.eq_ignore_ascii_case(key))
                                            .map(|(_, v)| v)
                                    })
                            })
                            .map(|v| match v {
                                serde_json::Value::String(s) => s.clone(),
                                serde_json::Value::Number(n) => n.to_string(),
                                serde_json::Value::Bool(b) => if *b { "Yes".to_string() } else { "No".to_string() },
                                serde_json::Value::Null => "-".to_string(),
                                other => other.to_string(),
                            })
                            .unwrap_or_else(|| "-".to_string());

                        current_elements.push(PlacedElement::Text(PlacedText {
                            text: val_str,
                            x: margin_left_pt + (idx as f64) * col_w + 4.0,
                            y: current_y + 2.0,
                            width: col_w - 8.0,
                            height: dynamic_row_h - 2.0,
                            font_family: "Helvetica".to_string(),
                            font_size: 8.5,
                            font_weight: "normal".to_string(),
                            font_style: "normal".to_string(),
                            color: "#1E293B".to_string(),
                            align: "left".to_string(),
                        drill_page: None,
                        drill_filter: None,
                        }));
                    }
                    current_elements.push(PlacedElement::Line(PlacedLine {
                        x1: margin_left_pt,
                        y1: current_y + dynamic_row_h - 1.0,
                        x2: margin_left_pt + printable_w,
                        y2: current_y + dynamic_row_h - 1.0,
                        color: "#F1F5F9".to_string(),
                        line_width: 0.5,
                    }));
                }
                current_y += dynamic_row_h;
            }
        }
        } // !detail_is_grouped_tablix

        // Final group footer if active
        if let Some(prev) = current_group.take() {
            emit_group_footer(&mut current_elements, prev, group_subtotal, &mut current_y, page_no);
        }

        // 3. Report summary (Grand totals)
        if let Some(rs) = report_summary_band {
            let rs_h = rs.height.as_deref().map(|h| parse_dimension_pt(h, 15.0)).unwrap_or(15.0 * MM_TO_PT);
            if current_y + rs_h + page_footer_h > (paper_h_pt - margin_bottom_pt) {
                emit_page_footer(&mut current_elements, page_no);
                pages_data.push(std::mem::take(&mut current_elements));
                page_no += 1;
                current_y = margin_top_pt;
                emit_page_header(&mut current_elements, page_no, &mut current_y);
            }

            let mut summary_map = HashMap::new();
            summary_map.insert("grandTotal".to_string(), serde_json::json!(running_total.to_string()));
            Self::render_band_controls(
                rs,
                &mut current_elements,
                margin_left_pt,
                current_y,
                printable_w,
                Some(&summary_map),
                page_no,
                Some(rows),
                Some(&dataset.nested_docs),
            )?;
            let _ = rs_h;
        }

        // Final page footer
        emit_page_footer(&mut current_elements, page_no);
        pages_data.push(current_elements);

        // Split on explicit PageBreak markers before finalizing page count.
        let mut expanded_pages: Vec<Vec<PlacedElement>> = Vec::new();
        for page_elems in pages_data {
            let mut bucket: Vec<PlacedElement> = Vec::new();
            for elem in page_elems {
                match elem {
                    PlacedElement::PageBreak => {
                        if !bucket.is_empty() {
                            expanded_pages.push(std::mem::take(&mut bucket));
                        }
                    }
                    other => bucket.push(other),
                }
            }
            if !bucket.is_empty() || expanded_pages.is_empty() {
                expanded_pages.push(bucket);
            }
        }
        let pages_data = expanded_pages;
        let total_pages = pages_data.len().max(1);

        let embedded_font_ttf = load_embedded_font_bytes(layout)?;
        let has_unicode_font = !embedded_font_ttf.is_empty();
        let mut stripped_unicode = false;

        // 4. Pass 2: Substitute Globals.TotalPages and "Page N of M" in placed text elements
        let mut final_pages = Vec::new();
        for (idx, elements) in pages_data.into_iter().enumerate() {
            let p_num = idx + 1;
            let mut resolved_elements = Vec::new();

            for elem in elements {
                match elem {
                    PlacedElement::Text(mut t) => {
                        t.text = t
                            .text
                            .replace("{TotalPages}", &total_pages.to_string())
                            .replace("{PageNo}", &p_num.to_string())
                            .replace("{PageOf}", &format!("Page {} of {}", p_num, total_pages));
                        if text_needs_unicode_font(&t.text) {
                            if has_unicode_font {
                                // Keep glyphs for TTF rasterization in the PDF renderer.
                            } else {
                                // Helvetica path: refuse silent full-document failure on incidental
                                // Unicode in fixtures; strip to '?' and require TTF for real scripts.
                                stripped_unicode = true;
                                t.text = t
                                    .text
                                    .chars()
                                    .map(|c| if c.is_ascii() { c } else { '?' })
                                    .collect();
                            }
                        }
                        resolved_elements.push(PlacedElement::Text(t));
                    }
                    other => resolved_elements.push(other),
                }
            }

            final_pages.push(PaginatedPage {
                page_number: p_num,
                total_pages,
                width_pt: paper_w_pt,
                height_pt: paper_h_pt,
                elements: resolved_elements,
            });
        }

        if stripped_unicode {
            tracing::warn!(
                target: "bos::reports",
                "Report '{}' had non-WinAnsi text stripped to '?'; set embedFontPath or BOS_REPORT_FONT_TTF for Unicode glyphs",
                report.name
            );
        }

        Ok(PaginatedDocument {
            report_name: report.name.clone(),
            total_pages,
            pages: final_pages,
            embedded_font_ttf,
        })
    }

    fn validate_layout(layout: &ReportLayoutIR) -> Result<(), ReportPaginationError> {
        for band in &layout.bands {
            Self::validate_controls(&band.controls)?;
        }
        Ok(())
    }

    fn validate_controls(controls: &[ReportControlIR]) -> Result<(), ReportPaginationError> {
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
                        return Err(ReportPaginationError::Unsupported(format!(
                            "Subreport '{}' requires reportName (REPORT_CONTROL_UNSUPPORTED)",
                            ctrl.name
                        )));
                    }
                }
                ReportControlKind::Barcode => {
                    let fmt = ctrl
                        .barcode_format
                        .as_deref()
                        .unwrap_or("Code128")
                        .trim();
                    if !(fmt.eq_ignore_ascii_case("Code128")
                        || fmt.eq_ignore_ascii_case("QRCode")
                        || fmt.eq_ignore_ascii_case("QR"))
                    {
                        return Err(ReportPaginationError::Unsupported(format!(
                            "Barcode '{}' format '{}' unsupported; only Code128 and QRCode (REPORT_BARCODE_FORMAT_UNSUPPORTED)",
                            ctrl.name, fmt
                        )));
                    }
                }
                ReportControlKind::Tablix => {
                    if let Some(tab) = &ctrl.tablix {
                        if let Err(msg) = column_groups_supported(tab) {
                            return Err(ReportPaginationError::Unsupported(format!(
                                "Tablix '{}' {msg} (REPORT_TABLIX_GROUPS_UNSUPPORTED)",
                                ctrl.name
                            )));
                        }
                        fn walk_group(g: &TablixGroupIR) -> Result<(), ReportPaginationError> {
                            for cell in g.header_cells.iter().chain(g.footer_cells.iter()) {
                                ReportPaginator::validate_controls(&cell.controls)?;
                            }
                            for sg in &g.sub_groups {
                                walk_group(sg)?;
                            }
                            Ok(())
                        }
                        for g in &tab.row_groups {
                            walk_group(g)?;
                        }
                        for g in &tab.column_groups {
                            for cell in g.header_cells.iter().chain(g.footer_cells.iter()) {
                                Self::validate_controls(&cell.controls)?;
                            }
                        }
                        for row in &tab.body_rows {
                            for cell in &row.cells {
                                Self::validate_controls(&cell.controls)?;
                            }
                        }
                        for row in &tab.corner_rows {
                            for cell in &row.cells {
                                Self::validate_controls(&cell.controls)?;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn render_tablix_cells(
        cells: &[TablixCellIR],
        elements: &mut Vec<PlacedElement>,
        x: f64,
        y: f64,
        band_w: f64,
        record: Option<&HashMap<String, serde_json::Value>>,
        page_no: usize,
    ) -> Result<(), ReportPaginationError> {
        for cell in cells {
            Self::render_controls_slice(
                &cell.controls,
                elements,
                x,
                y,
                band_w,
                record,
                page_no,
                None,
                None,
            )?;
        }
        Ok(())
    }

    fn emit_grouped_tablix(
        tab: &TablixIR,
        elements: &mut Vec<PlacedElement>,
        start_x: f64,
        start_y: f64,
        band_w: f64,
        all_rows: &[serde_json::Value],
        page_no: usize,
        row_height_pt: f64,
    ) -> Result<f64, ReportPaginationError> {
        let rh = if row_height_pt > 0.0 {
            row_height_pt
        } else {
            14.0
        };

        // Matrix path: one column group → dynamic pivot columns (capped).
        if let Some(col_group) = tab.column_groups.first() {
            return Self::emit_matrix_tablix(
                tab, col_group, elements, start_x, start_y, band_w, all_rows, page_no, rh,
            );
        }

        // Nested / multi-level row groups (row_groups order nests outer→inner; also sub_groups).
        let groups: Vec<&TablixGroupIR> = if tab.row_groups.len() > 1 {
            tab.row_groups.iter().collect()
        } else if let Some(g) = tab.row_groups.first() {
            let mut chain = vec![g];
            let mut cur = g;
            while let Some(sg) = cur.sub_groups.first() {
                chain.push(sg);
                cur = sg;
            }
            chain
        } else {
            return Ok(0.0);
        };

        let mut y = start_y;
        Self::emit_row_group_level(
            tab,
            &groups,
            0,
            all_rows,
            elements,
            start_x,
            &mut y,
            band_w,
            page_no,
            rh,
        )?;
        Ok(y - start_y)
    }

    fn emit_row_group_level(
        tab: &TablixIR,
        groups: &[&TablixGroupIR],
        level: usize,
        rows: &[serde_json::Value],
        elements: &mut Vec<PlacedElement>,
        start_x: f64,
        y: &mut f64,
        band_w: f64,
        page_no: usize,
        rh: f64,
    ) -> Result<(), ReportPaginationError> {
        let Some(group) = groups.get(level).copied() else {
            for row in rows {
                let row_map: HashMap<String, serde_json::Value> = row
                    .as_object()
                    .map(|obj| obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                    .unwrap_or_default();
                for body_row in &tab.body_rows {
                    Self::render_tablix_cells(
                        &body_row.cells,
                        elements,
                        start_x,
                        *y,
                        band_w,
                        Some(&row_map),
                        page_no,
                    )?;
                    *y += rh;
                }
            }
            return Ok(());
        };

        let mut key_order: Vec<String> = Vec::new();
        let mut buckets: HashMap<String, Vec<serde_json::Value>> = HashMap::new();
        for row in rows {
            let map: HashMap<String, serde_json::Value> = row
                .as_object()
                .map(|obj| obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                .unwrap_or_default();
            let key = resolve_group_key_from_expr(&map, &group.group_expr);
            if !buckets.contains_key(&key) {
                key_order.push(key.clone());
            }
            buckets.entry(key).or_default().push((*row).clone());
        }

        for key in key_order {
            let group_rows = buckets.remove(&key).unwrap_or_default();
            let mut header_map = HashMap::new();
            header_map.insert(
                "groupKey".to_string(),
                serde_json::Value::String(key.clone()),
            );
            Self::render_tablix_cells(
                &group.header_cells,
                elements,
                start_x,
                *y,
                band_w,
                Some(&header_map),
                page_no,
            )?;
            *y += rh;

            Self::emit_row_group_level(
                tab,
                groups,
                level + 1,
                &group_rows,
                elements,
                start_x,
                y,
                band_w,
                page_no,
                rh,
            )?;

            let mut subtotal = Decimal::ZERO;
            for row in &group_rows {
                if let Some(obj) = row.as_object() {
                    let map: HashMap<_, _> =
                        obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                    subtotal += extract_row_decimal_total(&map, &[]);
                }
            }
            let mut footer_map = HashMap::new();
            footer_map.insert(
                "groupKey".to_string(),
                serde_json::Value::String(key),
            );
            footer_map.insert(
                "groupSubtotal".to_string(),
                serde_json::Value::String(subtotal.to_string()),
            );
            Self::render_tablix_cells(
                &group.footer_cells,
                elements,
                start_x,
                *y,
                band_w,
                Some(&footer_map),
                page_no,
            )?;
            *y += rh;
        }
        Ok(())
    }

    fn emit_matrix_tablix(
        tab: &TablixIR,
        col_group: &TablixGroupIR,
        elements: &mut Vec<PlacedElement>,
        start_x: f64,
        start_y: f64,
        band_w: f64,
        all_rows: &[serde_json::Value],
        page_no: usize,
        rh: f64,
    ) -> Result<f64, ReportPaginationError> {
        // Leaf columns: outer, outer|mid, or outer|mid|inner (up to two nested sub_groups levels).
        let chain = column_group_chain(col_group).map_err(ReportPaginationError::Unsupported)?;
        let nest_depth = chain.len().saturating_sub(1); // 0, 1, or 2
        let mut col_order: Vec<String> = Vec::new();
        for row in all_rows {
            let map: HashMap<String, serde_json::Value> = row
                .as_object()
                .map(|obj| obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                .unwrap_or_default();
            let key = matrix_leaf_key(&map, &chain);
            if !col_order.iter().any(|k| k == &key) {
                col_order.push(key);
            }
        }
        if col_order.len() > MATRIX_MAX_COLUMNS {
            return Err(ReportPaginationError::Unsupported(format!(
                "Tablix matrix produced {} distinct column_groups keys; hard cap is {MATRIX_MAX_COLUMNS} (REPORT_TABLIX_GROUPS_UNSUPPORTED)",
                col_order.len()
            )));
        }

        let mut y = start_y;
        // Corner + column headers
        for crow in &tab.corner_rows {
            Self::render_tablix_cells(
                &crow.cells,
                elements,
                start_x,
                y,
                band_w,
                None,
                page_no,
            )?;
        }
        let col_w = if col_order.is_empty() {
            band_w
        } else {
            (band_w / (col_order.len() as f64 + 1.0)).max(28.0)
        };
        // Ancestor header rows (all segments except the leaf label).
        if nest_depth >= 1 {
            for seg_idx in 0..nest_depth {
                let mut hx = start_x + col_w;
                for key in &col_order {
                    let seg = key.split('|').nth(seg_idx).unwrap_or(key);
                    elements.push(PlacedElement::Text(PlacedText {
                        text: seg.to_string(),
                        x: hx,
                        y,
                        width: col_w,
                        height: rh * 0.75,
                        font_family: "Helvetica".into(),
                        font_size: 7.0,
                        font_weight: "bold".into(),
                        font_style: "normal".into(),
                        color: "#475569".into(),
                        align: "center".into(),
                        drill_page: None,
                        drill_filter: None,
                    }));
                    hx += col_w;
                }
                y += rh * 0.75;
            }
        }
        let mut hx = start_x + col_w;
        for key in &col_order {
            let label = if nest_depth >= 1 {
                key.split('|').nth(nest_depth).unwrap_or(key).to_string()
            } else {
                key.clone()
            };
            let mut header_map = HashMap::new();
            header_map.insert("groupKey".into(), serde_json::Value::String(key.clone()));
            if col_group.header_cells.is_empty() {
                elements.push(PlacedElement::Text(PlacedText {
                    text: label,
                    x: hx,
                    y,
                    width: col_w,
                    height: rh,
                    font_family: "Helvetica".into(),
                    font_size: 8.0,
                    font_weight: "bold".into(),
                    font_style: "normal".into(),
                    color: "#111827".into(),
                    align: "center".into(),
                    drill_page: None,
                    drill_filter: None,
                }));
            } else {
                Self::render_tablix_cells(
                    &col_group.header_cells,
                    elements,
                    hx,
                    y,
                    col_w,
                    Some(&header_map),
                    page_no,
                )?;
            }
            hx += col_w;
        }
        y += rh;

        // Row groups (optional) × column pivot aggregates
        let row_group = tab.row_groups.first();
        let mut row_keys: Vec<String> = Vec::new();
        let mut row_buckets: HashMap<String, Vec<&serde_json::Value>> = HashMap::new();
        if let Some(rg) = row_group {
            for row in all_rows {
                let map: HashMap<String, serde_json::Value> = row
                    .as_object()
                    .map(|obj| obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                    .unwrap_or_default();
                let key = resolve_group_key_from_expr(&map, &rg.group_expr);
                if !row_buckets.contains_key(&key) {
                    row_keys.push(key.clone());
                }
                row_buckets.entry(key).or_default().push(row);
            }
        } else {
            row_keys.push(String::new());
            row_buckets.insert(String::new(), all_rows.iter().collect());
        }

        for rkey in row_keys {
            let group_rows = row_buckets.remove(&rkey).unwrap_or_default();
            elements.push(PlacedElement::Text(PlacedText {
                text: if rkey.is_empty() {
                    "(all)".into()
                } else {
                    rkey.clone()
                },
                x: start_x,
                y,
                width: col_w,
                height: rh,
                font_family: "Helvetica".into(),
                font_size: 8.0,
                font_weight: "bold".into(),
                font_style: "normal".into(),
                color: "#111827".into(),
                align: "left".into(),
                drill_page: None,
                drill_filter: None,
            }));
            let mut cx = start_x + col_w;
            for ckey in &col_order {
                let mut cell_total = Decimal::ZERO;
                for row in &group_rows {
                    let map: HashMap<String, serde_json::Value> = row
                        .as_object()
                        .map(|obj| obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                        .unwrap_or_default();
                    let col_match = matrix_leaf_key(&map, &chain);
                    if col_match == *ckey {
                        cell_total += extract_row_decimal_total(&map, &[]);
                    }
                }
                elements.push(PlacedElement::Text(PlacedText {
                    text: cell_total.normalize().to_string(),
                    x: cx,
                    y,
                    width: col_w,
                    height: rh,
                    font_family: "Helvetica".into(),
                    font_size: 8.0,
                    font_weight: "normal".into(),
                    font_style: "normal".into(),
                    color: "#111827".into(),
                    align: "right".into(),
                    drill_page: None,
                    drill_filter: None,
                }));
                cx += col_w;
            }
            y += rh;
        }

        Ok(y - start_y)
    }

    fn render_band_controls(
        band: &ReportBandIR,
        elements: &mut Vec<PlacedElement>,
        band_x: f64,
        band_y: f64,
        band_w: f64,
        record: Option<&HashMap<String, serde_json::Value>>,
        page_no: usize,
        all_rows: Option<&[serde_json::Value]>,
        nested_docs: Option<&HashMap<String, PaginatedDocument>>,
    ) -> Result<(), ReportPaginationError> {
        Self::render_controls_slice(
            &band.controls,
            elements,
            band_x,
            band_y,
            band_w,
            record,
            page_no,
            all_rows,
            nested_docs,
        )
    }

    fn render_controls_slice(
        controls: &[ReportControlIR],
        elements: &mut Vec<PlacedElement>,
        band_x: f64,
        band_y: f64,
        band_w: f64,
        record: Option<&HashMap<String, serde_json::Value>>,
        page_no: usize,
        all_rows: Option<&[serde_json::Value]>,
        nested_docs: Option<&HashMap<String, PaginatedDocument>>,
    ) -> Result<(), ReportPaginationError> {
        for ctrl in controls {
            let left_pt = parse_dimension_pt(&ctrl.x, 0.0);
            let top_pt = parse_dimension_pt(&ctrl.y, 0.0);
            let width_pt = parse_dimension_pt(&ctrl.width, 30.0);
            let height_pt = parse_dimension_pt(&ctrl.height, 6.0);

            let abs_x = band_x + left_pt;
            let abs_y = band_y + top_pt;

            let font_sz = ctrl.style.get("fontSize").and_then(|s| s.strip_suffix("pt")).and_then(|s| s.parse::<f64>().ok()).unwrap_or(9.0);
            let font_weight = ctrl.style.get("fontWeight").cloned().unwrap_or_else(|| "normal".to_string());
            let font_style = ctrl.style.get("fontStyle").cloned().unwrap_or_else(|| "normal".to_string());
            let color = ctrl.style.get("color").cloned().unwrap_or_else(|| "#111827".to_string());
            let align = ctrl.style.get("textAlign").cloned().unwrap_or_else(|| "left".to_string());

            match ctrl.kind {
                ReportControlKind::Tablix => {
                    if let Some(ref tab) = ctrl.tablix {
                        if tablix_needs_grouped_emit(tab) {
                            if let Some(rows) = all_rows {
                                Self::emit_grouped_tablix(
                                    tab,
                                    elements,
                                    abs_x,
                                    abs_y,
                                    band_w,
                                    rows,
                                    page_no,
                                    14.0,
                                )?;
                            } else {
                                for row in &tab.body_rows {
                                    Self::render_tablix_cells(
                                        &row.cells,
                                        elements,
                                        abs_x,
                                        abs_y,
                                        band_w,
                                        record,
                                        page_no,
                                    )?;
                                }
                            }
                        } else {
                            for row in &tab.body_rows {
                                Self::render_tablix_cells(
                                    &row.cells,
                                    elements,
                                    abs_x,
                                    abs_y,
                                    band_w,
                                    record,
                                    page_no,
                                )?;
                            }
                        }
                    }
                }
                ReportControlKind::Textbox => {
                    let has_source_expr = ctrl.source_expr.is_some();
                    let raw_expr = ctrl
                        .source_expr
                        .clone()
                        .or_else(|| ctrl.properties.get("caption").and_then(|v| v.as_str()).map(|s| s.to_string()))
                        .unwrap_or_default();
                    let mut text = raw_expr.trim().to_string();
                    if text.len() >= 2 && text.starts_with('"') && text.ends_with('"') {
                        text = text[1..text.len() - 1].to_string();
                    }

                    let is_formula = text.starts_with('=');
                    let is_expression = has_source_expr || is_formula;
                    let clean_text = text.trim_start_matches('=').trim();

                    if is_expression
                        || clean_text.contains("Globals")
                        || clean_text.contains("Fields!")
                        || clean_text.contains("Parameters!")
                        || clean_text.contains("IIF")
                        || clean_text.starts_with("Sum(")
                        || clean_text.starts_with("Count(")
                    {
                        let ctx = ExprContext {
                            record,
                            parameters: None,
                            scope_rows: all_rows,
                            page_number: page_no,
                            total_pages: None,
                        };
                        match eval_report_expr(&raw_expr, &ctx) {
                            Ok(v) => {
                                let d = v.as_display();
                                text = if d.is_empty() && is_formula {
                                    String::new()
                                } else if d.is_empty() {
                                    text
                                } else {
                                    d
                                };
                            }
                            Err(e) => {
                                return Err(ReportPaginationError::Unsupported(format!(
                                    "Expression error in '{}': {e}",
                                    ctrl.name
                                )));
                            }
                        }
                    } else {
                        // Static label/caption: preserve directly, never overwrite from record data
                        if let Some(cap) = ctrl.properties.get("caption").and_then(|v| v.as_str()) {
                            text = cap.to_string();
                        }
                    }

                    elements.push(PlacedElement::Text(
                        PlacedText {
                            text,
                            x: abs_x,
                            y: abs_y,
                            width: width_pt,
                            height: height_pt,
                            font_family: "Helvetica".to_string(),
                            font_size: font_sz,
                            font_weight,
                            font_style,
                            color,
                            align,
                            drill_page: None,
                            drill_filter: None,
                        }
                        .with_drill(ctrl, record),
                    ));
                }
                ReportControlKind::Line => {
                    elements.push(PlacedElement::Line(PlacedLine {
                        x1: abs_x,
                        y1: abs_y,
                        x2: abs_x + width_pt,
                        y2: abs_y,
                        color: ctrl.style.get("borderColor").cloned().unwrap_or_else(|| "#E5E7EB".to_string()),
                        line_width: 1.0,
                    }));
                }
                ReportControlKind::Box => {
                    elements.push(PlacedElement::Rect(PlacedRect {
                        x: abs_x,
                        y: abs_y,
                        width: width_pt,
                        height: height_pt,
                        fill_color: ctrl.style.get("backgroundColor").cloned(),
                        border_color: ctrl.style.get("borderColor").cloned(),
                        border_width: 1.0,
                    }));
                }
                ReportControlKind::Barcode => {
                    let data = ctrl
                        .source_expr
                        .as_deref()
                        .and_then(|expr| {
                            let clean = expr
                                .trim_start_matches('=')
                                .trim_matches(|c| c == '[' || c == ']')
                                .trim();
                            let short = clean.rsplit('.').next().unwrap_or(clean);
                            record.and_then(|r| {
                                r.get(expr)
                                    .or_else(|| r.get(clean))
                                    .or_else(|| r.get(short))
                                    .and_then(|v| match v {
                                        serde_json::Value::String(s) => Some(s.clone()),
                                        serde_json::Value::Number(n) => Some(n.to_string()),
                                        _ => v.as_str().map(|s| s.to_string()),
                                    })
                            })
                        })
                        .or_else(|| {
                            ctrl.properties
                                .get("caption")
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string())
                        })
                        .unwrap_or_else(|| "BOS-0000".to_string());

                    let mut barcode_type = ctrl
                        .barcode_format
                        .clone()
                        .unwrap_or_else(|| "Code128".to_string());
                    if barcode_type.eq_ignore_ascii_case("QR") {
                        barcode_type = "QRCode".to_string();
                    }

                    elements.push(PlacedElement::Barcode(PlacedBarcode {
                        x: abs_x,
                        y: abs_y,
                        width: width_pt,
                        height: height_pt,
                        barcode_type,
                        data,
                    }));
                }
                ReportControlKind::Image => {
                    let source = ctrl
                        .source_expr
                        .clone()
                        .or_else(|| {
                            ctrl.properties
                                .get("source")
                                .or_else(|| ctrl.properties.get("src"))
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string())
                        })
                        .unwrap_or_default();
                    let required = ctrl
                        .properties
                        .get("required")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);

                    let resolved = resolve_image_source(&source, record);
                    match resolved {
                        Some((data, mime)) => {
                            elements.push(PlacedElement::Image(PlacedImage {
                                x: abs_x,
                                y: abs_y,
                                width: width_pt,
                                height: height_pt,
                                data,
                                mime,
                                source_hint: source,
                            }));
                        }
                        None if required => {
                            // Placeholder box; runtime execute path also validates layouts up front.
                            elements.push(PlacedElement::Rect(PlacedRect {
                                x: abs_x,
                                y: abs_y,
                                width: width_pt,
                                height: height_pt,
                                fill_color: Some("#FEE2E2".to_string()),
                                border_color: Some("#DC2626".to_string()),
                                border_width: 1.0,
                            }));
                            elements.push(PlacedElement::Text(PlacedText {
                                text: format!("Missing image: {source}"),
                                x: abs_x + 2.0,
                                y: abs_y + 2.0,
                                width: (width_pt - 4.0).max(10.0),
                                height: 10.0,
                                font_family: "Helvetica".to_string(),
                                font_size: 7.0,
                                font_weight: "normal".to_string(),
                                font_style: "normal".to_string(),
                                color: "#991B1B".to_string(),
                                align: "left".to_string(),
                        drill_page: None,
                        drill_filter: None,
                            }));
                        }
                        None => {
                            elements.push(PlacedElement::Rect(PlacedRect {
                                x: abs_x,
                                y: abs_y,
                                width: width_pt,
                                height: height_pt,
                                fill_color: None,
                                border_color: Some("#CBD5E1".to_string()),
                                border_width: 0.75,
                            }));
                        }
                    }
                }
                ReportControlKind::PageBreak => {
                    elements.push(PlacedElement::PageBreak);
                }
                ReportControlKind::Checkbox => {
                    let checked = record
                        .and_then(|m| {
                            let key = ctrl
                                .source_expr
                                .as_deref()
                                .unwrap_or("checked")
                                .trim_start_matches('=');
                            m.get(key).or_else(|| m.get("checked"))
                        })
                        .map(|v| match v {
                            serde_json::Value::Bool(b) => *b,
                            serde_json::Value::String(s) => {
                                matches!(s.to_ascii_lowercase().as_str(), "true" | "1" | "yes" | "y")
                            }
                            serde_json::Value::Number(n) => n.as_i64().unwrap_or(0) != 0,
                            _ => false,
                        })
                        .unwrap_or(false);
                    let glyph = if checked { "[X]" } else { "[ ]" };
                    elements.push(PlacedElement::Text(PlacedText {
                        text: glyph.to_string(),
                        x: abs_x,
                        y: abs_y,
                        width: width_pt.max(12.0),
                        height: height_pt.max(10.0),
                        font_family: "Helvetica".to_string(),
                        font_size: font_sz.max(9.0),
                        font_weight: "bold".to_string(),
                        font_style: "normal".to_string(),
                        color,
                        align: "left".to_string(),
                        drill_page: None,
                        drill_filter: None,
                    }));
                }
                ReportControlKind::Chart => {
                    let chart_type = ctrl
                        .properties
                        .get("chartType")
                        .or_else(|| ctrl.properties.get("chart_type"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("bar")
                        .to_ascii_lowercase();
                    let chart = collect_chart_series(ctrl, record, all_rows);
                    let axis_label = ctrl
                        .properties
                        .get("axisLabel")
                        .or_else(|| ctrl.properties.get("axis_label"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let show_legend = ctrl
                        .properties
                        .get("showLegend")
                        .or_else(|| ctrl.properties.get("show_legend"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(chart.series.len() > 1);
                    let colors = [
                        "#2563EB", "#16A34A", "#F59E0B", "#DC2626", "#7C3AED", "#0891B2",
                    ];
                    elements.push(PlacedElement::Rect(PlacedRect {
                        x: abs_x,
                        y: abs_y,
                        width: width_pt,
                        height: height_pt,
                        fill_color: Some("#F8FAFC".to_string()),
                        border_color: Some("#CBD5E1".to_string()),
                        border_width: 0.5,
                    }));
                    let legend_h = if show_legend { 12.0 } else { 0.0 };
                    let plot_y = abs_y + 2.0;
                    let plot_h = (height_pt - legend_h - 10.0).max(12.0);
                    let plot_x = abs_x + 4.0;
                    let plot_w = (width_pt - 8.0).max(20.0);
                    if chart.series.is_empty()
                        || chart.series.iter().all(|(_, v)| v.is_empty())
                    {
                        elements.push(PlacedElement::Text(PlacedText {
                            text: "Chart: no series data".to_string(),
                            x: abs_x + 4.0,
                            y: abs_y + 4.0,
                            width: (width_pt - 8.0).max(20.0),
                            height: 12.0,
                            font_family: "Helvetica".to_string(),
                            font_size: 8.0,
                            font_weight: "normal".to_string(),
                            font_style: "normal".to_string(),
                            color: "#64748B".to_string(),
                            align: "left".to_string(),
                            drill_page: None,
                            drill_filter: None,
                        }));
                    } else if chart_type == "line" {
                        let max_v = chart
                            .series
                            .iter()
                            .flat_map(|(_, v)| v.iter().copied())
                            .fold(0.0_f64, f64::max)
                            .max(1.0);
                        let n = chart
                            .categories
                            .len()
                            .max(chart.series.first().map(|(_, v)| v.len()).unwrap_or(1))
                            .max(1) as f64;
                        for (si, (_name, values)) in chart.series.iter().enumerate() {
                            let color = colors[si % colors.len()];
                            let mut prev: Option<(f64, f64)> = None;
                            for (i, v) in values.iter().enumerate() {
                                let x = plot_x + plot_w * (i as f64) / (n - 1.0).max(1.0);
                                let y = plot_y + plot_h - plot_h * (*v / max_v);
                                if let Some((px, py)) = prev {
                                    elements.push(PlacedElement::Line(PlacedLine {
                                        x1: px,
                                        y1: py,
                                        x2: x,
                                        y2: y,
                                        color: color.into(),
                                        line_width: 1.5,
                                    }));
                                }
                                elements.push(PlacedElement::Rect(PlacedRect {
                                    x: x - 1.5,
                                    y: y - 1.5,
                                    width: 3.0,
                                    height: 3.0,
                                    fill_color: Some(color.into()),
                                    border_color: None,
                                    border_width: 0.0,
                                }));
                                prev = Some((x, y));
                            }
                        }
                    } else if chart_type == "pie" {
                        let values = chart
                            .series
                            .first()
                            .map(|(_, v)| v.clone())
                            .unwrap_or_default();
                        let sum: f64 = values.iter().sum::<f64>().max(1.0);
                        let cx = abs_x + width_pt / 2.0;
                        let cy = abs_y + (height_pt - legend_h) / 2.0;
                        let radius = (width_pt.min(height_pt - legend_h) / 2.0 - 4.0).max(8.0);
                        let mut angle = -std::f64::consts::FRAC_PI_2;
                        for (i, v) in values.iter().enumerate() {
                            let sweep = (*v / sum) * std::f64::consts::TAU;
                            let steps = ((sweep.abs() / 0.15).ceil() as usize).max(1).min(24);
                            for s in 0..steps {
                                let a0 = angle + sweep * (s as f64) / steps as f64;
                                let a1 = angle + sweep * ((s + 1) as f64) / steps as f64;
                                let x0 = cx + radius * a0.cos();
                                let y0 = cy + radius * a0.sin();
                                let x1 = cx + radius * a1.cos();
                                let y1 = cy + radius * a1.sin();
                                elements.push(PlacedElement::Line(PlacedLine {
                                    x1: cx,
                                    y1: cy,
                                    x2: x0,
                                    y2: y0,
                                    color: colors[i % colors.len()].into(),
                                    line_width: 1.0,
                                }));
                                elements.push(PlacedElement::Line(PlacedLine {
                                    x1: x0,
                                    y1: y0,
                                    x2: x1,
                                    y2: y1,
                                    color: colors[i % colors.len()].into(),
                                    line_width: 1.5,
                                }));
                            }
                            angle += sweep;
                        }
                    } else {
                        // Grouped bar (multi-series) / single-series bar
                        let cat_n = chart
                            .categories
                            .len()
                            .max(
                                chart
                                    .series
                                    .iter()
                                    .map(|(_, v)| v.len())
                                    .max()
                                    .unwrap_or(1),
                            )
                            .max(1);
                        let series_n = chart.series.len().max(1);
                        let max_v = chart
                            .series
                            .iter()
                            .flat_map(|(_, v)| v.iter().copied())
                            .fold(0.0_f64, f64::max)
                            .max(1.0);
                        let gap = 2.0;
                        let group_w = ((plot_w - gap * (cat_n as f64 + 1.0)) / cat_n as f64).max(6.0);
                        let bar_w = ((group_w - gap) / series_n as f64).max(2.0);
                        for (ci, _cat) in (0..cat_n).enumerate() {
                            for (si, (_name, values)) in chart.series.iter().enumerate() {
                                let v = values.get(ci).copied().unwrap_or(0.0);
                                let h = plot_h * (v / max_v);
                                let x = plot_x
                                    + gap
                                    + (ci as f64) * (group_w + gap)
                                    + (si as f64) * (bar_w + 0.5);
                                let y = plot_y + plot_h - h;
                                elements.push(PlacedElement::Rect(PlacedRect {
                                    x,
                                    y,
                                    width: bar_w,
                                    height: h.max(1.0),
                                    fill_color: Some(colors[si % colors.len()].to_string()),
                                    border_color: None,
                                    border_width: 0.0,
                                }));
                            }
                        }
                    }
                    if show_legend {
                        let mut lx = abs_x + 4.0;
                        let ly = abs_y + height_pt - legend_h;
                        for (si, (name, _)) in chart.series.iter().enumerate() {
                            elements.push(PlacedElement::Rect(PlacedRect {
                                x: lx,
                                y: ly + 2.0,
                                width: 6.0,
                                height: 6.0,
                                fill_color: Some(colors[si % colors.len()].into()),
                                border_color: None,
                                border_width: 0.0,
                            }));
                            elements.push(PlacedElement::Text(PlacedText {
                                text: name.clone(),
                                x: lx + 8.0,
                                y: ly,
                                width: 48.0,
                                height: 10.0,
                                font_family: "Helvetica".into(),
                                font_size: 7.0,
                                font_weight: "normal".into(),
                                font_style: "normal".into(),
                                color: "#334155".into(),
                                align: "left".into(),
                                drill_page: None,
                                drill_filter: None,
                            }));
                            lx += 58.0;
                        }
                    }
                    if !axis_label.is_empty() {
                        elements.push(PlacedElement::Text(PlacedText {
                            text: axis_label.to_string(),
                            x: abs_x + 4.0,
                            y: abs_y + height_pt - if show_legend { legend_h + 8.0 } else { 8.0 },
                            width: (width_pt - 8.0).max(20.0),
                            height: 8.0,
                            font_family: "Helvetica".into(),
                            font_size: 7.0,
                            font_weight: "normal".into(),
                            font_style: "normal".into(),
                            color: "#64748B".into(),
                            align: "center".into(),
                            drill_page: None,
                            drill_filter: None,
                        }));
                    }
                    // Category tick labels (compact).
                    if !chart.categories.is_empty() && chart_type != "pie" {
                        let n = chart.categories.len() as f64;
                        for (i, cat) in chart.categories.iter().enumerate().take(12) {
                            let x = plot_x + plot_w * (i as f64 + 0.5) / n.max(1.0) - 12.0;
                            elements.push(PlacedElement::Text(PlacedText {
                                text: cat.chars().take(8).collect(),
                                x,
                                y: plot_y + plot_h + 1.0,
                                width: 28.0,
                                height: 8.0,
                                font_family: "Helvetica".into(),
                                font_size: 6.0,
                                font_weight: "normal".into(),
                                font_style: "normal".into(),
                                color: "#94A3B8".into(),
                                align: "center".into(),
                                drill_page: None,
                                drill_filter: None,
                            }));
                        }
                    }
                }
                ReportControlKind::Subreport => {
                    let child = ctrl
                        .properties
                        .get("reportName")
                        .or_else(|| ctrl.properties.get("report_name"))
                        .and_then(|v| v.as_str())
                        .or(ctrl.source_expr.as_deref())
                        .unwrap_or("?")
                        .trim_start_matches('=')
                        .to_string();
                    let overflow_policy = ctrl
                        .properties
                        .get("overflowPolicy")
                        .or_else(|| ctrl.properties.get("overflow_policy"))
                        .or_else(|| ctrl.properties.get("keepTogether"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("clip")
                        .to_ascii_lowercase();
                    let keep_together_error = matches!(
                        overflow_policy.as_str(),
                        "error" | "keeptogether" | "keep_together" | "true"
                    );
                    let pagebreak_overflow = overflow_policy == "pagebreak";
                    let budget_h = height_pt.max(18.0);
                    elements.push(PlacedElement::Rect(PlacedRect {
                        x: abs_x,
                        y: abs_y,
                        width: width_pt,
                        height: budget_h,
                        fill_color: Some("#F8FAFC".to_string()),
                        border_color: Some("#64748B".to_string()),
                        border_width: 0.75,
                    }));
                    if let Some(nested) = nested_docs.and_then(|m| m.get(&child)) {
                        // Merge child pages into parent: clip (default), pagebreak continuation, or BOS3506.
                        let source_elems: Vec<PlacedElement> = nested
                            .pages
                            .iter()
                            .flat_map(|p| p.elements.iter().cloned())
                            .collect();
                        let mut used = 0.0_f64;
                        let mut overflow_src: Vec<&PlacedElement> = Vec::new();
                        let mut overflowing = false;
                        for elem in &source_elems {
                            if overflowing {
                                overflow_src.push(elem);
                                continue;
                            }
                            let shifted = shift_placed_element(elem, abs_x + 2.0, abs_y + 2.0);
                            let bottom = placed_element_bottom(&shifted);
                            if bottom - abs_y > budget_h - 2.0 {
                                overflowing = true;
                                overflow_src.push(elem);
                                continue;
                            }
                            used = used.max(bottom - abs_y);
                            elements.push(shifted);
                        }
                        if overflowing && keep_together_error {
                            return Err(ReportPaginationError::Unsupported(format!(
                                "BOS3506: Subreport '{child}' overflowPolicy=error/keepTogether but content exceeds {}pt height budget",
                                budget_h
                            )));
                        }
                        if overflowing && pagebreak_overflow && !overflow_src.is_empty() {
                            elements.push(PlacedElement::PageBreak);
                            // Continue overflow on next page near top margin (PageBreak splitter preserves x).
                            let continuation_y = 36.0_f64;
                            let first_top = overflow_src
                                .iter()
                                .map(|e| placed_element_top(e))
                                .fold(f64::INFINITY, f64::min);
                            let origin_y = if first_top.is_finite() {
                                first_top
                            } else {
                                0.0
                            };
                            for elem in overflow_src {
                                elements.push(shift_placed_element(
                                    elem,
                                    abs_x + 2.0,
                                    continuation_y - origin_y,
                                ));
                            }
                        }
                        if used <= 0.0 && !(overflowing && pagebreak_overflow) {
                            elements.push(PlacedElement::Text(PlacedText {
                                text: format!("Subreport: {child} (empty)"),
                                x: abs_x + 4.0,
                                y: abs_y + 4.0,
                                width: (width_pt - 8.0).max(20.0),
                                height: 12.0,
                                font_family: "Helvetica".into(),
                                font_size: 8.0,
                                font_weight: "bold".into(),
                                font_style: "normal".into(),
                                color: "#334155".into(),
                                align: "left".into(),
                                drill_page: None,
                                drill_filter: None,
                            }));
                        }
                    } else {
                        elements.push(PlacedElement::Text(PlacedText {
                            text: format!("Subreport: {child} (not resolved)"),
                            x: abs_x + 4.0,
                            y: abs_y + 4.0,
                            width: (width_pt - 8.0).max(20.0),
                            height: 12.0,
                            font_family: "Helvetica".into(),
                            font_size: 8.0,
                            font_weight: "bold".into(),
                            font_style: "normal".into(),
                            color: "#B45309".into(),
                            align: "left".into(),
                            drill_page: None,
                            drill_filter: None,
                        }));
                    }
                }
            }
        }
        Ok(())
    }
}

fn text_needs_unicode_font(input: &str) -> bool {
    input.chars().any(|c| !c.is_ascii())
}

fn load_embedded_font_bytes(layout: Option<&ReportLayoutIR>) -> Result<Vec<u8>, ReportPaginationError> {
    let path = layout
        .and_then(|l| {
            l.bands
                .iter()
                .flat_map(|b| b.controls.iter())
                .find_map(|c| {
                    c.properties
                        .get("embedFontPath")
                        .or_else(|| c.properties.get("embed_font_path"))
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                })
                .or_else(|| {
                    // layout-level props live on page_setup extras via first band control; also check env
                    None
                })
        })
        .or_else(|| std::env::var("BOS_REPORT_FONT_TTF").ok())
        .or_else(|| {
            layout.and_then(|l| {
                l.page_setup.as_ref().and_then(|ps| {
                    // page_setup may expose custom props in future; keep hook via paper size comment
                    let _ = ps;
                    None
                })
            })
        });

    // Also accept layout name properties stored on ReportLayoutIR via template_path misuse — prefer explicit env/control.
    let path = path.or_else(|| {
        layout.and_then(|l| l.template_path.clone()).filter(|p| {
            p.to_ascii_lowercase().ends_with(".ttf") || p.to_ascii_lowercase().ends_with(".otf")
        })
    });

    match path {
        Some(p) if !p.trim().is_empty() => std::fs::read(&p).map_err(|e| {
            ReportPaginationError::Unsupported(format!(
                "Failed to read embedFontPath/BOS_REPORT_FONT_TTF '{p}': {e}"
            ))
        }),
        _ => Ok(Vec::new()),
    }
}

fn resolve_image_source(
    source: &str,
    record: Option<&HashMap<String, serde_json::Value>>,
) -> Option<(Vec<u8>, String)> {
    let trimmed = source.trim().trim_start_matches('=').trim();
    if trimmed.is_empty() {
        return None;
    }

    // Field reference → value from record (data URI, path, or logoUrl string)
    if let Some(map) = record {
        let clean = trimmed.trim_matches(|c| c == '[' || c == ']').trim();
        let short = clean.rsplit('.').next().unwrap_or(clean);
        if let Some(val) = map
            .get(trimmed)
            .or_else(|| map.get(clean))
            .or_else(|| map.get(short))
            .or_else(|| {
                map.iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(short))
                    .map(|(_, v)| v)
            })
        {
            if let Some(s) = val.as_str() {
                if let Some(resolved) = decode_image_ref(s) {
                    return Some(resolved);
                }
            }
        }
    }

    decode_image_ref(trimmed)
}

fn decode_image_ref(s: &str) -> Option<(Vec<u8>, String)> {
    let s = s.trim();
    if let Some(rest) = s.strip_prefix("data:") {
        let (meta, b64) = rest.split_once(',')?;
        let mime = meta
            .split(';')
            .next()
            .unwrap_or("image/png")
            .trim()
            .to_string();
        use base64::Engine;
        let data = base64::engine::general_purpose::STANDARD
            .decode(b64.trim().as_bytes())
            .ok()?;
        return Some((data, mime));
    }

    // Local filesystem path (samples / packaged assets)
    let path = std::path::Path::new(s);
    if path.is_file() {
        let data = std::fs::read(path).ok()?;
        let mime = match path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" => "image/jpeg".to_string(),
            "png" => "image/png".to_string(),
            _ => sniff_image_mime(&data).unwrap_or_else(|| "image/png".to_string()),
        };
        return Some((data, mime));
    }

    None
}

fn sniff_image_mime(data: &[u8]) -> Option<String> {
    if data.starts_with(&[0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n']) {
        Some("image/png".to_string())
    } else if data.len() > 2 && data[0] == 0xFF && data[1] == 0xD8 {
        Some("image/jpeg".to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pagination_and_trans_carry_forwards() {
        let report = CompiledReportIR {
            name: "Invoice".to_string(),
            caption: "Sales Invoice".to_string(),
            package_name: "bos.app".to_string(),
            usage_category: Some("Documents".to_string()),
            processing_only: false,
            parameters: Vec::new(),
            data_sources: Vec::new(),
            data_items: Vec::new(),
            permissions: Vec::new(),
            default_layout: "Main".to_string(),
            request_page: ReportRequestPageIR {
                save_values: true,
                caption: Some("Sales Invoice".to_string()),
                controls: Vec::new(),
            },
            layouts: vec![ReportLayoutIR {
                name: "Main".to_string(),
                layout_type: ReportLayoutType::BosLayout,
                caption: Some("Main PDF".to_string()),
                is_default: true,
                template_path: None,
                page_setup: Some(ReportPageSetupIR {
                    paper_size: "A4".to_string(),
                    orientation: "Portrait".to_string(),
                    margins: ReportMarginsIR {
                        top: "5mm".to_string(),
                        bottom: "5mm".to_string(),
                        left: "5mm".to_string(),
                        right: "5mm".to_string(),
                    },
                    columns: 1,
                    column_spacing: None,
                }),
                bands: vec![
                    ReportBandIR {
                        band_type: ReportBandType::PageHeader,
                        name: Some("PH".to_string()),
                        height: Some("10mm".to_string()),
                        controls: vec![ReportControlIR {
                            id: "PageNum".to_string(),
                            kind: ReportControlKind::Textbox,
                            name: "PageNum".to_string(),
                            x: "0mm".to_string(),
                            y: "0mm".to_string(),
                            width: "30mm".to_string(),
                            height: "5mm".to_string(),
                            source_expr: Some("Globals.PageOf".to_string()),
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                    ReportBandIR {
                        band_type: ReportBandType::TransHeader,
                        name: Some("TH".to_string()),
                        height: Some("5mm".to_string()),
                        controls: vec![ReportControlIR {
                            id: "BroughtFwd".to_string(),
                            kind: ReportControlKind::Textbox,
                            name: "BroughtFwd".to_string(),
                            x: "0mm".to_string(),
                            y: "0mm".to_string(),
                            width: "30mm".to_string(),
                            height: "4mm".to_string(),
                            source_expr: Some("Brought Forward".to_string()),
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                    ReportBandIR {
                        band_type: ReportBandType::Detail,
                        name: Some("Lines".to_string()),
                        height: Some("8mm".to_string()),
                        controls: vec![ReportControlIR {
                            id: "Amount".to_string(),
                            kind: ReportControlKind::Textbox,
                            name: "Amount".to_string(),
                            x: "0mm".to_string(),
                            y: "0mm".to_string(),
                            width: "20mm".to_string(),
                            height: "6mm".to_string(),
                            source_expr: Some("amount".to_string()),
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                    ReportBandIR {
                        band_type: ReportBandType::TransFooter,
                        name: Some("TF".to_string()),
                        height: Some("5mm".to_string()),
                        controls: vec![ReportControlIR {
                            id: "CarriedFwd".to_string(),
                            kind: ReportControlKind::Textbox,
                            name: "CarriedFwd".to_string(),
                            x: "0mm".to_string(),
                            y: "0mm".to_string(),
                            width: "30mm".to_string(),
                            height: "4mm".to_string(),
                            source_expr: Some("Carried Forward".to_string()),
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                ],
                watermark: None,
            }],
            triggers: Vec::new(),
        };

        // Create 45 rows to trigger page breaks on A4
        let mut rows = Vec::new();
        for i in 1..=45 {
            rows.push(serde_json::json!({
                "line_no": i,
                "amount": 100.0,
            }));
        }

        let dataset = ReportDataset {
            report_name: "Invoice".to_string(),
            execution_time_utc: "2026-11-03T00:00:00Z".to_string(),
            filters_applied: HashMap::new(),
            parameters_applied: HashMap::new(),
            root_items: HashMap::new(),
            flattened_rows: rows,
            totals: HashMap::new(),
            total_records: 45,
            warnings: Vec::new(),
            nested_docs: HashMap::new(),
        };

        let doc = ReportPaginator::paginate(&report, &dataset, Some("Main")).expect("paginate");
        assert!(doc.total_pages >= 2, "Expected multiple pages but got {}", doc.total_pages);

        // Verify Page 1 has Carried Forward
        let p1_has_carried_fwd = doc.pages[0].elements.iter().any(|e| {
            if let PlacedElement::Text(t) = e {
                t.text.contains("Carried Forward")
            } else {
                false
            }
        });
        assert!(p1_has_carried_fwd, "Page 1 must contain TransFooter Carried Forward");

        // Verify Page 2 has Brought Forward
        let p2_has_brought_fwd = doc.pages[1].elements.iter().any(|e| {
            if let PlacedElement::Text(t) = e {
                t.text.contains("Brought Forward")
            } else {
                false
            }
        });
        assert!(p2_has_brought_fwd, "Page 2 must contain TransHeader Brought Forward");
    }

    #[test]
    fn test_running_total_uses_decimal_strings_and_ignores_line_no() {
        let report = CompiledReportIR {
            name: "DecimalSummary".to_string(),
            caption: "Decimal Summary".to_string(),
            package_name: "test.pkg".to_string(),
            usage_category: None,
            processing_only: false,
            parameters: Vec::new(),
            data_sources: Vec::new(),
            data_items: Vec::new(),
            permissions: Vec::new(),
            default_layout: "Main".to_string(),
            request_page: ReportRequestPageIR {
                save_values: false,
                caption: None,
                controls: Vec::new(),
            },
            layouts: vec![ReportLayoutIR {
                name: "Main".to_string(),
                layout_type: ReportLayoutType::BosLayout,
                caption: None,
                is_default: true,
                template_path: None,
                page_setup: None,
                bands: vec![
                    ReportBandIR {
                        band_type: ReportBandType::Detail,
                        name: Some("Detail".to_string()),
                        height: Some("8mm".to_string()),
                        controls: vec![ReportControlIR {
                            id: "Amt".to_string(),
                            kind: ReportControlKind::Textbox,
                            name: "Amt".to_string(),
                            x: "0mm".to_string(),
                            y: "0mm".to_string(),
                            width: "30mm".to_string(),
                            height: "5mm".to_string(),
                            source_expr: Some("amount".to_string()),
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                    ReportBandIR {
                        band_type: ReportBandType::ReportSummary,
                        name: Some("Summary".to_string()),
                        height: Some("10mm".to_string()),
                        controls: vec![ReportControlIR {
                            id: "GrandTotal".to_string(),
                            kind: ReportControlKind::Textbox,
                            name: "GrandTotal".to_string(),
                            x: "0mm".to_string(),
                            y: "0mm".to_string(),
                            width: "40mm".to_string(),
                            height: "6mm".to_string(),
                            source_expr: Some("grandTotal".to_string()),
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                ],
                watermark: None,
            }],
            triggers: Vec::new(),
        };

        let dataset = ReportDataset {
            report_name: "DecimalSummary".to_string(),
            execution_time_utc: "2026-11-14T00:00:00Z".to_string(),
            filters_applied: HashMap::new(),
            parameters_applied: HashMap::new(),
            root_items: HashMap::new(),
            flattened_rows: vec![
                serde_json::json!({ "line_no": 10000, "amount": "125.50" }),
                serde_json::json!({ "line_no": 20000, "amount": "74.25" }),
            ],
            totals: HashMap::new(),
            total_records: 2,
            warnings: Vec::new(),
            nested_docs: HashMap::new(),
        };

        let doc = ReportPaginator::paginate(&report, &dataset, Some("Main")).expect("paginate");
        let texts: Vec<&str> = doc.pages[0]
            .elements
            .iter()
            .filter_map(|e| match e {
                PlacedElement::Text(t) => Some(t.text.as_str()),
                _ => None,
            })
            .collect();
        assert!(texts.contains(&"199.75"), "expected grandTotal 199.75 in {:?}", texts);
        assert!(!texts.contains(&"30000"), "must not sum line_no identifiers");
    }

    #[test]
    fn test_group_on_uses_band_metadata() {
        let report = CompiledReportIR {
            name: "DeptReport".to_string(),
            caption: "Department Totals".to_string(),
            package_name: "test.pkg".to_string(),
            usage_category: None,
            processing_only: false,
            parameters: Vec::new(),
            data_sources: Vec::new(),
            data_items: vec![ReportDataItemIR {
                name: "Entry".to_string(),
                source_type: ReportDataSourceType::Table,
                source_name: "LedgerEntry".to_string(),
                link: None,
                where_clause: None,
                sorting: Vec::new(),
                request_filter_fields: Vec::new(),
                print_only_if_detail: false,
                columns: vec![ReportColumnIR {
                    name: "hours".to_string(),
                    source_expr: "hours".to_string(),
                    caption: Some("Hours".to_string()),
                    include_caption: true,
                    aggregate: Some(ReportAggregateFunc::Sum),
                    data_type: Some("Decimal".to_string()),
                }],
                data_items: Vec::new(),
                triggers: Vec::new(),
                span: Default::default(),
            }],
            permissions: Vec::new(),
            default_layout: "Main".to_string(),
            request_page: ReportRequestPageIR {
                save_values: false,
                caption: None,
                controls: Vec::new(),
            },
            layouts: vec![ReportLayoutIR {
                name: "Main".to_string(),
                layout_type: ReportLayoutType::BosLayout,
                caption: None,
                is_default: true,
                template_path: None,
                page_setup: None,
                bands: vec![
                    ReportBandIR {
                        band_type: ReportBandType::GroupHeader,
                        name: Some("GH".to_string()),
                        height: Some("8mm".to_string()),
                        group_on: Some("department_code".to_string()),
                        controls: vec![ReportControlIR {
                            id: "GrpKey".to_string(),
                            kind: ReportControlKind::Textbox,
                            name: "GrpKey".to_string(),
                            x: "0mm".to_string(),
                            y: "0mm".to_string(),
                            width: "40mm".to_string(),
                            height: "5mm".to_string(),
                            source_expr: Some("groupKey".to_string()),
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                    ReportBandIR {
                        band_type: ReportBandType::Detail,
                        name: Some("D".to_string()),
                        height: Some("6mm".to_string()),
                        controls: Vec::new(),
                        ..Default::default()
                    },
                    ReportBandIR {
                        band_type: ReportBandType::GroupFooter,
                        name: Some("GF".to_string()),
                        height: Some("8mm".to_string()),
                        group_on: Some("department_code".to_string()),
                        controls: vec![ReportControlIR {
                            id: "GrpSub".to_string(),
                            kind: ReportControlKind::Textbox,
                            name: "GrpSub".to_string(),
                            x: "0mm".to_string(),
                            y: "0mm".to_string(),
                            width: "40mm".to_string(),
                            height: "5mm".to_string(),
                            source_expr: Some("groupSubtotal".to_string()),
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                ],
                watermark: None,
            }],
            triggers: Vec::new(),
        };

        let dataset = ReportDataset {
            report_name: "DeptReport".to_string(),
            execution_time_utc: "2026-11-14T00:00:00Z".to_string(),
            filters_applied: HashMap::new(),
            parameters_applied: HashMap::new(),
            root_items: HashMap::new(),
            flattened_rows: vec![
                serde_json::json!({ "department_code": "ENG", "hours": "12.50" }),
                serde_json::json!({ "department_code": "ENG", "hours": "7.50" }),
                serde_json::json!({ "department_code": "OPS", "hours": "5.25" }),
            ],
            totals: HashMap::new(),
            total_records: 3,
            warnings: Vec::new(),
            nested_docs: HashMap::new(),
        };

        let doc = ReportPaginator::paginate(&report, &dataset, Some("Main")).expect("paginate");
        let texts: Vec<&str> = doc.pages[0]
            .elements
            .iter()
            .filter_map(|e| match e {
                PlacedElement::Text(t) => Some(t.text.as_str()),
                _ => None,
            })
            .collect();
        assert!(texts.contains(&"ENG"), "missing ENG group header in {:?}", texts);
        assert!(texts.contains(&"OPS"), "missing OPS group header in {:?}", texts);
        assert!(texts.contains(&"20.00"), "missing ENG subtotal 20.00 in {:?}", texts);
        assert!(texts.contains(&"5.25"), "missing OPS subtotal 5.25 in {:?}", texts);
    }

    #[test]
    fn test_tablix_single_row_group_emits_headers() {
        let report = CompiledReportIR {
            name: "RegionTablix".to_string(),
            caption: "Region Groups".to_string(),
            package_name: "test.pkg".to_string(),
            usage_category: None,
            processing_only: false,
            parameters: Vec::new(),
            data_sources: Vec::new(),
            data_items: Vec::new(),
            permissions: Vec::new(),
            default_layout: "Main".to_string(),
            request_page: ReportRequestPageIR {
                save_values: false,
                caption: None,
                controls: Vec::new(),
            },
            layouts: vec![ReportLayoutIR {
                name: "Main".to_string(),
                layout_type: ReportLayoutType::BosLayout,
                caption: None,
                is_default: true,
                template_path: None,
                page_setup: None,
                bands: vec![ReportBandIR {
                    band_type: ReportBandType::Detail,
                    name: Some("Detail".to_string()),
                    height: Some("8mm".to_string()),
                    controls: vec![ReportControlIR {
                        id: "Tx".to_string(),
                        kind: ReportControlKind::Tablix,
                        name: "Tx".to_string(),
                        x: "0mm".to_string(),
                        y: "0mm".to_string(),
                        width: "100mm".to_string(),
                        height: "40mm".to_string(),
                        tablix: Some(TablixIR {
                            row_groups: vec![TablixGroupIR {
                                name: "ByRegion".to_string(),
                                group_expr: "region".to_string(),
                                header_cells: vec![TablixCellIR {
                                    controls: vec![ReportControlIR {
                                        id: "Hdr".to_string(),
                                        kind: ReportControlKind::Textbox,
                                        name: "Hdr".to_string(),
                                        x: "0mm".to_string(),
                                        y: "0mm".to_string(),
                                        width: "40mm".to_string(),
                                        height: "5mm".to_string(),
                                        source_expr: Some("groupKey".to_string()),
                                        properties: {
                                            let mut m = std::collections::BTreeMap::new();
                                            m.insert(
                                                "caption".to_string(),
                                                serde_json::json!("Region"),
                                            );
                                            m
                                        },
                                        ..Default::default()
                                    }],
                                    ..Default::default()
                                }],
                                footer_cells: vec![TablixCellIR {
                                    controls: vec![ReportControlIR {
                                        id: "Ftr".to_string(),
                                        kind: ReportControlKind::Textbox,
                                        name: "Ftr".to_string(),
                                        x: "0mm".to_string(),
                                        y: "0mm".to_string(),
                                        width: "40mm".to_string(),
                                        height: "5mm".to_string(),
                                        source_expr: Some("groupSubtotal".to_string()),
                                        ..Default::default()
                                    }],
                                    ..Default::default()
                                }],
                                sub_groups: Vec::new(),
                            }],
                            column_groups: Vec::new(),
                            corner_rows: Vec::new(),
                            body_rows: vec![TablixRowIR {
                                height: "6mm".to_string(),
                                cells: vec![TablixCellIR {
                                    controls: vec![ReportControlIR {
                                        id: "Body".to_string(),
                                        kind: ReportControlKind::Textbox,
                                        name: "Body".to_string(),
                                        x: "0mm".to_string(),
                                        y: "0mm".to_string(),
                                        width: "40mm".to_string(),
                                        height: "5mm".to_string(),
                                        source_expr: Some("item".to_string()),
                                        ..Default::default()
                                    }],
                                    ..Default::default()
                                }],
                            }],
                        }),
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                watermark: None,
            }],
            triggers: Vec::new(),
        };

        let dataset = ReportDataset {
            report_name: "RegionTablix".to_string(),
            execution_time_utc: "2026-12-08T00:00:00Z".to_string(),
            filters_applied: HashMap::new(),
            parameters_applied: HashMap::new(),
            root_items: HashMap::new(),
            flattened_rows: vec![
                serde_json::json!({ "region": "North", "item": "A", "amount": "10" }),
                serde_json::json!({ "region": "North", "item": "B", "amount": "20" }),
                serde_json::json!({ "region": "South", "item": "C", "amount": "5" }),
                serde_json::json!({ "region": "South", "item": "D", "amount": "15" }),
            ],
            totals: HashMap::new(),
            total_records: 4,
            warnings: Vec::new(),
            nested_docs: HashMap::new(),
        };

        let doc = ReportPaginator::paginate(&report, &dataset, Some("Main")).expect("paginate");
        let texts: Vec<&str> = doc
            .pages
            .iter()
            .flat_map(|p| p.elements.iter())
            .filter_map(|e| match e {
                PlacedElement::Text(t) => Some(t.text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            texts.iter().any(|t| t.contains("North")),
            "expected North group key in {:?}",
            texts
        );
        assert!(
            texts.iter().any(|t| t.contains("South")),
            "expected South group key in {:?}",
            texts
        );
    }

    #[test]
    fn test_empty_dataset_produces_single_page() {
        let report = CompiledReportIR {
            name: "EmptyReport".to_string(),
            caption: "Empty".to_string(),
            package_name: "test.pkg".to_string(),
            usage_category: None,
            processing_only: false,
            permissions: Vec::new(),
            parameters: Vec::new(),
            data_sources: Vec::new(),
            data_items: Vec::new(),
            request_page: ReportRequestPageIR::default(),
            layouts: vec![ReportLayoutIR {
                name: "Main".to_string(),
                ..Default::default()
            }],
            default_layout: "Main".to_string(),
            triggers: Vec::new(),
        };
        let dataset = ReportDataset {
            report_name: "EmptyReport".to_string(),
            execution_time_utc: "2026-11-17T00:00:00Z".to_string(),
            filters_applied: HashMap::new(),
            parameters_applied: HashMap::new(),
            root_items: HashMap::new(),
            flattened_rows: Vec::new(),
            totals: HashMap::new(),
            total_records: 0,
            warnings: Vec::new(),
            nested_docs: HashMap::new(),
        };
        let doc = ReportPaginator::paginate(&report, &dataset, Some("Main")).expect("paginate");
        assert_eq!(doc.pages.len(), 1);
    }

    #[test]
    fn test_matrix_column_groups_pivot() {
        let report = CompiledReportIR {
            name: "Matrix".into(),
            caption: "Matrix".into(),
            package_name: "test.pkg".into(),
            usage_category: None,
            processing_only: false,
            permissions: Vec::new(),
            parameters: Vec::new(),
            data_sources: Vec::new(),
            data_items: Vec::new(),
            request_page: ReportRequestPageIR::default(),
            default_layout: "Main".into(),
            triggers: Vec::new(),
            layouts: vec![ReportLayoutIR {
                name: "Main".into(),
                layout_type: ReportLayoutType::BosLayout,
                is_default: true,
                bands: vec![ReportBandIR {
                    band_type: ReportBandType::Detail,
                    height: Some("40mm".into()),
                    controls: vec![ReportControlIR {
                        id: "mx".into(),
                        kind: ReportControlKind::Tablix,
                        name: "mx".into(),
                        x: "0mm".into(),
                        y: "0mm".into(),
                        width: "180mm".into(),
                        height: "30mm".into(),
                        tablix: Some(TablixIR {
                            row_groups: vec![TablixGroupIR {
                                name: "region".into(),
                                group_expr: "region".into(),
                                ..Default::default()
                            }],
                            column_groups: vec![TablixGroupIR {
                                name: "month".into(),
                                group_expr: "month".into(),
                                ..Default::default()
                            }],
                            body_rows: vec![TablixRowIR {
                                height: "5mm".into(),
                                cells: vec![TablixCellIR {
                                    controls: vec![ReportControlIR {
                                        kind: ReportControlKind::Textbox,
                                        name: "amt".into(),
                                        source_expr: Some("amount".into()),
                                        ..Default::default()
                                    }],
                                    ..Default::default()
                                }],
                            }],
                            ..Default::default()
                        }),
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }],
        };
        let dataset = ReportDataset {
            report_name: "Matrix".into(),
            execution_time_utc: "2026-12-08T00:00:00Z".into(),
            filters_applied: HashMap::new(),
            parameters_applied: HashMap::new(),
            root_items: HashMap::new(),
            flattened_rows: vec![
                serde_json::json!({"region": "West", "month": "2026-01", "amount": "10"}),
                serde_json::json!({"region": "West", "month": "2026-02", "amount": "5"}),
                serde_json::json!({"region": "East", "month": "2026-01", "amount": "7"}),
            ],
            totals: HashMap::new(),
            total_records: 3,
            warnings: Vec::new(),
            nested_docs: HashMap::new(),
        };
        let doc = ReportPaginator::paginate(&report, &dataset, Some("Main")).expect("matrix");
        let texts: Vec<String> = doc.pages[0]
            .elements
            .iter()
            .filter_map(|e| match e {
                PlacedElement::Text(t) => Some(t.text.clone()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t == "West"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "2026-01"), "{texts:?}");
        assert!(texts.iter().any(|t| t.contains('1') || t == "10" || t == "7" || t == "5"), "{texts:?}");
    }

    #[test]
    fn test_matrix_nested_column_groups_one_level() {
        let report = CompiledReportIR {
            name: "NestedMatrix".into(),
            caption: "NestedMatrix".into(),
            package_name: "test.pkg".into(),
            usage_category: None,
            processing_only: false,
            permissions: Vec::new(),
            parameters: Vec::new(),
            data_sources: Vec::new(),
            data_items: Vec::new(),
            request_page: ReportRequestPageIR::default(),
            default_layout: "Main".into(),
            triggers: Vec::new(),
            layouts: vec![ReportLayoutIR {
                name: "Main".into(),
                layout_type: ReportLayoutType::BosLayout,
                is_default: true,
                bands: vec![ReportBandIR {
                    band_type: ReportBandType::Detail,
                    height: Some("50mm".into()),
                    controls: vec![ReportControlIR {
                        id: "mx".into(),
                        kind: ReportControlKind::Tablix,
                        name: "mx".into(),
                        x: "0mm".into(),
                        y: "0mm".into(),
                        width: "180mm".into(),
                        height: "40mm".into(),
                        tablix: Some(TablixIR {
                            row_groups: vec![TablixGroupIR {
                                name: "region".into(),
                                group_expr: "region".into(),
                                ..Default::default()
                            }],
                            column_groups: vec![TablixGroupIR {
                                name: "year".into(),
                                group_expr: "year".into(),
                                sub_groups: vec![TablixGroupIR {
                                    name: "month".into(),
                                    group_expr: "month".into(),
                                    ..Default::default()
                                }],
                                ..Default::default()
                            }],
                            body_rows: vec![TablixRowIR {
                                height: "5mm".into(),
                                cells: vec![TablixCellIR {
                                    controls: vec![ReportControlIR {
                                        kind: ReportControlKind::Textbox,
                                        name: "amt".into(),
                                        source_expr: Some("amount".into()),
                                        ..Default::default()
                                    }],
                                    ..Default::default()
                                }],
                            }],
                            ..Default::default()
                        }),
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }],
        };
        let dataset = ReportDataset {
            report_name: "NestedMatrix".into(),
            execution_time_utc: "2026-12-08T00:00:00Z".into(),
            filters_applied: HashMap::new(),
            parameters_applied: HashMap::new(),
            root_items: HashMap::new(),
            flattened_rows: vec![
                serde_json::json!({"region": "West", "year": "2026", "month": "01", "amount": "10"}),
                serde_json::json!({"region": "West", "year": "2026", "month": "02", "amount": "5"}),
            ],
            totals: HashMap::new(),
            total_records: 2,
            warnings: Vec::new(),
            nested_docs: HashMap::new(),
        };
        let doc = ReportPaginator::paginate(&report, &dataset, Some("Main")).expect("nested matrix");
        let texts: Vec<String> = doc.pages[0]
            .elements
            .iter()
            .filter_map(|e| match e {
                PlacedElement::Text(t) => Some(t.text.clone()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t == "2026"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "01" || t == "02"), "{texts:?}");
        assert!(column_groups_supported(report.layouts[0].bands[0].controls[0].tablix.as_ref().unwrap()).is_ok());
    }

    #[test]
    fn test_matrix_nested_column_groups_two_levels() {
        let report = CompiledReportIR {
            name: "DeepMatrix".into(),
            caption: "DeepMatrix".into(),
            package_name: "test.pkg".into(),
            usage_category: None,
            processing_only: false,
            permissions: Vec::new(),
            parameters: Vec::new(),
            data_sources: Vec::new(),
            data_items: Vec::new(),
            request_page: ReportRequestPageIR::default(),
            default_layout: "Main".into(),
            triggers: Vec::new(),
            layouts: vec![ReportLayoutIR {
                name: "Main".into(),
                layout_type: ReportLayoutType::BosLayout,
                is_default: true,
                bands: vec![ReportBandIR {
                    band_type: ReportBandType::Detail,
                    height: Some("60mm".into()),
                    controls: vec![ReportControlIR {
                        id: "mx".into(),
                        kind: ReportControlKind::Tablix,
                        name: "mx".into(),
                        x: "0mm".into(),
                        y: "0mm".into(),
                        width: "180mm".into(),
                        height: "50mm".into(),
                        tablix: Some(TablixIR {
                            row_groups: vec![TablixGroupIR {
                                name: "region".into(),
                                group_expr: "region".into(),
                                ..Default::default()
                            }],
                            column_groups: vec![TablixGroupIR {
                                name: "year".into(),
                                group_expr: "year".into(),
                                sub_groups: vec![TablixGroupIR {
                                    name: "quarter".into(),
                                    group_expr: "quarter".into(),
                                    sub_groups: vec![TablixGroupIR {
                                        name: "month".into(),
                                        group_expr: "month".into(),
                                        ..Default::default()
                                    }],
                                    ..Default::default()
                                }],
                                ..Default::default()
                            }],
                            body_rows: vec![TablixRowIR {
                                height: "5mm".into(),
                                cells: vec![TablixCellIR {
                                    controls: vec![ReportControlIR {
                                        kind: ReportControlKind::Textbox,
                                        name: "amt".into(),
                                        source_expr: Some("amount".into()),
                                        ..Default::default()
                                    }],
                                    ..Default::default()
                                }],
                            }],
                            ..Default::default()
                        }),
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }],
        };
        let tab = report.layouts[0].bands[0].controls[0]
            .tablix
            .as_ref()
            .unwrap();
        assert!(column_groups_supported(tab).is_ok());
        let dataset = ReportDataset {
            report_name: "DeepMatrix".into(),
            execution_time_utc: "2026-12-08T00:00:00Z".into(),
            filters_applied: HashMap::new(),
            parameters_applied: HashMap::new(),
            root_items: HashMap::new(),
            flattened_rows: vec![
                serde_json::json!({"region": "West", "year": "2026", "quarter": "Q1", "month": "01", "amount": "10"}),
                serde_json::json!({"region": "West", "year": "2026", "quarter": "Q1", "month": "02", "amount": "5"}),
            ],
            totals: HashMap::new(),
            total_records: 2,
            warnings: Vec::new(),
            nested_docs: HashMap::new(),
        };
        let doc = ReportPaginator::paginate(&report, &dataset, Some("Main")).expect("depth-2 matrix");
        let texts: Vec<String> = doc.pages[0]
            .elements
            .iter()
            .filter_map(|e| match e {
                PlacedElement::Text(t) => Some(t.text.clone()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t == "2026"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "Q1"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "01" || t == "02"), "{texts:?}");
    }

    #[test]
    fn test_matrix_column_groups_depth_three_rejected() {
        let tab = TablixIR {
            column_groups: vec![TablixGroupIR {
                name: "a".into(),
                group_expr: "a".into(),
                sub_groups: vec![TablixGroupIR {
                    name: "b".into(),
                    group_expr: "b".into(),
                    sub_groups: vec![TablixGroupIR {
                        name: "c".into(),
                        group_expr: "c".into(),
                        sub_groups: vec![TablixGroupIR {
                            name: "d".into(),
                            group_expr: "d".into(),
                            ..Default::default()
                        }],
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let err = column_groups_supported(&tab).expect_err("depth 3");
        assert!(err.contains("BOS3504") || err.contains("deeper"), "{err}");
    }

    #[test]
    fn test_subreport_overflow_policy_error() {
        let nested = PaginatedDocument {
            report_name: "Child".into(),
            total_pages: 1,
            pages: vec![PaginatedPage {
                page_number: 1,
                total_pages: 1,
                width_pt: 200.0,
                height_pt: 200.0,
                elements: vec![PlacedElement::Rect(PlacedRect {
                    x: 0.0,
                    y: 0.0,
                    width: 50.0,
                    height: 80.0,
                    fill_color: None,
                    border_color: None,
                    border_width: 0.0,
                })],
            }],
            embedded_font_ttf: Vec::new(),
        };
        let mut props = std::collections::BTreeMap::new();
        props.insert("reportName".into(), serde_json::json!("Child"));
        props.insert("overflowPolicy".into(), serde_json::json!("error"));
        let report = CompiledReportIR {
            name: "Parent".into(),
            caption: "Parent".into(),
            package_name: "test.pkg".into(),
            usage_category: None,
            processing_only: false,
            permissions: Vec::new(),
            parameters: Vec::new(),
            data_sources: Vec::new(),
            data_items: Vec::new(),
            request_page: ReportRequestPageIR::default(),
            default_layout: "Main".into(),
            triggers: Vec::new(),
            layouts: vec![ReportLayoutIR {
                name: "Main".into(),
                layout_type: ReportLayoutType::BosLayout,
                is_default: true,
                bands: vec![ReportBandIR {
                    band_type: ReportBandType::Detail,
                    height: Some("20mm".into()),
                    controls: vec![ReportControlIR {
                        id: "sr".into(),
                        kind: ReportControlKind::Subreport,
                        name: "sr".into(),
                        x: "0mm".into(),
                        y: "0mm".into(),
                        width: "50mm".into(),
                        height: "10mm".into(),
                        properties: props,
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }],
        };
        let mut nested_docs = HashMap::new();
        nested_docs.insert("Child".into(), nested);
        let dataset = ReportDataset {
            report_name: "Parent".into(),
            execution_time_utc: "2026-12-08T00:00:00Z".into(),
            filters_applied: HashMap::new(),
            parameters_applied: HashMap::new(),
            root_items: HashMap::new(),
            flattened_rows: vec![serde_json::json!({"x": 1})],
            totals: HashMap::new(),
            total_records: 1,
            warnings: Vec::new(),
            nested_docs,
        };
        let err = ReportPaginator::paginate(&report, &dataset, Some("Main")).expect_err("overflow");
        let msg = err.to_string();
        assert!(msg.contains("BOS3506"), "{msg}");
    }

    #[test]
    fn test_subreport_overflow_policy_pagebreak() {
        let nested = PaginatedDocument {
            report_name: "Child".into(),
            total_pages: 1,
            pages: vec![PaginatedPage {
                page_number: 1,
                total_pages: 1,
                width_pt: 200.0,
                height_pt: 200.0,
                elements: vec![
                    PlacedElement::Rect(PlacedRect {
                        x: 0.0,
                        y: 0.0,
                        width: 40.0,
                        height: 20.0,
                        fill_color: Some("#111111".into()),
                        border_color: None,
                        border_width: 0.0,
                    }),
                    PlacedElement::Rect(PlacedRect {
                        x: 0.0,
                        y: 40.0,
                        width: 40.0,
                        height: 60.0,
                        fill_color: Some("#222222".into()),
                        border_color: None,
                        border_width: 0.0,
                    }),
                ],
            }],
            embedded_font_ttf: Vec::new(),
        };
        let mut props = std::collections::BTreeMap::new();
        props.insert("reportName".into(), serde_json::json!("Child"));
        props.insert("overflowPolicy".into(), serde_json::json!("pagebreak"));
        let report = CompiledReportIR {
            name: "ParentPb".into(),
            caption: "ParentPb".into(),
            package_name: "test.pkg".into(),
            usage_category: None,
            processing_only: false,
            permissions: Vec::new(),
            parameters: Vec::new(),
            data_sources: Vec::new(),
            data_items: Vec::new(),
            request_page: ReportRequestPageIR::default(),
            default_layout: "Main".into(),
            triggers: Vec::new(),
            layouts: vec![ReportLayoutIR {
                name: "Main".into(),
                layout_type: ReportLayoutType::BosLayout,
                is_default: true,
                bands: vec![ReportBandIR {
                    band_type: ReportBandType::Detail,
                    height: Some("20mm".into()),
                    controls: vec![ReportControlIR {
                        id: "sr".into(),
                        kind: ReportControlKind::Subreport,
                        name: "sr".into(),
                        x: "0mm".into(),
                        y: "0mm".into(),
                        width: "50mm".into(),
                        height: "10mm".into(),
                        properties: props,
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }],
        };
        let mut nested_docs = HashMap::new();
        nested_docs.insert("Child".into(), nested);
        let dataset = ReportDataset {
            report_name: "ParentPb".into(),
            execution_time_utc: "2026-12-08T00:00:00Z".into(),
            filters_applied: HashMap::new(),
            parameters_applied: HashMap::new(),
            root_items: HashMap::new(),
            flattened_rows: vec![serde_json::json!({"x": 1})],
            totals: HashMap::new(),
            total_records: 1,
            warnings: Vec::new(),
            nested_docs,
        };
        let doc = ReportPaginator::paginate(&report, &dataset, Some("Main")).expect("pagebreak");
        assert!(
            doc.pages.len() >= 2,
            "pagebreak should split pages, got {}",
            doc.pages.len()
        );
        let has_continuation = doc.pages.iter().skip(1).any(|p| {
            p.elements.iter().any(|e| matches!(e, PlacedElement::Rect(_)))
        });
        assert!(has_continuation, "continuation page should carry overflow rects");
    }
}
