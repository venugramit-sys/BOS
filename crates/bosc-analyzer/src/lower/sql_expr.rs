use std::collections::HashSet;

use bosc_ir::*;
use bosc_syntax::ast::*;

use super::{format_expr, to_snake_case};

pub(super) fn escape_sql_str(s: &str) -> String {
    s.replace('\'', "''")
}

pub(super) fn format_sql_literal(expr: &Expr) -> Option<String> {
    match expr {
        Expr::StringLit(s) => Some(format!("'{}'", escape_sql_str(s))),
        Expr::IntLit(n) => Some(n.to_string()),
        Expr::DecimalLit(d) => Some(d.clone()),
        Expr::BoolLit(b) => Some(if *b { "TRUE".to_string() } else { "FALSE".to_string() }),
        Expr::NullLit => Some("NULL".to_string()),
        _ => None,
    }
}

fn lower_sql_rhs_value(expr: &Expr, default_table: &str, snake_aliases: bool) -> String {
    if let Some(lit) = format_sql_literal(expr) {
        return lit;
    }
    match expr {
        Expr::Ident(s) => {
            if s == "currentUserId" || s == "user_id" {
                "NULLIF(current_setting('bos.current_user_id', true), '')::uuid".to_string()
            } else if s == "currentTenantId" || s == "tenant_id" {
                "NULLIF(current_setting('bos.current_tenant_id', true), '')::uuid".to_string()
            } else if snake_aliases {
                format!("\"{}\"", to_snake_case(s))
            } else {
                format!("\"{}\"", s)
            }
        }
        Expr::MemberAccess { object, member } => {
            let obj_name = format_expr(object);
            let tbl = if obj_name == "this" || obj_name == "rec" {
                default_table.to_string()
            } else if snake_aliases {
                to_snake_case(&obj_name)
            } else {
                obj_name
            };
            format!("\"{}\".\"{}\"", tbl, to_snake_case(member))
        }
        Expr::Unary {
            op: UnaryOp::Neg,
            operand,
        } => format!("-{}", lower_sql_rhs_value(operand, default_table, snake_aliases)),
        Expr::Binary { left, op, right } => {
            let op_str = match op {
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                _ => return lower_expr_to_sql_filter_impl(expr, default_table, snake_aliases),
            };
            format!(
                "({} {} {})",
                lower_sql_rhs_value(left, default_table, snake_aliases),
                op_str,
                lower_sql_rhs_value(right, default_table, snake_aliases)
            )
        }
        _ => format_expr(expr),
    }
}

fn lower_expr_to_sql_filter_impl(expr: &Expr, table_name: &str, snake_aliases: bool) -> String {
    match expr {
        Expr::Binary { left, op, right } => {
            match op {
                BinaryOp::And => {
                    return format!(
                        "({} AND {})",
                        lower_expr_to_sql_filter_impl(left, table_name, snake_aliases),
                        lower_expr_to_sql_filter_impl(right, table_name, snake_aliases)
                    );
                }
                BinaryOp::Or => {
                    return format!(
                        "({} OR {})",
                        lower_expr_to_sql_filter_impl(left, table_name, snake_aliases),
                        lower_expr_to_sql_filter_impl(right, table_name, snake_aliases)
                    );
                }
                BinaryOp::Eq | BinaryOp::NotEq
                    if matches!(**right, Expr::NullLit) || matches!(**left, Expr::NullLit) =>
                {
                    let target = if matches!(**right, Expr::NullLit) { left } else { right };
                    let target_sql = match &**target {
                        Expr::Ident(s) => format!("\"{}\".\"{}\"", table_name, to_snake_case(s)),
                        Expr::MemberAccess { .. } => {
                            lower_sql_rhs_value(target, table_name, snake_aliases)
                        }
                        other => lower_sql_rhs_value(other, table_name, snake_aliases),
                    };
                    let pred = if *op == BinaryOp::Eq { "IS NULL" } else { "IS NOT NULL" };
                    return format!("{target_sql} {pred}");
                }
                BinaryOp::In => {
                    let left_sql = match &**left {
                        Expr::Ident(s) => format!("\"{}\".\"{}\"", table_name, to_snake_case(s)),
                        other => lower_sql_rhs_value(other, table_name, snake_aliases),
                    };
                    if let Expr::ArrayLit(items) = &**right {
                        if items.is_empty() {
                            return "FALSE".to_string();
                        }
                        let rendered: Vec<String> = items
                            .iter()
                            .map(|item| lower_sql_rhs_value(item, table_name, snake_aliases))
                            .collect();
                        return format!("{left_sql} IN ({})", rendered.join(", "));
                    }
                    let rhs_sql = lower_sql_rhs_value(right, table_name, snake_aliases);
                    return format!("{left_sql} = ANY({rhs_sql})");
                }
                _ => {}
            }

            let left_str = match &**left {
                Expr::Ident(s) => format!("\"{}\".\"{}\"", table_name, to_snake_case(s)),
                Expr::MemberAccess { object, member } => {
                    let obj_name = format_expr(object);
                    let tbl = if obj_name == "this" || obj_name == "rec" {
                        table_name.to_string()
                    } else if snake_aliases {
                        to_snake_case(&obj_name)
                    } else {
                        obj_name
                    };
                    format!("\"{}\".\"{}\"", tbl, to_snake_case(member))
                }
                _ => lower_sql_rhs_value(left, table_name, snake_aliases),
            };
            let right_str = lower_sql_rhs_value(right, table_name, snake_aliases);
            let op_str = match op {
                BinaryOp::Eq => "=",
                BinaryOp::NotEq => "<>",
                BinaryOp::Lt => "<",
                BinaryOp::Lte => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::Gte => ">=",
                BinaryOp::And => "AND",
                BinaryOp::Or => "OR",
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::In => "IN",
            };
            format!("{left_str} {op_str} {right_str}")
        }
        Expr::Unary {
            op: UnaryOp::Not,
            operand,
        } => format!(
            "NOT ({})",
            lower_expr_to_sql_filter_impl(operand, table_name, snake_aliases)
        ),
        _ => lower_sql_rhs_value(expr, table_name, snake_aliases),
    }
}

