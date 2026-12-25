use crate::RuntimeError;

pub fn sanitize_identifier(ident: &str) -> Result<String, RuntimeError> {
    let clean = ident.trim();

    if clean.is_empty() {
        return Err(RuntimeError::SecurityError(
            "SQL identifier cannot be empty".to_string(),
        ));
    }

    if clean
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
    {
        Ok(clean.to_string())
    } else {
        Err(RuntimeError::SecurityError(format!(
            "Invalid characters in SQL identifier: '{}'",
            ident
        )))
    }
}

/// Columns the runtime owns; client patches can never overwrite them.

pub(crate) const SYSTEM_WRITE_PROTECTED: &[&str] = &[
    "_system_version",
    "system_version",
    "systemversion",
    "_id",
    "id",
    "_tenant_id",
    "tenant_id",
    "tenantid",
    "_company_id",
    "company_id",
    "companyid",
    "_created_at",
    "created_at",
    "createdat",
    "_created_by",
    "created_by",
    "createdby",
    "_updated_at",
    "updated_at",
    "updatedat",
    "_updated_by",
    "updated_by",
    "updatedby",
    "_system_messages",
    "system_messages",
    "systemmessages",
    "_messages",
    "messages",
];

/// Parsed physical table reference supporting `"schema"."table"`, `schema.table`,
/// `company$table`, and `table`, with every identifier segment validated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PhysicalTableRef {
    pub schema: Option<String>,
    pub table: String,
}

impl PhysicalTableRef {
    pub(crate) fn parse(physical: &str) -> Result<Self, RuntimeError> {
        let trimmed = physical.trim();
        if let Some((raw_schema, raw_table)) = trimmed.split_once('.') {
            let s_clean = raw_schema.trim().trim_matches('"');
            let t_clean = raw_table.trim().trim_matches('"');
            let safe_schema = sanitize_identifier(s_clean)?;
            let safe_table = sanitize_identifier(t_clean)?;
            Ok(Self {
                schema: Some(safe_schema),
                table: safe_table,
            })
        } else {
            let t_clean = trimmed.trim_matches('"');
            let safe_table = sanitize_identifier(t_clean)?;
            Ok(Self {
                schema: None,
                table: safe_table,
            })
        }
    }

    pub(crate) fn quoted(&self) -> String {
        match &self.schema {
            Some(schema) => format!("\"{}\".\"{}\"", schema, self.table),
            None => format!("\"{}\"", self.table),
        }
    }
}

/// Quote a resolved physical table name; schema-qualified names are parsed and quoted per segment.
pub(crate) fn quote_physical(physical: &str) -> String {
    match PhysicalTableRef::parse(physical) {
        Ok(r) => r.quoted(),
        Err(_) => {
            if physical.starts_with('"') {
                physical.to_string()
            } else {
                format!("\"{}\"", physical)
            }
        }
    }
}

/// Single source of truth for privileged roles that bypass object-level permission and
/// field-exclusion checks and may apply schema. Used by the HTTP engine, the sandbox
/// bridge, and the schema-apply gate so the three cannot drift apart.
pub(crate) fn is_privileged_role(roles: &[String]) -> bool {
    roles.iter().any(|r| {
        matches!(
            r.trim().to_ascii_lowercase().as_str(),
            "admin"
                | "administrator"
                | "super"
                | "super_admin"
                | "superadmin"
                | "system"
                | "systemworker"
                | "global admin"
                | "global_admin"
        )
    })
}

/// Query and view access. Execute allows the object. Otherwise every source table
/// must be readable. An object with no source table is denied.
pub(crate) fn named_object_permitted(execute: bool, source_reads: &[bool]) -> bool {
    if execute {
        return true;
    }
    !source_reads.is_empty() && source_reads.iter().all(|allowed| *allowed)
}

/// Pure permission decision shared by the HTTP engine (`check_permission`) and the
/// sandbox bridge. Grants come only from permission sets whose name matches one of the
/// caller's roles — never from unrelated sets. Admin bypass is handled by callers before
/// this is reached. Keeping one function prevents the two enforcement points from drifting.
pub(crate) fn permission_granted(
    parsed_sets: &[bosc_ir::PermissionSetIR],
    roles: &[String],
    entity: &str,
    action: &str,
) -> bool {
    let entity = entity.trim();
    if crate::capability::is_entry_point_object(entity, action) {
        return true;
    }
    for ps in parsed_sets
        .iter()
        .filter(|ps| roles.iter().any(|r| r.eq_ignore_ascii_case(&ps.name)))
    {
        if action.eq_ignore_ascii_case("execute") {
            if ps.execute.iter().any(|cu| cu.eq_ignore_ascii_case(entity)) {
                return true;
            }
            for perm in &ps.permissions {
                let matches_entity = perm.table_name.eq_ignore_ascii_case(entity)
                    || perm.sql_table_name.eq_ignore_ascii_case(entity);
                if matches_entity
                    && (perm.can_read || perm.can_insert || perm.can_modify || perm.can_delete)
                {
                    return true;
                }
            }
            continue;
        }
        for perm in &ps.permissions {
            let matches_entity = perm.table_name.eq_ignore_ascii_case(entity)
                || perm.sql_table_name.eq_ignore_ascii_case(entity);
            if matches_entity {
                let allowed = match action.to_ascii_lowercase().as_str() {
                    "read" => perm.can_read,
                    "insert" => perm.can_insert,
                    "modify" | "update" => perm.can_modify,
                    "delete" => perm.can_delete,
                    _ => false,
                };
                if allowed {
                    return true;
                }
            }
        }
    }
    false
}

