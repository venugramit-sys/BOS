//! Structural guards for designer edits.
//!
//! A designer insert may add exactly one control, action, or property, and nothing else. Re-parsing the
//! whole file after a splice is not enough: text such as `} } table Evil { ... } page X { layout {` still
//! parses. These guards therefore
//! 1. parse the inserted snippet on its own as exactly one construct (`bosc_syntax` strict entry points),
//! 2. after the splice, compare the before/after programs: the top-level objects (kind and name, in order)
//!    must be identical, every untouched object must be unchanged except for source positions, and the
//!    edited object may differ only by the one inserted node.

use bosc_syntax::{
    parse_page_action_snippet, parse_page_control_snippet, parse_program_strict, parse_single_expression, Item,
    Lexer, Program, TokenKind,
};
use serde_json::Value;
use std::fmt;

/// Why a designer edit was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditRejection {
    /// The inserted text is not exactly one control / action / property.
    Snippet { expected: &'static str, reason: String },
    /// The set of top-level objects (kind, name, order) changed.
    ObjectsChanged { before: Vec<String>, after: Vec<String> },
    /// An object other than the edited one changed, or the edited one changed beyond the insertion point.
    StructureChanged { object: String, reason: String },
    /// A field of a report designer operation is not a plain identifier / value / expression.
    InvalidField { field: &'static str, value: String, reason: String },
    /// The source did not parse before or after the edit.
    Source(String),
}

impl fmt::Display for EditRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Snippet { expected, reason } => write!(f, "inserted text must be exactly one {expected}: {reason}"),
            Self::ObjectsChanged { before, after } => write!(
                f,
                "edit would change the objects in this file (before: [{}], after: [{}])",
                before.join(", "),
                after.join(", ")
            ),
            Self::StructureChanged { object, reason } => write!(f, "edit would change '{object}' beyond the edited node: {reason}"),
            Self::InvalidField { field, value, reason } => write!(f, "invalid {field} '{value}': {reason}"),
            Self::Source(msg) => write!(f, "edit produced invalid source: {msg}"),
        }
    }
}

impl std::error::Error for EditRejection {}

impl From<EditRejection> for String {
    fn from(e: EditRejection) -> Self {
        e.to_string()
    }
}

/// Which page tree an insert targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsertTree {
    Layout,
    Actions,
}

impl InsertTree {
    fn key(self) -> &'static str {
        match self {
            Self::Layout => "controls",
            Self::Actions => "actions",
        }
    }
}

/// Parses `text` as exactly one page control or action and returns its position-free JSON form.
pub fn check_page_snippet(text: &str, tree: InsertTree) -> Result<Value, EditRejection> {
    let parsed = match tree {
        InsertTree::Layout => parse_page_control_snippet(text).map(|c| to_value(&c)),
        InsertTree::Actions => parse_page_action_snippet(text).map(|a| to_value(&a)),
    };
    let expected = match tree {
        InsertTree::Layout => "page control",
        InsertTree::Actions => "page action",
    };
    match parsed {
        Ok(Ok(v)) => Ok(normalize(v)),
        Ok(Err(reason)) => Err(EditRejection::Snippet { expected, reason }),
        Err(e) => Err(EditRejection::Snippet { expected, reason: e.to_string() }),
    }
}

fn to_value<T: serde::Serialize>(v: &T) -> Result<Value, String> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

/// Drops source positions and whitespace inside raw script bodies so values compare by structure.
fn normalize(v: Value) -> Value {
    match v {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .filter(|(k, _)| !matches!(k.as_str(), "span" | "body_line" | "body_column"))
                .map(|(k, v)| {
                    let v = match (k.as_str(), v) {
                        ("raw_source", Value::String(s)) => Value::String(s.split_whitespace().collect()),
                        (_, other) => normalize(other),
                    };
                    (k, v)
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(normalize).collect()),
        other => other,
    }
}

fn parse(src: &str) -> Result<Program, EditRejection> {
    parse_program_strict(src).map_err(|e| EditRejection::Source(e.to_string()))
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
        Item::Menu(_) => "menu",
        Item::Report(_) => "report",
        Item::ReportExtension(_) => "reportextension",
        Item::CustomMetadata(_) => "custommetadata",
        Item::Job(_) => "job",
        Item::WasmPlugin(_) => "wasmplugin",
    }
}

