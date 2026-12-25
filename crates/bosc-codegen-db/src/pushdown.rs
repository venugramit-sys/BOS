//! Total translation of a codeunit method into PL/pgSQL.
//!
//! A body is either translated completely or refused. Partial SQL is not emitted:
//! a skipped line would drop business logic.

use bosc_ir::{ActionIR, MethodIR, PushdownCmpOp, PushdownCondIR, PushdownStmtIR, PushdownValueIR};

pub fn body(method: &MethodIR) -> Result<String, String> {
    if !method.pushdown_body.is_empty() {
        return translate_pushdown_stmts(&method.pushdown_body);
    }
    if let Some(script) = method.script.as_deref().filter(|s| !s.trim().is_empty()) {
        return translate_script(script);
    }
    if method.actions.is_empty() {
        return Err("the method has no body to run inside PostgreSQL".to_string());
    }
    translate_actions(&method.actions)
}

fn translate_pushdown_stmts(stmts: &[PushdownStmtIR]) -> Result<String, String> {
    let mut sql = String::new();
    for stmt in stmts {
        sql.push_str(&translate_pushdown_stmt(stmt)?);
    }
    Ok(sql)
}

fn render_pushdown_cond(cond: &PushdownCondIR) -> Result<String, String> {
    match cond {
        PushdownCondIR::And(parts) => {
            let rendered: Result<Vec<String>, String> = parts.iter().map(render_pushdown_cond).collect();
            Ok(format!("({})", rendered?.join(" AND ")))
        }
        PushdownCondIR::Or(parts) => {
            let rendered: Result<Vec<String>, String> = parts.iter().map(render_pushdown_cond).collect();
            Ok(format!("({})", rendered?.join(" OR ")))
        }
        PushdownCondIR::Compare { field, op, rhs } => {
            if !is_safe_field_ident(field) {
                return Err(format!("unsafe field '{field}' in pushdown condition"));
            }
            let sql_op = match op {
                PushdownCmpOp::Eq => "=",
                PushdownCmpOp::Ne => "<>",
                PushdownCmpOp::Lt => "<",
                PushdownCmpOp::Lte => "<=",
                PushdownCmpOp::Gt => ">",
                PushdownCmpOp::Gte => ">=",
            };
            match rhs {
                PushdownValueIR::Numeric(n) => {
                    if !is_valid_pg_numeric(n) {
                        return Err(format!("invalid numeric literal '{n}' in pushdown condition"));
                    }
                    Ok(format!("COALESCE((p_params->>'{field}')::numeric, 0) {sql_op} {n}"))
                }
                PushdownValueIR::Text(t) => Ok(format!(
                    "COALESCE(p_params->>'{field}', '') {sql_op} '{}'",
                    t.replace('\'', "''")
                )),
                PushdownValueIR::Bool(b) => Ok(format!(
                    "COALESCE((p_params->>'{field}')::boolean, false) {sql_op} {b}"
                )),
                PushdownValueIR::Null => match op {
                    PushdownCmpOp::Eq => Ok(format!("(p_params->>'{field}') IS NULL")),
                    PushdownCmpOp::Ne => Ok(format!("(p_params->>'{field}') IS NOT NULL")),
                    _ => Err("null cannot be used with ordering comparison in pushdown".to_string()),
                },
                PushdownValueIR::Field(other) => {
                    if !is_safe_field_ident(other) {
                        return Err(format!("unsafe rhs field '{other}' in pushdown condition"));
                    }
                    Ok(format!("p_params->>'{field}' {sql_op} p_params->>'{other}'"))
                }
            }
        }
    }
}

