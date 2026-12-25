//! SSRS-subset report expression evaluator for native BosLayout.
//!
//! Supported (leading `=` optional):
//! - `Fields!Name.Value` / bare field name / `[Name]`
//! - `Parameters!Name.Value`
//! - `Globals!PageNumber` / `Globals!TotalPages` / `Globals.PageNumber`
//! - `Sum|Count|Avg|Min|Max(Fields!X.Value)` over provided scope rows
//! - `Sum|Count|...(Fields!X.Value, "GroupField")` scoped to rows matching current record's group field
//! - `First(Fields!X.Value)`, `Lookup(source, destField, resultField)` over scope rows
//! - `IIF(cond, a, b)`, `IsNothing(x)`
//! - arithmetic `+ - * /`, string `&` / `+` concat, string/number literals

use rust_decimal::Decimal;
use serde_json::Value;
use std::collections::HashMap;
use std::str::FromStr;

#[derive(Debug, Clone, Default)]
pub struct ExprContext<'a> {
    pub record: Option<&'a HashMap<String, Value>>,
    pub parameters: Option<&'a HashMap<String, Value>>,
    pub scope_rows: Option<&'a [Value]>,
    pub page_number: usize,
    pub total_pages: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprValue {
    Null,
    Bool(bool),
    Number(Decimal),
    Str(String),
}

impl ExprValue {
    pub fn as_display(&self) -> String {
        match self {
            ExprValue::Null => String::new(),
            ExprValue::Bool(b) => b.to_string(),
            // Keep Decimal's scale (e.g. 20.00) for report money/subtotal fidelity.
            ExprValue::Number(n) => n.to_string(),
            ExprValue::Str(s) => s.clone(),
        }
    }

    fn as_bool(&self) -> bool {
        match self {
            ExprValue::Null => false,
            ExprValue::Bool(b) => *b,
            ExprValue::Number(n) => !n.is_zero(),
            ExprValue::Str(s) => !s.is_empty() && !s.eq_ignore_ascii_case("false"),
        }
    }

    fn as_number(&self) -> Option<Decimal> {
        match self {
            ExprValue::Number(n) => Some(*n),
            ExprValue::Str(s) => Decimal::from_str(s.trim()).ok(),
            ExprValue::Bool(b) => Some(if *b { Decimal::ONE } else { Decimal::ZERO }),
            ExprValue::Null => None,
        }
    }
}

pub fn eval_report_expr(expr: &str, ctx: &ExprContext<'_>) -> Result<ExprValue, String> {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return Ok(ExprValue::Str(String::new()));
    }
    // Quoted literal caption
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        return Ok(ExprValue::Str(trimmed[1..trimmed.len() - 1].to_string()));
    }
    // Leading `=` ⇒ strict mode: unknown Fields!/forms fail loudly (no silent string fallback).
    let strict = trimmed.starts_with('=');
    let body = trimmed.trim_start_matches('=').trim();
    parse_or_eval(body, ctx, strict)
}

