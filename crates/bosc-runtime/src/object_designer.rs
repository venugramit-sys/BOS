//! Compiler-backed parse and span edits for query, view, permission set, and state machine.
//!
//! | Route | Purpose |
//! | :--- | :--- |
//! | `POST /api/v1/objects/parse` | `.bos` source → designer model (AST spans + lowered IR when it compiles) |
//! | `POST /api/v1/objects/edit` | apply one designer operation by replacing or inserting a span |
//! | `POST /api/v1/objects/lsp` | definition, references, rename, and hover for the open buffer |
//!
//! Opening an object only parses. Source changes only when an edit operation is applied,
//! and unchanged spans, comments, and object kind stay in the file.

use axum::{
    Json, Router,
    extract::Extension,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use bosc_analyzer::SemanticAnalyzer;
use bosc_syntax::{Expr, Item, Lexer, Parser, PermissionAction};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

use crate::capability::{Capability, mount};
use crate::server::AppError;
use crate::BosEngine;

pub(crate) fn designer_routes() -> Router {
    Router::new()
        .route("/api/v1/objects/parse", mount(Capability::DesignPage, post(parse_handler)))
        .route("/api/v1/objects/edit", mount(Capability::DesignPage, post(edit_handler)))
        .route("/api/v1/objects/lsp", mount(Capability::DesignPage, post(lsp_handler)))
        .route("/api/v1/objects/jobs", mount(Capability::DesignPage, post(job_status_handler)))
}

fn bad_request(message: impl Into<String>) -> Response {
    AppError::new(StatusCode::BAD_REQUEST, message.into())
        .with_code("INVALID_OBJECT_SOURCE")
        .into_response()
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
    #[serde(default)]
    package_name: Option<String>,
    op: Value,
}

#[derive(Debug, Deserialize)]
struct LspRequest {
    source: String,
    #[serde(default)]
    line: u32,
    #[serde(default)]
    column: u32,
    #[serde(default)]
    action: String,
    #[serde(default)]
    new_name: Option<String>,
}

async fn parse_handler(Json(req): Json<ParseRequest>) -> Response {
    let package = req.package_name.unwrap_or_else(|| "bos.app".to_string());
    match parse_object(&req.source, &package) {
        Ok(model) => Json(model).into_response(),
        Err(e) => bad_request(e),
    }
}

async fn edit_handler(Json(req): Json<EditRequest>) -> Response {
    let package = req.package_name.clone().unwrap_or_else(|| "bos.app".to_string());
    match apply_edit(&req.source, &req.op) {
        Ok(source) => match parse_object(&source, &package) {
            Ok(mut model) => {
                if let Some(obj) = model.as_object_mut() {
                    obj.insert("source".into(), json!(source));
                }
                Json(model).into_response()
            }
            Err(e) => bad_request(e),
        },
        Err(e) => bad_request(e),
    }
}

#[derive(Debug, Deserialize)]
struct JobStatusRequest {
    codeunit: String,
    procedure: String,
}

async fn job_status_handler(Extension(engine): Extension<Arc<BosEngine>>, Json(req): Json<JobStatusRequest>) -> Response {
    let pool = engine.pool().await;
    let rows = sqlx::query(
        r#"SELECT "job_id", "status", "error_message", "created_at", "completed_at"
           FROM "_bos_job_queue"
           WHERE "codeunit_name" = $1 AND "method_name" = $2
           ORDER BY "created_at" DESC
           LIMIT 5"#,
    )
    .bind(&req.codeunit)
    .bind(&req.procedure)
    .fetch_all(&pool)
    .await;
    match rows {
        Ok(rows) => {
            use sqlx::Row;
            let jobs: Vec<Value> = rows
                .iter()
                .map(|row| {
                    json!({
                        "job_id": row.try_get::<uuid::Uuid, _>("job_id").ok(),
                        "status": row.try_get::<String, _>("status").unwrap_or_default(),
                        "error_message": row.try_get::<Option<String>, _>("error_message").ok().flatten(),
                        "created_at": row.try_get::<chrono::DateTime<chrono::Utc>, _>("created_at").ok(),
                        "completed_at": row.try_get::<Option<chrono::DateTime<chrono::Utc>>, _>("completed_at").ok().flatten(),
                    })
                })
                .collect();
            Json(json!({ "jobs": jobs })).into_response()
        }
        Err(e) => bad_request(e.to_string()),
    }
}

async fn lsp_handler(Extension(_engine): Extension<Arc<BosEngine>>, Json(req): Json<LspRequest>) -> Response {
    match lsp_query(&req) {
        Ok(value) => Json(value).into_response(),
        Err(e) => bad_request(e),
    }
}

fn parse_program(source: &str) -> Result<bosc_syntax::Program, String> {
    let tokens = Lexer::new(source).tokenize().map_err(|e| e.to_string())?;
    Parser::with_source(tokens, source.to_string())
        .parse_program()
        .map_err(|e| e.to_string())
}

/// Designer read model. `source` is not returned; callers keep the text they sent.
pub fn parse_object(source: &str, package: &str) -> Result<Value, String> {
    let program = parse_program(source)?;
    let item = program
        .items
        .first()
        .ok_or_else(|| "source has no meta-object".to_string())?;
    let mut model = model_from_item(source, item);
    match SemanticAnalyzer::new(package).analyze_and_lower(&program) {
        Ok(ir) => {
            model["compiled_ir"] = json!({
                "queries": ir.queries,
                "views": ir.views,
                "permission_sets": ir.permission_sets,
                "state_machines": ir.state_machines,
                "diagnostics": ir.diagnostics,
            });
            model["diagnostics"] = json!(ir.diagnostics);
        }
        Err(e) => {
            model["diagnostics"] = json!([{ "severity": "error", "message": e.to_string() }]);
        }
    }
    Ok(model)
}

fn model_from_item(source: &str, item: &Item) -> Value {
    match item {
        Item::Query(q) => json!({
            "kind": "query",
            "name": q.name,
            "caption": prop_text(&q.properties, "caption"),
            "elements": q.elements.iter().map(|d| dataitem_json(source, d)).collect::<Vec<_>>(),
            "group_by": q.group_by,
            "having": q.having.as_ref().map(format_expr_dsl),
            "order_by": q.order_by.iter().map(|o| json!({ "column": o.column, "ascending": o.ascending })).collect::<Vec<_>>(),
            "span": span_json(q.span.start, q.span.end),
        }),
        Item::View(v) => json!({
            "kind": "view",
            "name": v.name,
            "caption": prop_text(&v.properties, "caption"),
            "select_fields": v.select_fields.iter().map(|f| json!({
                "expr": format_expr_dsl(&f.field_expr),
                "alias": f.alias,
                "span": span_json(f.span.start, f.span.end),
            })).collect::<Vec<_>>(),
            "source_table": v.source_table,
            "joins": v.joins.iter().map(|j| json!({
                "join_type": match j.join_type { bosc_syntax::JoinType::Left => "left", bosc_syntax::JoinType::Inner => "inner" },
                "target_table": j.target_table,
                "alias": j.alias,
                "condition": format_expr_dsl(&j.condition),
                "span": span_json(j.span.start, j.span.end),
            })).collect::<Vec<_>>(),
            "where_filter": v.where_filter.as_ref().map(format_expr_dsl),
            "span": span_json(v.span.start, v.span.end),
        }),
        Item::PermissionSet(p) => json!({
            "kind": "permissionset",
            "name": p.name,
            "caption": prop_text(&p.properties, "caption"),
            "permissions": p.permissions.iter().map(|perm| json!({
                "table_name": perm.table_name,
                "actions": actions_mask(&perm.actions),
                "row_filter": perm.row_filter.as_ref().map(format_expr_dsl),
                "exclude_fields": perm.exclude_fields,
                "span": span_json(perm.span.start, perm.span.end),
                "source": slice(source, perm.span.start, perm.span.end),
            })).collect::<Vec<_>>(),
            "execute": p.execute,
            "span": span_json(p.span.start, p.span.end),
        }),
        Item::StateMachine(sm) => json!({
            "kind": "statemachine",
            "name": sm.name,
            "target_table": sm.target_table,
            "status_field": sm.status_field,
            "initial": initial_of(&sm.properties, &sm.states),
            "list_form": sm.states.iter().any(|s| s.properties.is_empty() && slice(source, s.span.start, s.span.end) == s.name),
            "states": sm.states.iter().map(|s| state_json(source, s, &sm.properties)).collect::<Vec<_>>(),
            "transitions": sm.transitions.iter().map(transition_json).collect::<Vec<_>>(),
            "span": span_json(sm.span.start, sm.span.end),
        }),
        Item::StateMachineExtension(sm) => json!({
            "kind": "statemachineextension",
            "name": sm.name,
            "target_state_machine": sm.target_state_machine,
            "states": sm.states.iter().map(|s| state_json(source, s, &[])).collect::<Vec<_>>(),
            "transitions": sm.transitions.iter().map(transition_json).collect::<Vec<_>>(),
            "span": span_json(sm.span.start, sm.span.end),
        }),
        other => {
            let mut value = json!({
                "kind": item_kind(other),
                "name": item_name(other),
                "outline": outline_of(source, other),
            });
            enrich_kind(source, &mut value, other);
            value
        }
    }
}

fn dataitem_json(source: &str, d: &bosc_syntax::DataItemDef) -> Value {
    json!({
        "name": d.name,
        "table_name": d.table_name,
        "filter": d.filter.as_ref().map(format_expr_dsl),
        "join_type": d.join_type.map(|j| match j { bosc_syntax::JoinType::Left => "left", bosc_syntax::JoinType::Inner => "inner" }),
        "join_condition": d.join_condition.as_ref().map(format_expr_dsl),
        "columns": d.columns.iter().map(|c| json!({
            "name": c.name,
            "source_field": c.source_field,
            "aggregation": c.aggregation.as_ref().map(|a| format!("{a:?}").to_ascii_lowercase()),
            "span": span_json(c.span.start, statement_end(source, c.span.end as usize) as u32),
        })).collect::<Vec<_>>(),
        "data_items": d.data_items.iter().map(|c| dataitem_json(source, c)).collect::<Vec<_>>(),
        "span": span_json(d.span.start, d.span.end),
    })
}

fn state_json(source: &str, s: &bosc_syntax::StateDef, machine_props: &[bosc_syntax::Property]) -> Value {
    let initial_prop = machine_props.iter().find(|p| p.name == "initial" || p.name == "initialState");
    let initial = prop_ident_or_string(s, "initial").unwrap_or(false)
        || initial_prop.and_then(prop_as_name).as_deref() == Some(s.name.as_str())
        || source_prefix_is_initial(source, s.span.start);
    json!({
        "name": s.name,
        "initial": initial,
        "final": prop_ident_or_string(s, "final").unwrap_or(false),
        "allow_modify": prop_bool(s, "allowModify").unwrap_or(true),
        "allow_delete": prop_bool(s, "allowDelete").unwrap_or(true),
        "caption": s.properties.iter().find(|p| p.name == "caption").map(|p| format_expr_dsl(&p.value)),
        "span": span_json(s.span.start, s.span.end),
    })
}

fn transition_json(t: &bosc_syntax::TransitionDef) -> Value {
    let roles = t.properties.iter().find(|p| p.name == "roles").map(|p| format_expr_dsl(&p.value)).unwrap_or_default();
    let guard = t.properties.iter().find(|p| p.name == "guard").map(|p| format_expr_dsl(&p.value));
    json!({
        "name": t.name,
        "from_states": t.from_states,
        "to_state": t.to_state,
        "roles": roles,
        "guard": guard,
        "has_guard_block": t.guard.is_some(),
        "span": span_json(t.span.start, t.span.end),
    })
}

fn source_prefix_is_initial(source: &str, start: u32) -> bool {
    let start = start as usize;
    let from = start.saturating_sub(16);
    source.get(from..start).is_some_and(|s| s.contains("initial"))
}

fn prop_ident_or_string(state: &bosc_syntax::StateDef, name: &str) -> Option<bool> {
    state.properties.iter().find(|p| p.name == name).map(|p| match &p.value {
        Expr::BoolLit(value) => *value,
        Expr::Ident(value) => value == "true",
        _ => false,
    })
}

fn prop_bool(state: &bosc_syntax::StateDef, name: &str) -> Option<bool> {
    state.properties.iter().find(|p| p.name == name).and_then(|p| match &p.value {
        Expr::BoolLit(b) => Some(*b),
        _ => None,
    })
}

fn prop_as_name(prop: &bosc_syntax::Property) -> Option<String> {
    match &prop.value {
        Expr::Ident(s) | Expr::StringLit(s) => Some(s.clone()),
        _ => None,
    }
}

fn initial_of(props: &[bosc_syntax::Property], states: &[bosc_syntax::StateDef]) -> Option<String> {
    for p in props {
        if p.name == "initial" || p.name == "initialState" {
            return prop_as_name(p);
        }
    }
    states.first().map(|s| s.name.clone())
}

fn prop_text(props: &[bosc_syntax::Property], name: &str) -> Option<String> {
    props.iter().find(|p| p.name == name).and_then(prop_as_name)
}

fn actions_mask(actions: &[PermissionAction]) -> String {
    let mut mask = String::new();
    if actions.contains(&PermissionAction::Read) { mask.push('R'); }
    if actions.contains(&PermissionAction::Insert) { mask.push('I'); }
    if actions.contains(&PermissionAction::Modify) { mask.push('M'); }
    if actions.contains(&PermissionAction::Delete) { mask.push('D'); }
    mask
}

fn span_json(start: u32, end: u32) -> Value {
    json!({ "start": start, "end": end })
}

fn slice(source: &str, start: u32, end: u32) -> String {
    source.get(start as usize..end as usize).unwrap_or("").to_string()
}

fn format_expr_dsl(expr: &Expr) -> String {
    match expr {
        Expr::Ident(s) => s.clone(),
        Expr::StringLit(s) => format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")),
        Expr::IntLit(n) => n.to_string(),
        Expr::DecimalLit(d) => d.clone(),
        Expr::BoolLit(b) => b.to_string(),
        Expr::NullLit => "null".to_string(),
        Expr::Binary { left, op, right } => {
            format!("{} {} {}", format_expr_dsl(left), binary_op(op.clone()), format_expr_dsl(right))
        }
        Expr::Unary { op, operand } => {
            let op_str = match op {
                bosc_syntax::UnaryOp::Not => "!",
                bosc_syntax::UnaryOp::Neg => "-",
            };
            format!("{}{}", op_str, format_expr_dsl(operand))
        }
        Expr::MemberAccess { object, member } => format!("{}.{}", format_expr_dsl(object), member),
        Expr::Call { callee, args } => {
            let args_str: Vec<String> = args.iter().map(format_expr_dsl).collect();
            format!("{}({})", format_expr_dsl(callee), args_str.join(", "))
        }
        other => bosc_analyzer::format_expr(other),
    }
}

fn binary_op(op: bosc_syntax::BinaryOp) -> &'static str {
    match op {
        bosc_syntax::BinaryOp::Eq => "==",
        bosc_syntax::BinaryOp::NotEq => "!=",
        bosc_syntax::BinaryOp::Lt => "<",
        bosc_syntax::BinaryOp::Lte => "<=",
        bosc_syntax::BinaryOp::Gt => ">",
        bosc_syntax::BinaryOp::Gte => ">=",
        bosc_syntax::BinaryOp::And => "&&",
        bosc_syntax::BinaryOp::Or => "||",
        bosc_syntax::BinaryOp::Add => "+",
        bosc_syntax::BinaryOp::Sub => "-",
        bosc_syntax::BinaryOp::Mul => "*",
        bosc_syntax::BinaryOp::Div => "/",
        bosc_syntax::BinaryOp::In => "in",
    }
}