fn render_pushdown_value(val: &PushdownValueIR) -> Result<String, String> {
    match val {
        PushdownValueIR::Null => Ok("'null'::jsonb".to_string()),
        PushdownValueIR::Bool(b) => Ok(format!("to_jsonb({b}::boolean)")),
        PushdownValueIR::Numeric(n) => {
            if !is_valid_pg_numeric(n) {
                return Err(format!("invalid numeric literal '{n}' in pushdown assignment"));
            }
            Ok(format!("to_jsonb({n}::numeric)"))
        }
        PushdownValueIR::Text(t) => Ok(format!("to_jsonb('{}'::text)", t.replace('\'', "''"))),
        PushdownValueIR::Field(other) => {
            if !is_safe_field_ident(other) {
                return Err(format!("unsafe field '{other}' in pushdown assignment"));
            }
            Ok(format!("p_params->'{other}'"))
        }
    }
}

fn translate_pushdown_stmt(stmt: &PushdownStmtIR) -> Result<String, String> {
    match stmt {
        PushdownStmtIR::ValidateRequired { field } => {
            if !is_safe_field_ident(field) {
                return Err(format!("unsafe field '{field}'"));
            }
            Ok(format!(
                "    IF (p_params->>'{field}') IS NULL OR TRIM(p_params->>'{field}') = '' THEN\n        RAISE EXCEPTION 'Business Rule Violation: Field ''%'' is required', '{field}';\n    END IF;\n"
            ))
        }
        PushdownStmtIR::Assert { condition, message } => {
            let cond = render_pushdown_cond(condition)?;
            Ok(format!(
                "    IF NOT ({cond}) THEN\n        RAISE EXCEPTION 'Business Rule Assertion Failed: {}';\n    END IF;\n",
                message.replace('\'', "''")
            ))
        }
        PushdownStmtIR::ThrowError { message } => Ok(format!(
            "    RAISE EXCEPTION '{}';\n",
            message.replace('\'', "''")
        )),
        PushdownStmtIR::TestNotEmpty { field } => {
            if !is_safe_field_ident(field) {
                return Err(format!("unsafe field '{field}'"));
            }
            Ok(format!(
                "    IF (p_params->>'{field}') IS NULL OR TRIM(p_params->>'{field}') = '' THEN\n        RAISE EXCEPTION 'Field ''{}'' must not be empty', '{field}';\n    END IF;\n",
                field
            ))
        }
        PushdownStmtIR::TestPositive { field } => {
            if !is_safe_field_ident(field) {
                return Err(format!("unsafe field '{field}'"));
            }
            Ok(format!(
                "    IF (p_params->>'{field}') IS NULL OR (p_params->>'{field}')::numeric <= 0 THEN\n        RAISE EXCEPTION 'Field ''{}'' must be greater than zero', '{field}';\n    END IF;\n",
                field
            ))
        }
        PushdownStmtIR::TestField { field, expected } => {
            if !is_safe_field_ident(field) {
                return Err(format!("unsafe field '{field}'"));
            }
            if let Some(exp) = expected {
                Ok(format!(
                    "    IF COALESCE(p_params->>'{}', '') <> '{}' THEN\n        RAISE EXCEPTION 'Field ''{}'' assertion failed: expected ''{}''';\n    END IF;\n",
                    field,
                    exp.replace('\'', "''"),
                    field,
                    exp.replace('\'', "''")
                ))
            } else {
                Ok(format!(
                    "    IF (p_params->>'{field}') IS NULL OR TRIM(p_params->>'{field}') = '' THEN\n        RAISE EXCEPTION 'Business Rule Violation: Field ''%'' is required', '{field}';\n    END IF;\n"
                ))
            }
        }
        PushdownStmtIR::SetField { field, value } => {
            if !is_safe_field_ident(field) {
                return Err(format!("unsafe field '{field}'"));
            }
            let expr = render_pushdown_value(value)?;
            Ok(format!("    p_params := jsonb_set(p_params, ARRAY['{field}'], {expr});\n"))
        }
        PushdownStmtIR::AuditLog { message } => Ok(audit_insert(message)),
        PushdownStmtIR::IfElse {
            condition,
            then_branch,
            else_branch,
        } => {
            let cond = render_pushdown_cond(condition)?;
            let mut sql = format!("    IF {cond} THEN\n");
            sql.push_str(&translate_pushdown_stmts(then_branch)?);
            if !else_branch.is_empty() {
                sql.push_str("    ELSE\n");
                sql.push_str(&translate_pushdown_stmts(else_branch)?);
            }
            sql.push_str("    END IF;\n");
            Ok(sql)
        }
        PushdownStmtIR::Return => Ok("    RETURN p_params;\n".to_string()),
    }
}