pub(in crate::lower) fn lower_expr_to_sql_filter(expr: &Expr, table_name: &str) -> String {
    lower_expr_to_sql_filter_impl(expr, table_name, true)
}

pub(in crate::lower) fn lower_query_expr_to_sql(expr: &Expr, default_alias: &str) -> String {
    lower_expr_to_sql_filter_impl(expr, default_alias, false)
}

/// Column on the FlowField's target table (left side of a filter term).
fn filter_target_column(expr: &Expr, target_table: &str) -> Result<String, String> {
    match expr {
        Expr::Ident(s) => Ok(format!("\"{}\".\"{}\"", target_table, to_snake_case(s))),
        Expr::MemberAccess { object, member } => match &**object {
            Expr::Ident(obj) if obj == "this" || obj == "rec" => Err(format!(
                "'{obj}.{member}' refers to this record; put the target table's field on the left, e.g. `customerNo == {obj}.{member}`"
            )),
            Expr::Ident(obj) if to_snake_case(obj) == target_table || obj == target_table => {
                Ok(format!("\"{}\".\"{}\"", target_table, to_snake_case(member)))
            }
            Expr::Ident(obj) => Err(format!(
                "'{obj}.{member}' is not a column of target table '{target_table}'; write `{member}` or `{target_table}.{member}`"
            )),
            _ => Err(format!(
                "'{}' is not a column reference; use `field` or `Table.field`",
                format_expr(expr)
            )),
        },
        other => Err(format!(
            "the left side of a FlowField filter term must be a column of the target table, found '{}'",
            format_expr(other)
        )),
    }
}

/// Value side of a filter term: a literal, a column of the parent record, or a known SQL clock function.
fn filter_value(expr: &Expr, parent_table: &str) -> Result<String, String> {
    if let Some(lit) = format_sql_literal(expr) {
        return Ok(lit);
    }
    match expr {
        Expr::Ident(s) => Ok(format!("\"{}\".\"{}\"", parent_table, to_snake_case(s))),
        Expr::MemberAccess { object, member } => match &**object {
            Expr::Ident(obj) if obj == "this" || obj == "rec" => {
                Ok(format!("\"{}\".\"{}\"", parent_table, to_snake_case(member)))
            }
            Expr::Ident(obj) => Ok(format!("\"{}\".\"{}\"", to_snake_case(obj), to_snake_case(member))),
            _ => Err(format!("'{}' is not a column reference", format_expr(expr))),
        },
        Expr::Unary { op: UnaryOp::Neg, operand } => match &**operand {
            Expr::IntLit(n) => Ok(format!("-{n}")),
            Expr::DecimalLit(d) => Ok(format!("-{d}")),
            other => Err(format!("cannot negate '{}' in a FlowField filter", format_expr(other))),
        },
        Expr::Call { callee, args } if args.is_empty() => match &**callee {
            Expr::Ident(name) => match name.as_str() {
                "now" | "autoNow" => Ok("NOW()".to_string()),
                "today" | "autoDate" => Ok("CURRENT_DATE".to_string()),
                _ => Err(format!("function '{name}()' is not supported in a FlowField filter; use now() or today()")),
            },
            other => Err(format!("'{}' is not a supported function call", format_expr(other))),
        },
        other => Err(format!(
            "'{}' is not a supported FlowField filter value; use a literal, a field of this record, now() or today()",
            format_expr(other)
        )),
    }
}