fn enum_member_range(source: &str, member: &bosc_syntax::EnumMemberDef) -> (usize, usize) {
    let start = member.span.start as usize;
    let rest = source.get(start..).unwrap_or("");
    if rest.starts_with("value") {
        if let Some(close) = rest.find(')') {
            let mut end = start + close + 1;
            let bytes = source.as_bytes();
            while end < bytes.len() && (bytes[end] == b' ' || bytes[end] == b'\t') {
                end += 1;
            }
            if end < bytes.len() && bytes[end] == b';' {
                end += 1;
            }
            return (start, end);
        }
    }
    (start, statement_end(source, member.span.end as usize))
}

fn enum_member_json(source: &str, member: &bosc_syntax::EnumMemberDef) -> Value {
    let (start, end) = enum_member_range(source, member);
    let text = source.get(start..end).unwrap_or("");
    let ordinal = text
        .split('(')
        .nth(1)
        .and_then(|rest| rest.split([',', ')']).next())
        .and_then(|raw| raw.trim().parse::<i64>().ok());
    json!({
        "name": member.name,
        "ordinal": ordinal,
        "caption": member.name,
    })
}

fn enrich_kind(source: &str, value: &mut Value, item: &Item) {
    match item {
        Item::Enum(e) => {
            value["extensible"] = json!(e.extensible);
            value["caption"] = json!(prop_text(&e.properties, "caption"));
            value["members"] = json!(e.members.iter().map(|m| enum_member_json(source, m)).collect::<Vec<_>>());
        }
        Item::EnumExtension(e) => {
            value["target_enum"] = json!(e.target_enum);
            value["members"] = json!(e.members.iter().map(|m| enum_member_json(source, m)).collect::<Vec<_>>());
        }
        Item::Codeunit(c) => {
            value["methods"] = json!(c.methods.iter().map(|m| json!({
                "name": m.name,
                "params": m.params,
                "return_type": m.return_type,
                "line": m.span.line,
            })).collect::<Vec<_>>());
        }
        Item::Interface(i) => {
            value["methods"] = json!(i.methods.iter().map(|m| json!({
                "name": m.name,
                "params": m.params,
                "return_type": m.return_type,
                "line": m.span.line,
            })).collect::<Vec<_>>());
        }
        Item::Job(j) => {
            value["cron"] = json!(j.cron);
            value["enabled"] = json!(j.enabled);
            value["codeunit"] = json!(j.codeunit);
            value["procedure"] = json!(j.procedure);
            value["timeout_seconds"] = json!(j.timeout_seconds);
            value["description"] = json!(j.description);
        }
        Item::WasmPlugin(w) => {
            value["path"] = json!(w.path);
            value["exports"] = json!(w.exports);
            value["memory_limit_mb"] = json!(w.memory_limit_mb);
            value["description"] = json!(w.description);
        }
        Item::CustomMetadata(c) => {
            value["fields"] = json!(c.fields.iter().map(|f| f.name.clone()).collect::<Vec<_>>());
            value["properties"] = json!(c.properties.iter().map(|p| json!({ "name": p.name, "value": format_expr_dsl(&p.value) })).collect::<Vec<_>>());
        }
        Item::TableLogic(t) => {
            value["target_table"] = json!(t.target_table);
        }
        Item::TableLogicExtension(t) => {
            value["target_table"] = json!(t.target_table);
        }
        Item::TableExtension(t) => {
            value["target_table"] = json!(t.target_table);
            value["fields"] = json!(t.fields.iter().map(|f| f.name.clone()).collect::<Vec<_>>());
        }
        Item::Table(t) => {
            value["primary_key"] = json!(t.primary_key);
            value["fields"] = json!(t.fields.iter().map(|f| f.name.clone()).collect::<Vec<_>>());
        }
        Item::Page(p) => {
            value["source_table"] = json!(p.source_table);
        }
        _ => {}
    }
}