fn translate_actions(actions: &[ActionIR]) -> Result<String, String> {
    let mut sql = String::new();
    for action in actions {
        sql.push_str(&translate_action(action)?);
    }
    Ok(sql)
}

fn translate_action(action: &ActionIR) -> Result<String, String> {
    match action {
        ActionIR::ValidateRequired { field, .. } => {
            if !is_safe_field_ident(field) {
                return Err(format!("unsafe field '{field}' in validateRequired"));
            }
            Ok(format!(
                "    IF (p_params->>'{field}') IS NULL OR TRIM(p_params->>'{field}') = '' THEN\n        RAISE EXCEPTION 'Business Rule Violation: Field ''%'' is required', '{field}';\n    END IF;\n"
            ))
        }
        ActionIR::Assert { condition, message, .. } => {
            let cond = sql_comparison(condition).ok_or_else(|| {
                format!("assertion '{condition}' is not a single comparison")
            })?;
            Ok(format!(
                "    IF NOT ({cond}) THEN\n        RAISE EXCEPTION 'Business Rule Assertion Failed: {}';\n    END IF;\n",
                message.replace('\'', "''")
            ))
        }
        ActionIR::SetField { field, value_expr, .. } => {
            if !is_safe_field_ident(field) {
                return Err(format!("unsafe field '{field}' in setField"));
            }
            let expr = literal_jsonb(value_expr)?;
            Ok(format!("    p_params := jsonb_set(p_params, ARRAY['{field}'], {expr});\n"))
        }
        ActionIR::LogAudit { message, .. } => Ok(audit_insert(message)),
        ActionIR::GetRecord { table, filter, target_buffer, .. } => {
            let safe_table = crate::PostgresGenerator::sanitize_ddl_identifier(&table.to_lowercase())
                .map_err(|r| format!("getRecord table is unsafe: {r}"))?;
            let safe_filter = crate::PostgresGenerator::sanitize_ddl_fragment(filter)
                .map_err(|_| "getRecord filter is not a single predicate".to_string())?;
            let safe_target = crate::PostgresGenerator::sanitize_ddl_identifier(target_buffer)
                .map_err(|r| format!("getRecord target buffer is unsafe: {r}"))?;
            Ok(format!(
                "    SELECT to_jsonb(t.*) INTO v_rec FROM \"{}\" t WHERE {} LIMIT 1;\n    IF v_rec IS NOT NULL THEN\n        p_params := jsonb_set(p_params, ARRAY['{}'], v_rec);\n    END IF;\n",
                safe_table, safe_filter, safe_target
            ))
        }
        ActionIR::CallProcedure { codeunit, method, .. } => {
            let safe_cu = crate::PostgresGenerator::sanitize_ddl_identifier(&codeunit.to_lowercase())
                .map_err(|r| format!("callProcedure codeunit is unsafe: {r}"))?;
            let safe_method = crate::PostgresGenerator::sanitize_ddl_identifier(&method.to_lowercase())
                .map_err(|r| format!("callProcedure method is unsafe: {r}"))?;
            let target = crate::sanitize::truncate_pg_ident(&format!("bos_proc_{}_{}", safe_cu, safe_method));
            Ok(format!("    p_params := \"{target}\"(p_params, p_ctx);\n"))
        }
        ActionIR::IfElse { condition, then_branch, else_branch, .. } => {
            let cond = sql_comparison(condition).ok_or_else(|| {
                format!("if condition '{condition}' is not a single comparison")
            })?;
            let mut sql = format!("    IF {cond} THEN\n");
            sql.push_str(&translate_actions(then_branch)?);
            if let Some(else_branch) = else_branch {
                sql.push_str("    ELSE\n");
                sql.push_str(&translate_actions(else_branch)?);
            }
            sql.push_str("    END IF;\n");
            Ok(sql)
        }
        ActionIR::HashPassword { .. } => {
            Err("hashPassword stays in the QuickJS host".to_string())
        }
        ActionIR::ForEachRecord { .. } => {
            Err("a record loop stays in QuickJS; PostgreSQL pushdown has no partial for-each".to_string())
        }
        ActionIR::NotLowered { kind } => {
            Err(format!("{kind} stays in QuickJS; it is not a PostgreSQL action"))
        }
    }
}