fn parse_or_eval(body: &str, ctx: &ExprContext<'_>, strict: bool) -> Result<ExprValue, String> {
    let body = body.trim();
    if body.len() >= 2 && body.starts_with('"') && body.ends_with('"') {
        return Ok(ExprValue::Str(body[1..body.len() - 1].to_string()));
    }
    // Fast-path globals
    let compact = body.replace(' ', "");
    if matches!(
        compact.as_str(),
        "Globals!PageNumber"
            | "Globals.PageNumber"
            | "PageNumber"
            | "pageNo"
            | "Globals!PageNumber.Value"
    ) {
        return Ok(ExprValue::Number(Decimal::from(ctx.page_number as u64)));
    }
    if matches!(
        compact.as_str(),
        "Globals!TotalPages" | "Globals.TotalPages" | "TotalPages" | "Globals!TotalPages.Value"
    ) {
        return Ok(match ctx.total_pages {
            Some(n) => ExprValue::Number(Decimal::from(n as u64)),
            None => ExprValue::Str("{TotalPages}".into()),
        });
    }
    if compact == "Globals.PageOf" || compact == "PageOf" {
        return Ok(ExprValue::Str("{PageOf}".into()));
    }

    if let Some(v) = try_aggregate(body, ctx)? {
        return Ok(v);
    }
    if let Some(v) = try_first(body, ctx)? {
        return Ok(v);
    }
    if let Some(v) = try_lookup(body, ctx, strict)? {
        return Ok(v);
    }
    if let Some(v) = try_iif(body, ctx, strict)? {
        return Ok(v);
    }
    if let Some(v) = try_is_nothing(body, ctx, strict)? {
        return Ok(v);
    }
    if let Some(v) = try_fields_or_params(body, ctx, strict)? {
        return Ok(v);
    }
    if let Some(v) = try_binary(body, ctx, strict)? {
        return Ok(v);
    }
    // Bare identifier / record lookup
    if let Some(rec) = ctx.record {
        if let Some(v) = lookup_field(rec, body) {
            return Ok(json_to_expr(v));
        }
        if strict && is_simple_ident(body) {
            return Err(format!("unknown field '{body}' in report expression"));
        }
    } else if strict && is_simple_ident(body) {
        return Err(format!("unknown field '{body}' (no current record)"));
    }
    // Numeric / bool literal
    if let Ok(n) = Decimal::from_str(body) {
        return Ok(ExprValue::Number(n));
    }
    if body.eq_ignore_ascii_case("true") {
        return Ok(ExprValue::Bool(true));
    }
    if body.eq_ignore_ascii_case("false") {
        return Ok(ExprValue::Bool(false));
    }
    if strict && looks_like_expr_form(body) {
        return Err(format!("invalid report expression '{body}'"));
    }
    Ok(ExprValue::Str(body.to_string()))
}

fn is_simple_ident(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn looks_like_expr_form(s: &str) -> bool {
    s.contains('!')
        || s.contains('(')
        || s.contains(')')
        || s.contains('&')
        || s.contains('+')
        || s.contains('-')
        || s.contains('*')
        || s.contains('/')
}

fn json_to_expr(v: &Value) -> ExprValue {
    match v {
        Value::Null => ExprValue::Null,
        Value::Bool(b) => ExprValue::Bool(*b),
        Value::Number(n) => Decimal::from_str(&n.to_string())
            .map(ExprValue::Number)
            .unwrap_or_else(|_| ExprValue::Str(n.to_string())),
        // Keep original string form for captions/subtotals (avoid forcing numeric normalize).
        Value::String(s) => ExprValue::Str(s.clone()),
        other => ExprValue::Str(other.to_string()),
    }
}

fn lookup_field<'a>(rec: &'a HashMap<String, Value>, name: &str) -> Option<&'a Value> {
    let clean = name
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim();
    let short = clean.rsplit('.').next().unwrap_or(clean);
    rec.get(clean)
        .or_else(|| rec.get(short))
        .or_else(|| {
            rec.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(short))
                .map(|(_, v)| v)
        })
}