fn item_kind(item: &Item) -> &'static str {
    match item {
        Item::Table(_) => "table",
        Item::TableLogic(_) => "tablelogic",
        Item::TableExtension(_) => "tableextension",
        Item::TableLogicExtension(_) => "tablelogicextension",
        Item::StateMachine(_) => "statemachine",
        Item::StateMachineExtension(_) => "statemachineextension",
        Item::Codeunit(_) => "codeunit",
        Item::Interface(_) => "interface",
        Item::Enum(_) => "enum",
        Item::EnumExtension(_) => "enumextension",
        Item::PermissionSet(_) => "permissionset",
        Item::View(_) => "view",
        Item::Query(_) => "query",
        Item::Page(_) => "page",
        Item::PageExtension(_) => "pageextension",
        Item::Menu(_) => "navmenu",
        Item::Report(_) => "report",
        Item::ReportExtension(_) => "reportextension",
        Item::CustomMetadata(_) => "custommetadata",
        Item::Job(_) => "job",
        Item::WasmPlugin(_) => "wasmplugin",
    }
}

fn item_name(item: &Item) -> &str {
    match item {
        Item::Table(d) => &d.name,
        Item::TableLogic(d) => &d.name,
        Item::TableExtension(d) => &d.name,
        Item::TableLogicExtension(d) => &d.name,
        Item::StateMachine(d) => &d.name,
        Item::StateMachineExtension(d) => &d.name,
        Item::Codeunit(d) => &d.name,
        Item::Interface(d) => &d.name,
        Item::Enum(d) => &d.name,
        Item::EnumExtension(d) => &d.name,
        Item::PermissionSet(d) => &d.name,
        Item::View(d) => &d.name,
        Item::Query(d) => &d.name,
        Item::Page(d) => &d.name,
        Item::PageExtension(d) => &d.name,
        Item::Menu(d) => &d.name,
        Item::Report(d) => &d.name,
        Item::ReportExtension(d) => &d.name,
        Item::CustomMetadata(d) => &d.name,
        Item::Job(d) => &d.name,
        Item::WasmPlugin(d) => &d.name,
    }
}