fn translate_script(script: &str) -> Result<String, String> {
    let mut sql = String::new();
    for raw_line in script.lines() {
        let line = raw_line.trim().trim_end_matches(';').trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if line == "}" {
            sql.push_str("    END IF;\n");
            continue;
        }
        if line == "} else {" {
            sql.push_str("    ELSE\n");
            continue;
        }
        sql.push_str(&translate_script_line(line)?);
    }
    Ok(sql)
}

fn translate_script_line(line: &str) -> Result<String, String> {
    if let Some(cond) = line.strip_prefix("if (").and_then(|s| s.strip_suffix(") {")) {
        let cond = sql_comparison(cond.trim()).ok_or_else(|| {
            format!("if condition '{}' is not a single comparison", cond.trim())
        })?;
        return Ok(format!("    IF {cond} THEN\n"));
    }
    if let Some(rest) = line.strip_prefix("throw new Error(").or_else(|| line.strip_prefix("error(")) {
        let msg = rest.trim_end_matches(')').trim().trim_matches('"').trim_matches('\'');
        return Ok(format!("    RAISE EXCEPTION '{}';\n", msg.replace('\'', "''")));
    }
    if let Some(rest) = line.strip_prefix("assert(").or_else(|| line.strip_prefix("ctx.assert(")) {
        let inner = rest.trim_end_matches(')');
        if let Some((cond_str, msg_str)) = inner.split_once(',') {
            let cond = sql_comparison(cond_str.trim()).ok_or_else(|| {
                format!("assertion condition '{}' is not a single comparison", cond_str.trim())
            })?;
            let msg = msg_str.trim().trim_matches('"').trim_matches('\'');
            return Ok(format!(
                "    IF NOT ({cond}) THEN\n        RAISE EXCEPTION 'Business Rule Assertion Failed: {}';\n    END IF;\n",
                msg.replace('\'', "''")
            ));
        }
    }
    if let Some(rest) = line.strip_prefix("rec.testNotEmpty(") {
        let field = rest.trim_end_matches(')').trim().trim_matches('"').trim_matches('\'');
        if !is_safe_field_ident(field) {
            return Err(format!("unsafe field '{field}' in testNotEmpty"));
        }
        return Ok(format!(
            "    IF (p_params->>'{field}') IS NULL OR TRIM(p_params->>'{field}') = '' THEN\n        RAISE EXCEPTION 'Field ''{}'' must not be empty', '{field}';\n    END IF;\n",
            field
        ));
    }
    if let Some(rest) = line.strip_prefix("rec.testPositive(") {
        let field = rest.trim_end_matches(')').trim().trim_matches('"').trim_matches('\'');
        if !is_safe_field_ident(field) {
            return Err(format!("unsafe field '{field}' in testPositive"));
        }
        return Ok(format!(
            "    IF (p_params->>'{field}') IS NULL OR (p_params->>'{field}')::numeric <= 0 THEN\n        RAISE EXCEPTION 'Field ''{}'' must be greater than zero', '{field}';\n    END IF;\n",
            field
        ));
    }
    if line == "return" || line == "return;" || line == "return p_params" || line == "return p_params;" || line == "return rec" || line == "return rec;" {
        return Ok("    RETURN p_params;\n".to_string());
    }
    if let Some(rest) = line.strip_prefix("rec.testField(") {
        let inner = rest.trim_end_matches(')');
        let parts: Vec<&str> = inner.split(',').map(|s| s.trim().trim_matches('"').trim_matches('\'')).collect();
        if !parts.is_empty() && !is_safe_field_ident(parts[0]) {
            return Err(format!("unsafe field '{}' in testField", parts[0]));
        }
        if parts.len() == 1 && !parts[0].is_empty() {
            let field = parts[0];
            return Ok(format!(
                "    IF (p_params->>'{field}') IS NULL OR TRIM(p_params->>'{field}') = '' THEN\n        RAISE EXCEPTION 'Business Rule Violation: Field ''%'' is required', '{field}';\n    END IF;\n"
            ));
        }
        if parts.len() >= 2 {
            return Ok(format!(
                "    IF COALESCE(p_params->>'{}', '') <> '{}' THEN\n        RAISE EXCEPTION 'Field ''{}'' assertion failed: expected ''{}''';\n    END IF;\n",
                parts[0],
                parts[1].replace('\'', "''"),
                parts[0],
                parts[1].replace('\'', "''")
            ));
        }
        return Err("testField needs a field name".to_string());
    }
    if let Some((field, value)) = line.strip_prefix("rec.").and_then(|r| r.split_once('=')) {
        let field = field.trim();
        if is_safe_field_ident(field) {
            let expr = literal_jsonb(value)?;
            return Ok(format!("    p_params := jsonb_set(p_params, ARRAY['{field}'], {expr});\n"));
        }
    }
    if let Some(rest) = line.strip_prefix("ctx.audit.log(") {
        let msg = rest.trim_end_matches(')').trim().trim_matches('"').trim_matches('\'');
        return Ok(audit_insert(msg));
    }
    Err(format!("'{line}' stays on QuickJS"))
}