/// Lowers a FlowField `where { ... }` filter to a SQL predicate. Every shape that is not explicitly
/// supported is an error: a filter must never silently widen to every row.
pub(in crate::lower) fn lower_filter_to_sql(
    filter: &Expr,
    target_table: &str,
    parent_table: &str,
) -> Result<String, String> {
    match filter {
        Expr::Binary { op: BinaryOp::And, left, right } => Ok(format!(
            "({} AND {})",
            lower_filter_to_sql(left, target_table, parent_table)?,
            lower_filter_to_sql(right, target_table, parent_table)?
        )),
        Expr::Binary { op: BinaryOp::Or, left, right } => Ok(format!(
            "({} OR {})",
            lower_filter_to_sql(left, target_table, parent_table)?,
            lower_filter_to_sql(right, target_table, parent_table)?
        )),
        Expr::Unary { op: UnaryOp::Not, operand } => Ok(format!(
            "NOT ({})",
            lower_filter_to_sql(operand, target_table, parent_table)?
        )),
        Expr::Binary { left, op, right }
            if (*op == BinaryOp::Eq || *op == BinaryOp::NotEq)
                && (matches!(**right, Expr::NullLit) || matches!(**left, Expr::NullLit)) =>
        {
            let target = if matches!(**right, Expr::NullLit) { left } else { right };
            if matches!(**target, Expr::NullLit) {
                return Err("`null == null` is not a FlowField filter".to_string());
            }
            let target_sql = filter_target_column(target, target_table)?;
            let pred = if *op == BinaryOp::Eq { "IS NULL" } else { "IS NOT NULL" };
            Ok(format!("{target_sql} {pred}"))
        }
        Expr::Binary { left, op: BinaryOp::In, right } => {
            let left_str = filter_target_column(left, target_table)?;
            let Expr::ArrayLit(items) = &**right else {
                return Err(format!(
                    "`in` needs a list such as `status in [\"Open\", \"Released\"]`, found '{}'",
                    format_expr(right)
                ));
            };
            if items.is_empty() {
                return Ok("FALSE".to_string());
            }
            let vals = items
                .iter()
                .map(|item| filter_value(item, parent_table))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(format!("{left_str} IN ({})", vals.join(", ")))
        }
        Expr::Binary { left, op, right } => {
            let op_str = match op {
                BinaryOp::Eq => "=",
                BinaryOp::NotEq => "<>",
                BinaryOp::Lt => "<",
                BinaryOp::Lte => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::Gte => ">=",
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => {
                    return Err(format!(
                        "'{}' is arithmetic, not a condition; compare it with a value",
                        format_expr(filter)
                    ));
                }
                BinaryOp::And | BinaryOp::Or | BinaryOp::In => {
                    return Err(format!("operator in '{}' is not supported here", format_expr(filter)));
                }
            };
            let left_str = filter_target_column(left, target_table)?;
            let right_str = filter_value(right, parent_table)?;
            Ok(format!("{left_str} {op_str} {right_str}"))
        }
        Expr::Ident(_) | Expr::MemberAccess { .. } => {
            Ok(format!("{} = TRUE", filter_target_column(filter, target_table)?))
        }
        other => Err(format!(
            "'{}' is not a supported FlowField filter; use comparisons, `in [...]`, null tests, &&, || and !",
            format_expr(other)
        )),
    }
}