fn extract_bang_name(body: &str, prefix: &str) -> Option<String> {
    let t = body.trim();
    let rest = if let Some(r) = t.strip_prefix(prefix) {
        r
    } else {
        return None;
    };
    let name = rest
        .split('.')
        .next()?
        .trim()
        .trim_end_matches(')')
        .to_string();
    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

fn try_fields_or_params(
    body: &str,
    ctx: &ExprContext<'_>,
    strict: bool,
) -> Result<Option<ExprValue>, String> {
    if let Some(name) = extract_bang_name(body, "Fields!") {
        // Missing Fields! → Null (SSRS-like) so IsNothing / IIF keep working.
        let Some(rec) = ctx.record else {
            let _ = strict;
            return Ok(Some(ExprValue::Null));
        };
        return Ok(Some(
            lookup_field(rec, &name)
                .map(json_to_expr)
                .unwrap_or(ExprValue::Null),
        ));
    }
    if let Some(name) = extract_bang_name(body, "Parameters!") {
        let Some(params) = ctx.parameters else {
            return if strict {
                Err(format!("Parameters!{name}.Value requires report parameters"))
            } else {
                Ok(Some(ExprValue::Null))
            };
        };
        return match params
            .get(&name)
            .or_else(|| {
                params
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(&name))
                    .map(|(_, v)| v)
            })
            .map(json_to_expr)
        {
            Some(v) => Ok(Some(v)),
            None if strict => Err(format!("unknown parameter '{name}'")),
            None => Ok(Some(ExprValue::Null)),
        };
    }
    Ok(None)
}

fn try_is_nothing(
    body: &str,
    ctx: &ExprContext<'_>,
    strict: bool,
) -> Result<Option<ExprValue>, String> {
    let t = body.trim();
    let Some(inner) = t
        .strip_prefix("IsNothing(")
        .or_else(|| t.strip_prefix("isnothing("))
        .and_then(|s| s.strip_suffix(')'))
    else {
        return Ok(None);
    };
    let v = parse_or_eval(inner.trim(), ctx, strict)?;
    Ok(Some(ExprValue::Bool(match v {
        ExprValue::Null => true,
        ExprValue::Str(s) if s.is_empty() => true,
        _ => false,
    })))
}

fn try_iif(
    body: &str,
    ctx: &ExprContext<'_>,
    strict: bool,
) -> Result<Option<ExprValue>, String> {
    let t = body.trim();
    let lower = t.to_ascii_lowercase();
    if !lower.starts_with("iif(") || !t.ends_with(')') {
        return Ok(None);
    }
    let inner = &t[4..t.len() - 1];
    let parts = split_top_commas(inner);
    if parts.len() != 3 {
        return Err(format!(
            "IIF expects 3 arguments (cond, a, b), got {}",
            parts.len()
        ));
    }
    let cond = parse_or_eval(parts[0].trim(), ctx, strict)?;
    if cond.as_bool() {
        Ok(Some(parse_or_eval(parts[1].trim(), ctx, strict)?))
    } else {
        Ok(Some(parse_or_eval(parts[2].trim(), ctx, strict)?))
    }
}

fn scoped_rows<'a>(ctx: &'a ExprContext<'a>, scope_name: Option<&str>) -> Vec<&'a Value> {
    let all = ctx.scope_rows.unwrap_or(&[]);
    let Some(name) = scope_name.map(|s| s.trim().trim_matches('"').trim_matches('\'')).filter(|s| !s.is_empty()) else {
        return all.iter().collect();
    };
    let Some(rec) = ctx.record else {
        return all.iter().collect();
    };
    let Some(want) = lookup_field(rec, name).map(json_to_expr) else {
        return all.iter().collect();
    };
    let want_disp = want.as_display();
    all.iter()
        .filter(|row| {
            row.as_object()
                .and_then(|obj| {
                    let map: HashMap<_, _> =
                        obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                    lookup_field(&map, name).map(json_to_expr)
                })
                .map(|v| v.as_display() == want_disp)
                .unwrap_or(false)
        })
        .collect()
}