fn audit_insert(message: &str) -> String {
    format!(
        "    INSERT INTO \"_system_privileged_audit_log\" (\"table_name\", \"record_id\", \"action\", \"reason\", \"ticket_ref\", \"authorized_by\") VALUES ('codeunit', COALESCE(p_ctx->>'company_id', 'SYSTEM'), 'EXECUTE', '{}', 'AMDP-ENGINE', COALESCE(p_ctx->>'user_id', 'SYSTEM'));\n",
        message.replace('\'', "''")
    )
}

fn is_valid_pg_numeric(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let unsigned = trimmed
        .strip_prefix('+')
        .or_else(|| trimmed.strip_prefix('-'))
        .unwrap_or(trimmed);
    if unsigned.is_empty() {
        return false;
    }
    let mut dot_count = 0usize;
    let mut digit_count = 0usize;
    for b in unsigned.bytes() {
        if b.is_ascii_digit() {
            digit_count += 1;
        } else if b == b'.' {
            dot_count += 1;
            if dot_count > 1 {
                return false;
            }
        } else {
            return false;
        }
    }
    digit_count > 0
}

fn is_safe_field_ident(s: &str) -> bool {
    let mut bytes = s.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    if !bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return false;
    }
    !matches!(
        s.to_ascii_lowercase().as_str(),
        "nan" | "inf" | "infinity" | "undefined" | "null" | "true" | "false"
    )
}

fn literal_jsonb(value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("null") {
        return Ok("'null'::jsonb".to_string());
    }
    if value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("false") {
        return Ok(format!("to_jsonb({}::boolean)", value.to_ascii_lowercase()));
    }
    if is_valid_pg_numeric(value) {
        return Ok(format!("to_jsonb({value}::numeric)"));
    }
    let quoted = (value.starts_with('\'') && value.ends_with('\'') && value.len() >= 2)
        || (value.starts_with('"') && value.ends_with('"') && value.len() >= 2);
    if quoted {
        let inner = &value[1..value.len() - 1];
        return Ok(format!("to_jsonb('{}'::text)", inner.replace('\'', "''")));
    }
    let other = value.trim_start_matches("rec.").trim_start_matches("this.").trim();
    if is_safe_field_ident(other) {
        return Ok(format!("p_params->'{other}'"));
    }
    Err(format!("value '{value}' is not a literal"))
}