pub(in crate::lower) fn lower_view_select_expr(expr: &Expr) -> String {
    if let Some(lit) = format_sql_literal(expr) {
        return lit;
    }
    match expr {
        Expr::Ident(s) => format!("\"{}\"", to_snake_case(s)),
        Expr::MemberAccess { object, member } => format!(
            "\"{}\".\"{}\"",
            to_snake_case(&format_expr(object)),
            to_snake_case(member)
        ),
        Expr::Call { callee, args } => {
            let fn_name = format_expr(callee).to_ascii_uppercase();
            let rendered_args: Vec<String> = args.iter().map(lower_view_select_expr).collect();
            format!("{fn_name}({})", rendered_args.join(", "))
        }
        Expr::Binary { left, op, right } => {
            let op_str = match op {
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::Eq => "=",
                BinaryOp::NotEq => "<>",
                BinaryOp::Lt => "<",
                BinaryOp::Lte => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::Gte => ">=",
                BinaryOp::And => "AND",
                BinaryOp::Or => "OR",
                BinaryOp::In => "IN",
            };
            format!(
                "({} {} {})",
                lower_view_select_expr(left),
                op_str,
                lower_view_select_expr(right)
            )
        }
        Expr::Unary {
            op: UnaryOp::Neg,
            operand,
        } => format!("-{}", lower_view_select_expr(operand)),
        _ => format_expr(expr),
    }
}

fn append_dataitem_sql(
    elem: &DataItemIR,
    is_root: bool,
    from_clause: &mut String,
    join_clauses: &mut Vec<String>,
    select_clauses: &mut Vec<String>,
    where_clauses: &mut Vec<String>,
    known_aliases: &mut HashSet<String>,
) {
    known_aliases.insert(elem.name.clone());
    if is_root {
        *from_clause = format!("\"{}\" AS \"{}\"", elem.table_name, elem.name);
    } else {
        let jt = elem.join_type.as_deref().unwrap_or("LEFT JOIN");
        let jc = elem.join_condition.as_deref().unwrap_or("TRUE");
        join_clauses.push(format!(
            "{} \"{}\" AS \"{}\" ON {}",
            jt, elem.table_name, elem.name, jc
        ));
    }

    for col in &elem.columns {
        let col_expr = if let Some(agg) = &col.aggregation {
            format!(
                "{}(\"{}\".\"{}\") AS \"{}\"",
                agg, elem.name, col.source_field, col.name
            )
        } else {
            format!("\"{}\".\"{}\" AS \"{}\"", elem.name, col.source_field, col.name)
        };
        select_clauses.push(col_expr);
    }

    if let Some(filt) = &elem.filter {
        where_clauses.push(filt.clone());
    }

    for child in &elem.data_items {
        append_dataitem_sql(
            child,
            false,
            from_clause,
            join_clauses,
            select_clauses,
            where_clauses,
            known_aliases,
        );
    }
}

pub(in crate::lower) fn generate_query_sql(
    elements: &[DataItemIR],
    group_by: &[String],
    having: Option<&str>,
    order_by: &[(String, bool)],
) -> String {
    let mut select_clauses = Vec::new();
    let mut from_clause = String::new();
    let mut join_clauses = Vec::new();
    let mut where_clauses = Vec::new();
    let mut known_aliases = HashSet::new();

    for (idx, elem) in elements.iter().enumerate() {
        append_dataitem_sql(
            elem,
            idx == 0,
            &mut from_clause,
            &mut join_clauses,
            &mut select_clauses,
            &mut where_clauses,
            &mut known_aliases,
        );
    }

    let mut sql = format!("SELECT {}\nFROM {}", select_clauses.join(", "), from_clause);
    if !join_clauses.is_empty() {
        sql.push_str(&format!("\n{}", join_clauses.join("\n")));
    }
    if !where_clauses.is_empty() {
        sql.push_str(&format!("\nWHERE {}", where_clauses.join(" AND ")));
    }
    if !group_by.is_empty() {
        let group_cols: Vec<String> = group_by
            .iter()
            .map(|col| {
                if let Some((alias, fld)) = col.split_once('.') {
                    let alias_ident = if known_aliases.contains(alias) {
                        alias.to_string()
                    } else {
                        to_snake_case(alias)
                    };
                    format!("\"{}\".\"{}\"", alias_ident, to_snake_case(fld))
                } else {
                    format!("\"{}\"", to_snake_case(col))
                }
            })
            .collect();
        sql.push_str(&format!("\nGROUP BY {}", group_cols.join(", ")));
    }
    if let Some(h) = having {
        sql.push_str(&format!("\nHAVING {}", h));
    }
    if !order_by.is_empty() {
        let ord_strs: Vec<String> = order_by
            .iter()
            .map(|(col, asc)| format!("\"{}\" {}", col, if *asc { "ASC" } else { "DESC" }))
            .collect();
        sql.push_str(&format!("\nORDER BY {}", ord_strs.join(", ")));
    }

    sql
}
