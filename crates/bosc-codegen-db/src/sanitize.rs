use crate::PostgresGenerator;

impl PostgresGenerator {
    /// Validates a SQL identifier (table, view, alias, or policy token) before DDL interpolation.
    pub fn sanitize_ddl_identifier(ident: &str) -> Result<String, &'static str> {
        let trimmed = ident.trim();
        if trimmed.is_empty() || trimmed.len() > 128 {
            return Err("identifier must be 1..=128 characters");
        }
        if !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'$')
        {
            return Err("identifier contains disallowed characters");
        }
        Ok(trimmed.to_string())
    }

    /// Validates an ASCII role token for PostgreSQL RLS `bos.current_roles` comparisons.
    pub(crate) fn sanitize_role_token(role: &str) -> Result<String, &'static str> {
        let trimmed = role.trim();
        if trimmed.is_empty() || trimmed.len() > 128 {
            return Err("role token must be 1..=128 characters");
        }
        if !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'$' || b == b' ' || b == b'-')
        {
            return Err("role token contains disallowed characters");
        }
        Ok(trimmed.to_ascii_lowercase())
    }

    /// Validates a SQL join type against the supported PostgreSQL join keywords.
    pub(crate) fn sanitize_join_type(join_type: &str) -> Result<String, &'static str> {
        let normalized = join_type.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase();
        match normalized.as_str() {
            "INNER" | "LEFT" | "RIGHT" | "FULL" | "CROSS" | "LEFT OUTER" | "RIGHT OUTER"
            | "FULL OUTER" => Ok(normalized),
            _ => Err("unsupported SQL join type"),
        }
    }

    /// Validates an analyzer-emitted SQL expression fragment (row filter, select expr, join/where)
    /// against statement terminators, comments, and unbalanced delimiters.
    pub fn sanitize_ddl_fragment(fragment: &str) -> Result<String, &'static str> {
        let trimmed = fragment.trim();
        if trimmed.is_empty() {
            return Err("DDL expression fragment must not be empty");
        }
        if trimmed.bytes().any(|b| b == 0) {
            return Err("DDL expression fragment contains NUL byte");
        }

        let bytes = trimmed.as_bytes();
        let mut i = 0;
        let mut in_single_quote = false;
        let mut in_double_quote = false;
        let mut paren_depth: i32 = 0;

        while i < bytes.len() {
            let b = bytes[i];
            if in_single_quote {
                if b == b'\'' {
                    if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                        i += 2;
                        continue;
                    }
                    in_single_quote = false;
                }
                i += 1;
                continue;
            }
            if in_double_quote {
                if b == b'"' {
                    if i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                        i += 2;
                        continue;
                    }
                    in_double_quote = false;
                }
                if b == b';' {
                    return Err("semicolon is not permitted in DDL fragment");
                }
                i += 1;
                continue;
            }

            match b {
                b'\'' => in_single_quote = true,
                b'"' => in_double_quote = true,
                b';' => return Err("semicolon is not permitted in DDL fragment"),
                b'-' if i + 1 < bytes.len() && bytes[i + 1] == b'-' => {
                    return Err("SQL line comment is not permitted in DDL fragment");
                }
                b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                    return Err("SQL block comment is not permitted in DDL fragment");
                }
                b'*' if i + 1 < bytes.len() && bytes[i + 1] == b'/' => {
                    return Err("SQL block comment terminator is not permitted in DDL fragment");
                }
                b'(' => paren_depth += 1,
                b')' => {
                    paren_depth -= 1;
                    if paren_depth < 0 {
                        return Err("unbalanced closing parenthesis in DDL fragment");
                    }
                }
                _ => {}
            }
            i += 1;
        }

        if in_single_quote {
            return Err("unterminated single-quoted string in DDL fragment");
        }
        if in_double_quote {
            return Err("unterminated double-quoted identifier in DDL fragment");
        }
        if paren_depth != 0 {
            return Err("unbalanced parentheses in DDL fragment");
        }

        Ok(trimmed.to_string())
    }
}

/// Functions a column default, CHECK or generated formula may call. Anything else is refused
/// so a package cannot smuggle a side-effecting call (`pg_sleep`, `dblink`, `lo_import`) into DDL.
const ALLOWED_EXPR_FUNCTIONS: &[&str] = &[
    "abs", "btrim", "ceil", "ceiling", "char_length", "coalesce", "concat", "date_part",
    "date_trunc", "extract", "floor", "gen_random_uuid", "greatest", "least", "left", "length",
    "lower", "ltrim", "mod", "now", "nullif", "position", "replace", "right", "round", "rtrim",
    "sign", "substr", "substring", "to_char", "trim", "trunc", "upper", "uuid_generate_v4",
];

