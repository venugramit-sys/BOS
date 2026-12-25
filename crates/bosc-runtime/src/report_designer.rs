//! HTTP routes and designer backend for Report meta-objects (Studio WYSIWYG editor).
//!
//! Provides:
//! - `POST /api/v1/reports/parse` (source -> outline, lowered report, diagnostics)
//! - `POST /api/v1/reports/edit` (span-preserving edits, keeping comments and formatting)
//! - `GET  /api/v1/reports/property-schema` (vocabulary of report properties, bands, controls)

use axum::{
    Json, Router,
    extract::Extension,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use bosc_analyzer::page_resolver::ModelCatalog;
use bosc_analyzer::report_resolver::ReportResolver;
use bosc_designer::report_source::{apply_report_edits, parse_report_outline, ReportEditOp};
use bosc_analyzer::SemanticAnalyzer;
use bosc_syntax::{Lexer, Parser};
use serde::Deserialize;
use std::sync::Arc;

use crate::capability::{Capability, mount};
use crate::server::{AppError, extract_context};
use crate::BosEngine;

const DESIGNER_ROLES: &[&str] = &["SUPER", "Admin", "Global Admin", "Developer", "ReportDesigner", "PageDesigner"];

pub(crate) fn designer_routes() -> Router {
    Router::new()
        .route("/api/v1/reports/parse", mount(Capability::DesignPage, post(parse_handler)))
        .route("/api/v1/reports/edit", mount(Capability::DesignPage, post(edit_handler)))
        .route("/api/v1/reports/property-schema", mount(Capability::DesignPage, get(property_schema_handler)))
}

fn public_designer_message(message: impl AsRef<str>) -> String {
    let message = message.as_ref();
    let lower = message.to_ascii_lowercase();
    let driver = lower.contains("sqlx") || lower.contains("postgres");
    let path = message.contains(":\\")
        || message.contains("\\\\")
        || message.contains(":/")
        || message.contains("/home/")
        || message.contains("/usr/")
        || message.contains("/var/")
        || lower.contains(".rs:")
        || lower.contains("target/debug")
        || lower.contains("target\\debug");
    if driver || path {
        tracing::warn!(target: "bos::report_designer", "hidden designer error: {message}");
        "The request could not be completed.".to_string()
    } else {
        message.to_string()
    }
}

fn bad_request(message: impl Into<String>) -> Response {
    AppError::new(StatusCode::BAD_REQUEST, public_designer_message(message.into()))
        .with_code("INVALID_REPORT_SOURCE")
        .into_response()
}

#[allow(clippy::result_large_err)]
fn require_designer(headers: &HeaderMap) -> Result<(), Response> {
    let ctx = extract_context(headers)?;
    if ctx.roles.iter().any(|r| DESIGNER_ROLES.iter().any(|d| d.eq_ignore_ascii_case(r))) {
        Ok(())
    } else {
        Err(AppError::new(StatusCode::FORBIDDEN, "the report designer requires a developer or designer role")
            .with_code("FORBIDDEN")
            .into_response())
    }
}

#[derive(Debug, Deserialize)]
struct ParseRequest {
    source: String,
    #[serde(default)]
    package_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct EditRequest {
    source: String,
    report: String,
    ops: Vec<ReportEditOp>,
    #[serde(default)]
    package_name: Option<String>,
}

async fn parse_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    headers: HeaderMap,
    Json(req): Json<ParseRequest>,
) -> Response {
    if let Err(r) = require_designer(&headers) {
        return r;
    }

    let outline = match parse_report_outline(&req.source) {
        Ok(o) => o,
        Err(e) => return bad_request(e),
    };

    let package = req.package_name.unwrap_or_else(|| "bos.app".to_string());
    let tokens_res = Lexer::new(&req.source).tokenize();
    let tokens = match tokens_res {
        Ok(t) => t,
        Err(e) => return bad_request(e.to_string()),
    };

    let mut parser = Parser::with_source(tokens, req.source.clone());
    let program = match parser.parse_program() {
        Ok(p) => p,
        Err(e) => return bad_request(e.to_string()),
    };

    let analyzer = SemanticAnalyzer::new(&package);
    let model = match analyzer.analyze_and_lower(&program) {
        Ok(m) => m,
        Err(e) => {
            return Json(serde_json::json!({
                "outline": outline,
                "report": null,
                "error": public_designer_message(e.to_string()),
            }))
            .into_response();
        }
    };

    let db_catalog = crate::page_artifacts::load_catalog(&engine.pool().await).await.ok();
    let catalog = match db_catalog.as_ref() {
        Some(snap) => ModelCatalog::new(vec![&model, &snap.model]),
        None => ModelCatalog::new(vec![&model]),
    };
    let resolver = ReportResolver::new(&catalog, &package);

    let first_report = model.reports.first();
    let resolved = first_report.map(|rep| {
        let matching_exts: Vec<_> = model
            .report_extensions
            .iter()
            .filter(|ext| ext.target_report.eq_ignore_ascii_case(&rep.name))
            .cloned()
            .collect();
        resolver.resolve_and_compile(rep, &matching_exts)
    });

    Json(serde_json::json!({
        "outline": outline,
        "report": resolved.as_ref().map(|r| &r.compiled_report),
        "diagnostics": resolved.as_ref().map(|r| &r.diagnostics).unwrap_or(&vec![]),
        "modelReports": model.reports,
    }))
    .into_response()
}

async fn edit_handler(
    Extension(engine): Extension<Arc<BosEngine>>,
    headers: HeaderMap,
    Json(req): Json<EditRequest>,
) -> Response {
    if let Err(r) = require_designer(&headers) {
        return r;
    }

    let result = match apply_report_edits(&req.source, &req.report, &req.ops) {
        Ok(r) => r,
        Err(e) => return bad_request(e),
    };

    let package = req.package_name.unwrap_or_else(|| "bos.app".to_string());
    let mut resolved_report = None;

    if let Ok(tokens) = Lexer::new(&result.source).tokenize() {
        if let Ok(program) = Parser::with_source(tokens, result.source.clone()).parse_program() {
            let analyzer = SemanticAnalyzer::new(&package);
            if let Ok(model) = analyzer.analyze_and_lower(&program) {
                let db_catalog = crate::page_artifacts::load_catalog(&engine.pool().await).await.ok();
                let catalog = match db_catalog.as_ref() {
                    Some(snap) => ModelCatalog::new(vec![&model, &snap.model]),
                    None => ModelCatalog::new(vec![&model]),
                };
                let resolver = ReportResolver::new(&catalog, &package);
                if let Some(rep) = model.reports.iter().find(|r| r.name.eq_ignore_ascii_case(&req.report)) {
                    let matching_exts: Vec<_> = model
                        .report_extensions
                        .iter()
                        .filter(|ext| ext.target_report.eq_ignore_ascii_case(&rep.name))
                        .cloned()
                        .collect();
                    let out = resolver.resolve_and_compile(rep, &matching_exts);
                    resolved_report = Some(out.compiled_report);
                }
            }
        }
    }

    Json(serde_json::json!({
        "source": result.source,
        "outline": result.outline,
        "selected": result.selected,
        "report": resolved_report,
    }))
    .into_response()
}

async fn property_schema_handler() -> Response {
    Json(property_schema()).into_response()
}

pub fn property_schema() -> serde_json::Value {
    serde_json::json!({
        "reportProperties": [
            { "name": "caption", "type": "string", "description": "Display title in navigation, Request Page and document headers" },
            { "name": "usageCategory", "type": "enum", "options": ["ReportsAndAnalysis", "Documents", "Administration", "Tasks", "None"] },
            { "name": "defaultLayout", "type": "string", "description": "Identifier of the default layout to render" },
            { "name": "processingOnly", "type": "boolean", "description": "When true, runs data processing without generating a visual layout" },
            { "name": "wordMergeDataItem", "type": "string", "description": "DataItem that acts as the repeat boundary for Word .docx mail-merge" },
            { "name": "excelMergeDataItem", "type": "string", "description": "DataItem that acts as the sheet boundary for Excel .xlsx templates" },
            { "name": "previewMode", "type": "enum", "options": ["Normal", "PrintLayout"] },
        ],
        "dataItemProperties": [
            { "name": "requestFilterFields", "type": "fieldList", "description": "Comma-separated table fields shown on the Request Page for user filtering" },
            { "name": "dataItemLink", "type": "string", "description": "Join condition to parent DataItem (e.g. document_no = FIELD(no))" },
            { "name": "dataItemTableView", "type": "string", "description": "Permanent filters, sort orders, and key expressions" },
            { "name": "printOnlyIfDetail", "type": "boolean", "description": "Omit parent record if no child records are found" },
            { "name": "maxIteration", "type": "integer", "description": "Maximum records to fetch (safety limit)" },
        ],
        "bandTypes": [
            { "kind": "ReportHeader", "description": "Prints once at the very top of the report" },
            { "kind": "PageHeader", "description": "Prints at the top of every page" },
            { "kind": "TransHeader", "description": "Carry-forward / brought-forward subtotals printed at top of continued pages" },
            { "kind": "GroupHeader", "description": "Prints at the start of a logical grouping" },
            { "kind": "Detail", "description": "Repeats for each record in the DataItem" },
            { "kind": "ChildBand", "description": "Dependent detail band printed directly after parent" },
            { "kind": "GroupFooter", "description": "Prints at the end of a logical grouping with subtotals" },
            { "kind": "TransFooter", "description": "Carry-forward subtotal printed at bottom of page when continued on next page" },
            { "kind": "ReportSummary", "description": "Prints once at the very end of the report with grand totals" },
            { "kind": "PageFooter", "description": "Prints at the bottom of every page (page numbering, audit)" },
            { "kind": "Watermark", "description": "Diagonal or background text/image (e.g. 'DRAFT', 'CONFIDENTIAL')" },
        ],
        "bandProperties": [
            { "name": "height", "type": "dimension", "description": "Height in mm, cm, pt, or in" },
            { "name": "printAtBottom", "type": "boolean", "description": "Anchors footer band to the absolute physical bottom of page" },
            { "name": "keepTogether", "type": "boolean", "description": "Prevents page break inside this band" },
            { "name": "resetPageNumber", "type": "boolean", "description": "Resets page number to 1 (e.g. at document/invoice boundaries)" },
            { "name": "condition", "type": "expression", "description": "Dynamic visibility expression" },
        ],
        "controlTypes": [
            { "kind": "textbox", "description": "Dynamic expression or text with formatting" },
            { "kind": "label", "description": "Static text or column caption" },
            { "kind": "image", "description": "PNG/JPEG logo or picture (data URI, file path, or field)" },
            { "kind": "barcode", "description": "Vector barcode — Code128 or QRCode only" },
            { "kind": "line", "description": "Horizontal or vertical separator line" },
            { "kind": "tablix", "description": "Nested row_groups/sub_groups; column_groups + up to two nested sub_groups levels (max 48 leaf keys)" },
            { "kind": "box", "description": "Rectangle or colored container" },
            { "kind": "pagebreak", "description": "Force a page break after this control" },
            { "kind": "checkbox", "description": "Boolean glyph [X] / [ ] from sourceExpr" },
            { "kind": "chart", "description": "bar|line|pie via chartType; multi-series + categoryField + legend/axisLabel; Excel ChartData twin" },
            { "kind": "subreport", "description": "Nested report execute + merge (depth≤3, cycle-safe); requires reportName" },
        ],
        "unsupportedControlTypes": [
            { "kind": "tablix.column_groups.deep_nest", "reason": "column_groups deeper than two sub_groups levels unsupported (BOS3504)" }
        ],
    })
}