fn try_aggregate(body: &str, ctx: &ExprContext<'_>) -> Result<Option<ExprValue>, String> {
    let t = body.trim();
    let funcs = ["Sum", "Count", "Avg", "Min", "Max"];
    for func in funcs {
        let prefix = format!("{func}(");
        if t.len() > prefix.len()
            && t[..prefix.len()].eq_ignore_ascii_case(&prefix)
            && t.ends_with(')')
        {
            let inner = &t[prefix.len()..t.len() - 1];
            let parts = split_top_commas(inner);
            if parts.is_empty() {
                return Err(format!("{func}() requires a field argument"));
            }
            if parts.len() > 2 {
                return Err(format!(
                    "{func} expects 1 or 2 arguments (field[, \"GroupField\"]), got {}",
                    parts.len()
                ));
            }
            let field = field_name_from_agg_arg(parts[0].trim());
            let scope = parts.get(1).map(|s| s.trim());
            let rows = scoped_rows(ctx, scope);
            let mut nums: Vec<Decimal> = Vec::new();
            let mut count = 0usize;
            for row in rows {
                count += 1;
                if let Some(obj) = row.as_object() {
                    let map: HashMap<_, _> =
                        obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                    if let Some(v) = lookup_field(&map, &field) {
                        if let Some(n) = json_to_expr(v).as_number() {
                            nums.push(n);
                        }
                    }
                }
            }
            let out = match func.to_ascii_lowercase().as_str() {
                "count" => ExprValue::Number(Decimal::from(count as u64)),
                "sum" => ExprValue::Number(nums.iter().copied().sum()),
                "avg" => {
                    if nums.is_empty() {
                        ExprValue::Null
                    } else {
                        let s: Decimal = nums.iter().copied().sum();
                        ExprValue::Number(s / Decimal::from(nums.len() as u64))
                    }
                }
                "min" => ExprValue::Number(nums.into_iter().min().unwrap_or(Decimal::ZERO)),
                "max" => ExprValue::Number(nums.into_iter().max().unwrap_or(Decimal::ZERO)),
                _ => unreachable!(),
            };
            return Ok(Some(out));
        }
    }
    Ok(None)
}

fn try_first(body: &str, ctx: &ExprContext<'_>) -> Result<Option<ExprValue>, String> {
    let t = body.trim();
    let prefix = "First(";
    if t.len() <= prefix.len()
        || !t[..prefix.len()].eq_ignore_ascii_case(prefix)
        || !t.ends_with(')')
    {
        return Ok(None);
    }
    let inner = &t[prefix.len()..t.len() - 1];
    let parts = split_top_commas(inner);
    if parts.len() != 1 || parts[0].trim().is_empty() {
        return Err(format!(
            "First expects 1 argument (field), got {}",
            parts.iter().filter(|p| !p.trim().is_empty()).count()
        ));
    }
    let field = field_name_from_agg_arg(parts[0].trim());
    for row in ctx.scope_rows.unwrap_or(&[]) {
        if let Some(obj) = row.as_object() {
            let map: HashMap<_, _> = obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            if let Some(v) = lookup_field(&map, &field) {
                let ev = json_to_expr(v);
                if !matches!(ev, ExprValue::Null) {
                    return Ok(Some(ev));
                }
            }
        }
    }
    Ok(Some(ExprValue::Null))
}

fn try_lookup(
    body: &str,
    ctx: &ExprContext<'_>,
    strict: bool,
) -> Result<Option<ExprValue>, String> {
    let t = body.trim();
    let prefix = "Lookup(";
    if t.len() <= prefix.len()
        || !t[..prefix.len()].eq_ignore_ascii_case(prefix)
        || !t.ends_with(')')
    {
        return Ok(None);
    }
    let inner = &t[prefix.len()..t.len() - 1];
    let parts = split_top_commas(inner);
    if parts.len() != 3 {
        return Err(format!(
            "Lookup expects 3 arguments (source, destField, resultField), got {}",
            parts.len()
        ));
    }
    let source = parse_or_eval(parts[0].trim(), ctx, strict)?;
    let dest_field = field_name_from_agg_arg(parts[1].trim());
    let result_field = field_name_from_agg_arg(parts[2].trim());
    if dest_field.is_empty() || result_field.is_empty() {
        return Err("Lookup destField and resultField must be non-empty".into());
    }
    let want = source.as_display();
    for row in ctx.scope_rows.unwrap_or(&[]) {
        if let Some(obj) = row.as_object() {
            let map: HashMap<_, _> = obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            let dest = lookup_field(&map, &dest_field)
                .map(json_to_expr)
                .unwrap_or(ExprValue::Null);
            if dest.as_display() == want {
                return Ok(Some(
                    lookup_field(&map, &result_field)
                        .map(json_to_expr)
                        .unwrap_or(ExprValue::Null),
                ));
            }
        }
    }
    Ok(Some(ExprValue::Null))
}