fn outline_of(source: &str, item: &Item) -> Vec<Value> {
    let mut out = Vec::new();
    match item {
        Item::Enum(e) => {
            for m in &e.members {
                out.push(json!({ "name": m.name, "kind": "value", "line": m.span.line }));
            }
        }
        Item::EnumExtension(e) => {
            for m in &e.members {
                out.push(json!({ "name": m.name, "kind": "value", "line": m.span.line }));
            }
        }
        Item::Codeunit(c) => {
            for m in &c.methods {
                out.push(json!({ "name": m.name, "kind": "procedure", "line": m.span.line, "params": m.params, "return_type": m.return_type }));
            }
        }
        Item::Interface(i) => {
            for m in &i.methods {
                out.push(json!({ "name": m.name, "kind": "method", "line": m.span.line, "params": m.params, "return_type": m.return_type }));
            }
        }
        Item::TableLogic(t) => {
            for tr in &t.triggers {
                out.push(json!({ "name": tr.name, "kind": "trigger", "line": tr.span.line }));
            }
            for m in &t.methods {
                out.push(json!({ "name": m.name, "kind": "method", "line": m.span.line }));
            }
        }
        Item::Job(j) => {
            out.push(json!({ "name": "cron", "kind": "property", "value": j.cron }));
            out.push(json!({ "name": "codeunit", "kind": "property", "value": j.codeunit }));
            out.push(json!({ "name": "procedure", "kind": "property", "value": j.procedure }));
            out.push(json!({ "name": "enabled", "kind": "property", "value": j.enabled }));
        }
        Item::WasmPlugin(w) => {
            out.push(json!({ "name": "path", "kind": "property", "value": w.path }));
            out.push(json!({ "name": "exports", "kind": "property", "value": w.exports }));
            out.push(json!({ "name": "memoryLimit", "kind": "property", "value": w.memory_limit_mb }));
        }
        Item::CustomMetadata(c) => {
            for f in &c.fields {
                out.push(json!({ "name": f.name, "kind": "field", "line": f.span.line }));
            }
        }
        Item::TableExtension(t) => {
            out.push(json!({ "name": t.target_table, "kind": "base" }));
            for f in &t.fields {
                out.push(json!({ "name": f.name, "kind": "field", "line": f.span.line }));
            }
        }
        _ => {
            let _ = source;
        }
    }
    out
}

/// Apply one span edit. The returned source differs from the input only at the edited span.
pub fn apply_edit(source: &str, op: &Value) -> Result<String, String> {
    let program = parse_program(source)?;
    let item = program.items.first().ok_or_else(|| "source has no meta-object".to_string())?;
    let name = op.get("op").and_then(|v| v.as_str()).ok_or_else(|| "edit op is required".to_string())?;
    match (item, name) {
        (_, "set_caption") => {
            let caption = req_str(op, "value")?;
            set_caption(source, item, &caption)
        }
        (Item::Query(q), "add_column") => add_query_column(source, q, op),
        (Item::Query(q), "remove_column") => remove_query_column(source, q, op),
        (Item::Query(q), "add_dataitem") => add_dataitem(source, q, op),
        (Item::Query(q), "remove_dataitem") => remove_dataitem(source, q, op),
        (Item::Query(q), "set_group_by") => set_call_list(source, q.span, "groupBy", &req_strings(op, "fields")?),
        (Item::Query(q), "set_order_by") => set_order_by(source, q, op),
        (Item::View(v), "set_select") => set_view_select(source, v, op),
        (Item::View(v), "set_from") => set_view_from(source, v, op),
        (Item::View(v), "set_where") => set_view_where(source, v, op),
        (Item::View(v), "add_join") => add_view_join(source, v, op),
        (Item::View(v), "remove_join") => remove_view_join(source, v, op),
        (Item::PermissionSet(p), "set_permission") => set_permission(source, p, op),
        (Item::PermissionSet(p), "add_permission") => add_permission(source, p, op),
        (Item::PermissionSet(p), "remove_permission") => remove_permission(source, p, op),
        (Item::StateMachine(sm), "add_state") => add_state(source, sm.span, &sm.states, op),
        (Item::StateMachine(sm), "remove_state") => {
            let name = req_str(op, "name")?;
            remove_named_span(source, sm.states.iter().find(|s| s.name == name).map(|s| s.span), "state")
        }
        (Item::StateMachine(sm), "add_transition") => add_transition(source, sm.span, op),
        (Item::StateMachine(sm), "remove_transition") => {
            let name = req_str(op, "name")?;
            remove_named_span(source, sm.transitions.iter().find(|t| t.name == name).map(|t| t.span), "transition")
        }
        (Item::StateMachine(sm), "set_state_flag") => set_state_flag(source, &sm.states, op),
        (Item::StateMachineExtension(sm), "add_state") => add_state(source, sm.span, &sm.states, op),
        (Item::StateMachineExtension(sm), "remove_state") => {
            let name = req_str(op, "name")?;
            remove_named_span(source, sm.states.iter().find(|s| s.name == name).map(|s| s.span), "state")
        }
        (Item::StateMachineExtension(sm), "add_transition") => add_transition(source, sm.span, op),
        (Item::StateMachineExtension(sm), "remove_transition") => {
            let name = req_str(op, "name")?;
            remove_named_span(source, sm.transitions.iter().find(|t| t.name == name).map(|t| t.span), "transition")
        }
        (Item::Enum(e), "set_enum_member") => set_enum_member(source, &e.members, op),
        (Item::EnumExtension(e), "set_enum_member") => set_enum_member(source, &e.members, op),
        (Item::Enum(e), "add_enum_value") => insert_before_close(source, e.span, &format!("    {};\n", req_str(op, "name")?)),
        (Item::Enum(e), "remove_enum_value") => {
            let name = req_str(op, "name")?;
            let member = e.members.iter().find(|m| m.name == name).ok_or_else(|| format!("enum value '{name}' was not found"))?;
            let (start, end) = enum_member_range(source, member);
            let (from, to) = line_span(source, start, end);
            splice(source, from, to, "")
        }
        (Item::EnumExtension(e), "remove_enum_value") => {
            let name = req_str(op, "name")?;
            let member = e.members.iter().find(|m| m.name == name).ok_or_else(|| format!("enum value '{name}' was not found"))?;
            let (start, end) = enum_member_range(source, member);
            let (from, to) = line_span(source, start, end);
            splice(source, from, to, "")
        }
        (Item::EnumExtension(e), "add_enum_value") => insert_before_close(source, e.span, &format!("    value({}, {});\n", op.get("ordinal").and_then(|v| v.as_i64()).unwrap_or(10), req_str(op, "name")?)),
        (Item::Job(j), "set_job_field") => set_job_field(source, j, op),
        (Item::WasmPlugin(w), "set_wasm_field") => set_wasm_field(source, w, op),
        (Item::CustomMetadata(c), "set_metadata_field") => set_metadata_field(source, c, op),
        _ => Err(format!("edit '{name}' is not valid for this object")),
    }
}

fn req_str(op: &Value, key: &str) -> Result<String, String> {
    op.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("{key} is required"))
}

