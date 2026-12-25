//! Report & report extension IR.
//!
//! Two layers live here:
//! - **Authored IR** (`ReportIR`, `ReportExtensionIR`, `ReportDataItemIR`, `ReportBandIR`, `TablixIR`):
//!   what the analyzer lowers from `.bos` source and persists in `_bos_meta_objects.definition`.
//!   All new v2 fields are annotated with `#[serde(default)]` so existing serialized records deserialize cleanly.
//! - **Compiled IR** (`CompiledReportIR`):
//!   The fully resolved and merged report with auto-synthesized default corporate layout and dynamic request page.

use crate::SourceSpanIR;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::{DataItemIR, TriggerIR};

/// Current report IR version written by the analyzer.
pub const REPORT_IR_VERSION: u32 = 2;

fn default_true() -> bool {
    true
}

fn is_false(b: &bool) -> bool {
    !*b
}

// ----------------------------------------------------
// REPORT DATA SOURCE & ITEMS
// ----------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ReportDataSourceType {
    #[default]
    Table,
    Query,
    View,
    Codeunit,
    Virtual,
}

impl ReportDataSourceType {
    pub const ALL: [ReportDataSourceType; 5] = [
        ReportDataSourceType::Table,
        ReportDataSourceType::Query,
        ReportDataSourceType::View,
        ReportDataSourceType::Codeunit,
        ReportDataSourceType::Virtual,
    ];