/// Words that only appear in statements or subqueries, never in a column expression.
const FORBIDDEN_EXPR_WORDS: &[&str] = &[
    "alter", "analyze", "call", "copy", "create", "delete", "do", "drop", "execute", "grant",
    "insert", "into", "listen", "lock", "merge", "notify", "perform", "prepare", "reindex",
    "returning", "revoke", "select", "set", "table", "truncate", "union", "update", "vacuum",
    "values", "with",
];

/// Structured check for an expression that is interpolated into column DDL (`DEFAULT`, `CHECK`,
/// `GENERATED ALWAYS AS`). Only the shapes the analyzer emits are accepted: identifiers, quoted
/// identifiers, string and numeric literals, operators, `::type` casts and calls to
/// [`ALLOWED_EXPR_FUNCTIONS`]. [`PostgresGenerator::sanitize_ddl_fragment`] runs afterwards as a
/// second layer.
pub fn validate_column_expression(expr: &str) -> Result<String, String> {
    let bytes = expr.trim().as_bytes();
    let text = expr.trim();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b' ' | b'\t' | b'\r' | b'\n' => i += 1,
            b'\'' => {
                i += 1;
                loop {
                    match bytes.get(i) {
                        None => return Err(format!("unterminated string literal in '{text}'")),
                        Some(b'\'') if bytes.get(i + 1) == Some(&b'\'') => i += 2,
                        Some(b'\'') => {
                            i += 1;
                            break;
                        }
                        Some(0) => return Err("NUL byte in expression".to_string()),
                        Some(_) => i += 1,
                    }
                }
            }
            b'"' => {
                i += 1;
                loop {
                    match bytes.get(i) {
                        None => return Err(format!("unterminated quoted identifier in '{text}'")),
                        Some(b'"') if bytes.get(i + 1) == Some(&b'"') => i += 2,
                        Some(b'"') => {
                            i += 1;
                            break;
                        }
                        Some(0) | Some(b';') => {
                            return Err(format!("quoted identifier in '{text}' contains a disallowed character"));
                        }
                        Some(_) => i += 1,
                    }
                }
            }
            b'0'..=b'9' => {
                while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                    i += 1;
                }
            }
            b':' if bytes.get(i + 1) == Some(&b':') => {
                i += 2;
                while i < bytes.len() && bytes[i] == b' ' {
                    i += 1;
                }
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b' ')) {
                    i += 1;
                }
                if i == start {
                    return Err(format!("cast without a type in '{text}'"));
                }
                if bytes.get(i) == Some(&b'(') {
                    i += 1;
                    while i < bytes.len() && (bytes[i].is_ascii_digit() || matches!(bytes[i], b',' | b' ')) {
                        i += 1;
                    }
                    if bytes.get(i) != Some(&b')') {
                        return Err(format!("malformed type modifier in '{text}'"));
                    }
                    i += 1;
                }
                while bytes.get(i) == Some(&b'[') && bytes.get(i + 1) == Some(&b']') {
                    i += 2;
                }
            }
            b if b.is_ascii_alphabetic() || b == b'_' => {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'$')) {
                    i += 1;
                }
                let word = text[start..i].to_ascii_lowercase();
                if FORBIDDEN_EXPR_WORDS.contains(&word.as_str()) {
                    return Err(format!("'{word}' is not allowed in a column expression"));
                }
                let mut j = i;
                while j < bytes.len() && bytes[j] == b' ' {
                    j += 1;
                }
                if bytes.get(j) == Some(&b'(') && !ALLOWED_EXPR_FUNCTIONS.contains(&word.as_str()) {
                    return Err(format!("function '{word}' is not allowed in a column expression"));
                }
            }
            b'(' | b')' | b',' | b'.' | b'+' | b'*' | b'%' | b'=' | b'<' | b'>' | b'!' | b'|' | b'[' | b']' => {
                i += 1
            }
            b'-' if bytes.get(i + 1) != Some(&b'-') => i += 1,
            b'/' if bytes.get(i + 1) != Some(&b'*') => i += 1,
            other => {
                return Err(format!(
                    "character '{}' is not allowed in a column expression '{text}'",
                    other as char
                ));
            }
        }
    }
    PostgresGenerator::sanitize_ddl_fragment(text).map_err(|e| format!("{e}: '{text}'"))
}

