//! HTTP routes of the page designer (Studio WYSIWYG editor).
//!
//! | Route | Purpose |
//! | :--- | :--- |
//! | `POST /api/v1/pages/parse` | `.bos` source → outline (node paths + byte ranges), lowered pages, diagnostics |
//! | `POST /api/v1/pages/edit` | apply designer operations to the source (span edits, comments kept) |
//! | `GET  /api/v1/pages/property-schema` | property vocabulary of the designer (from the page IR types) |
//! | `GET  /api/v1/pages/{name}/customization` | the super-user customization layer of a page |
//! | `PUT  /api/v1/pages/{name}/customization` | save (and publish) the customization layer |
//! | `POST /api/v1/pages/{name}/customization/preview` | compile the page with unsaved customization changes |
//!
//! Develop mode edits source text, which the Studio then applies through `/api/script/apply` like any
//! hand-written change. Customize mode never touches source: it stores the machine-owned extension
//! `<Page>_Customization` (package `bos.customizations`), restricted to the customization whitelist.

use axum::{
    Json, Router,
    extract::{Extension, Path},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use bosc_analyzer::page_resolver::enforce_customization_whitelist;
use bosc_designer::page_source::{self, CustomizationChanges, PageEditOp};
use bosc_analyzer::SemanticAnalyzer;
use bosc_ir::*;
use bosc_syntax::{Lexer, Parser};
use serde::Deserialize;
use std::sync::Arc;

use crate::capability::{Capability, mount};
use crate::meta_manager::RegisterMetaObjectRequest;
use crate::server::{AppError, extract_context};
use crate::BosEngine;

/// Package that owns every customization layer.
pub const CUSTOMIZATION_PACKAGE: &str = "bos.customizations";

/// Roles allowed to change pages in the designer.
const DESIGNER_ROLES: &[&str] = &["SUPER", "Admin", "Global Admin", "Developer", "PageDesigner"];

pub(crate) fn designer_routes() -> Router {
    Router::new()
        .route("/api/v1/pages/parse", mount(Capability::DesignPage, post(parse_handler)))
        .route("/api/v1/pages/edit", mount(Capability::DesignPage, post(edit_handler)))
        .route("/api/v1/pages/property-schema", mount(Capability::DesignPage, get(property_schema_handler)))
        .route("/api/v1/pages/{name}/customization", mount(Capability::DesignPage, get(get_customization_handler).put(put_customization_handler)))
        .route("/api/v1/pages/{name}/customization/preview", mount(Capability::DesignPage, post(preview_customization_handler)))
        .route("/api/v1/pages/{name}/deltas", mount(Capability::Public, get(get_deltas_handler).put(put_deltas_handler)))
}

fn bad_request(message: impl Into<String>) -> Response {
    AppError::new(StatusCode::BAD_REQUEST, message.into()).with_code("INVALID_PAGE_SOURCE").into_response()
}

#[allow(clippy::result_large_err)]
fn require_designer(headers: &HeaderMap) -> Result<(), Response> {
    let ctx = extract_context(headers)?;
    if ctx.roles.iter().any(|r| DESIGNER_ROLES.iter().any(|d| d.eq_ignore_ascii_case(r))) {
        Ok(())
    } else {
        Err(AppError::new(StatusCode::FORBIDDEN, "the page designer requires a designer role").with_code("FORBIDDEN").into_response())
    }
}

/// Lowers `source` into pages / extensions with the analyzer (open catalog: references to objects that
/// are not in the source are warnings, the node's closed catalog checks them at preview / publish).
fn lower(source: &str, package: &str) -> Result<ModelIR, String> {
    let tokens = Lexer::new(source).tokenize().map_err(|e| e.to_string())?;
    let program = Parser::with_source(tokens, source.to_string()).parse_program().map_err(|e| e.to_string())?;
    SemanticAnalyzer::new(package).analyze_and_lower(&program).map_err(|e| e.to_string())
}

async fn lower_with_catalog(engine: &BosEngine, source: &str, package: &str) -> Result<ModelIR, String> {
    let tokens = Lexer::new(source).tokenize().map_err(|e| e.to_string())?;
    let program = Parser::with_source(tokens, source.to_string()).parse_program().map_err(|e| e.to_string())?;
    let mut model = SemanticAnalyzer::new(package).analyze_and_lower(&program).map_err(|e| e.to_string())?;
    if !model.pages.is_empty() || !model.page_extensions.is_empty() {
        let pool = engine.pool().await;
        if let Ok(snapshot) = crate::page_artifacts::load_catalog(&pool).await {
            let single_file_page_diags = bosc_analyzer::check_pages_with_catalog(&program, &model, &[]);
            model.diagnostics.retain(|d| {
                !single_file_page_diags.iter().any(|pd| {
                    pd.code == d.code
                        && pd.line == d.line
                        && pd.column == d.column
                        && pd.message == d.message
                })
            });
            model.diagnostics.extend(bosc_analyzer::check_pages_with_catalog(
                &program,
                &model,
                &[&snapshot.model],
            ));
        }
    }
    Ok(model)
}

fn model_json(model: &ModelIR) -> serde_json::Value {
    serde_json::json!({
        "pages": model.pages,
        "page_extensions": model.page_extensions,
        "diagnostics": model.diagnostics,
    })
}

#[derive(Debug, Deserialize)]
struct ParseRequest {
    source: String,
    #[serde(default)]
    package_name: Option<String>,
}

async fn parse_handler(Extension(engine): Extension<Arc<BosEngine>>, Json(req): Json<ParseRequest>) -> Response {
    let outline = match page_source::outline(&req.source) {
        Ok(o) => o,
        Err(e) => return bad_request(e),
    };
    let package = req.package_name.unwrap_or_else(|| "bos.app".to_string());
    match lower_with_catalog(&engine, &req.source, &package).await {
        Ok(model) => Json(serde_json::json!({ "outline": outline, "model": model_json(&model) })).into_response(),
        Err(e) => Json(serde_json::json!({ "outline": outline, "model": null, "error": e })).into_response(),
    }
}

#[derive(Debug, Deserialize)]
struct EditRequest {
    source: String,
    page: String,
    ops: Vec<PageEditOp>,
    #[serde(default)]
    package_name: Option<String>,
}

async fn edit_handler(Extension(engine): Extension<Arc<BosEngine>>, headers: HeaderMap, Json(req): Json<EditRequest>) -> Response {
    if let Err(r) = require_designer(&headers) {
        return r;
    }
    let result = match page_source::apply_edits(&req.source, &req.page, &req.ops) {
        Ok(r) => r,
        Err(e) => return bad_request(e),
    };
    let package = req.package_name.unwrap_or_else(|| "bos.app".to_string());
    let model = lower_with_catalog(&engine, &result.source, &package).await;
    Json(serde_json::json!({
        "source": result.source,
        "outline": result.outline,
        "selected": result.selected,
        "model": model.as_ref().ok().map(model_json),
        "error": model.err(),
    }))
    .into_response()
}

async fn property_schema_handler() -> Response {
    Json(property_schema()).into_response()
}

/// Designer property vocabulary, generated from the page IR types so it never drifts from the compiler.
pub fn property_schema() -> serde_json::Value {
    use PageControlKind as K;
    let kinds = [
        K::Area, K::Group, K::Grid, K::Fixed, K::Repeater, K::Part, K::SystemPart, K::Field, K::Label, K::Image, K::Spacer,
        K::Divider, K::CueGroup, K::Cue, K::Headline, K::UserControl, K::Tabs, K::Tab, K::Flex, K::Split, K::Card,
        K::WizardStep, K::Container, K::Section, K::Header, K::Footer, K::Nav, K::Aside, K::Article, K::Action,
    ];
    let page_types: Vec<serde_json::Value> = PageType::ALL
        .iter()
        .map(|t| {
            serde_json::json!({
                "name": t.as_str(),
                "allows": kinds.iter().filter(|k| t.allows((*k).clone())).map(|k| k.as_str()).collect::<Vec<_>>(),
            })
        })
        .collect();
    let names = |v: Vec<&'static str>| serde_json::json!(v);
    serde_json::json!({
        "page_types": page_types,
        "control_kinds": kinds.iter().map(|k| k.as_str()).collect::<Vec<_>>(),
        "field_controls": FieldControl::ALL.iter().map(|c| serde_json::to_value(c).unwrap_or_default()).collect::<Vec<_>>(),
        "color_tokens": ColorToken::ALL.iter().map(|t| t.as_str()).collect::<Vec<_>>(),
        "radius": names(Radius::names()),
        "shadow": names(Shadow::names()),
        "density": names(Density::names()),
        "emphasis": names(Emphasis::names()),
        "breakpoints": names(Breakpoint::names()),
        "importance": names(Importance::names()),
        "action_areas": names(ActionArea::names()),
        "extended_datatypes": names(ExtendedDatatype::names()),
        "open_modes": names(PageOpenMode::names()),
        "selection": names(ActionSelection::names()),
        "max_border_width": PageStyleIR::MAX_BORDER_WIDTH,
        "grid_columns": BreakpointSpans::COLUMNS,
        // Property sheet rows: `customize` marks what Customize mode may change (server-enforced).
        "page_properties": [
            { "name": "caption", "type": "text", "customize": true },
            { "name": "icon", "type": "icon", "customize": true },
            { "name": "pageType", "type": "enum:page_types" },
            { "name": "sourceTable", "type": "text" },
            { "name": "aboutTitle", "type": "text", "customize": true },
            { "name": "cardPageId", "type": "page" },
            { "name": "dataCaptionFields", "type": "fields" },
            { "name": "editable", "type": "bool" },
            { "name": "insertAllowed", "type": "bool" },
            { "name": "modifyAllowed", "type": "bool" },
            { "name": "deleteAllowed", "type": "bool" },
            { "name": "showFilter", "type": "bool" },
            { "name": "delayedInsert", "type": "bool" },
            { "name": "refreshOnActivate", "type": "bool" },
            { "name": "multipleNewLines", "type": "bool" },
            { "name": "autoSplitKey", "type": "bool" },
            { "name": "usageCategory", "type": "text" },
            { "name": "instructionalText", "type": "text" },
        ],
        "control_properties": [
            { "name": "caption", "type": "text", "customize": true },
            { "name": "icon", "type": "icon", "customize": true, "kinds": ["field", "group", "part", "action", "actionref", "cue"] },
            { "name": "tooltip", "type": "text", "customize": true },
            { "name": "visible", "type": "bool", "customize": true },
            { "name": "importance", "type": "enum:importance", "customize": true, "kinds": ["field"] },
            { "name": "editable", "type": "bool", "kinds": ["field"] },
            { "name": "showMandatory", "type": "bool", "kinds": ["field"] },
            { "name": "control", "type": "enum:field_controls", "kinds": ["field"] },
            { "name": "extendedDatatype", "type": "enum:extended_datatypes", "kinds": ["field"] },
            { "name": "decimalPlaces", "type": "text", "kinds": ["field"] },
            { "name": "blankZero", "type": "bool", "kinds": ["field"] },
            { "name": "placeholder", "type": "text", "kinds": ["field"] },
            { "name": "numberFormat", "type": "text", "kinds": ["field"] },
            { "name": "drillDown", "type": "bool", "kinds": ["field"] },
            { "name": "assistEdit", "type": "bool", "kinds": ["field"] },
            { "name": "quickEntry", "type": "bool", "kinds": ["field"] },
            { "name": "lookupPageId", "type": "page", "kinds": ["field"] },
            { "name": "drillDownPageId", "type": "page", "kinds": ["field", "cue"] },
            { "name": "instructionalText", "type": "text" },
            { "name": "showWhen", "type": "expr" },
            { "name": "enableWhen", "type": "expr" },
            { "name": "editableWhen", "type": "expr", "kinds": ["field"] },
            { "name": "styleExpr", "type": "expr" },
            { "name": "cols", "type": "int", "kinds": ["grid", "fixed"] },
            { "name": "showTotals", "type": "bool", "kinds": ["repeater"] },
            { "name": "freezeCount", "type": "int", "kinds": ["repeater"] },
            { "name": "ratio", "type": "text", "kinds": ["split"] },
            { "name": "gap", "type": "enum:sm,md,lg,none", "kinds": ["flex"] },
            { "name": "src", "type": "text", "kinds": ["image"] },
            { "name": "size", "type": "enum:sm,md,lg,xl", "kinds": ["image", "spacer"] },
            { "name": "subPage", "type": "page", "kinds": ["part"] },
            { "name": "subPageLink", "type": "link", "kinds": ["part"] },
            { "name": "updatePropagation", "type": "bool", "kinds": ["part"] },
            { "name": "showCaption", "type": "bool" },
            { "name": "labelPosition", "type": "enum:top,left,right,none", "kinds": ["field", "label"], "customize": true },
        ],
        "style_properties": [
            { "name": "background", "type": "color", "customize": true },
            { "name": "textColor", "type": "color", "customize": true },
            { "name": "borderColor", "type": "color", "customize": true },
            { "name": "borderWidth", "type": "int", "customize": true },
            { "name": "radius", "type": "enum:radius", "customize": true },
            { "name": "shadow", "type": "enum:shadow", "customize": true },
            { "name": "density", "type": "enum:density", "customize": true },
            { "name": "emphasis", "type": "enum:emphasis", "customize": true },
            { "name": "icon", "type": "icon", "customize": true },
            { "name": "fontSize", "type": "text", "customize": true },
            { "name": "fontWeight", "type": "text", "customize": true },
            { "name": "textAlign", "type": "enum:left,center,right,justify", "customize": true },
            { "name": "letterSpacing", "type": "text", "customize": true },
            { "name": "lineHeight", "type": "text", "customize": true },
            { "name": "textTransform", "type": "enum:none,uppercase,lowercase,capitalize", "customize": true },
            { "name": "textDecoration", "type": "enum:none,underline,line-through", "customize": true },
            { "name": "borderStyle", "type": "enum:solid,dashed,dotted,none", "customize": true },
            { "name": "padding", "type": "text", "customize": true },
            { "name": "margin", "type": "text", "customize": true },
            { "name": "gap", "type": "text", "customize": true },
            { "name": "width", "type": "text", "customize": true },
            { "name": "maxWidth", "type": "text", "customize": true },
            { "name": "minWidth", "type": "text", "customize": true },
            { "name": "height", "type": "text", "customize": true },
            { "name": "minHeight", "type": "text", "customize": true },
            { "name": "maxHeight", "type": "text", "customize": true },
            { "name": "opacity", "type": "text", "customize": true },
            { "name": "overflow", "type": "enum:visible,hidden,auto,scroll", "customize": true },
            { "name": "display", "type": "enum:block,flex,grid,inline-flex,none", "customize": true },
            { "name": "justifyContent", "type": "enum:start,center,end,between,around,evenly", "customize": true },
            { "name": "alignItems", "type": "enum:start,center,end,stretch,baseline", "customize": true },
            { "name": "flexDirection", "type": "enum:row,column,row-reverse,column-reverse", "customize": true },
            { "name": "flexWrap", "type": "enum:wrap,nowrap", "customize": true },
            { "name": "icon", "type": "icon", "customize": true },
            { "name": "iconSize", "type": "enum:xs,sm,md,lg,xl,2xl", "customize": true },
            { "name": "iconColor", "type": "color", "customize": true },
            { "name": "iconBackground", "type": "color", "customize": true },
            { "name": "iconRadius", "type": "enum:radius", "customize": true },
        ],
        "responsive_properties": [
            { "name": "xs", "type": "span", "customize": true },
            { "name": "sm", "type": "span", "customize": true },
            { "name": "md", "type": "span", "customize": true },
            { "name": "lg", "type": "span", "customize": true },
            { "name": "xl", "type": "span", "customize": true },
            { "name": "hideBelow", "type": "enum:breakpoints", "customize": true },
        ],
    })
}

fn customization_name(page: &str) -> String {
    format!("{page}_Customization")
}

/// Builds the customization extension of `page` from designer changes (printed, parsed and lowered exactly
/// like hand-written source, then filtered by the whitelist).
fn build_customization(page: &str, changes: &CustomizationChanges) -> Result<(String, PageExtensionIR, Vec<PageDiagnosticIR>), String> {
    let source = page_source::print_customization(page, changes)?;
    let model = lower(&source, CUSTOMIZATION_PACKAGE)?;
    let mut ext = model
        .page_extensions
        .into_iter()
        .next()
        .ok_or_else(|| "the customization did not produce a page extension".to_string())?;
    ext.is_customization = true;
    ext.scope = None;
    let (clean, diags) = enforce_customization_whitelist(&ext);
    Ok((source, clean, diags))
}

async fn get_customization_handler(Extension(engine): Extension<Arc<BosEngine>>, Path(name): Path<String>) -> Response {
    let Some(svc) = engine.page_service() else {
        return AppError::new(StatusCode::SERVICE_UNAVAILABLE, "page service is not running").with_code("PAGES_NOT_READY").into_response();
    };
    let Some(entry) = svc.page(&name) else {
        return AppError::new(StatusCode::NOT_FOUND, format!("page '{name}' does not exist")).with_code("UNKNOWN_PAGE").into_response();
    };
    let ext = svc.page_extension(&customization_name(&entry.name));
    let changes = ext.as_ref().map(page_source::changes_from_extension).unwrap_or_default();
    let source = page_source::print_customization(&entry.name, &changes).unwrap_or_default();
    Json(serde_json::json!({ "page": entry.name, "exists": ext.is_some(), "changes": changes, "source": source })).into_response()
}

#[derive(Debug, Deserialize)]
struct CustomizationRequest {
    changes: CustomizationChanges,
}

async fn put_customization_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
    Json(req): Json<CustomizationRequest>,
) -> Response {
    if let Err(r) = require_designer(&headers) {
        return r;
    }
    let Some(svc) = engine.page_service() else {
        return AppError::new(StatusCode::SERVICE_UNAVAILABLE, "page service is not running").with_code("PAGES_NOT_READY").into_response();
    };
    let Some(entry) = svc.page(&name) else {
        return AppError::new(StatusCode::NOT_FOUND, format!("page '{name}' does not exist")).with_code("UNKNOWN_PAGE").into_response();
    };
    let (source, ext, denied) = match build_customization(&entry.name, &req.changes) {
        Ok(v) => v,
        Err(e) => return bad_request(e),
    };
    if !denied.is_empty() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({ "error": "the customization contains changes that are not allowed", "code": "BOS3009", "diagnostics": denied })),
        )
            .into_response();
    }
    let definition = match serde_json::to_value(&ext) {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(target: "bos::pages", "customization encode failed: {e}");
            return AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "The request could not be completed.").into_response();
        }
    };
    let request = RegisterMetaObjectRequest {
        object_type: "pageextension".to_string(),
        name: ext.name.clone(),
        package_name: Some(CUSTOMIZATION_PACKAGE.to_string()),
        version: None,
        caption: Some(format!("Customization of {}", entry.name)),
        sub_type: Some("PageExtension".to_string()),
        data_per_company: None,
        columns: None,
        primary_key: None,
        check_constraints: None,
        state_machine: None,
        definition: Some(definition),
        allow_destructive: false,
    };
    if let Err(e) = engine.register_meta_object(request).await {
        tracing::warn!(target: "bos::pages", "customization save failed: {e}");
        return AppError::from_runtime_error(&e).into_response();
    }
    let compiled = engine.page_service().and_then(|s| s.page(&entry.name));
    Json(serde_json::json!({
        "page": entry.name,
        "source": source,
        "extension": ext,
        "diagnostics": compiled.map(|c| c.diagnostics.clone()).unwrap_or_default(),
    }))
    .into_response()
}