fn field_name_from_agg_arg(arg: &str) -> String {
    if let Some(name) = extract_bang_name(arg, "Fields!") {
        return name;
    }
    arg.trim()
        .trim_start_matches('=')
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim()
        .to_string()
}

fn try_binary(
    body: &str,
    ctx: &ExprContext<'_>,
    strict: bool,
) -> Result<Option<ExprValue>, String> {
    // Split on top-level & + - * /
    for (op, is_concat) in [("&", true), ("+", false), ("-", false), ("*", false), ("/", false)] {
        if let Some((l, r)) = split_top_op(body, op) {
            let left = parse_or_eval(l.trim(), ctx, strict)?;
            let right = parse_or_eval(r.trim(), ctx, strict)?;
            if is_concat || (op == "+" && (matches!(left, ExprValue::Str(_)) || matches!(right, ExprValue::Str(_))))
            {
                return Ok(Some(ExprValue::Str(format!(
                    "{}{}",
                    left.as_display(),
                    right.as_display()
                ))));
            }
            let ln = left.as_number().ok_or_else(|| {
                format!(
                    "left operand of '{op}' is not numeric (got '{}') in '{body}'",
                    left.as_display()
                )
            })?;
            let rn = right.as_number().ok_or_else(|| {
                format!(
                    "right operand of '{op}' is not numeric (got '{}') in '{body}'",
                    right.as_display()
                )
            })?;
            let n = match op {
                "+" => ln + rn,
                "-" => ln - rn,
                "*" => ln * rn,
                "/" => {
                    if rn.is_zero() {
                        return Err(format!("division by zero in '{body}'"));
                    }
                    ln / rn
                }
                _ => unreachable!(),
            };
            return Ok(Some(ExprValue::Number(n)));
        }
    }
    Ok(None)
}