fn req_strings(op: &Value, key: &str) -> Result<Vec<String>, String> {
    let arr = op.get(key).and_then(|v| v.as_array()).ok_or_else(|| format!("{key} is required"))?;
    Ok(arr.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
}

fn splice(source: &str, start: usize, end: usize, replacement: &str) -> Result<String, String> {
    if start > end || end > source.len() || !source.is_char_boundary(start) || !source.is_char_boundary(end) {
        return Err("edit span is outside the source".into());
    }
    let mut out = String::with_capacity(source.len() + replacement.len());
    out.push_str(&source[..start]);
    out.push_str(replacement);
    out.push_str(&source[end..]);
    Ok(out)
}

fn statement_end(source: &str, mut end: usize) -> usize {
    let bytes = source.as_bytes();
    while end < bytes.len() && (bytes[end] == b' ' || bytes[end] == b'\t') {
        end += 1;
    }
    if source[end..].starts_with("{}") {
        end += 2;
    } else if source[end..].starts_with('{') {
        if let Some(close) = source[end..].find('}') {
            end += close + 1;
        }
    }
    while end < bytes.len() && (bytes[end] == b' ' || bytes[end] == b'\t') {
        end += 1;
    }
    if end < bytes.len() && bytes[end] == b';' {
        end += 1;
    }
    end
}

fn line_span(source: &str, start: usize, end: usize) -> (usize, usize) {
    let mut from = start;
    while from > 0 && source.as_bytes()[from - 1] != b'\n' {
        from -= 1;
    }
    let mut to = end;
    while to < source.len() && source.as_bytes()[to] != b'\n' {
        to += 1;
    }
    if to < source.len() {
        to += 1;
    }
    (from, to)
}

fn insert_before_close(source: &str, span: bosc_syntax::Span, text: &str) -> Result<String, String> {
    let end = span.end as usize;
    let close = source[..end.min(source.len())]
        .rfind('}')
        .ok_or_else(|| "object has no closing brace".to_string())?;
    let mut insert_at = close;
    while insert_at > 0 && matches!(source.as_bytes()[insert_at - 1], b' ' | b'\t') {
        insert_at -= 1;
    }
    let prefix = if insert_at > 0 && source.as_bytes()[insert_at - 1] != b'\n' { "\n" } else { "" };
    splice(source, insert_at, insert_at, &format!("{prefix}{text}"))
}

fn set_enum_member(source: &str, members: &[bosc_syntax::EnumMemberDef], op: &Value) -> Result<String, String> {
    let name = req_str(op, "name")?;
    let member = members.iter().find(|m| m.name == name).ok_or_else(|| format!("enum value '{name}' was not found"))?;
    let ordinal = op.get("ordinal").and_then(|v| v.as_i64()).unwrap_or(0);
    let replacement = if ordinal > 0 {
        format!("value({ordinal}, {name})")
    } else {
        name.clone()
    };
    let (start, end) = enum_member_range(source, member);
    let suffix = if source.get(start..end).is_some_and(|text| text.trim_end().ends_with(';')) { ";" } else { "" };
    splice(source, start, end, &format!("{replacement}{suffix}"))
}

fn set_caption(source: &str, item: &Item, caption: &str) -> Result<String, String> {
    let props = match item {
        Item::Query(q) => &q.properties,
        Item::View(v) => &v.properties,
        Item::PermissionSet(p) => &p.properties,
        Item::Enum(e) => &e.properties,
        _ => return Err("caption edit is not valid for this object".into()),
    };
    let span = match item {
        Item::Query(q) => q.span,
        Item::View(v) => v.span,
        Item::PermissionSet(p) => p.span,
        Item::Enum(e) => e.span,
        _ => return Err("caption edit is not valid for this object".into()),
    };
    let quoted = format!("\"{}\"", caption.replace('\\', "\\\\").replace('"', "\\\""));
    if let Some(prop) = props.iter().find(|p| p.name == "caption") {
        return splice(source, prop.span.start as usize, prop.span.end as usize, &format!("caption = {quoted}"));
    }
    insert_after_open(source, span, &format!("    caption = {quoted};\n"))
}

fn insert_after_open(source: &str, span: bosc_syntax::Span, text: &str) -> Result<String, String> {
    let start = span.start as usize;
    let open = source[start..].find('{').ok_or_else(|| "object has no opening brace".to_string())? + start + 1;
    let prefix = if source[open..].starts_with('\n') { "" } else { "\n" };
    splice(source, open, open, &format!("{prefix}{text}"))
}

fn find_dataitem<'a>(items: &'a [bosc_syntax::DataItemDef], name: &str) -> Option<&'a bosc_syntax::DataItemDef> {
    for item in items {
        if item.name == name {
            return Some(item);
        }
        if let Some(found) = find_dataitem(&item.data_items, name) {
            return Some(found);
        }
    }
    None
}

fn add_query_column(source: &str, q: &bosc_syntax::QueryDef, op: &Value) -> Result<String, String> {
    let dataitem = req_str(op, "dataitem")?;
    let name = req_str(op, "name")?;
    let field = req_str(op, "field")?;
    let item = find_dataitem(&q.elements, &dataitem).ok_or_else(|| format!("dataitem '{dataitem}' was not found"))?;
    let agg = op.get("aggregation").and_then(|v| v.as_str()).filter(|s| !s.is_empty());
    let line = match agg {
        Some(func) => format!("            column({name}; {field}; {func}) {{}}\n"),
        None => format!("            column({name}; {field}) {{}}\n"),
    };
    insert_before_close(source, item.span, &line)
}

fn remove_query_column(source: &str, q: &bosc_syntax::QueryDef, op: &Value) -> Result<String, String> {
    let dataitem = req_str(op, "dataitem")?;
    let name = req_str(op, "name")?;
    let item = find_dataitem(&q.elements, &dataitem).ok_or_else(|| format!("dataitem '{dataitem}' was not found"))?;
    let col = item.columns.iter().find(|c| c.name == name).ok_or_else(|| format!("column '{name}' was not found"))?;
    let end = statement_end(source, col.span.end as usize);
    let (from, to) = line_span(source, col.span.start as usize, end);
    splice(source, from, to, "")
}

fn add_dataitem(source: &str, q: &bosc_syntax::QueryDef, op: &Value) -> Result<String, String> {
    let name = req_str(op, "name")?;
    let table = req_str(op, "table")?;
    let parent = op.get("parent").and_then(|v| v.as_str()).unwrap_or("");
    let join = op.get("join").and_then(|v| v.as_str()).unwrap_or("left");
    let condition = op.get("condition").and_then(|v| v.as_str()).unwrap_or("");
    let join_kw = if join.eq_ignore_ascii_case("inner") { "innerJoin" } else { "leftJoin" };
    let block = if condition.is_empty() {
        format!("        dataitem({name}; {table}) {{\n        }}\n")
    } else {
        format!("        dataitem({name}; {table}) {{\n            {join_kw} ({condition});\n        }}\n")
    };
    if parent.is_empty() {
        return insert_before_close(source, q.span, &block);
    }
    let item = find_dataitem(&q.elements, parent).ok_or_else(|| format!("dataitem '{parent}' was not found"))?;
    insert_before_close(source, item.span, &block)
}

fn remove_dataitem(source: &str, q: &bosc_syntax::QueryDef, op: &Value) -> Result<String, String> {
    let name = req_str(op, "name")?;
    let item = find_dataitem(&q.elements, &name).ok_or_else(|| format!("dataitem '{name}' was not found"))?;
    let (from, to) = line_span(source, item.span.start as usize, item.span.end as usize);
    splice(source, from, to, "")
}