async fn preview_customization_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
    Json(req): Json<CustomizationRequest>,
) -> Response {
    if let Err(r) = require_designer(&headers) {
        return r;
    }
    let Some(svc) = engine.page_service() else {
        return AppError::new(StatusCode::SERVICE_UNAVAILABLE, "page service is not running").with_code("PAGES_NOT_READY").into_response();
    };
    let Some((base, mut extensions)) = svc.base_page(&name) else {
        return AppError::new(StatusCode::NOT_FOUND, format!("page '{name}' does not exist")).with_code("UNKNOWN_PAGE").into_response();
    };
    let (_, draft, denied) = match build_customization(&base.name, &req.changes) {
        Ok(v) => v,
        Err(e) => return bad_request(e),
    };
    extensions.retain(|e| !e.name.eq_ignore_ascii_case(&draft.name));
    extensions.push(draft);
    match svc.preview(base, Some(extensions), true).await {
        Ok(mut result) => {
            result.diagnostics.extend(denied);
            Json(result).into_response()
        }
        Err(e) => {
            tracing::warn!(target: "bos::pages", "customization preview failed: {e}");
            AppError::new(StatusCode::BAD_REQUEST, "The page could not be compiled.").into_response()
        }
    }
}

#[derive(Debug, Deserialize)]
struct PageDeltasRequest {
    deltas: Vec<serde_json::Value>,
    #[serde(default = "default_delta_scope")]
    scope: String,
}