fn signature(p: &Program) -> Vec<String> {
    p.items.iter().map(|i| format!("{} {}", item_kind(i), i.name())).collect()
}

/// Checks that `before` and `after` declare the same top-level objects and that every object except
/// `edited` is unchanged apart from source positions. Returns the normalized before/after JSON of the
/// edited object.
fn compare_programs(
    before: &Program,
    after: &Program,
    edited: &str,
    kinds: &[&str],
) -> Result<(Value, Value), EditRejection> {
    let (sb, sa) = (signature(before), signature(after));
    if sb != sa {
        return Err(EditRejection::ObjectsChanged { before: sb, after: sa });
    }
    let mut edited_pair = None;
    for (b, a) in before.items.iter().zip(&after.items) {
        let vb = normalize(to_value(b).map_err(EditRejection::Source)?);
        let va = normalize(to_value(a).map_err(EditRejection::Source)?);
        if edited_pair.is_none() && kinds.contains(&item_kind(b)) && b.name().eq_ignore_ascii_case(edited) {
            edited_pair = Some((vb, va));
        } else if vb != va {
            return Err(EditRejection::StructureChanged {
                object: a.name().to_string(),
                reason: "an object that was not edited changed".to_string(),
            });
        }
    }
    edited_pair.ok_or_else(|| EditRejection::Source(format!("'{edited}' is not defined in this source")))
}

/// The single object payload inside an `Item` JSON value (`{"Page": {...}}` -> `{...}`).
fn payload(v: &Value) -> Option<&serde_json::Map<String, Value>> {
    v.as_object().and_then(|m| m.values().next()).and_then(Value::as_object)
}

/// `after` equals `before` with exactly `inserted` added once somewhere in the tree (any depth,
/// descending through `children`).
fn is_single_insertion(before: &[Value], after: &[Value], inserted: &Value) -> bool {
    if after.len() == before.len() + 1 {
        return (0..after.len()).any(|i| {
            after[i] == *inserted && after[..i].iter().chain(&after[i + 1..]).eq(before.iter())
        });
    }
    if after.len() != before.len() {
        return false;
    }
    let mut differing = before.iter().zip(after).filter(|(b, a)| b != a);
    let Some((b, a)) = differing.next() else { return false };
    if differing.next().is_some() {
        return false;
    }
    let (Some(bm), Some(am)) = (b.as_object(), a.as_object()) else { return false };
    let same_except_children = bm.len() == am.len()
        && bm.iter().all(|(k, v)| k == "children" || am.get(k) == Some(v));
    let empty = Vec::new();
    let bc = bm.get("children").and_then(Value::as_array).unwrap_or(&empty);
    let ac = am.get("children").and_then(Value::as_array).unwrap_or(&empty);
    same_except_children && is_single_insertion(bc, ac, inserted)
}

/// Verifies a page insert: `inserted` (from [`check_page_snippet`]) was added exactly once to `tree` of
/// page or page extension `page`, and nothing else in the file changed.
pub fn check_page_insert(
    before_src: &str,
    after_src: &str,
    page: &str,
    tree: InsertTree,
    inserted: &Value,
) -> Result<(), EditRejection> {
    let (vb, va) = compare_programs(&parse(before_src)?, &parse(after_src)?, page, PAGE_KINDS)?;
    let (Some(pb), Some(pa)) = (payload(&vb), payload(&va)) else {
        return Err(EditRejection::Source(format!("'{page}' is not a page")));
    };
    let key = tree.key();
    for (k, v) in pb {
        if k != key && pa.get(k) != Some(v) {
            return Err(EditRejection::StructureChanged { object: page.to_string(), reason: format!("'{k}' changed") });
        }
    }
    let empty = Vec::new();
    let tb = pb.get(key).and_then(Value::as_array).unwrap_or(&empty);
    let ta = pa.get(key).and_then(Value::as_array).unwrap_or(&empty);
    if is_single_insertion(tb, ta, inserted) {
        Ok(())
    } else {
        Err(EditRejection::StructureChanged {
            object: page.to_string(),
            reason: "the inserted text did not become exactly one new node at the insertion point".to_string(),
        })
    }
}