/// Evaluate active `(is_muting, actions, exclude_fields)` rows matched from dynamic
/// `security_policy` / `security_policy_rule` / `security_binding` records.
pub(crate) fn evaluate_policy_rule_rows(
    rows: &[(bool, String, String)],
    action: &str,
) -> (Option<bool>, Vec<String>) {
    let action_char = match action.trim().to_ascii_lowercase().as_str() {
        "read" | "r" => 'R',
        "insert" | "i" => 'I',
        "modify" | "update" | "m" => 'M',
        "delete" | "d" => 'D',
        "execute" | "x" => 'X',
        other => other.chars().next().map(|c| c.to_ascii_uppercase()).unwrap_or('R'),
    };

    let mut muted = false;
    let mut granted = false;
    let mut excluded_fields: Vec<String> = Vec::new();

    for (is_muting, actions, exclude_csv) in rows {
        let act_upper = actions.trim().to_ascii_uppercase();
        if act_upper != "*" && !act_upper.contains(action_char) {
            continue;
        }
        if *is_muting {
            muted = true;
        } else {
            granted = true;
            for field in exclude_csv.split(',') {
                let clean = field.trim().to_ascii_lowercase();
                if !clean.is_empty() && !excluded_fields.contains(&clean) {
                    excluded_fields.push(clean);
                }
            }
        }
    }

    if muted {
        (Some(false), excluded_fields)
    } else if granted {
        (Some(true), excluded_fields)
    } else {
        (None, excluded_fields)
    }
}

/// Render a JSON value as an escaped SQL literal whose type PostgreSQL infers from the target column.

pub(crate) fn bind_json_arg(
    args: &mut sqlx::postgres::PgArguments,
    v: &serde_json::Value,
) -> Result<(), RuntimeError> {
    use sqlx::Arguments;
    let added = match v {
        serde_json::Value::Null => args.add(Option::<String>::None),
        serde_json::Value::Bool(b) => args.add(*b),
        serde_json::Value::String(s) => args.add(s.clone()),
        serde_json::Value::Number(n) => {
            let text = n.to_string();
            match text.parse::<rust_decimal::Decimal>() {
                Ok(dec) => args.add(dec),
                Err(_) => args.add(text),
            }
        }
        other => args.add(other.clone()),
    };
    added.map_err(|e| RuntimeError::Internal(e.to_string()))
}

pub(crate) fn sql_literal(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => format!("'{}'", s.replace('\'', "''")),

        serde_json::Value::Number(n) => n.to_string(),

        serde_json::Value::Bool(b) => {
            if *b {
                "TRUE".to_string()
            } else {
                "FALSE".to_string()
            }
        }

        serde_json::Value::Null => "NULL".to_string(),

        other => format!("'{}'::jsonb", other.to_string().replace('\'', "''")),
    }
}

pub(crate) fn cast_literal(literal: &str, value: &serde_json::Value, sql_type: &str) -> String {
    let Some(text) = value.as_str() else {
        return literal.to_string();
    };
    let upper = sql_type.trim().to_ascii_uppercase();
    let kind = upper.split('(').next().unwrap_or(upper.as_str()).trim();
    match kind {
        "UUID" => format!("'{}'::uuid", text.replace('\'', "''")),
        "DATE" => format!("'{}'::date", text.replace('\'', "''")),
        kind if kind.starts_with("TIMESTAMP") => format!("'{}'::timestamptz", text.replace('\'', "''")),
        "NUMERIC" | "DECIMAL" | "INTEGER" | "BIGINT" | "SMALLINT" | "INT" | "INT4" | "INT8" | "FLOAT" | "DOUBLE" | "REAL"
            if text.trim().parse::<rust_decimal::Decimal>().is_ok() =>
        {
            text.trim().to_string()
        }
        _ => literal.to_string(),
    }
}

pub(crate) fn typed_sql_literal(literal: &str) -> Option<(&str, &str)> {
    for cast in ["uuid", "date", "timestamptz"] {
        let suffix = format!("::{cast}");
        let Some(body) = literal.strip_suffix(&suffix) else {
            continue;
        };
        let body = body.strip_prefix('\'')?.strip_suffix('\'')?;
        return Some((body, cast));
    }
    None
}

/// Turn `:name` markers in a compiler-built SELECT into `$n` bindings.