fn default_delta_scope() -> String {
    "tenant".to_string()
}

async fn ensure_page_deltas_table(pool: &sqlx::PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS "_bos_page_deltas" (
            "_tenant_id" VARCHAR(64) NOT NULL DEFAULT 'DEFAULT',
            "_company_id" VARCHAR(64) NOT NULL DEFAULT 'MAIN',
            "page_name" VARCHAR(128) NOT NULL,
            "user_id" VARCHAR(128) NOT NULL DEFAULT '*',
            "deltas" JSONB NOT NULL DEFAULT '[]'::jsonb,
            "updated_at" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            PRIMARY KEY ("_tenant_id", "_company_id", "page_name", "user_id")
        );
        "#,
    )
    .execute(pool)
    .await?;
    Ok(())
}

fn delta_scope_keys(headers: &HeaderMap) -> (String, String, String) {
    if let Ok(ctx) = extract_context(headers) {
        let tenant = if ctx.tenant_id.is_nil() {
            "DEFAULT".to_string()
        } else {
            ctx.tenant_id.to_string()
        };
        let company = if ctx.company_id.is_nil() {
            "MAIN".to_string()
        } else {
            ctx.company_id.to_string()
        };
        let user = if ctx.user_id.is_nil() {
            "*".to_string()
        } else {
            ctx.user_id.to_string()
        };
        (tenant, company, user)
    } else {
        ("DEFAULT".to_string(), "MAIN".to_string(), "*".to_string())
    }
}