/// One comparison: `field === "Open"`, `amount >= 10`. Longer operators are tried first.
#[cfg(test)]
mod tests {
    use super::*;
    use bosc_ir::ActionIR;

    #[test]
    fn refuses_a_query_inside_the_body() {
        let method = MethodIR {
            name: "Load".into(),
            is_public: true,
            is_static: false,
            params: Vec::new(),
            return_type: None,
            trigger_event: None,
            annotations: Vec::new(),
            actions: Vec::new(),
            script: Some("const item = Item.get(rec.itemNo);".into()),
            is_pushdown: true,
            is_wasm: false,
            wasm_bytes: None,
            ..Default::default()
        };
        assert!(body(&method).is_err());
    }

    #[test]
    fn translates_an_assignment_and_a_comparison() {
        let method = MethodIR {
            name: "Mark".into(),
            is_public: true,
            is_static: false,
            params: Vec::new(),
            return_type: None,
            trigger_event: None,
            annotations: Vec::new(),
            actions: vec![ActionIR::SetField {
                field: "status".into(),
                value_expr: "\"Posted\"".into(),
                location: None,
            }],
            script: Some("if (rec.amount >= 10) {\n  rec.status = \"Posted\";\n}\n".into()),
            is_pushdown: false,
            is_wasm: false,
            wasm_bytes: None,
            ..Default::default()
        };
        let sql = body(&method).expect("script translates");
        assert!(sql.contains(">= 10"), "{sql}");
        assert!(sql.contains("jsonb_set"), "{sql}");
        assert!(sql.contains("END IF"), "{sql}");
    }