fn set_call_list(source: &str, span: bosc_syntax::Span, keyword: &str, fields: &[String]) -> Result<String, String> {
    let rendered = format!("{keyword}({});", fields.join(", "));
    let region = &source[span.start as usize..span.end as usize];
    if let Some(rel) = region.find(keyword) {
        let abs = span.start as usize + rel;
        let end = statement_end(source, abs + keyword.len());
        return splice(source, abs, end, &rendered);
    }
    if fields.is_empty() {
        return Ok(source.to_string());
    }
    insert_before_close(source, span, &format!("    {rendered}\n"))
}

fn set_order_by(source: &str, q: &bosc_syntax::QueryDef, op: &Value) -> Result<String, String> {
    let items = op.get("items").and_then(|v| v.as_array()).ok_or_else(|| "items is required".to_string())?;
    let rendered: Vec<String> = items.iter().filter_map(|item| {
        let col = item.get("column")?.as_str()?;
        let asc = item.get("ascending").and_then(|v| v.as_bool()).unwrap_or(true);
        Some(if asc { col.to_string() } else { format!("{col} desc") })
    }).collect();
    set_call_list(source, q.span, "orderBy", &rendered)
}

fn set_view_select(source: &str, v: &bosc_syntax::ViewDef, op: &Value) -> Result<String, String> {
    let fields = req_strings(op, "fields")?;
    if let Some(first) = v.select_fields.first() {
        let last = v.select_fields.last().unwrap_or(first);
        let start = first.span.start as usize;
        let end = last.span.end as usize;
        let body = fields.join(",\n        ");
        return splice(source, start, end, &body);
    }
    insert_before_close(source, v.span, &format!("    select {{\n        {}\n    }}\n", fields.join(",\n        ")))
}

fn set_view_from(source: &str, v: &bosc_syntax::ViewDef, op: &Value) -> Result<String, String> {
    let table = req_str(op, "table")?;
    let region_start = v.span.start as usize;
    let region = &source[region_start..v.span.end as usize];
    let rel = region.find("from").ok_or_else(|| "view has no from clause".to_string())?;
    let abs = region_start + rel + 4;
    let rest = &source[abs..v.span.end as usize];
    let name_start = abs + rest.find(|c: char| !c.is_whitespace()).unwrap_or(0);
    let name_end = name_start + source[name_start..].find(|c: char| c.is_whitespace() || c == '{' || c == ';').unwrap_or(0);
    if &source[name_start..name_end] != v.source_table {
        return Err("view from clause does not match the parsed table".into());
    }
    splice(source, name_start, name_end, &table)
}

fn set_view_where(source: &str, v: &bosc_syntax::ViewDef, op: &Value) -> Result<String, String> {
    let filter = op.get("filter").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let region_start = v.span.start as usize;
    let region = &source[region_start..v.span.end as usize];
    if let Some(rel) = find_keyword(region, "where") {
        let abs = region_start + rel;
        let end = statement_end(source, abs + 5);
        if filter.is_empty() {
            let (from, to) = line_span(source, abs, end);
            return splice(source, from, to, "");
        }
        return splice(source, abs, end, &format!("where ({filter});"));
    }
    if filter.is_empty() {
        return Ok(source.to_string());
    }
    insert_before_close(source, v.span, &format!("    where ({filter});\n"))
}

fn find_keyword(region: &str, keyword: &str) -> Option<usize> {
    let mut search = 0;
    while let Some(rel) = region[search..].find(keyword) {
        let at = search + rel;
        let before_ok = at == 0 || !region.as_bytes()[at - 1].is_ascii_alphanumeric();
        let after = at + keyword.len();
        let after_ok = after >= region.len() || !region.as_bytes()[after].is_ascii_alphanumeric();
        if before_ok && after_ok {
            return Some(at);
        }
        search = at + keyword.len();
    }
    None
}

fn add_view_join(source: &str, v: &bosc_syntax::ViewDef, op: &Value) -> Result<String, String> {
    let table = req_str(op, "table")?;
    let condition = req_str(op, "condition")?;
    let join = op.get("join").and_then(|x| x.as_str()).unwrap_or("left");
    let kw = if join.eq_ignore_ascii_case("inner") { "innerJoin" } else { "leftJoin" };
    insert_before_close(source, v.span, &format!("    {kw} {table} on ({condition});\n"))
}

fn remove_view_join(source: &str, v: &bosc_syntax::ViewDef, op: &Value) -> Result<String, String> {
    let table = req_str(op, "table")?;
    let join = v.joins.iter().find(|j| j.target_table == table).ok_or_else(|| format!("join '{table}' was not found"))?;
    let end = statement_end(source, join.span.end as usize);
    let (from, to) = line_span(source, join.span.start as usize, end);
    splice(source, from, to, "")
}

fn permission_line(table: &str, actions: &str, filter: Option<&str>, exclude: &[String], original: &str) -> String {
    let prefix = if original.trim_start().starts_with("tabledata") { "tabledata " } else { "" };
    let mask = if actions.is_empty() { "R" } else { actions };
    if !exclude.is_empty() {
        let mut line = format!("{prefix}{table} = {mask} {{\n        exclude: [{}];", exclude.join(", "));
        if let Some(filter) = filter.filter(|s| !s.is_empty()) {
            line.push_str(&format!("\n        where ({filter});"));
        }
        line.push_str("\n    }");
        line
    } else if let Some(filter) = filter.filter(|s| !s.is_empty()) {
        format!("{prefix}{table} = {mask} where ({filter})")
    } else {
        format!("{prefix}{table} = {mask}")
    }
}

fn set_permission(source: &str, p: &bosc_syntax::PermissionSetDef, op: &Value) -> Result<String, String> {
    let table = req_str(op, "table")?;
    let perm = p.permissions.iter().find(|x| x.table_name == table).ok_or_else(|| format!("permission '{table}' was not found"))?;
    let actions = op.get("actions").and_then(|v| v.as_str()).unwrap_or("R");
    let filter = op.get("filter").and_then(|v| v.as_str());
    let exclude = op.get("exclude").and_then(|v| v.as_array()).map(|arr| {
        arr.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect::<Vec<_>>()
    }).unwrap_or_default();
    let original = slice(source, perm.span.start, perm.span.end);
    let rendered = permission_line(&table, actions, filter, &exclude, &original);
    splice(source, perm.span.start as usize, perm.span.end as usize, &rendered)
}

fn add_permission(source: &str, p: &bosc_syntax::PermissionSetDef, op: &Value) -> Result<String, String> {
    let table = req_str(op, "table")?;
    let actions = op.get("actions").and_then(|v| v.as_str()).unwrap_or("R");
    let line = format!("        {table} = {actions};\n");
    let region = &source[p.span.start as usize..p.span.end as usize];
    if let Some(rel) = region.find("permissions") {
        let block_start = p.span.start as usize + rel;
        if let Some(open) = source[block_start..p.span.end as usize].find('{') {
            let abs_open = block_start + open;
            // Insert before the permissions block close, not the object close.
            let close = matching_brace(source, abs_open).ok_or_else(|| "permissions block is not closed".to_string())?;
            return splice(source, close, close, &line);
        }
    }
    insert_before_close(source, p.span, &format!("    {table} = {actions};\n"))
}

