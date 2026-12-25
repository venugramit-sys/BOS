//! Report designer source manipulation: structural outline and span-preserving edits.
//!
//! Provides AST/source mapping for BOS Studio Report Designer:
//! - Exact token-level outline of report dataset (dataitems, columns), layouts (bands, controls, tablix),
//!   request page, and properties with byte ranges.
//! - Span-based edits that preserve user comments, indentation, formatting, and unmodified sections.

use crate::edit_guard::{
    check_objects_unchanged, require_expression, require_identifier, require_property_name, require_type_name,
    require_value_fragment, EditRejection, REPORT_KINDS,
};
use crate::span_edit::{apply_non_overlapping_splices, validate_bos_source, SpliceEdit};
use bosc_syntax::{Lexer, Token, TokenKind};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportOutlineProp {
    pub name: String,
    pub value: String,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportOutlineColumn {
    pub name: String,
    pub expr: String,
    pub start: usize,
    pub end: usize,
    pub props: Vec<ReportOutlineProp>,
}

fn default_dataitem_kind() -> String {
    "dataitem".to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportOutlineDataItem {
    pub name: String,
    pub source: String,
    #[serde(default = "default_dataitem_kind")]
    pub kind: String,
    pub start: usize,
    pub end: usize,
    pub open: usize,
    pub close: usize,
    pub props: Vec<ReportOutlineProp>,
    pub columns: Vec<ReportOutlineColumn>,
    pub items: Vec<ReportOutlineDataItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportOutlineParameter {
    pub name: String,
    pub data_type: String,
    pub start: usize,
    pub end: usize,
    pub props: Vec<ReportOutlineProp>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportOutlineControl {
    pub control_type: String,
    pub name: String,
    pub start: usize,
    pub end: usize,
    pub open: usize,
    pub close: usize,
    pub props: Vec<ReportOutlineProp>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportOutlineBand {
    pub band_type: String,
    pub name: String,
    pub start: usize,
    pub end: usize,
    pub open: usize,
    pub close: usize,
    pub props: Vec<ReportOutlineProp>,
    pub controls: Vec<ReportOutlineControl>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportOutlineLayout {
    pub name: String,
    pub layout_type: String,
    pub start: usize,
    pub end: usize,
    pub open: usize,
    pub close: usize,
    #[serde(default)]
    pub bands_open: Option<usize>,
    #[serde(default)]
    pub bands_close: Option<usize>,
    pub bands: Vec<ReportOutlineBand>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportOutlineReport {
    pub name: String,
    pub is_extension: bool,
    pub target_report: Option<String>,
    #[serde(default)]
    pub source_table: Option<String>,
    pub start: usize,
    pub end: usize,
    pub open: usize,
    pub close: usize,
    pub props: Vec<ReportOutlineProp>,
    #[serde(default)]
    pub parameters: Vec<ReportOutlineParameter>,
    pub dataset: Vec<ReportOutlineDataItem>,
    pub layouts: Vec<ReportOutlineLayout>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportOutline {
    pub reports: Vec<ReportOutlineReport>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum ReportEditOp {
    SetReportProperty {
        name: String,
        value: String,
    },
    AddParameter {
        name: String,
        data_type: String,
        #[serde(default)]
        caption: Option<String>,
        #[serde(default)]
        default_value: Option<String>,
        #[serde(default)]
        required: Option<bool>,
    },
    RemoveParameter {
        name: String,
    },
    AddDataItem {
        parent_item: Option<String>,
        name: String,
        source: String,
        #[serde(default)]
        props: Vec<(String, String)>,
    },
    RemoveDataItem {
        name: String,
    },
    SetDataItemProperty {
        data_item: String,
        prop: String,
        value: String,
    },
    AddColumn {
        data_item: String,
        name: String,
        expr: String,
        #[serde(default)]
        props: Vec<(String, String)>,
    },
    RemoveColumn {
        data_item: String,
        name: String,
    },
    AddBand {
        layout: String,
        band_type: String,
        name: String,
        #[serde(default)]
        height: Option<f64>,
        #[serde(default)]
        data_item: Option<String>,
    },
    RemoveBand {
        layout: String,
        name: String,
    },
    SetBandProperty {
        layout: String,
        band: String,
        prop: String,
        value: String,
    },
    ClearBandControls {
        layout: String,
        band: String,
    },
    AddLayout {
        name: String,
        #[serde(default)]
        layout_type: Option<String>,
        #[serde(default)]
        caption: Option<String>,
    },
    AddControl {
        layout: String,
        band: String,
        control_type: String,
        name: String,
        #[serde(default)]
        props: Vec<(String, String)>,
    },
    RemoveControl {
        layout: String,
        band: String,
        name: String,
    },
    SetControlProperty {
        layout: String,
        band: String,
        control: String,
        prop: String,
        value: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportEditResult {
    pub source: String,
    pub outline: ReportOutline,
    pub selected: Option<String>,
}

struct OutlineCursor<'a> {
    src: &'a str,
    toks: Vec<Token>,
}

impl<'a> OutlineCursor<'a> {
    fn new(src: &'a str) -> Result<Self, String> {
        let toks = Lexer::new(src).tokenize().map_err(|e| e.to_string())?;
        Ok(Self { src, toks })
    }

    fn kind(&self, i: usize) -> &TokenKind {
        if i < self.toks.len() {
            &self.toks[i].kind
        } else {
            &TokenKind::Eof
        }
    }

    fn is(&self, i: usize, k: &TokenKind) -> bool {
        self.kind(i) == k
    }

    fn ident(&self, i: usize) -> Option<String> {
        match self.kind(i) {
            TokenKind::Ident(s) => Some(s.clone()),
            TokenKind::StringLit(s) => Some(s.clone()),
            TokenKind::State => Some("state".to_string()),
            TokenKind::From => Some("from".to_string()),
            TokenKind::Select => Some("select".to_string()),
            TokenKind::Elements => Some("elements".to_string()),
            TokenKind::Dataitem => Some("dataitem".to_string()),
            TokenKind::Guard => Some("guard".to_string()),
            TokenKind::Tier => Some("tier".to_string()),
            TokenKind::Params => Some("params".to_string()),
            TokenKind::Timeout => Some("timeout".to_string()),
            TokenKind::EscalateTo => Some("escalateTo".to_string()),
            TokenKind::Where => Some("where".to_string()),
            TokenKind::Relation => Some("relation".to_string()),
            TokenKind::Computed => Some("computed".to_string()),
            TokenKind::Key => Some("key".to_string()),
            TokenKind::In => Some("in".to_string()),
            TokenKind::Table => Some("table".to_string()),
            TokenKind::Page => Some("page".to_string()),
            TokenKind::View => Some("view".to_string()),
            TokenKind::Query => Some("query".to_string()),
            TokenKind::Report => Some("report".to_string()),
            TokenKind::ReportExtension => Some("reportextension".to_string()),
            TokenKind::Enum => Some("enum".to_string()),
            TokenKind::OrderBy => Some("orderBy".to_string()),
            TokenKind::GroupBy => Some("groupBy".to_string()),
            TokenKind::Having => Some("having".to_string()),
            TokenKind::Transition => Some("transition".to_string()),
            TokenKind::Codeunit => Some("codeunit".to_string()),
            TokenKind::Interface => Some("interface".to_string()),
            TokenKind::For => Some("for".to_string()),
            TokenKind::PrimaryKey => Some("primaryKey".to_string()),
            TokenKind::FlowFilter => Some("flowFilter".to_string()),
            TokenKind::ApprovalMatrix => Some("approvalMatrix".to_string()),
            TokenKind::Extends => Some("extends".to_string()),
            TokenKind::Implements => Some("implements".to_string()),
            TokenKind::Public => Some("public".to_string()),
            TokenKind::Private => Some("private".to_string()),
            TokenKind::Static => Some("static".to_string()),
            TokenKind::Function => Some("function".to_string()),
            _ => None,
        }
    }

    fn start(&self, i: usize) -> usize {
        self.toks.get(i).map(|t| t.span.start as usize).unwrap_or(self.src.len())
    }

    fn end(&self, i: usize) -> usize {
        self.toks.get(i).map(|t| t.span.end as usize).unwrap_or(self.src.len())
    }

    fn matching(&self, open: usize) -> Result<usize, String> {
        let (o, c) = match self.kind(open) {
            TokenKind::OpenBrace => (TokenKind::OpenBrace, TokenKind::CloseBrace),
            TokenKind::OpenParen => (TokenKind::OpenParen, TokenKind::CloseParen),
            TokenKind::OpenBracket => (TokenKind::OpenBracket, TokenKind::CloseBracket),
            _ => return Err(format!("expected open bracket at offset {}", self.start(open))),
        };
        let mut depth = 1;
        let mut i = open + 1;
        while i < self.toks.len() {
            if self.is(i, &o) {
                depth += 1;
            } else if self.is(i, &c) {
                depth -= 1;
                if depth == 0 {
                    return Ok(i);
                }
            } else if self.is(i, &TokenKind::Eof) {
                break;
            }
            i += 1;
        }
        Err(format!("unclosed bracket matching offset {}", self.start(open)))
    }

    fn skip_value(&self, mut i: usize, stop: usize) -> Result<usize, String> {
        while i < stop {
            match self.kind(i) {
                TokenKind::OpenBrace | TokenKind::OpenParen | TokenKind::OpenBracket => {
                    i = self.matching(i)? + 1;
                }
                TokenKind::Semicolon => return Ok(i + 1),
                _ => i += 1,
            }
        }
        Ok(stop)
    }

    fn prop(&self, i: usize, stop: usize) -> Result<(ReportOutlineProp, usize), String> {
        let name = self.ident(i).unwrap_or_default();
        if self.is(i + 1, &TokenKind::Assign) || self.is(i + 1, &TokenKind::Colon) {
            let next = self.skip_value(i + 2, stop)?;
            let value_end = if next > 0 && self.is(next - 1, &TokenKind::Semicolon) {
                self.start(next - 1)
            } else {
                self.end(next - 1)
            };
            let raw_val = self.src[self.start(i + 2)..value_end.max(self.start(i + 2))].trim();
            let value = strip_outer_quotes(raw_val);
            Ok((
                ReportOutlineProp {
                    name,
                    value,
                    start: self.start(i),
                    end: self.end(next - 1),
                },
                next,
            ))
        } else {
            let next = if self.is(i + 1, &TokenKind::Semicolon) {
                i + 2
            } else {
                i + 1
            };
            Ok((
                ReportOutlineProp {
                    name,
                    value: "true".into(),
                    start: self.start(i),
                    end: self.end(next - 1),
                },
                next,
            ))
        }
    }

    fn collect_props(&self, start: usize, close_idx: usize) -> Result<Vec<ReportOutlineProp>, String> {
        let mut props = Vec::new();
        let mut k = start;
        while k < close_idx {
            if self.ident(k).is_some()
                && (self.is(k + 1, &TokenKind::Assign) || self.is(k + 1, &TokenKind::Colon))
            {
                let (p, next_k) = self.prop(k, close_idx)?;
                props.push(p);
                k = next_k;
            } else {
                k += 1;
            }
        }
        Ok(props)
    }
}

fn strip_outer_quotes(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        t[1..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}

fn format_prop_value(prop_name: &str, raw_val: &str) -> String {
    let trimmed = raw_val.trim();
    if trimmed.is_empty() {
        return "\"\"".to_string();
    }
    if (trimmed.starts_with('"') && trimmed.ends_with('"'))
        || trimmed == "true"
        || trimmed == "false"
        || trimmed.parse::<i64>().is_ok()
        || trimmed.parse::<f64>().is_ok()
    {
        return trimmed.to_string();
    }
    let prop_lower = prop_name.to_ascii_lowercase();
    if matches!(
        prop_lower.as_str(),
        "usagecategory"
            | "type"
            | "aggregate"
            | "sorting"
            | "link"
            | "dataitemlink"
            | "requestfilterfields"
            | "request_filter_fields"
            | "defaultlayout"
    ) {
        if prop_lower == "defaultlayout" {
            // Both ident and string are valid in BOS; keep simple ident unquoted if alphanumeric
            if trimmed.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return trimmed.to_string();
            }
        } else {
            return trimmed.to_string();
        }
    }
    format!("\"{}\"", trimmed.replace('\\', "\\\\").replace('"', "\\\""))
}

fn escape_bos_string(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\r', "\\r")
}

fn validate_props(props: &[(String, String)]) -> Result<(), EditRejection> {
    for (k, v) in props {
        require_property_name("property name", k)?;
        require_value_fragment("property value", &format_prop_value(k, v))?;
    }
    Ok(())
}

fn validate_prop(name: &str, value: &str) -> Result<(), EditRejection> {
    require_property_name("property name", name)?;
    require_value_fragment("property value", &format_prop_value(name, value))
}

/// Every operation field that is written into the source must be a plain identifier, a single value,
/// a type name, or a single expression, so no field can close the report and open another object.
fn validate_report_op(op: &ReportEditOp) -> Result<(), EditRejection> {
    match op {
        ReportEditOp::SetReportProperty { name, value } => validate_prop(name, value),
        ReportEditOp::AddParameter { name, data_type, default_value, .. } => {
            require_identifier("parameter name", name)?;
            require_type_name("parameter type", data_type)?;
            match default_value.as_deref().filter(|d| !d.trim().is_empty()) {
                Some(d) => require_value_fragment("default value", &format_prop_value("default", d)),
                None => Ok(()),
            }
        }
        ReportEditOp::AddDataItem { parent_item, name, source, props } => {
            if let Some(p) = parent_item.as_deref().filter(|p| !p.is_empty()) {
                require_identifier("parent data item", p)?;
            }
            require_identifier("data item name", name)?;
            require_identifier("data item source table", source)?;
            validate_props(props)
        }
        ReportEditOp::SetDataItemProperty { prop, value, .. }
        | ReportEditOp::SetBandProperty { prop, value, .. }
        | ReportEditOp::SetControlProperty { prop, value, .. } => validate_prop(prop, value),
        ReportEditOp::AddColumn { name, expr, props, .. } => {
            require_identifier("column name", name)?;
            require_expression("column expression", expr)?;
            validate_props(props)
        }
        ReportEditOp::AddBand { band_type, name, data_item, .. } => {
            require_identifier("band type", band_type)?;
            if !name.is_empty() {
                require_identifier("band name", name)?;
            }
            match data_item.as_deref().filter(|d| !d.is_empty()) {
                Some(d) => require_identifier("band data item", d),
                None => Ok(()),
            }
        }
        ReportEditOp::AddLayout { name, layout_type, .. } => {
            require_identifier("layout name", name)?;
            match layout_type {
                Some(t) => require_identifier("layout type", t),
                None => Ok(()),
            }
        }
        ReportEditOp::AddControl { control_type, name, props, .. } => {
            require_identifier("control type", control_type)?;
            require_identifier("control name", name)?;
            validate_props(props)
        }
        ReportEditOp::RemoveParameter { .. }
        | ReportEditOp::RemoveDataItem { .. }
        | ReportEditOp::RemoveColumn { .. }
        | ReportEditOp::RemoveBand { .. }
        | ReportEditOp::ClearBandControls { .. }
        | ReportEditOp::RemoveControl { .. } => Ok(()),
    }
}

pub fn parse_report_outline(source: &str) -> Result<ReportOutline, String> {
    let cursor = OutlineCursor::new(source)?;
    let mut reports = Vec::new();
    let mut i = 0;

    while i < cursor.toks.len() {
        if cursor.is(i, &TokenKind::Report) || cursor.is(i, &TokenKind::ReportExtension) {
            let is_extension = cursor.is(i, &TokenKind::ReportExtension);
            let start = cursor.start(i);
            i += 1;

            let name = match cursor.kind(i) {
                TokenKind::Ident(s) | TokenKind::StringLit(s) => s.clone(),
                _ => {
                    i += 1;
                    continue;
                }
            };
            i += 1;

            let mut target_report = None;
            let mut source_table = None;
            if cursor.ident(i).as_deref() == Some("extends") || cursor.is(i, &TokenKind::For) {
                let is_for = cursor.is(i, &TokenKind::For);
                i += 1;
                if let Some(target) = cursor.ident(i) {
                    if is_extension {
                        target_report = Some(target);
                    } else if is_for {
                        source_table = Some(target);
                    } else {
                        target_report = Some(target);
                    }
                    i += 1;
                }
            }

            if !cursor.is(i, &TokenKind::OpenBrace) {
                i += 1;
                continue;
            }

            let open = cursor.start(i);
            let close_idx = cursor.matching(i)?;
            let close = cursor.end(close_idx);
            let end = close;

            let mut props = Vec::new();
            let mut parameters = Vec::new();
            let mut dataset = Vec::new();
            let mut layouts = Vec::new();

            let mut k = i + 1;
            while k < close_idx {
                if let Some(kw) = cursor.ident(k) {
                    let kw_lower = kw.to_ascii_lowercase();
                    if (kw_lower == "parameters" || kw_lower == "params") && cursor.is(k + 1, &TokenKind::OpenBrace) {
                        let params_close = cursor.matching(k + 1)?;
                        let mut m = k + 2;
                        while m < params_close {
                            if let Some(p_name) = cursor.ident(m) {
                                if cursor.is(m + 1, &TokenKind::Colon) {
                                    let p_start = cursor.start(m);
                                    let p_type = cursor.ident(m + 2).unwrap_or_else(|| "String".to_string());
                                    let mut n = m + 3;
                                    if cursor.is(n, &TokenKind::OpenParen) {
                                        if let Ok(pc) = cursor.matching(n) {
                                            n = pc + 1;
                                        }
                                    }
                                    let mut p_props = Vec::new();
                                    if cursor.is(n, &TokenKind::OpenBracket) || cursor.is(n, &TokenKind::OpenBrace) {
                                        if let Ok(bc) = cursor.matching(n) {
                                            let mut bp = n + 1;
                                            while bp < bc {
                                                if let Some(pk) = cursor.ident(bp) {
                                                    if cursor.is(bp + 1, &TokenKind::Colon) || cursor.is(bp + 1, &TokenKind::Assign) {
                                                        let val_start = cursor.start(bp + 2);
                                                        let mut vp = bp + 2;
                                                        while vp < bc && !cursor.is(vp, &TokenKind::Comma) && !cursor.is(vp, &TokenKind::Semicolon) {
                                                            if matches!(cursor.kind(vp), TokenKind::OpenParen | TokenKind::OpenBracket | TokenKind::OpenBrace) {
                                                                if let Ok(mc) = cursor.matching(vp) {
                                                                    vp = mc + 1;
                                                                    continue;
                                                                }
                                                            }
                                                            vp += 1;
                                                        }
                                                        let val_end = cursor.start(vp);
                                                        let val_str = strip_outer_quotes(&cursor.src[val_start..val_end.max(val_start)]);
                                                        p_props.push(ReportOutlineProp {
                                                            name: pk,
                                                            value: val_str,
                                                            start: cursor.start(bp),
                                                            end: cursor.end(vp.saturating_sub(1)),
                                                        });
                                                        bp = if vp < bc { vp + 1 } else { bc };
                                                        continue;
                                                    }
                                                }
                                                bp += 1;
                                            }
                                            n = bc + 1;
                                        }
                                    }
                                    if cursor.is(n, &TokenKind::Semicolon) {
                                        n += 1;
                                    }
                                    let p_end = cursor.end(n.saturating_sub(1));
                                    parameters.push(ReportOutlineParameter {
                                        name: p_name,
                                        data_type: p_type,
                                        start: p_start,
                                        end: p_end,
                                        props: p_props,
                                    });
                                    m = n;
                                    continue;
                                }
                            }
                            m += 1;
                        }
                        k = params_close + 1;
                        continue;
                    } else if kw_lower == "dataset" && cursor.is(k + 1, &TokenKind::OpenBrace) {
                        let ds_close = cursor.matching(k + 1)?;
                        let mut m = k + 2;
                        while m < ds_close {
                            let item_kw = cursor.ident(m).map(|s| s.to_ascii_lowercase());
                            if matches!(item_kw.as_deref(), Some("dataitem") | Some("datasource")) {
                                let (item, next_m) = parse_dataitem(&cursor, m, ds_close)?;
                                dataset.push(item);
                                m = next_m;
                            } else {
                                m += 1;
                            }
                        }
                        k = ds_close + 1;
                        continue;
                    } else if matches!(kw_lower.as_str(), "dataitem" | "datasource") {
                        let (item, next_k) = parse_dataitem(&cursor, k, close_idx)?;
                        dataset.push(item);
                        k = next_k;
                        continue;
                    } else if (kw_lower == "rendering" || kw_lower == "layouts" || kw_lower == "layout") && cursor.is(k + 1, &TokenKind::OpenBrace) {
                        let rend_close = cursor.matching(k + 1)?;
                        let mut m = k + 2;
                        while m < rend_close {
                            if cursor.ident(m).map(|s| s.eq_ignore_ascii_case("layout")).unwrap_or(false) {
                                let (layout, next_m) = parse_layout(&cursor, m, rend_close)?;
                                layouts.push(layout);
                                m = next_m;
                            } else {
                                m += 1;
                            }
                        }
                        k = rend_close + 1;
                        continue;
                    } else if (kw_lower == "requestpage") && cursor.is(k + 1, &TokenKind::OpenBrace) {
                        let rp_close = cursor.matching(k + 1)?;
                        k = rp_close + 1;
                        continue;
                    } else if kw_lower.starts_with("on") && cursor.is(k + 1, &TokenKind::OpenParen) {
                        if let Ok(paren_close) = cursor.matching(k + 1) {
                            if cursor.is(paren_close + 1, &TokenKind::OpenBrace) {
                                if let Ok(body_close) = cursor.matching(paren_close + 1) {
                                    k = body_close + 1;
                                    continue;
                                }
                            }
                        }
                    } else if cursor.is(k + 1, &TokenKind::Assign) || cursor.is(k + 1, &TokenKind::Colon) {
                        let (p, next_k) = cursor.prop(k, close_idx)?;
                        props.push(p);
                        k = next_k;
                        continue;
                    }
                }
                k += 1;
            }

            reports.push(ReportOutlineReport {
                name,
                is_extension,
                target_report,
                source_table,
                start,
                end,
                open,
                close,
                props,
                parameters,
                dataset,
                layouts,
            });

            i = close_idx + 1;
        } else {
            i += 1;
        }
    }

    Ok(ReportOutline { reports })
}

fn parse_dataitem(cursor: &OutlineCursor, start_idx: usize, _stop_idx: usize) -> Result<(ReportOutlineDataItem, usize), String> {
    let start = cursor.start(start_idx);
    let kind = cursor
        .ident(start_idx)
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "dataitem".to_string());
    let mut i = start_idx + 1;
    let mut name = String::new();
    let mut source = String::new();

    if cursor.is(i, &TokenKind::OpenParen) {
        let paren_close = cursor.matching(i)?;
        i += 1;
        if let Some(n) = cursor.ident(i) {
            name = n;
            i += 1;
        }
        if cursor.is(i, &TokenKind::Semicolon) || cursor.is(i, &TokenKind::Comma) {
            i += 1;
            if let Some(s) = cursor.ident(i) {
                source = s;
            }
        }
        i = paren_close + 1;
    } else {
        if let Some(n) = cursor.ident(i) {
            name = n;
            i += 1;
        }
        if cursor.ident(i).map(|s| s.eq_ignore_ascii_case("from")).unwrap_or(false) {
            i += 1;
            if let Some(t_kw) = cursor.ident(i) {
                if matches!(t_kw.to_ascii_lowercase().as_str(), "table" | "query" | "view" | "codeunit" | "virtual") {
                    i += 1;
                }
            }
        }
        if !cursor.is(i, &TokenKind::OpenBrace) {
            if let Some(s) = cursor.ident(i) {
                source = s;
                i += 1;
            }
        }
        if source.is_empty() {
            source = name.clone();
        }
    }

    if !cursor.is(i, &TokenKind::OpenBrace) {
        return Ok((
            ReportOutlineDataItem {
                name,
                source,
                kind,
                start,
                end: cursor.end(i),
                open: start,
                close: cursor.end(i),
                props: Vec::new(),
                columns: Vec::new(),
                items: Vec::new(),
            },
            i + 1,
        ));
    }

    let open = cursor.start(i);
    let close_idx = cursor.matching(i)?;
    let close = cursor.end(close_idx);

    let mut props = Vec::new();
    let mut columns = Vec::new();
    let mut items = Vec::new();

    let mut k = i + 1;
    while k < close_idx {
        if let Some(ident) = cursor.ident(k) {
            let ident_lower = ident.to_ascii_lowercase();
            if ident_lower == "column" {
                let (col, next_k) = parse_column(cursor, k, close_idx)?;
                columns.push(col);
                k = next_k;
                continue;
            } else if ident_lower == "dataitem" || ident_lower == "datasource" {
                let (sub_item, next_k) = parse_dataitem(cursor, k, close_idx)?;
                items.push(sub_item);
                k = next_k;
                continue;
            } else if ident_lower.starts_with("on") && cursor.is(k + 1, &TokenKind::OpenParen) {
                if let Ok(pc) = cursor.matching(k + 1) {
                    if cursor.is(pc + 1, &TokenKind::OpenBrace) {
                        if let Ok(bc) = cursor.matching(pc + 1) {
                            k = bc + 1;
                            continue;
                        }
                    }
                }
            } else if cursor.is(k + 1, &TokenKind::Assign) || cursor.is(k + 1, &TokenKind::Colon) {
                let (p, next_k) = cursor.prop(k, close_idx)?;
                props.push(p);
                k = next_k;
                continue;
            }
        }
        k += 1;
    }

    Ok((
        ReportOutlineDataItem {
            name,
            source,
            kind,
            start,
            end: close,
            open,
            close,
            props,
            columns,
            items,
        },
        close_idx + 1,
    ))
}

fn parse_column(cursor: &OutlineCursor, start_idx: usize, _stop_idx: usize) -> Result<(ReportOutlineColumn, usize), String> {
    let start = cursor.start(start_idx);
    let mut i = start_idx + 1;
    let mut name = String::new();
    let mut expr = String::new();

    if cursor.is(i, &TokenKind::OpenParen) {
        let paren_close = cursor.matching(i)?;
        i += 1;
        if let Some(n) = cursor.ident(i) {
            name = n;
            i += 1;
        }
        if cursor.is(i, &TokenKind::Semicolon) || cursor.is(i, &TokenKind::Comma) || cursor.is(i, &TokenKind::Colon) {
            i += 1;
            let expr_start = cursor.start(i);
            let expr_end = cursor.start(paren_close);
            expr = cursor.src[expr_start..expr_end.max(expr_start)].trim().to_string();
        } else {
            expr = name.clone();
        }
        i = paren_close + 1;
    } else if let Some(n) = cursor.ident(i) {
        name = n.clone();
        expr = n;
        i += 1;
        if cursor.is(i, &TokenKind::Colon) || cursor.is(i, &TokenKind::Assign) {
            i += 1;
            if let Some(e) = cursor.ident(i) {
                expr = e;
                i += 1;
            }
        }
    }

    let mut props = Vec::new();
    let end;
    if cursor.is(i, &TokenKind::OpenBrace) || cursor.is(i, &TokenKind::OpenBracket) {
        let close_idx = cursor.matching(i)?;
        props = cursor.collect_props(i + 1, close_idx)?;
        i = close_idx + 1;
        if cursor.is(i, &TokenKind::Semicolon) {
            i += 1;
        }
        end = cursor.end(i.saturating_sub(1));
    } else {
        if cursor.is(i, &TokenKind::Semicolon) {
            i += 1;
        }
        end = cursor.end(i.saturating_sub(1));
    }

    Ok((
        ReportOutlineColumn {
            name,
            expr,
            start,
            end,
            props,
        },
        i,
    ))
}

fn parse_layout(cursor: &OutlineCursor, start_idx: usize, _stop_idx: usize) -> Result<(ReportOutlineLayout, usize), String> {
    let start = cursor.start(start_idx);
    let mut i = start_idx + 1;
    let mut name = String::new();
    let mut layout_type = "BosLayout".to_string();

    if cursor.is(i, &TokenKind::OpenParen) {
        let paren_close = cursor.matching(i)?;
        i += 1;
        if let Some(n) = cursor.ident(i) {
            name = n;
            i += 1;
        }
        if cursor.is(i, &TokenKind::Semicolon) || cursor.is(i, &TokenKind::Comma) {
            i += 1;
            if let Some(t) = cursor.ident(i) {
                layout_type = t;
            }
        }
        i = paren_close + 1;
    } else if let Some(n) = cursor.ident(i) {
        name = n;
        i += 1;
    }

    if !cursor.is(i, &TokenKind::OpenBrace) {
        return Ok((
            ReportOutlineLayout {
                name,
                layout_type,
                start,
                end: cursor.end(i),
                open: start,
                close: cursor.end(i),
                bands_open: None,
                bands_close: None,
                bands: Vec::new(),
            },
            i + 1,
        ));
    }

    let open = cursor.start(i);
    let close_idx = cursor.matching(i)?;
    let close = cursor.end(close_idx);

    let mut bands = Vec::new();
    let mut bands_open = None;
    let mut bands_close_pos = None;
    let mut k = i + 1;
    while k < close_idx {
        if let Some(ident) = cursor.ident(k) {
            let ident_lower = ident.to_ascii_lowercase();
            if ident_lower == "type" && (cursor.is(k + 1, &TokenKind::Colon) || cursor.is(k + 1, &TokenKind::Assign)) {
                let (p, next_k) = cursor.prop(k, close_idx)?;
                layout_type = p.value;
                k = next_k;
                continue;
            } else if (ident_lower == "bands" || ident_lower == "sections") && cursor.is(k + 1, &TokenKind::OpenBrace) {
                if let Ok(bands_close) = cursor.matching(k + 1) {
                    bands_open = Some(cursor.start(k + 1));
                    bands_close_pos = Some(cursor.end(bands_close));
                    let mut m = k + 2;
                    while m < bands_close {
                        if let Some(sub_ident) = cursor.ident(m) {
                            let sub_lower = sub_ident.to_ascii_lowercase();
                            if sub_lower == "band" || matches!(sub_lower.as_str(), "reportheader" | "pageheader" | "transheader" | "groupheader" | "detail" | "childband" | "groupfooter" | "transfooter" | "reportsummary" | "pagefooter" | "watermark") {
                                if let Ok((band, next_m)) = parse_band(cursor, m, bands_close) {
                                    bands.push(band);
                                    m = next_m;
                                    continue;
                                }
                            }
                        }
                        m += 1;
                    }
                    k = bands_close + 1;
                    continue;
                }
            } else if ident_lower == "band" || matches!(ident_lower.as_str(), "reportheader" | "pageheader" | "transheader" | "groupheader" | "detail" | "childband" | "groupfooter" | "transfooter" | "reportsummary" | "pagefooter" | "watermark") {
                if let Ok((band, next_k)) = parse_band(cursor, k, close_idx) {
                    bands.push(band);
                    k = next_k;
                    continue;
                }
            }
        }
        k += 1;
    }

    Ok((
        ReportOutlineLayout {
            name,
            layout_type,
            start,
            end: close,
            open,
            close,
            bands_open,
            bands_close: bands_close_pos,
            bands,
        },
        close_idx + 1,
    ))
}

fn parse_band(cursor: &OutlineCursor, start_idx: usize, _stop_idx: usize) -> Result<(ReportOutlineBand, usize), String> {
    let start = cursor.start(start_idx);
    let raw_ident = cursor.ident(start_idx).unwrap_or_else(|| "Detail".to_string());
    let mut i = start_idx + 1;
    let mut band_type = raw_ident.clone();
    let mut name = String::new();
    let mut props = Vec::new();

    if cursor.is(i, &TokenKind::OpenParen) {
        let paren_close = cursor.matching(i)?;
        i += 1;
        if raw_ident.eq_ignore_ascii_case("band") {
            if let Some(bt) = cursor.ident(i) {
                band_type = bt;
                i += 1;
            }
            if cursor.is(i, &TokenKind::Semicolon) || cursor.is(i, &TokenKind::Comma) {
                i += 1;
                if let Some(n) = cursor.ident(i) {
                    if !cursor.is(i + 1, &TokenKind::Colon) && !cursor.is(i + 1, &TokenKind::Assign) {
                        name = n;
                        i += 1;
                        if cursor.is(i, &TokenKind::Semicolon) || cursor.is(i, &TokenKind::Comma) {
                            i += 1;
                        }
                    }
                }
            }
        } else if let Some(n) = cursor.ident(i) {
            if !cursor.is(i + 1, &TokenKind::Colon) && !cursor.is(i + 1, &TokenKind::Assign) {
                name = n;
                i += 1;
                if cursor.is(i, &TokenKind::Semicolon) || cursor.is(i, &TokenKind::Comma) {
                    i += 1;
                }
            }
        }

        // Parse any inline properties inside (...) such as height: "25mm", dataItem: "Series"
        while i < paren_close {
            if let Some(pk) = cursor.ident(i) {
                if cursor.is(i + 1, &TokenKind::Colon) || cursor.is(i + 1, &TokenKind::Assign) {
                    let prop_start = cursor.start(i);
                    let val_start = cursor.start(i + 2);
                    let mut vp = i + 2;
                    while vp < paren_close && !cursor.is(vp, &TokenKind::Comma) && !cursor.is(vp, &TokenKind::Semicolon) {
                        if matches!(cursor.kind(vp), TokenKind::OpenParen | TokenKind::OpenBracket | TokenKind::OpenBrace) {
                            if let Ok(mc) = cursor.matching(vp) {
                                vp = mc + 1;
                                continue;
                            }
                        }
                        vp += 1;
                    }
                    let val_end = cursor.start(vp);
                    let prop_end = cursor.end(vp.saturating_sub(1));
                    let val_str = strip_outer_quotes(&cursor.src[val_start..val_end.max(val_start)]);
                    props.push(ReportOutlineProp {
                        name: pk,
                        value: val_str,
                        start: prop_start,
                        end: prop_end,
                    });
                    i = if vp < paren_close { vp + 1 } else { paren_close };
                    continue;
                }
            }
            i += 1;
        }

        i = paren_close + 1;
    }

    if !cursor.is(i, &TokenKind::OpenBrace) {
        if name.is_empty() {
            if let Some(di) = props.iter().find(|p| p.name.eq_ignore_ascii_case("dataItem") || p.name.eq_ignore_ascii_case("data_item")) {
                name = format!("{}_{}", band_type, di.value);
            } else {
                name = band_type.clone();
            }
        }
        return Ok((
            ReportOutlineBand {
                band_type,
                name,
                start,
                end: cursor.end(i),
                open: start,
                close: cursor.end(i),
                props,
                controls: Vec::new(),
            },
            i + 1,
        ));
    }

    let open = cursor.start(i);
    let close_idx = cursor.matching(i)?;
    let close = cursor.end(close_idx);

    let mut controls = Vec::new();
    let mut k = i + 1;
    while k < close_idx {
        if let Some(kw) = cursor.ident(k) {
            let kw_lower = kw.to_ascii_lowercase();
            if matches!(kw_lower.as_str(), "textbox" | "label" | "image" | "barcode" | "line" | "box" | "shape" | "tablix" | "control") {
                let (ctrl, next_k) = parse_control(cursor, k, close_idx)?;
                controls.push(ctrl);
                k = next_k;
                continue;
            } else if cursor.is(k + 1, &TokenKind::Assign) || cursor.is(k + 1, &TokenKind::Colon) {
                let (p, next_k) = cursor.prop(k, close_idx)?;
                props.push(p);
                k = next_k;
                continue;
            }
        }
        k += 1;
    }

    if name.is_empty() {
        if let Some(explicit_name) = props.iter().find(|p| p.name.eq_ignore_ascii_case("name")) {
            name = explicit_name.value.clone();
        } else if let Some(di) = props.iter().find(|p| p.name.eq_ignore_ascii_case("dataItem") || p.name.eq_ignore_ascii_case("data_item")) {
            name = format!("{}_{}", band_type, di.value);
        } else {
            name = band_type.clone();
        }
    }

    Ok((
        ReportOutlineBand {
            band_type,
            name,
            start,
            end: close,
            open,
            close,
            props,
            controls,
        },
        close_idx + 1,
    ))
}

fn parse_control(cursor: &OutlineCursor, start_idx: usize, _stop_idx: usize) -> Result<(ReportOutlineControl, usize), String> {
    let start = cursor.start(start_idx);
    let control_type = cursor.ident(start_idx).unwrap_or_else(|| "textbox".to_string());
    let mut i = start_idx + 1;
    let mut name = control_type.clone();

    if cursor.is(i, &TokenKind::OpenParen) {
        let paren_close = cursor.matching(i)?;
        i += 1;
        if let Some(n) = cursor.ident(i) {
            name = n;
        }
        i = paren_close + 1;
    }

    if !cursor.is(i, &TokenKind::OpenBrace) {
        let end = if cursor.is(i, &TokenKind::Semicolon) {
            cursor.end(i)
        } else {
            cursor.end(i.saturating_sub(1))
        };
        return Ok((
            ReportOutlineControl {
                control_type,
                name,
                start,
                end,
                open: start,
                close: end,
                props: Vec::new(),
            },
            if cursor.is(i, &TokenKind::Semicolon) { i + 1 } else { i },
        ));
    }

    let open = cursor.start(i);
    let close_idx = cursor.matching(i)?;
    let close = cursor.end(close_idx);

    let props = cursor.collect_props(i + 1, close_idx)?;

    let mut next_idx = close_idx + 1;
    if cursor.is(next_idx, &TokenKind::Semicolon) {
        next_idx += 1;
    }

    Ok((
        ReportOutlineControl {
            control_type,
            name,
            start,
            end: close,
            open,
            close,
            props,
        },
        next_idx,
    ))
}

fn find_dataitem_recursive<'a>(items: &'a [ReportOutlineDataItem], name: &str) -> Option<&'a ReportOutlineDataItem> {
    for item in items {
        if item.name.eq_ignore_ascii_case(name) {
            return Some(item);
        }
        if let Some(found) = find_dataitem_recursive(&item.items, name) {
            return Some(found);
        }
    }
    None
}

fn find_band<'a>(bands: &'a [ReportOutlineBand], target: &str) -> Option<&'a ReportOutlineBand> {
    bands
        .iter()
        .find(|b| b.name.eq_ignore_ascii_case(target))
        .or_else(|| bands.iter().find(|b| b.band_type.eq_ignore_ascii_case(target)))
}

fn flush_report_batch(
    current_source: &mut String,
    pending: &mut Vec<SpliceEdit>,
    cur_outline: &mut Option<ReportOutline>,
) -> Result<(), String> {
    if !pending.is_empty() {
        *current_source = apply_non_overlapping_splices(current_source, std::mem::take(pending))?;
        *cur_outline = None;
    }
    Ok(())
}

fn find_target_report<'a>(outline: &'a ReportOutline, report_name: &str) -> Result<&'a ReportOutlineReport, String> {
    outline
        .reports
        .iter()
        .find(|r| r.name.eq_ignore_ascii_case(report_name))
        .or_else(|| outline.reports.first())
        .ok_or_else(|| format!("report '{}' not found in source", report_name))
}

fn plan_report_batch_splices(
    report: &ReportOutlineReport,
    op: &ReportEditOp,
) -> Option<(Vec<SpliceEdit>, Option<String>)> {
    match op {
        ReportEditOp::SetReportProperty { name, value } => {
            let formatted = format_prop_value(name, value);
            let sp = if let Some(existing) = report.props.iter().find(|p| p.name.eq_ignore_ascii_case(name)) {
                SpliceEdit::new(existing.start, existing.end, format!("{}: {};", name, formatted))
            } else {
                let insert_pos = report.open + 1;
                SpliceEdit::new(insert_pos, insert_pos, format!("\n    {}: {};", name, formatted))
            };
            Some((vec![sp], Some(format!("prop:{}", name))))
        }
        ReportEditOp::RemoveParameter { name } => {
            let splices = report
                .parameters
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(name))
                .map(|p| vec![SpliceEdit::new(p.start, p.end, "")])
                .unwrap_or_default();
            Some((splices, None))
        }
        ReportEditOp::RemoveDataItem { name } => {
            let splices = find_dataitem_recursive(&report.dataset, name)
                .map(|item| vec![SpliceEdit::new(item.start, item.end, "")])
                .unwrap_or_default();
            Some((splices, None))
        }
        ReportEditOp::SetDataItemProperty { data_item, prop, value } => {
            let mut splices = Vec::new();
            let mut sel = None;
            if let Some(item) = find_dataitem_recursive(&report.dataset, data_item) {
                let formatted = format_prop_value(prop, value);
                if let Some(existing) = item.props.iter().find(|p| p.name.eq_ignore_ascii_case(prop)) {
                    splices.push(SpliceEdit::new(existing.start, existing.end, format!("{}: {};", prop, formatted)));
                } else {
                    splices.push(SpliceEdit::new(item.open + 1, item.open + 1, format!("\n            {}: {};", prop, formatted)));
                }
                sel = Some(format!("dataitem:{}/prop:{}", data_item, prop));
            }
            Some((splices, sel))
        }
        ReportEditOp::RemoveColumn { data_item, name } => {
            let mut splices = Vec::new();
            if let Some(item) = find_dataitem_recursive(&report.dataset, data_item) {
                if let Some(col) = item.columns.iter().find(|c| c.name.eq_ignore_ascii_case(name)) {
                    splices.push(SpliceEdit::new(col.start, col.end, ""));
                }
            }
            Some((splices, None))
        }
        ReportEditOp::RemoveBand { layout, name } => {
            let mut splices = Vec::new();
            if let Some(lay) = report
                .layouts
                .iter()
                .find(|l| l.name.eq_ignore_ascii_case(layout))
                .or_else(|| report.layouts.first())
            {
                if let Some(band) = find_band(&lay.bands, name) {
                    splices.push(SpliceEdit::new(band.start, band.end, ""));
                }
            }
            Some((splices, None))
        }
        ReportEditOp::SetBandProperty { layout, band, prop, value } => {
            let mut splices = Vec::new();
            let mut sel = None;
            if let Some(lay) = report
                .layouts
                .iter()
                .find(|l| l.name.eq_ignore_ascii_case(layout))
                .or_else(|| report.layouts.first())
            {
                if let Some(b) = find_band(&lay.bands, band) {
                    let formatted = format_prop_value(prop, value);
                    if let Some(existing) = b.props.iter().find(|p| p.name.eq_ignore_ascii_case(prop)) {
                        let repl = if existing.end <= b.open {
                            format!("{}: {}", prop, formatted)
                        } else {
                            format!("{}: {};", prop, formatted)
                        };
                        splices.push(SpliceEdit::new(existing.start, existing.end, repl));
                    } else {
                        splices.push(SpliceEdit::new(b.open + 1, b.open + 1, format!("\n                    {}: {};", prop, formatted)));
                    }
                    sel = Some(format!("band:{}/prop:{}", band, prop));
                }
            }
            Some((splices, sel))
        }
        ReportEditOp::ClearBandControls { layout, band } => {
            let mut splices = Vec::new();
            if let Some(lay) = report
                .layouts
                .iter()
                .find(|l| l.name.eq_ignore_ascii_case(layout))
                .or_else(|| report.layouts.first())
            {
                if let Some(b) = find_band(&lay.bands, band) {
                    for c in &b.controls {
                        splices.push(SpliceEdit::new(c.start, c.end, ""));
                    }
                }
            }
            Some((splices, None))
        }
        ReportEditOp::RemoveControl { layout, band, name } => {
            let mut splices = Vec::new();
            if let Some(lay) = report
                .layouts
                .iter()
                .find(|l| l.name.eq_ignore_ascii_case(layout))
                .or_else(|| report.layouts.first())
            {
                if let Some(b) = find_band(&lay.bands, band) {
                    if let Some(c) = b.controls.iter().find(|c| c.name.eq_ignore_ascii_case(name)) {
                        splices.push(SpliceEdit::new(c.start, c.end, ""));
                    }
                }
            }
            Some((splices, None))
        }
        ReportEditOp::SetControlProperty { layout, band, control, prop, value } => {
            let mut splices = Vec::new();
            let mut sel = None;
            if let Some(lay) = report
                .layouts
                .iter()
                .find(|l| l.name.eq_ignore_ascii_case(layout))
                .or_else(|| report.layouts.first())
            {
                if let Some(b) = find_band(&lay.bands, band) {
                    if let Some(c) = b.controls.iter().find(|c| c.name.eq_ignore_ascii_case(control)) {
                        let formatted = format_prop_value(prop, value);
                        if let Some(existing) = c.props.iter().find(|p| p.name.eq_ignore_ascii_case(prop)) {
                            splices.push(SpliceEdit::new(existing.start, existing.end, format!("{}: {};", prop, formatted)));
                        } else {
                            splices.push(SpliceEdit::new(c.open + 1, c.open + 1, format!("\n                        {}: {};", prop, formatted)));
                        }
                        sel = Some(format!("control:{}/prop:{}", control, prop));
                    }
                }
            }
            Some((splices, sel))
        }
        _ => None,
    }
}

/// Applies report designer operations to source text while preserving unchanged sections.
/// Non-overlapping property/remove edits are batched on one outline pass in reverse byte order.
pub fn apply_report_edits(
    source: &str,
    report_name: &str,
    ops: &[ReportEditOp],
) -> Result<ReportEditResult, String> {
    let mut current_source = source.to_string();
    let mut selected = None;
    let mut cur_outline: Option<ReportOutline> = Some(parse_report_outline(&current_source)?);
    let mut pending_splices: Vec<SpliceEdit> = Vec::new();
    let edited_report = match cur_outline.as_ref() {
        Some(o) => find_target_report(o, report_name)?.name.clone(),
        None => report_name.to_string(),
    };
    for op in ops {
        validate_report_op(op)?;
    }

    for op in ops {
        let outline_ref = match cur_outline.as_ref() {
            Some(o) => o,
            None => cur_outline.insert(parse_report_outline(&current_source)?),
        };
        let report = find_target_report(outline_ref, report_name)?;

        if let Some((batch_splices, sel)) = plan_report_batch_splices(report, op) {
            if let Some(s) = sel {
                selected = Some(s);
            }
            let collides = batch_splices
                .iter()
                .any(|sp| pending_splices.iter().any(|p| p.overlaps(sp)));
            if collides {
                flush_report_batch(&mut current_source, &mut pending_splices, &mut cur_outline)?;
                let fresh_out = parse_report_outline(&current_source)?;
                let fresh_rep = find_target_report(&fresh_out, report_name)?;
                if let Some((fresh_splices, _)) = plan_report_batch_splices(fresh_rep, op) {
                    pending_splices.extend(fresh_splices);
                }
                cur_outline = Some(fresh_out);
            } else {
                pending_splices.extend(batch_splices);
            }
            continue;
        }

        flush_report_batch(&mut current_source, &mut pending_splices, &mut cur_outline)?;
        let outline = parse_report_outline(&current_source)?;
        let report = find_target_report(&outline, report_name)?;

        match op {
            ReportEditOp::AddParameter {
                name,
                data_type,
                caption,
                default_value,
                required,
            } => {
                let cap = caption.as_deref().unwrap_or(name);
                let req_val = required.unwrap_or(false);
                let mut meta_parts = vec![format!("caption: \"{}\"", escape_bos_string(cap))];
                if let Some(def) = default_value {
                    if !def.trim().is_empty() {
                        meta_parts.push(format!("default: {}", format_prop_value("default", def)));
                    }
                }
                meta_parts.push(format!("required: {}", req_val));
                let param_line = format!("        {}: {} [{}];\n", name, data_type, meta_parts.join(", "));

                if let Some(last_param) = report.parameters.last() {
                    current_source.insert_str(last_param.end, &format!("\n{}", param_line.trim_end()));
                } else {
                    let insert_pos = report.props.last().map(|p| p.end).unwrap_or(report.open + 1);
                    let block = format!("\n\n    parameters {{\n{}    }}", param_line);
                    current_source.insert_str(insert_pos, &block);
                }
                selected = Some(format!("param:{}", name));
            }
            ReportEditOp::AddDataItem {
                parent_item,
                name,
                source,
                props,
            } => {
                let mut props_str = String::new();
                for (k, v) in props {
                    props_str.push_str(&format!("            {}: {};\n", k, format_prop_value(k, v)));
                }

                if let Some(parent_name) = parent_item.as_deref().filter(|s| !s.is_empty()) {
                    if let Some(parent) = find_dataitem_recursive(&report.dataset, parent_name) {
                        let insert_pos = parent
                            .items
                            .last()
                            .map(|i| i.end)
                            .or_else(|| parent.columns.last().map(|c| c.end))
                            .unwrap_or(parent.open + 1);
                        let snippet = format!(
                            "\n            dataitem {} from table {} {{\n{}            }}",
                            name, source, props_str
                        );
                        current_source.insert_str(insert_pos, &snippet);
                        selected = Some(format!("dataitem:{}", name));
                        cur_outline = None;
                        continue;
                    }
                }

                if let Some(last_item) = report.dataset.last() {
                    let snippet = format!(
                        "\n        dataitem {} from table {} {{\n{}        }}",
                        name, source, props_str
                    );
                    current_source.insert_str(last_item.end, &snippet);
                } else {
                    let insert_pos = report.props.last().map(|p| p.end).unwrap_or(report.open + 1);
                    let snippet = format!(
                        "\n    dataset {{\n        dataitem {} from table {} {{\n{}        }}\n    }}\n",
                        name, source, props_str
                    );
                    current_source.insert_str(insert_pos, &snippet);
                }
                selected = Some(format!("dataitem:{}", name));
            }
            ReportEditOp::AddColumn {
                data_item,
                name,
                expr,
                props,
            } => {
                if let Some(item) = find_dataitem_recursive(&report.dataset, data_item) {
                    let insert_pos = if let Some(last_col) = item.columns.last() {
                        last_col.end
                    } else if let Some(last_prop) = item.props.last() {
                        last_prop.end
                    } else {
                        item.open + 1
                    };

                    let mut props_str = String::new();
                    if !props.is_empty() {
                        props_str.push_str(" { ");
                        for (k, v) in props {
                            props_str.push_str(&format!("{}: {}; ", k, format_prop_value(k, v)));
                        }
                        props_str.push('}');
                    } else {
                        props_str.push(';');
                    }

                    let snippet = format!("\n            column({}; {}){}", name, expr, props_str);
                    current_source.insert_str(insert_pos, &snippet);
                    selected = Some(format!("column:{}", name));
                }
            }
            ReportEditOp::AddBand {
                layout,
                band_type,
                name,
                height,
                data_item,
            } => {
                if let Some(lay) = report
                    .layouts
                    .iter()
                    .find(|l| l.name.eq_ignore_ascii_case(layout))
                    .or_else(|| report.layouts.first())
                {
                    fn get_band_rank(b_type: &str) -> u32 {
                        match b_type.to_ascii_lowercase().as_str() {
                            "reportheader" => 10,
                            "pageheader" => 20,
                            "transheader" => 30,
                            "groupheader" => 40,
                            "detail" => 50,
                            "groupfooter" => 60,
                            "transfooter" => 70,
                            "reportsummary" => 80,
                            "pagefooter" => 90,
                            _ => 55,
                        }
                    }

                    let target_rank = get_band_rank(band_type);
                    let mut target_insert_pos = None;

                    for existing_band in &lay.bands {
                        if get_band_rank(&existing_band.band_type) > target_rank {
                            target_insert_pos = Some(existing_band.start);
                            break;
                        }
                    }

                    let insert_pos = target_insert_pos.unwrap_or_else(|| {
                        if let Some(last_band) = lay.bands.last() {
                            last_band.end
                        } else if let Some(bo) = lay.bands_open {
                            bo + 1
                        } else {
                            lay.open + 1
                        }
                    });

                    let h_mm = height.unwrap_or(10.0);
                    let band_lower = band_type.to_ascii_lowercase();
                    let kw = match band_lower.as_str() {
                        "pageheader" => "pageHeader",
                        "pagefooter" => "pageFooter",
                        "reportheader" => "reportHeader",
                        "reportsummary" => "reportSummary",
                        "transheader" => "transHeader",
                        "transfooter" => "transFooter",
                        "groupheader" => "groupHeader",
                        "groupfooter" => "groupFooter",
                        "detail" => "detail",
                        _ => band_type,
                    };
                    let snippet = if let Some(di) = data_item.as_deref().filter(|s| !s.is_empty()) {
                        format!(
                            "\n                {}(dataItem: \"{}\", height: \"{}mm\") {{\n                }}\n",
                            kw, di, h_mm
                        )
                    } else if !name.is_empty() && !name.eq_ignore_ascii_case(band_type) {
                        format!(
                            "\n                band({}; {}) {{\n                    height: \"{}mm\";\n                }}\n",
                            kw, name, h_mm
                        )
                    } else {
                        format!(
                            "\n                {}(height: \"{}mm\") {{\n                }}\n",
                            kw, h_mm
                        )
                    };
                    current_source.insert_str(insert_pos, &snippet);
                    selected = Some(format!("band:{}", name));
                }
            }
            ReportEditOp::AddLayout {
                name,
                layout_type,
                caption,
            } => {
                let lt = layout_type.as_deref().unwrap_or("BosLayout");
                let default_cap = format!("{} Layout", name);
                let cap = escape_bos_string(caption.as_deref().unwrap_or(&default_cap));
                let snippet = format!(
                    "\n    rendering {{\n        layout({}) {{\n            type: {};\n            caption: \"{}\";\n            bands {{\n                pageHeader(height: \"25mm\") {{}}\n                detail(height: \"10mm\") {{}}\n                pageFooter(height: \"12mm\") {{}}\n            }}\n        }}\n    }}\n",
                    name, lt, cap
                );
                let insert_pos = report.close.saturating_sub(1);
                current_source.insert_str(insert_pos, &snippet);
                selected = Some(format!("layout:{}", name));
            }
            ReportEditOp::AddControl {
                layout,
                band,
                control_type,
                name,
                props,
            } => {
                if let Some(lay) = report
                    .layouts
                    .iter()
                    .find(|l| l.name.eq_ignore_ascii_case(layout))
                    .or_else(|| report.layouts.first())
                {
                    if let Some(b) = find_band(&lay.bands, band) {
                        let insert_pos = if let Some(last_c) = b.controls.last() {
                            last_c.end
                        } else {
                            b.open + 1
                        };

                        let mut props_str = String::new();
                        for (k, v) in props {
                            props_str.push_str(&format!(
                                "                        {}: {};\n",
                                k,
                                format_prop_value(k, v)
                            ));
                        }

                        let snippet = format!(
                            "\n                    {}({}) {{\n{}                    }}",
                            control_type, name, props_str
                        );
                        current_source.insert_str(insert_pos, &snippet);
                        selected = Some(format!("control:{}", name));
                    }
                }
            }
            _ => {}
        }
        cur_outline = None;
    }

    flush_report_batch(&mut current_source, &mut pending_splices, &mut cur_outline)?;
    validate_bos_source(&current_source)?;
    check_objects_unchanged(source, &current_source, &edited_report, REPORT_KINDS)?;

    let outline = parse_report_outline(&current_source)?;
    Ok(ReportEditResult {
        source: current_source,
        outline,
        selected,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_REPORT: &str = r#"
report "SalesInvoice" {
    caption: "Sales Invoice";
    usageCategory: ReportsAndAnalysis;

    dataset {
        dataitem(Header; SalesHeader) {
            column(InvoiceNo; no);
            column(CustomerName; sell_to_customer_name);

            dataitem(Line; SalesLine) {
                column(LineNo; line_no);
                column(Amount; amount);
            }
        }
    }

    rendering {
        layout(Main; pdf) {
            band(PageHeader; PH) {
                label(Title) {
                    caption: "INVOICE";
                }
            }
            band(Detail; Lines) {
                textbox(TxtAmount) {
                    sourceExpr: "amount";
                }
            }
        }
    }
}
"#;

    const CORE_STYLE_REPORT: &str = r#"
report NumberSeriesStatusReport for NoSeries {
    caption: "Number Series Status & Sequence Health";
    usageCategory: Administration;
    defaultLayout: "NumberSeriesPDF";
    processingOnly: false;

    parameters {
        showLines: Boolean [caption: "Show Number Series Lines", default: true, required: false];
    }

    dataset {
        datasource CompanyInfo from table Company {
            column(company_name; name) {}
        }

        dataitem Series from table NoSeries {
            sorting: code asc;
            requestFilterFields: code, seriesType, manualNos;
            column(code; code) { includeCaption: true; }
            column(description; description) { includeCaption: true; }

            dataitem Lines from table NoSeriesLine {
                link: seriesCode = field(Series.code);
                column(line_no; lineNo) {}
                column(starting_no; startingNo) { includeCaption: true; }
            }
        }
    }

    rendering {
        layout(NumberSeriesPDF) {
            type: BosLayout;
            caption: "Number Series Status (PDF)";
            bands {
                pageHeader(height: "25mm") {}
                detail(dataItem: "Series", height: "8mm") {}
                detail(dataItem: "Lines", height: "6mm") {}
                pageFooter(height: "12mm") {}
            }
        }
    }
}
"#;

    #[test]
    fn test_parse_report_outline() {
        let outline = parse_report_outline(SAMPLE_REPORT).expect("outline parse");
        assert_eq!(outline.reports.len(), 1);
        let r = &outline.reports[0];
        assert_eq!(r.name, "SalesInvoice");
        assert_eq!(r.props.len(), 2);
        assert_eq!(r.dataset.len(), 1);
        assert_eq!(r.dataset[0].name, "Header");
        assert_eq!(r.dataset[0].columns.len(), 2);
        assert_eq!(r.dataset[0].items.len(), 1);
        assert_eq!(r.dataset[0].items[0].name, "Line");
        assert_eq!(r.layouts.len(), 1);
        assert_eq!(r.layouts[0].bands.len(), 2);
        assert_eq!(r.layouts[0].bands[0].controls.len(), 1);
    }

    #[test]
    fn test_parse_and_edit_core_style_report() {
        let outline = parse_report_outline(CORE_STYLE_REPORT).expect("core outline parse");
        assert_eq!(outline.reports.len(), 1);
        let r = &outline.reports[0];
        assert_eq!(r.name, "NumberSeriesStatusReport");
        assert_eq!(r.source_table.as_deref(), Some("NoSeries"));
        assert_eq!(r.parameters.len(), 1);
        assert_eq!(r.parameters[0].name, "showLines");
        assert_eq!(r.dataset.len(), 2); // CompanyInfo (datasource) + Series (dataitem)
        assert_eq!(r.dataset[1].name, "Series");
        assert_eq!(r.dataset[1].items.len(), 1);
        assert_eq!(r.dataset[1].items[0].name, "Lines");
        assert_eq!(r.layouts[0].bands.len(), 4);
        assert_eq!(r.layouts[0].bands[1].name, "detail_Series");
        assert_eq!(r.layouts[0].bands[2].name, "detail_Lines");

        let ops = vec![
            ReportEditOp::AddControl {
                layout: "NumberSeriesPDF".to_string(),
                band: "pageHeader".to_string(),
                control_type: "label".to_string(),
                name: "LblTitle".to_string(),
                props: vec![
                    ("x".to_string(), "10mm".to_string()),
                    ("y".to_string(), "3mm".to_string()),
                    ("width".to_string(), "80mm".to_string()),
                    ("height".to_string(), "6mm".to_string()),
                    ("caption".to_string(), "Number Series Report".to_string()),
                ],
            },
            ReportEditOp::SetBandProperty {
                layout: "NumberSeriesPDF".to_string(),
                band: "pageHeader".to_string(),
                prop: "height".to_string(),
                value: "30mm".to_string(),
            },
            ReportEditOp::AddColumn {
                data_item: "Lines".to_string(),
                name: "ending_no".to_string(),
                expr: "endingNo".to_string(),
                props: vec![("includeCaption".to_string(), "true".to_string())],
            },
        ];

        let res = apply_report_edits(CORE_STYLE_REPORT, "NumberSeriesStatusReport", &ops).expect("apply core edits");
        assert!(res.source.contains("label(LblTitle)"));
        assert!(res.source.contains("height: \"30mm\""));
        assert!(res.source.contains("column(ending_no; endingNo)"));
    }

    #[test]
    fn test_apply_report_edits() {
        let ops = vec![
            ReportEditOp::SetReportProperty {
                name: "defaultLayout".to_string(),
                value: "Main".to_string(),
            },
            ReportEditOp::AddColumn {
                data_item: "Header".to_string(),
                name: "PostingDate".to_string(),
                expr: "posting_date".to_string(),
                props: Vec::new(),
            },
        ];

        let res = apply_report_edits(SAMPLE_REPORT, "SalesInvoice", &ops).expect("apply edits");
        assert!(res.source.contains("defaultLayout: Main;"));
        assert!(res.source.contains("column(PostingDate; posting_date)"));
    }

    #[test]
    fn test_batch_non_overlapping_report_edits() {
        let ops = vec![
            ReportEditOp::SetReportProperty {
                name: "caption".to_string(),
                value: "Updated Invoice".to_string(),
            },
            ReportEditOp::SetBandProperty {
                layout: "Main".to_string(),
                band: "PageHeader".to_string(),
                prop: "height".to_string(),
                value: "28mm".to_string(),
            },
            ReportEditOp::SetControlProperty {
                layout: "Main".to_string(),
                band: "PageHeader".to_string(),
                control: "Title".to_string(),
                prop: "caption".to_string(),
                value: "INVOICE V2".to_string(),
            },
            ReportEditOp::RemoveColumn {
                data_item: "Header".to_string(),
                name: "CustomerName".to_string(),
            },
        ];
        let res = apply_report_edits(SAMPLE_REPORT, "SalesInvoice", &ops).expect("batch report edits");
        assert!(res.source.contains("caption: \"Updated Invoice\";"), "{}", res.source);
        assert!(res.source.contains("height: \"28mm\";"), "{}", res.source);
        assert!(res.source.contains("caption: \"INVOICE V2\";"), "{}", res.source);
        assert!(!res.source.contains("CustomerName"), "{}", res.source);
    }
}