/// A declared SQL type is interpolated into `ADD COLUMN` / `ALTER COLUMN ... TYPE`.
pub fn validate_sql_type(sql_type: &str) -> Result<String, String> {
    let trimmed = sql_type.trim();
    if trimmed.is_empty()
        || trimmed.len() > 128
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'_' | b'(' | b')' | b',' | b'[' | b']'))
    {
        return Err(format!("'{sql_type}' is not a valid column type"));
    }
    PostgresGenerator::sanitize_ddl_fragment(trimmed).map_err(|e| format!("{e}: '{trimmed}'"))
}

pub(crate) fn sql_literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}


pub(crate) fn to_snake_case(s: &str) -> String {
    bosc_ir::to_snake_case(s)
}

/// Drop a legacy isolation disjunct that let every null-company row through.
/// The paired bootstrap `("_tenant_id" IS NULL AND "_company_id" IS NULL)` stays.
pub fn strip_legacy_company_null(sql: &str) -> String {
    let mut out = sql.replace(" OR \"_company_id\" IS NULL", "");
    while let Some(marker) = out.find("AND \"_company_id\" IS NULL") {
        let before = &out[..marker];
        let Some(or_at) = before.rfind("OR") else {
            break;
        };
        let Some(rel_open) = out[or_at..marker].find('(') else {
            break;
        };
        let open_at = or_at + rel_open;
        let mut depth = 0;
        let mut end = None;
        for (index, ch) in out[open_at..].char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(open_at + index + 1);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = end else {
            break;
        };
        if out[open_at..end].contains("current_company_id") {
            out.replace_range(or_at..end, "");
        } else {
            break;
        }
    }
    out
}

/// Enforces PostgreSQL's 63-byte identifier limit (`NAMEDATALEN - 1`).
/// Identifiers <= 63 bytes pass through unchanged; longer names are truncated on a valid
/// UTF-8 char boundary and suffixed with a deterministic 8-hex FNV-1a hash (`_hhhhhhhh`).
pub(crate) fn truncate_pg_ident(raw: &str) -> String {
    if raw.len() <= 63 {
        return raw.to_string();
    }
    let mut hash: u32 = 0x811c_9dc5;
    for &b in raw.as_bytes() {
        hash ^= b as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    let mut cut = 54;
    while cut > 0 && !raw.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}_{:08x}", &raw[..cut], hash)
}

/// Builds the restrictive `bos_isolation_{tbl}` RLS policy using a single shared predicate
/// for both `USING` and `WITH CHECK`, wrapping GUC reads in scalar subqueries so PostgreSQL
/// evaluates them once per statement as an InitPlan rather than per scanned row.
pub(crate) fn rls_isolation_policy_ddl(
    tbl: &str,
    include_company: bool,
    company_null_fallback: bool,
) -> String {
    const TENANT_SETTING: &str = "(SELECT NULLIF(current_setting('bos.current_tenant_id', true), ''))";
    const COMPANY_SETTING: &str = "(SELECT COALESCE(NULLIF(current_setting('bos.current_company_id', true), ''), NULLIF(current_setting('bos.company_id', true), '')))";

    let tenant_pred = format!(
        "        (\n            ({TENANT_SETTING} IS NOT NULL AND \"_tenant_id\" = {TENANT_SETTING}::uuid)\n            OR\n            ({TENANT_SETTING} IS NULL AND \"_tenant_id\" IS NULL)\n        )"
    );
    let company_pred = if include_company {
        if company_null_fallback {
            format!(
                "\n        AND (\n            (\n                {COMPANY_SETTING} IS NOT NULL\n                AND \"_company_id\" = {COMPANY_SETTING}::uuid\n            )\n            OR\n            (\n                {COMPANY_SETTING} IS NULL\n                AND \"_company_id\" IS NULL\n            )\n        )"
            )
        } else {
            format!(
                "\n        AND (\n            ({COMPANY_SETTING} IS NOT NULL AND (\"_company_id\" = {COMPANY_SETTING}::uuid))\n            \n        )"
            )
        }
    } else {
        String::new()
    };
    let bootstrap_tail = if include_company {
        "(\"_tenant_id\" IS NULL AND \"_company_id\" IS NULL)"
    } else {
        "\"_tenant_id\" IS NULL"
    };
    let bootstrap_pred = format!(
        "\n        AND (\n            {TENANT_SETTING} IS NOT NULL\n            OR {COMPANY_SETTING} IS NOT NULL\n            OR {bootstrap_tail}\n        )"
    );
    let pred = format!("{tenant_pred}{company_pred}{bootstrap_pred}");
    format!(
        "CREATE POLICY \"bos_isolation_{tbl}\" ON \"{tbl}\"\n    AS RESTRICTIVE\n    FOR ALL\n    USING (\n{pred}\n    )\n    WITH CHECK (\n{pred}\n    );\n"
    )
}