async fn get_deltas_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
) -> Response {
    let pool = engine.pool().await;
    if let Err(e) = ensure_page_deltas_table(&pool).await {
        tracing::warn!(target: "bos::pages", "failed to ensure _bos_page_deltas: {e}");
        return AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not load page deltas.").into_response();
    }
    let (tenant_id, company_id, user_id) = delta_scope_keys(&headers);
    let rows = sqlx::query_scalar::<_, serde_json::Value>(
        r#"
        SELECT "deltas"
        FROM "_bos_page_deltas"
        WHERE "_tenant_id" = $1
          AND "_company_id" = $2
          AND LOWER("page_name") = LOWER($3)
          AND ("user_id" = '*' OR "user_id" = $4)
        ORDER BY CASE WHEN "user_id" = '*' THEN 0 ELSE 1 END, "updated_at" ASC
        "#,
    )
    .bind(&tenant_id)
    .bind(&company_id)
    .bind(&name)
    .bind(&user_id)
    .fetch_all(&pool)
    .await;

    match rows {
        Ok(arrays) => {
            let mut merged = Vec::new();
            for arr in arrays {
                if let Some(items) = arr.as_array() {
                    merged.extend(items.iter().cloned());
                }
            }
            Json(serde_json::json!({
                "page": name,
                "deltas": merged,
            }))
            .into_response()
        }
        Err(e) => {
            tracing::warn!(target: "bos::pages", "failed to query _bos_page_deltas: {e}");
            AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not load page deltas.").into_response()
        }
    }
}