fn matching_brace(source: &str, open: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut depth = 0i32;
    for (i, b) in bytes.iter().enumerate().skip(open) {
        if *b == b'{' { depth += 1; }
        if *b == b'}' {
            depth -= 1;
            if depth == 0 { return Some(i); }
        }
    }
    None
}

fn remove_permission(source: &str, p: &bosc_syntax::PermissionSetDef, op: &Value) -> Result<String, String> {
    let table = req_str(op, "table")?;
    let perm = p.permissions.iter().find(|x| x.table_name == table).ok_or_else(|| format!("permission '{table}' was not found"))?;
    let end = statement_end(source, perm.span.end as usize);
    let (from, to) = line_span(source, perm.span.start as usize, end);
    splice(source, from, to, "")
}

fn add_state(source: &str, span: bosc_syntax::Span, states: &[bosc_syntax::StateDef], op: &Value) -> Result<String, String> {
    let name = req_str(op, "name")?;
    let list_form = states.iter().any(|s| slice(source, s.span.start, s.span.end) == s.name);
    if list_form {
        let last = states.last().ok_or_else(|| "state list is empty".to_string())?;
        let insert_at = last.span.end as usize;
        return splice(source, insert_at, insert_at, &format!(", {name}"));
    }
    insert_before_close(source, span, &format!("    state {name} {{\n        allowModify: true;\n        allowDelete: true;\n    }}\n"))
}

fn remove_named_span(source: &str, span: Option<bosc_syntax::Span>, what: &str) -> Result<String, String> {
    let span = span.ok_or_else(|| format!("{what} was not found"))?;
    // List-form state: remove the name and one adjacent comma.
    let text = slice(source, span.start, span.end);
    if !text.contains(' ') && !text.contains('\n') && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        let mut from = span.start as usize;
        let mut to = span.end as usize;
        let bytes = source.as_bytes();
        if to < bytes.len() && bytes[to] == b',' {
            to += 1;
            if to < bytes.len() && bytes[to] == b' ' { to += 1; }
        } else if from > 0 {
            let mut i = from;
            while i > 0 && (bytes[i - 1] == b' ' || bytes[i - 1] == b'\t') { i -= 1; }
            if i > 0 && bytes[i - 1] == b',' { from = i - 1; }
        }
        return splice(source, from, to, "");
    }
    let end = statement_end(source, span.end as usize);
    let (from, to) = line_span(source, span.start as usize, end.max(span.end as usize));
    splice(source, from, to, "")
}

fn add_transition(source: &str, span: bosc_syntax::Span, op: &Value) -> Result<String, String> {
    let name = req_str(op, "name")?;
    let from = req_str(op, "from")?;
    let to = req_str(op, "to")?;
    insert_before_close(source, span, &format!("    transition {name} from {from} to {to};\n"))
}

fn set_state_flag(source: &str, states: &[bosc_syntax::StateDef], op: &Value) -> Result<String, String> {
    let name = req_str(op, "name")?;
    let flag = req_str(op, "flag")?;
    let value = op.get("value").and_then(|v| v.as_bool()).ok_or_else(|| "value is required".to_string())?;
    let state = states.iter().find(|s| s.name == name).ok_or_else(|| format!("state '{name}' was not found"))?;
    if let Some(prop) = state.properties.iter().find(|p| p.name == flag) {
        return splice(source, prop.span.start as usize, prop.span.end as usize, &format!("{flag}: {value}"));
    }
    if slice(source, state.span.start, state.span.end) == state.name {
        return Err("this state machine uses a state list; flags belong in Code".into());
    }
    insert_before_close(source, state.span, &format!("        {flag}: {value};\n"))
}

fn set_job_field(source: &str, job: &bosc_syntax::JobDef, op: &Value) -> Result<String, String> {
    let field = req_str(op, "field")?;
    let value = req_str(op, "value")?;
    let rendered = match field.as_str() {
        "enabled" => value.clone(),
        "timeout" => value.clone(),
        _ => format!("\"{}\"", value.replace('"', "\\\"")),
    };
    replace_assignment(source, job.span, &field, &rendered)
}

fn set_wasm_field(source: &str, plugin: &bosc_syntax::WasmPluginDef, op: &Value) -> Result<String, String> {
    let field = req_str(op, "field")?;
    let value = req_str(op, "value")?;
    let rendered = if field == "memoryLimit" { value } else { format!("\"{}\"", value.replace('"', "\\\"")) };
    replace_assignment(source, plugin.span, &field, &rendered)
}

fn set_metadata_field(source: &str, meta: &bosc_syntax::CustomMetadataDef, op: &Value) -> Result<String, String> {
    let field = req_str(op, "field")?;
    let value = req_str(op, "value")?;
    if let Some(prop) = meta.properties.iter().find(|p| p.name == field) {
        return splice(source, prop.span.start as usize, prop.span.end as usize, &format!("{field} = \"{}\"", value.replace('"', "\\\"")));
    }
    insert_before_close(source, meta.span, &format!("    {field}: String(250);\n"))
}

fn replace_assignment(source: &str, span: bosc_syntax::Span, field: &str, rendered: &str) -> Result<String, String> {
    let region_start = span.start as usize;
    let region = &source[region_start..span.end as usize];
    let rel = find_keyword(region, field).ok_or_else(|| format!("{field} was not found"))?;
    let abs = region_start + rel;
    let after = &source[abs + field.len()..span.end as usize];
    let eq = after.find(['=', ':']).ok_or_else(|| format!("{field} has no value"))?;
    let value_start = abs + field.len() + eq + 1;
    let value_start = value_start + source[value_start..].find(|c: char| !c.is_whitespace()).unwrap_or(0);
    let value_end = if source[value_start..].starts_with('"') {
        value_start + 1 + source[value_start + 1..].find('"').ok_or_else(|| "unterminated string".to_string())? + 1
    } else {
        value_start + source[value_start..].find(|c: char| c == ';' || c == '\n' || c == ',').unwrap_or(0)
    };
    splice(source, value_start, value_end, rendered)
}

fn lsp_query(req: &LspRequest) -> Result<Value, String> {
    let word = word_at(&req.source, req.line, req.column);
    if word.is_empty() {
        return Ok(json!({ "word": "", "locations": [] }));
    }
    let locations = identifier_locations(&req.source, &word);
    match req.action.as_str() {
        "definition" | "hover" => Ok(json!({
            "word": word,
            "locations": locations.iter().take(1).cloned().collect::<Vec<_>>(),
            "hover": format!("{word} in the open buffer"),
        })),
        "references" => Ok(json!({ "word": word, "locations": locations })),
        "rename" => {
            let new_name = req.new_name.clone().unwrap_or_default();
            if !new_name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                || !new_name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                return Err("new name must be an identifier".into());
            }
            let mut source = req.source.clone();
            for loc in locations.iter().rev() {
                let start = loc["start"].as_u64().unwrap_or(0) as usize;
                let end = loc["end"].as_u64().unwrap_or(0) as usize;
                source = splice(&source, start, end, &new_name)?;
            }
            Ok(json!({ "word": word, "new_name": new_name, "source": source, "locations": locations }))
        }
        other => Err(format!("unknown lsp action '{other}'")),
    }
}