fn split_top_commas(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut depth = 0i32;
    let mut in_str = false;
    for (i, ch) in s.char_indices() {
        match ch {
            '"' => in_str = !in_str,
            '(' if !in_str => depth += 1,
            ')' if !in_str => depth -= 1,
            ',' if !in_str && depth == 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

fn split_top_op<'a>(s: &'a str, op: &str) -> Option<(&'a str, &'a str)> {
    let mut depth = 0i32;
    let mut in_str = false;
    let bytes = s.as_bytes();
    let op_b = op.as_bytes();
    let mut i = 0;
    // Prefer rightmost for + - to keep left-assoc simple via recursive left eval
    let mut last = None;
    while i + op_b.len() <= bytes.len() {
        let ch = bytes[i] as char;
        if ch == '"' {
            in_str = !in_str;
            i += 1;
            continue;
        }
        if !in_str {
            if ch == '(' {
                depth += 1;
            } else if ch == ')' {
                depth -= 1;
            } else if depth == 0 && bytes[i..].starts_with(op_b) {
                // skip unary +/-
                if (op == "+" || op == "-") && i == 0 {
                    i += 1;
                    continue;
                }
                last = Some(i);
            }
        }
        i += 1;
    }
    last.map(|idx| (&s[..idx], &s[idx + op.len()..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_globals_iif_sum() {
        let mut rec = HashMap::new();
        rec.insert("amount".into(), serde_json::json!("10"));
        rec.insert("name".into(), serde_json::json!("Acme"));
        let rows = vec![
            serde_json::json!({"amount": "10"}),
            serde_json::json!({"amount": "20"}),
        ];
        let ctx = ExprContext {
            record: Some(&rec),
            parameters: None,
            scope_rows: Some(&rows),
            page_number: 2,
            total_pages: Some(5),
        };
        assert_eq!(
            eval_report_expr("=Fields!amount.Value", &ctx)
                .unwrap()
                .as_display(),
            "10"
        );
        assert_eq!(
            eval_report_expr("=Globals!PageNumber", &ctx)
                .unwrap()
                .as_display(),
            "2"
        );
        assert_eq!(
            eval_report_expr("=Sum(Fields!amount.Value)", &ctx)
                .unwrap()
                .as_display(),
            "30"
        );
        assert_eq!(
            eval_report_expr("=IIF(IsNothing(Fields!missing.Value), \"n/a\", Fields!name.Value)", &ctx)
                .unwrap()
                .as_display(),
            "n/a"
        );
        assert_eq!(
            eval_report_expr("=\"Hello \" & Fields!name.Value", &ctx)
                .unwrap()
                .as_display(),
            "Hello Acme"
        );
    }

    #[test]
    fn scoped_sum_first_and_lookup() {
        let mut rec = HashMap::new();
        rec.insert("region".into(), serde_json::json!("West"));
        rec.insert("sku".into(), serde_json::json!("A1"));
        let rows = vec![
            serde_json::json!({"region": "West", "amount": "10", "sku": "A1", "name": "Alpha"}),
            serde_json::json!({"region": "West", "amount": "5", "sku": "A2", "name": "Beta"}),
            serde_json::json!({"region": "East", "amount": "100", "sku": "B1", "name": "Gamma"}),
        ];
        let ctx = ExprContext {
            record: Some(&rec),
            parameters: None,
            scope_rows: Some(&rows),
            page_number: 1,
            total_pages: Some(1),
        };
        assert_eq!(
            eval_report_expr("=Sum(Fields!amount.Value, \"region\")", &ctx)
                .unwrap()
                .as_display(),
            "15"
        );
        assert_eq!(
            eval_report_expr("=First(Fields!name.Value)", &ctx)
                .unwrap()
                .as_display(),
            "Alpha"
        );
        assert_eq!(
            eval_report_expr("=Lookup(Fields!sku.Value, Fields!sku.Value, Fields!name.Value)", &ctx)
                .unwrap()
                .as_display(),
            "Alpha"
        );
        assert!(
            eval_report_expr("=Sum(Fields!amount.Value, \"region\", \"extra\")", &ctx).is_err(),
            "extra aggregate args must fail loudly"
        );
    }

    #[test]
    fn strict_eq_unknown_field_and_arity_errors() {
        let mut rec = HashMap::new();
        rec.insert("amount".into(), serde_json::json!("10"));
        let ctx = ExprContext {
            record: Some(&rec),
            parameters: None,
            scope_rows: None,
            page_number: 1,
            total_pages: Some(1),
        };
        // Fields!missing → Null (not string); bare unknown ident with `=` fails.
        assert!(matches!(
            eval_report_expr("=Fields!missing.Value", &ctx).unwrap(),
            ExprValue::Null
        ));
        let err = eval_report_expr("=noSuchField", &ctx).expect_err("unknown ident");
        assert!(err.contains("unknown field"), "{err}");
        let err = eval_report_expr("=Lookup(Fields!amount.Value, sku)", &ctx).expect_err("arity");
        assert!(err.contains("Lookup expects 3"), "{err}");
        let err = eval_report_expr("=First()", &ctx).expect_err("first arity");
        assert!(err.contains("First expects 1"), "{err}");
        let err = eval_report_expr("=\"x\" * 2", &ctx).expect_err("type");
        assert!(err.contains("not numeric"), "{err}");
        // Without leading `=`, bare captions still stringify.
        assert_eq!(
            eval_report_expr("missing", &ctx).unwrap().as_display(),
            "missing"
        );
    }
}