    #[test]
    fn test_translates_assertions_and_validators() {
        let method = MethodIR {
            name: "ValidateOrder".into(),
            is_public: true,
            is_static: false,
            params: Vec::new(),
            return_type: None,
            trigger_event: None,
            annotations: Vec::new(),
            actions: Vec::new(),
            script: Some(r#"
                rec.testNotEmpty("customerNo");
                rec.testPositive("amount");
                assert(rec.amount >= 100, "Minimum order amount is 100");
                return;
            "#.into()),
            is_pushdown: true,
            is_wasm: false,
            wasm_bytes: None,
            ..Default::default()
        };
        let sql = body(&method).expect("script translates");
        assert!(sql.contains("customerNo"), "{sql}");
        assert!(sql.contains("must not be empty"), "{sql}");
        assert!(sql.contains("must be greater than zero"), "{sql}");
        assert!(sql.contains("Business Rule Assertion Failed: Minimum order amount is 100"), "{sql}");
        assert!(sql.contains("RETURN p_params"), "{sql}");
    }

    #[test]
    fn test_translates_compound_conditions() {
        let method = MethodIR {
            name: "ApproveOrder".into(),
            is_public: true,
            is_static: false,
            params: Vec::new(),
            return_type: None,
            trigger_event: None,
            annotations: Vec::new(),
            actions: Vec::new(),
            script: Some(r#"
                if (rec.amount > 0 && rec.status === "Draft") {
                    rec.status = "Approved";
                }
                return;
            "#.into()),
            is_pushdown: true,
            is_wasm: false,
            wasm_bytes: None,
            ..Default::default()
        };
        let sql = body(&method).expect("compound condition script translates");
        assert!(sql.contains("IF (COALESCE((p_params->>'amount')::numeric, 0) > 0 AND COALESCE(p_params->>'status', '') = 'Draft') THEN"), "{sql}");
        assert!(sql.contains("jsonb_set"), "{sql}");
        assert!(sql.contains("END IF;"), "{sql}");
    }

    #[test]
    fn test_pushdown_numeric_types_rejects_nan_inf_and_sanitizes_get_record() {
        let method = MethodIR {
            name: "SetTyped".into(),
            is_public: true,
            is_static: false,
            params: Vec::new(),
            return_type: None,
            trigger_event: None,
            annotations: Vec::new(),
            actions: vec![
                ActionIR::SetField {
                    field: "qty".into(),
                    value_expr: "42".into(),
                    location: None,
                },
                ActionIR::SetField {
                    field: "active".into(),
                    value_expr: "true".into(),
                    location: None,
                },
            ],
            script: None,
            is_pushdown: true,
            is_wasm: false,
            wasm_bytes: None,
            ..Default::default()
        };
        let sql = body(&method).expect("typed jsonb literals");
        assert!(sql.contains("to_jsonb(42::numeric)"), "{sql}");
        assert!(sql.contains("to_jsonb(true::boolean)"), "{sql}");

        for bad in ["NaN", "inf", "-inf", "Infinity"] {
            let bad_cmp = MethodIR {
                name: "BadNum".into(),
                is_public: true,
                is_static: false,
                params: Vec::new(),
                return_type: None,
                trigger_event: None,
                annotations: Vec::new(),
                actions: vec![ActionIR::Assert {
                    condition: format!("rec.amount > {bad}"),
                    message: "bad".into(),
                    location: None,
                }],
                script: None,
                is_pushdown: true,
                is_wasm: false,
                wasm_bytes: None,
                ..Default::default()
            };
            assert!(body(&bad_cmp).is_err(), "{bad} must be rejected in comparison");

            let bad_set = MethodIR {
                name: "BadSet".into(),
                is_public: true,
                is_static: false,
                params: Vec::new(),
                return_type: None,
                trigger_event: None,
                annotations: Vec::new(),
                actions: vec![ActionIR::SetField {
                    field: "amount".into(),
                    value_expr: bad.into(),
                    location: None,
                }],
                script: None,
                is_pushdown: true,
                is_wasm: false,
                wasm_bytes: None,
                ..Default::default()
            };
            assert!(body(&bad_set).is_err(), "{bad} must be rejected in literal_jsonb");
        }

        let unsafe_get = MethodIR {
            name: "BadGet".into(),
            is_public: true,
            is_static: false,
            params: Vec::new(),
            return_type: None,
            trigger_event: None,
            annotations: Vec::new(),
            actions: vec![ActionIR::GetRecord {
                table: "customer".into(),
                filter: "no = '1' /* comment".into(),
                target_buffer: "cust".into(),
                location: None,
            }],
            script: None,
            is_pushdown: true,
            is_wasm: false,
            wasm_bytes: None,
            ..Default::default()
        };
        assert!(body(&unsafe_get).is_err(), "unterminated comment in GetRecord filter must be rejected");
    }

    #[test]
    fn test_pushdown_precedence_and_unsafe_field_rejection() {
        let bad_action = MethodIR {
            name: "BadField".into(),
            is_public: true,
            actions: vec![ActionIR::SetField {
                field: "status'); DROP TABLE users; --".into(),
                value_expr: "'x'".into(),
                location: None,
            }],
            is_pushdown: true,
            ..Default::default()
        };
        assert!(body(&bad_action).is_err());

        let prec = MethodIR {
            name: "OrAnd".into(),
            is_public: true,
            script: Some("if (rec.a == 1 || rec.b == 2 && rec.c == 3) {\n  rec.status = \"Ok\";\n}\n".into()),
            is_pushdown: true,
            ..Default::default()
        };
        let sql = body(&prec).expect("precedence");
        assert!(
            sql.contains("IF (COALESCE((p_params->>'a')::numeric, 0) = 1 OR (COALESCE((p_params->>'b')::numeric, 0) = 2 AND COALESCE((p_params->>'c')::numeric, 0) = 3)) THEN"),
            "{sql}"
        );
    }
}

fn split_top_level_op<'a>(expr: &'a str, op: &str) -> Option<Vec<&'a str>> {
    let bytes = expr.as_bytes();
    let op_bytes = op.as_bytes();
    let mut parts = Vec::new();
    let mut last = 0usize;
    let mut i = 0usize;
    let mut depth = 0i32;
    let mut in_sq = false;
    let mut in_dq = false;