fn word_at(source: &str, line: u32, column: u32) -> String {
    let mut current = 1u32;
    for text in source.split_inclusive('\n') {
        if current == line.max(1) {
            let col = column.saturating_sub(1) as usize;
            let bytes = text.as_bytes();
            if col > bytes.len() { return String::new(); }
            let mut start = col.min(bytes.len());
            while start > 0 && is_ident(bytes[start - 1]) { start -= 1; }
            let mut end = col.min(bytes.len());
            while end < bytes.len() && is_ident(bytes[end]) { end += 1; }
            return text.get(start..end).unwrap_or("").trim_end_matches('\n').to_string();
        }
        current += 1;
    }
    String::new()
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn identifier_locations(source: &str, word: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let bytes = source.as_bytes();
    let mut i = 0;
    let mut line = 1u32;
    let mut col = 1u32;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            line += 1;
            col = 1;
            i += 1;
            continue;
        }
        if source[i..].starts_with(word) {
            let before_ok = i == 0 || !is_ident(bytes[i - 1]);
            let after = i + word.len();
            let after_ok = after >= bytes.len() || !is_ident(bytes[after]);
            if before_ok && after_ok {
                out.push(json!({ "start": i, "end": after, "line": line, "column": col }));
            }
        }
        i += 1;
        col += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUERY: &str = r#"query VendorSpendAnalytics {
    caption = "Vendor Spend Analytics";

    elements {
        dataitem(v; Vendor) {
            column(vendorNo; no) {}
            column(vendorName; name) {}

            dataitem(po; PurchaseOrderHeader) {
                leftJoin (po.vendorNo == v.no);
                column(totalSpend; totalAmount; sum) {}
                column(orderCount; orderNo; count) {}
            }
        }
    }

    groupBy(v.no, v.name);
    orderBy(totalSpend desc);
}
"#;

    const VIEW: &str = r#"view ActiveVendorView {
    caption = "Active Vendors";
    select {
        no,
        name,
        tier,
        contactEmail
    }
    from Vendor
    where (isBlocked == false);
}
"#;

    const PERM: &str = r#"permissionset CoreAdmin {
    caption = "Core Platform Super Administrator";

    permissions = {
        CoreSetup = RIMD;
        User = RIMD;
    };
}
"#;

    const SM: &str = r#"statemachine PurchaseOrderWorkflow for PurchaseOrderHeader {
    initial: Draft;
    states: [Draft, PendingApproval, Approved, Ordered, Closed];

    transition submit from Draft to PendingApproval;
    transition approve from PendingApproval to Approved;
}
"#;

    #[test]
    fn query_parse_keeps_joins_and_does_not_require_a_rewrite() {
        let model = parse_object(QUERY, "test.procurement").expect("parse query");
        assert_eq!(model["kind"], "query");
        assert_eq!(model["elements"][0]["data_items"][0]["join_type"], "left");
        assert_eq!(model["elements"][0]["data_items"][0]["columns"][0]["aggregation"], "sum");
        assert_eq!(model["group_by"][0], "v.no");
        assert_eq!(model["order_by"][0]["column"], "totalSpend");
        assert_eq!(model["order_by"][0]["ascending"], false);
    }

    #[test]
    fn view_parse_keeps_select_from_where() {
        let model = parse_object(VIEW, "test.procurement").expect("parse view");
        assert_eq!(model["kind"], "view");
        assert_eq!(model["source_table"], "Vendor");
        assert_eq!(model["select_fields"].as_array().map(|a| a.len()), Some(4));
        assert!(model["where_filter"].as_str().unwrap_or("").contains("isBlocked"));
    }

    #[test]
    fn query_column_edit_keeps_join_and_comments_around_it() {
        let edited = apply_edit(QUERY, &json!({
            "op": "add_column",
            "dataitem": "v",
            "name": "vendorTier",
            "field": "tier"
        })).expect("add column");
        assert!(edited.contains("leftJoin (po.vendorNo == v.no);"));
        assert!(edited.contains("column(vendorTier; tier)"));
        assert!(edited.contains("groupBy(v.no, v.name);"));
        assert!(edited.starts_with("query VendorSpendAnalytics"));
        let again = parse_object(&edited, "test.procurement").expect("reparse");
        assert_eq!(again["kind"], "query");
        assert_eq!(again["elements"][0]["data_items"][0]["table_name"], "PurchaseOrderHeader");
    }

    #[test]
    fn view_where_edit_keeps_view_syntax() {
        let edited = apply_edit(VIEW, &json!({ "op": "set_where", "filter": "isBlocked == true" })).expect("where");
        assert!(edited.contains("view ActiveVendorView"));
        assert!(edited.contains("from Vendor"));
        assert!(edited.contains("where (isBlocked == true);"));
        assert!(!edited.contains("query "));
        assert!(!edited.contains("sourceTable"));
    }

    #[test]
    fn permission_edit_keeps_permissions_block() {
        let model = parse_object(PERM, "bos.core").expect("parse permission");
        assert_eq!(model["permissions"][0]["table_name"], "CoreSetup");
        assert_eq!(model["permissions"][0]["actions"], "RIMD");
        let edited = apply_edit(PERM, &json!({
            "op": "set_permission",
            "table": "User",
            "actions": "R"
        })).expect("set permission");
        assert!(edited.contains("permissions = {"));
        assert!(edited.contains("CoreSetup = RIMD;"));
        assert!(edited.contains("User = R"));
        assert!(edited.contains("caption = \"Core Platform Super Administrator\""));
    }

    #[test]
    fn state_machine_list_form_round_trips_without_reprint() {
        let model = parse_object(SM, "test.procurement").expect("parse state machine");
        assert_eq!(model["kind"], "statemachine");
        assert_eq!(model["list_form"], true);
        assert_eq!(model["states"].as_array().map(|a| a.len()), Some(5));
        let edited = apply_edit(SM, &json!({ "op": "add_state", "name": "Cancelled" })).expect("add state");
        assert!(edited.contains("states: [Draft, PendingApproval, Approved, Ordered, Closed, Cancelled]"));
        assert!(edited.contains("transition submit from Draft to PendingApproval;"));
        assert!(!edited.contains("allowModify"));
    }

    #[test]
    fn rename_replaces_identifier_occurrences() {
        let req = LspRequest {
            source: "table Vendor {\n    code: String(20);\n}\n".into(),
            line: 1,
            column: 8,
            action: "rename".into(),
            new_name: Some("Supplier".into()),
        };
        let out = lsp_query(&req).expect("rename");
        assert!(out["source"].as_str().unwrap_or("").contains("table Supplier"));
    }

    #[test]
    fn enum_caption_and_ordinal_edits_keep_other_values() {
        let source = "enum UserStatus {\n    Active;\n    Inactive;\n}\n";
        let captioned = apply_edit(source, &json!({ "op": "set_caption", "value": "User status" })).expect("caption");
        assert!(captioned.contains("caption = \"User status\""));
        assert!(captioned.contains("Inactive;"));
        let ordinal = apply_edit(&captioned, &json!({ "op": "set_enum_member", "name": "Active", "ordinal": 10 })).expect("ordinal");
        assert!(ordinal.contains("value(10, Active)"));
        assert!(!ordinal.contains("value(10, Active)(10, Active)"));
        assert!(ordinal.contains("Inactive;"));
        let rewritten = apply_edit(&ordinal, &json!({ "op": "set_enum_member", "name": "Active", "ordinal": 20 })).expect("rewrite");
        assert!(rewritten.contains("value(20, Active)"));
        assert!(!rewritten.contains("value(10, Active)"));
    }
}