pub(crate) fn bind_named_query(
    sql: &str,
    params: &serde_json::Value,
) -> Result<(String, Vec<serde_json::Value>), RuntimeError> {
    let trimmed = sql.trim().trim_end_matches(';').trim();

    if trimmed.is_empty() {
        return Err(RuntimeError::Internal(
            "The query has no SQL to run".to_string(),
        ));
    }

    if trimmed.contains(';') {
        return Err(RuntimeError::SecurityError(
            "A query runs one statement".to_string(),
        ));
    }

    let head = trimmed
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_uppercase();

    if head != "SELECT" && head != "WITH" {
        return Err(RuntimeError::SecurityError(
            "A query runs a SELECT".to_string(),
        ));
    }

    let map = params.as_object();

    let chars: Vec<char> = trimmed.chars().collect();

    let mut out = String::new();

    let mut bound = Vec::new();

    let mut i = 0;

    while i < chars.len() {
        // Skip single-quoted SQL string literals ('...' with '' escapes)
        if chars[i] == '\'' {
            out.push(chars[i]);
            i += 1;
            while i < chars.len() {
                out.push(chars[i]);
                if chars[i] == '\'' {
                    i += 1;
                    if i < chars.len() && chars[i] == '\'' {
                        out.push(chars[i]);
                        i += 1;
                        continue;
                    }
                    break;
                }
                i += 1;
            }
            continue;
        }

        // Skip double-quoted SQL identifiers ("..." with "" escapes)
        if chars[i] == '"' {
            out.push(chars[i]);
            i += 1;
            while i < chars.len() {
                out.push(chars[i]);
                if chars[i] == '"' {
                    i += 1;
                    if i < chars.len() && chars[i] == '"' {
                        out.push(chars[i]);
                        i += 1;
                        continue;
                    }
                    break;
                }
                i += 1;
            }
            continue;
        }

        // Skip -- line comments
        if chars[i] == '-' && i + 1 < chars.len() && chars[i + 1] == '-' {
            while i < chars.len() && chars[i] != '\n' {
                out.push(chars[i]);
                i += 1;
            }
            continue;
        }

        // Skip /* ... */ block comments
        if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            out.push('/');
            out.push('*');
            i += 2;
            while i < chars.len() {
                if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                    out.push('*');
                    out.push('/');
                    i += 2;
                    break;
                }
                out.push(chars[i]);
                i += 1;
            }
            continue;
        }

        if chars[i] == ':' && i + 1 < chars.len() && chars[i + 1] == ':' {
            out.push(':');

            out.push(':');

            i += 2;

            continue;
        }

        if chars[i] == ':'
            && i + 1 < chars.len()
            && (chars[i + 1].is_ascii_alphabetic() || chars[i + 1] == '_')
        {
            let mut j = i + 1;

            while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
                j += 1;
            }

            let name: String = chars[i + 1..j].iter().collect();

            let value = map
                .and_then(|m| m.get(&name))
                .cloned()
                .unwrap_or(serde_json::Value::Null);

            bound.push(value);

            out.push('$');

            out.push_str(&bound.len().to_string());

            i = j;

            continue;
        }

        out.push(chars[i]);

        i += 1;
    }

    Ok((out, bound))
}

pub fn to_snake_case(s: &str) -> String {
    bosc_ir::to_snake_case(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_table_ref_parses_all_strategies_and_rejects_injection() {
        let plain = PhysicalTableRef::parse("customer").unwrap();
        assert_eq!(plain.schema, None);
        assert_eq!(plain.table, "customer");
        assert_eq!(plain.quoted(), "\"customer\"");

        let tpc = PhysicalTableRef::parse("acme$customer").unwrap();
        assert_eq!(tpc.schema, None);
        assert_eq!(tpc.table, "acme$customer");
        assert_eq!(tpc.quoted(), "\"acme$customer\"");

        let spc = PhysicalTableRef::parse("\"comp_acme\".\"customer\"").unwrap();
        assert_eq!(spc.schema.as_deref(), Some("comp_acme"));
        assert_eq!(spc.table, "customer");
        assert_eq!(spc.quoted(), "\"comp_acme\".\"customer\"");

        assert!(PhysicalTableRef::parse("customer; DROP TABLE users").is_err());
        assert!(PhysicalTableRef::parse("comp_acme.bad\"tbl").is_err());
    }

    #[test]
    fn bind_named_query_ignores_colons_inside_quotes_and_comments() {
        let sql = "SELECT 'status:active' AS tag, \"col:id\" FROM customer WHERE code = :cust_code AND amt = :min_amt::numeric -- :ignored";
        let params = serde_json::json!({ "cust_code": "C001", "min_amt": 50 });
        let (bound_sql, vals) = bind_named_query(sql, &params).unwrap();
        assert!(bound_sql.contains("'status:active'"), "{bound_sql}");
        assert!(bound_sql.contains("\"col:id\""), "{bound_sql}");
        assert!(bound_sql.contains("code = $1 AND amt = $2::numeric"), "{bound_sql}");
        assert!(bound_sql.contains("-- :ignored"), "{bound_sql}");
        assert_eq!(vals.len(), 2);
    }
}