pub const PAGE_KINDS: &[&str] = &["page", "pageextension"];
pub const REPORT_KINDS: &[&str] = &["report", "reportextension"];

/// Verifies an edit that may change the edited object freely (property edits, deletes, moves, report
/// edits) but must leave every other top-level object, and the object list itself, unchanged.
/// `kinds` names the object kinds the edited object may have ([`PAGE_KINDS`], [`REPORT_KINDS`]).
pub fn check_objects_unchanged(
    before_src: &str,
    after_src: &str,
    edited: &str,
    kinds: &[&str],
) -> Result<(), EditRejection> {
    compare_programs(&parse(before_src)?, &parse(after_src)?, edited, kinds).map(|_| ())
}

/// `true` for a plain identifier (`SalesLine`, `line_no`, `_x1`).
pub fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub(crate) fn require_identifier(field: &'static str, value: &str) -> Result<(), EditRejection> {
    if is_identifier(value) {
        Ok(())
    } else {
        Err(EditRejection::InvalidField {
            field,
            value: value.to_string(),
            reason: "must be a plain identifier (letters, digits, '_')".to_string(),
        })
    }
}

/// Property key: identifier segments separated by '.'.
pub(crate) fn require_property_name(field: &'static str, value: &str) -> Result<(), EditRejection> {
    if !value.is_empty() && value.split('.').all(is_identifier) {
        Ok(())
    } else {
        Err(EditRejection::InvalidField {
            field,
            value: value.to_string(),
            reason: "must be a property name such as caption or link.field".to_string(),
        })
    }
}

/// A value fragment written into source as-is: it must lex cleanly, contain no `;`, `{` or `}` token,
/// and have balanced parentheses and brackets, so it cannot end the current declaration.
pub(crate) fn require_value_fragment(field: &'static str, value: &str) -> Result<(), EditRejection> {
    let invalid = |reason: String| EditRejection::InvalidField { field, value: value.to_string(), reason };
    let tokens = Lexer::new(value).tokenize().map_err(|e| invalid(e.to_string()))?;
    let mut depth: i32 = 0;
    for t in &tokens {
        match t.kind {
            TokenKind::Semicolon | TokenKind::OpenBrace | TokenKind::CloseBrace => {
                return Err(invalid("must be a single value without ';', '{' or '}'".to_string()));
            }
            TokenKind::OpenParen | TokenKind::OpenBracket => depth += 1,
            TokenKind::CloseParen | TokenKind::CloseBracket => {
                depth -= 1;
                if depth < 0 {
                    return Err(invalid("unbalanced ')' or ']'".to_string()));
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        return Err(invalid("unbalanced '(' or '['".to_string()));
    }
    Ok(())
}

/// Type reference such as `Code`, `Decimal(18, 2)` or `Record Customer`: identifiers, integers,
/// parentheses and commas only.
pub(crate) fn require_type_name(field: &'static str, value: &str) -> Result<(), EditRejection> {
    let invalid = |reason: String| EditRejection::InvalidField { field, value: value.to_string(), reason };
    let tokens = Lexer::new(value).tokenize().map_err(|e| invalid(e.to_string()))?;
    let mut depth: i32 = 0;
    let mut saw_ident = false;
    for t in &tokens {
        match &t.kind {
            TokenKind::Eof | TokenKind::Comma | TokenKind::IntLit(_) => {}
            TokenKind::OpenParen => depth += 1,
            TokenKind::CloseParen => {
                depth -= 1;
                if depth < 0 {
                    return Err(invalid("unbalanced ')'".to_string()));
                }
            }
            _ => {
                let text = value.get(t.span.start as usize..t.span.end as usize).unwrap_or("");
                if !is_identifier(text) {
                    return Err(invalid("must be a type name such as Code or Decimal(18, 2)".to_string()));
                }
                saw_ident = true;
            }
        }
    }
    if depth != 0 || !saw_ident {
        return Err(invalid("must be a type name such as Code or Decimal(18, 2)".to_string()));
    }
    Ok(())
}

pub(crate) fn require_expression(field: &'static str, value: &str) -> Result<(), EditRejection> {
    parse_single_expression(value).map(|_| ()).map_err(|e| EditRejection::InvalidField {
        field,
        value: value.to_string(),
        reason: e.to_string(),
    })
}