    pub fn parse(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "table" => ReportDataSourceType::Table,
            "query" => ReportDataSourceType::Query,
            "view" => ReportDataSourceType::View,
            "codeunit" => ReportDataSourceType::Codeunit,
            "virtual" | "integer" | "date" => ReportDataSourceType::Virtual,
            _ => ReportDataSourceType::Table,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ReportDataSourceType::Table => "table",
            ReportDataSourceType::Query => "query",
            ReportDataSourceType::View => "view",
            ReportDataSourceType::Codeunit => "codeunit",
            ReportDataSourceType::Virtual => "virtual",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReportAggregateFunc {
    Sum,
    Count,
    CountDistinct,
    Avg,
    Min,
    Max,
    RunningSum,
}

impl ReportAggregateFunc {
    pub const ALL: [ReportAggregateFunc; 7] = [
        ReportAggregateFunc::Sum,
        ReportAggregateFunc::Count,
        ReportAggregateFunc::CountDistinct,
        ReportAggregateFunc::Avg,
        ReportAggregateFunc::Min,
        ReportAggregateFunc::Max,
        ReportAggregateFunc::RunningSum,
    ];

    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "sum" => Some(ReportAggregateFunc::Sum),
            "count" => Some(ReportAggregateFunc::Count),
            "countdistinct" | "count_distinct" => Some(ReportAggregateFunc::CountDistinct),
            "avg" | "average" => Some(ReportAggregateFunc::Avg),
            "min" => Some(ReportAggregateFunc::Min),
            "max" => Some(ReportAggregateFunc::Max),
            "runningsum" | "running_sum" => Some(ReportAggregateFunc::RunningSum),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ReportAggregateFunc::Sum => "Sum",
            ReportAggregateFunc::Count => "Count",
            ReportAggregateFunc::CountDistinct => "CountDistinct",
            ReportAggregateFunc::Avg => "Avg",
            ReportAggregateFunc::Min => "Min",
            ReportAggregateFunc::Max => "Max",
            ReportAggregateFunc::RunningSum => "RunningSum",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ReportColumnIR {
    pub name: String,
    pub source_expr: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub include_caption: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aggregate: Option<ReportAggregateFunc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportSortIR {
    pub column: String,
    pub ascending: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ReportParameterIR {
    pub name: String,
    pub data_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_value: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lookup_table: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enum_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_if: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled_if: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ReportDataSourceIR {
    pub name: String,
    pub source_type: ReportDataSourceType,
    pub source_name: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub single_row: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<ReportColumnIR>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_params: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "SourceSpanIR::is_empty")]
    pub span: SourceSpanIR,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ReportDataItemIR {
    pub name: String,
    pub source_type: ReportDataSourceType,
    pub source_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub where_clause: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sorting: Vec<ReportSortIR>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub request_filter_fields: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub print_only_if_detail: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<ReportColumnIR>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub data_items: Vec<ReportDataItemIR>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<TriggerIR>,
    #[serde(default, skip_serializing_if = "SourceSpanIR::is_empty")]
    pub span: SourceSpanIR,
}

// ----------------------------------------------------
// REQUEST PAGE IR
// ----------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ReportRequestPageIR {
    #[serde(default = "default_true")]
    pub save_values: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<crate::page::PageControlIR>,
}

// ----------------------------------------------------
// LAYOUT & RENDERING IR
// ----------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ReportLayoutType {
    #[default]
    BosLayout,
    WordTemplate,
    ExcelTemplate,
    AutoLayout,
}

impl ReportLayoutType {
    pub const ALL: [ReportLayoutType; 4] = [
        ReportLayoutType::BosLayout,
        ReportLayoutType::WordTemplate,
        ReportLayoutType::ExcelTemplate,
        ReportLayoutType::AutoLayout,
    ];

    pub fn parse(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "boslayout" | "rdlc" | "native" | "banded" => ReportLayoutType::BosLayout,
            "wordtemplate" | "word" | "docx" => ReportLayoutType::WordTemplate,
            "exceltemplate" | "excel" | "xlsx" => ReportLayoutType::ExcelTemplate,
            "autolayout" | "auto" => ReportLayoutType::AutoLayout,
            _ => ReportLayoutType::BosLayout,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ReportLayoutType::BosLayout => "BosLayout",
            ReportLayoutType::WordTemplate => "WordTemplate",
            ReportLayoutType::ExcelTemplate => "ExcelTemplate",
            ReportLayoutType::AutoLayout => "AutoLayout",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportMarginsIR {
    #[serde(default = "default_margin")]
    pub top: String,
    #[serde(default = "default_margin")]
    pub bottom: String,
    #[serde(default = "default_margin")]
    pub left: String,
    #[serde(default = "default_margin")]
    pub right: String,
}

fn default_margin() -> String {
    "12mm".to_string()
}

impl Default for ReportMarginsIR {
    fn default() -> Self {
        Self {
            top: default_margin(),
            bottom: default_margin(),
            left: default_margin(),
            right: default_margin(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportPageSetupIR {
    #[serde(default = "default_paper_size")]
    pub paper_size: String,
    #[serde(default = "default_orientation")]
    pub orientation: String,
    #[serde(default)]
    pub margins: ReportMarginsIR,
    #[serde(default = "default_one")]
    pub columns: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column_spacing: Option<String>,
}

fn default_paper_size() -> String {
    "A4".to_string()
}

fn default_orientation() -> String {
    "Portrait".to_string()
}

fn default_one() -> usize {
    1
}

impl Default for ReportPageSetupIR {
    fn default() -> Self {
        Self {
            paper_size: default_paper_size(),
            orientation: default_orientation(),
            margins: ReportMarginsIR::default(),
            columns: 1,
            column_spacing: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ReportBandType {
    ReportHeader,
    PageHeader,
    TransHeader,
    GroupHeader,
    #[default]
    Detail,
    ChildBand,
    GroupFooter,
    TransFooter,
    ReportSummary,
    PageFooter,
    Watermark,
}

impl ReportBandType {
    pub const ALL: [ReportBandType; 11] = [
        ReportBandType::ReportHeader,
        ReportBandType::PageHeader,
        ReportBandType::TransHeader,
        ReportBandType::GroupHeader,
        ReportBandType::Detail,
        ReportBandType::ChildBand,
        ReportBandType::GroupFooter,
        ReportBandType::TransFooter,
        ReportBandType::ReportSummary,
        ReportBandType::PageFooter,
        ReportBandType::Watermark,
    ];

    pub fn parse(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "reportheader" | "header" => ReportBandType::ReportHeader,
            "pageheader" => ReportBandType::PageHeader,
            "transheader" | "broughtforward" => ReportBandType::TransHeader,
            "groupheader" => ReportBandType::GroupHeader,
            "detail" => ReportBandType::Detail,
            "childband" | "subband" => ReportBandType::ChildBand,
            "groupfooter" => ReportBandType::GroupFooter,
            "transfooter" | "carriedforward" => ReportBandType::TransFooter,
            "reportsummary" | "summary" => ReportBandType::ReportSummary,
            "pagefooter" => ReportBandType::PageFooter,
            "watermark" => ReportBandType::Watermark,
            _ => ReportBandType::Detail,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ReportBandType::ReportHeader => "ReportHeader",
            ReportBandType::PageHeader => "PageHeader",
            ReportBandType::TransHeader => "TransHeader",
            ReportBandType::GroupHeader => "GroupHeader",
            ReportBandType::Detail => "Detail",
            ReportBandType::ChildBand => "ChildBand",
            ReportBandType::GroupFooter => "GroupFooter",
            ReportBandType::TransFooter => "TransFooter",
            ReportBandType::ReportSummary => "ReportSummary",
            ReportBandType::PageFooter => "PageFooter",
            ReportBandType::Watermark => "Watermark",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ReportControlKind {
    #[default]
    Textbox,
    Tablix,
    Image,
    Barcode,
    Chart,
    Line,
    Box,
    PageBreak,
    Subreport,
    Checkbox,
}

impl ReportControlKind {
    pub const ALL: [ReportControlKind; 10] = [
        ReportControlKind::Textbox,
        ReportControlKind::Tablix,
        ReportControlKind::Image,
        ReportControlKind::Barcode,
        ReportControlKind::Chart,
        ReportControlKind::Line,
        ReportControlKind::Box,
        ReportControlKind::PageBreak,
        ReportControlKind::Subreport,
        ReportControlKind::Checkbox,
    ];

    pub fn parse(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "textbox" | "text" | "field" => ReportControlKind::Textbox,
            "tablix" | "matrix" | "table" => ReportControlKind::Tablix,
            "image" | "picture" | "logo" => ReportControlKind::Image,
            "barcode" | "qrcode" | "qr" => ReportControlKind::Barcode,
            "chart" | "sparkline" => ReportControlKind::Chart,
            "line" => ReportControlKind::Line,
            "box" | "rectangle" => ReportControlKind::Box,
            "pagebreak" => ReportControlKind::PageBreak,
            "subreport" => ReportControlKind::Subreport,
            "checkbox" => ReportControlKind::Checkbox,
            _ => ReportControlKind::Textbox,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ReportControlKind::Textbox => "textbox",
            ReportControlKind::Tablix => "tablix",
            ReportControlKind::Image => "image",
            ReportControlKind::Barcode => "barcode",
            ReportControlKind::Chart => "chart",
            ReportControlKind::Line => "line",
            ReportControlKind::Box => "box",
            ReportControlKind::PageBreak => "pagebreak",
            ReportControlKind::Subreport => "subreport",
            ReportControlKind::Checkbox => "checkbox",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ReportConditionalStyleIR {
    pub condition: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub style: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ReportControlIR {
    pub id: String,
    pub kind: ReportControlKind,
    pub name: String,
    #[serde(default)]
    pub x: String,
    #[serde(default)]
    pub y: String,
    #[serde(default)]
    pub width: String,
    #[serde(default)]
    pub height: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_expr: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format_string: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub can_grow: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub can_shrink: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hide_duplicates: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub style: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditional_styles: Vec<ReportConditionalStyleIR>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tablix: Option<TablixIR>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub barcode_format: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct TablixCellIR {
    #[serde(default = "default_one")]
    pub col_span: usize,
    #[serde(default = "default_one")]
    pub row_span: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<ReportControlIR>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct TablixRowIR {
    #[serde(default)]
    pub height: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cells: Vec<TablixCellIR>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct TablixGroupIR {
    pub name: String,
    pub group_expr: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub header_cells: Vec<TablixCellIR>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub footer_cells: Vec<TablixCellIR>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sub_groups: Vec<TablixGroupIR>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct TablixIR {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub row_groups: Vec<TablixGroupIR>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub column_groups: Vec<TablixGroupIR>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub corner_rows: Vec<TablixRowIR>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub body_rows: Vec<TablixRowIR>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ReportBandIR {
    pub band_type: ReportBandType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_item: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_on: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub reset_page_number: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub print_at_bottom: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub keep_together: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub repeat_on_new_page: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub page_break_before: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub page_break_after: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub fill_empty_space_with_lines: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<ReportControlIR>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ReportWatermarkIR {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_path: Option<String>,
    #[serde(default = "default_watermark_opacity")]
    pub opacity: f32,
    #[serde(default = "default_watermark_angle")]
    pub angle: f32,
}

fn default_watermark_opacity() -> f32 {
    0.08
}

fn default_watermark_angle() -> f32 {
    -45.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ReportLayoutIR {
    pub name: String,
    pub layout_type: ReportLayoutType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_default: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_setup: Option<ReportPageSetupIR>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bands: Vec<ReportBandIR>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watermark: Option<ReportWatermarkIR>,
}

// ----------------------------------------------------
// ROOT REPORT & EXTENSION IR
// ----------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ReportIR {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_table: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_category: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_layout: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub processing_only: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub permissions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<ReportParameterIR>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub data_sources: Vec<ReportDataSourceIR>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub data_items: Vec<ReportDataItemIR>,
    /// Legacy elements field maintained for v1 AST / IR backward compatibility.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<DataItemIR>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_page: Option<ReportRequestPageIR>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rendering: Vec<ReportLayoutIR>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<TriggerIR>,
}

impl ReportIR {
    /// Looks up a top-level dataitem by its authored name.
    pub fn find_dataitem(&self, name: &str) -> Option<&ReportDataItemIR> {
        self.data_items.iter().find(|d| d.name == name)
    }
}

#[cfg(test)]
mod report_helper_tests {
    use super::*;

    #[test]
    fn report_find_dataitem_works() {
        let mut r = ReportIR::default();
        assert!(r.find_dataitem("Customer").is_none());
        r.data_items.push(ReportDataItemIR {
            name: "Customer".to_string(),
            ..Default::default()
        });
        assert!(r.find_dataitem("Customer").is_some());
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ReportExtensionIR {
    pub name: String,
    pub target_report: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<ReportParameterIR>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added_data_sources: Vec<ReportDataSourceIR>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added_data_items: Vec<ReportDataItemIR>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added_columns: Vec<(String, ReportColumnIR)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added_layouts: Vec<ReportLayoutIR>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub request_filter_fields: Vec<(String, Vec<String>)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<TriggerIR>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct CompiledReportIR {
    pub name: String,
    pub caption: String,
    pub package_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_category: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub processing_only: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub permissions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<ReportParameterIR>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub data_sources: Vec<ReportDataSourceIR>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub data_items: Vec<ReportDataItemIR>,
    pub request_page: ReportRequestPageIR,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layouts: Vec<ReportLayoutIR>,
    pub default_layout: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<TriggerIR>,
}