    while i < bytes.len() {
        let b = bytes[i];
        if in_sq {
            if b == b'\'' {
                in_sq = false;
            }
            i += 1;
            continue;
        }
        if in_dq {
            if b == b'"' {
                in_dq = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'\'' => in_sq = true,
            b'"' => in_dq = true,
            b'(' => depth += 1,
            b')' => depth -= 1,
            _ if depth == 0 && bytes[i..].starts_with(op_bytes) => {
                parts.push(expr[last..i].trim());
                i += op_bytes.len();
                last = i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    if parts.is_empty() {
        None
    } else {
        parts.push(expr[last..].trim());
        Some(parts)
    }
}

fn sql_comparison(cond: &str) -> Option<String> {
    let mut cond = cond.trim();
    while cond.starts_with('(') && cond.ends_with(')') && split_top_level_op(&cond[1..cond.len() - 1], "||").is_some() {
        // Keep balanced outer parens stripped only if whole expression is wrapped
        let inner = &cond[1..cond.len() - 1];
        let mut depth = 0i32;
        let mut wraps_all = true;
        for (idx, ch) in inner.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth < 0 && idx < inner.len() - 1 {
                        wraps_all = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps_all && depth == 0 {
            cond = inner.trim();
        } else {
            break;
        }
    }
    if let Some(parts) = split_top_level_op(cond, "||") {
        let mut sql_parts = Vec::with_capacity(parts.len());
        for p in parts {
            sql_parts.push(sql_comparison(p)?);
        }
        return Some(format!("({})", sql_parts.join(" OR ")));
    }
    if let Some(parts) = split_top_level_op(cond, "&&") {
        let mut sql_parts = Vec::with_capacity(parts.len());
        for p in parts {
            sql_parts.push(sql_comparison(p)?);
        }
        return Some(format!("({})", sql_parts.join(" AND ")));
    }
    sql_atomic_comparison(cond)
}

fn sql_atomic_comparison(cond: &str) -> Option<String> {
    let cond = cond.trim().trim_start_matches('(').trim_end_matches(')').trim();
    for op in ["===", "!==", "==", "!=", ">=", "<=", ">", "<"] {
        let Some((lhs, rhs)) = cond.split_once(op) else { continue };
        let field = lhs.trim().trim_start_matches("rec.").trim_start_matches("this.").trim();
        if !is_safe_field_ident(field) {
            return None;
        }
        let rhs = rhs.trim();
        let sql_op = match op {
            "===" | "==" => "=",
            "!==" | "!=" => "<>",
            other => other,
        };
        if is_valid_pg_numeric(rhs) {
            return Some(format!("COALESCE((p_params->>'{field}')::numeric, 0) {sql_op} {rhs}"));
        }
        let quoted = (rhs.starts_with('"') && rhs.ends_with('"') && rhs.len() >= 2)
            || (rhs.starts_with('\'') && rhs.ends_with('\'') && rhs.len() >= 2);
        if quoted {
            let inner = &rhs[1..rhs.len() - 1];
            return Some(format!(
                "COALESCE(p_params->>'{field}', '') {sql_op} '{}'",
                inner.replace('\'', "''")
            ));
        }
        if rhs.eq_ignore_ascii_case("true") || rhs.eq_ignore_ascii_case("false") {
            return Some(format!(
                "COALESCE((p_params->>'{field}')::boolean, false) {sql_op} {rhs}"
            ));
        }
        let other_field = rhs.trim_start_matches("rec.").trim_start_matches("this.").trim();
        if is_safe_field_ident(other_field) {
            return Some(format!("p_params->>'{field}' {sql_op} p_params->>'{other_field}'"));
        }
        return None;
    }
    None
}