async fn put_deltas_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Path(name): Path<String>,
    Json(req): Json<PageDeltasRequest>,
) -> Response {
    let ctx = match extract_context(&headers) {
        Ok(c) => c,
        Err(r) => return r,
    };
    if ctx.roles.is_empty() && ctx.user_id.is_nil() {
        return AppError::new(StatusCode::UNAUTHORIZED, "Authentication required.")
            .with_code("UNAUTHENTICATED")
            .into_response();
    }

    let is_user_scope = req.scope.eq_ignore_ascii_case("user");
    if !is_user_scope {
        if let Err(r) = require_designer(&headers) {
            return r;
        }
    }

    let pool = engine.pool().await;
    if let Err(e) = ensure_page_deltas_table(&pool).await {
        tracing::warn!(target: "bos::pages", "failed to ensure _bos_page_deltas: {e}");
        return AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not save page deltas.").into_response();
    }

    let (tenant_id, company_id, user_key) = delta_scope_keys(&headers);
    let target_user_id = if is_user_scope { user_key } else { "*".to_string() };
    let deltas_json = serde_json::Value::Array(req.deltas.clone());

    let res = sqlx::query(
        r#"
        INSERT INTO "_bos_page_deltas" ("_tenant_id", "_company_id", "page_name", "user_id", "deltas", "updated_at")
        VALUES ($1, $2, $3, $4, $5, NOW())
        ON CONFLICT ("_tenant_id", "_company_id", "page_name", "user_id") DO UPDATE
        SET "deltas" = EXCLUDED."deltas",
            "updated_at" = NOW()
        "#,
    )
    .bind(&tenant_id)
    .bind(&company_id)
    .bind(&name)
    .bind(&target_user_id)
    .bind(&deltas_json)
    .execute(&pool)
    .await;

    match res {
        Ok(_) => Json(serde_json::json!({
            "saved": true,
            "page": name,
            "scope": if is_user_scope { "user" } else { "tenant" },
            "deltas": req.deltas,
        }))
        .into_response(),
        Err(e) => {
            tracing::warn!(target: "bos::pages", "failed to save _bos_page_deltas: {e}");
            AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not save page deltas.").into_response()
        }
    }
}
