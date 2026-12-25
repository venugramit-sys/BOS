//! Security and Data Isolation Engine for BosEngine.
//!
//! Handles multi-tenant RLS context, object and field permissions,
//! dynamic SecurityPolicy evaluation, sensitive field masking,
//! and immutable ledger protection.

use sqlx::Row;
use crate::{BosEngine, RuntimeError, SessionContext, sanitize_identifier};
use crate::sql_helpers::{evaluate_policy_rule_rows, is_privileged_role, permission_granted};

/// Refuse a request that filters or sorts on a masked field. Stripping the field from the
/// response is not enough: matching rows or their order would still reveal its value.
pub(crate) fn reject_masked_fields<'a>(
    mask: &[String],
    fields: impl IntoIterator<Item = &'a str>,
) -> Result<(), RuntimeError> {
    let normalize = |name: &str| -> String {
        name.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect()
    };
    let masked: std::collections::HashSet<String> = mask.iter().map(|m| normalize(m)).collect();
    for field in fields {
        if masked.contains(&normalize(field)) {
            return Err(RuntimeError::SecurityError(format!(
                "Field '{}' cannot be used to filter or sort.",
                field.trim()
            )));
        }
    }
    Ok(())
}

impl BosEngine {
    pub(crate) async fn evaluate_dynamic_security_policies(
        &self,
        ctx: &SessionContext,
        entity: &str,
        action: &str,
    ) -> Result<(Option<bool>, Vec<String>), RuntimeError> {
        let cached_ready = self
            .security_tables_ready
            .load(std::sync::atomic::Ordering::Acquire);
        let tables_ready = match cached_ready {
            2 => true,
            1 => false,
            _ => {
                let pool = self.pool_fast();
                let ready: bool = sqlx::query_scalar(
                    r#"SELECT to_regclass('public."security_policy"') IS NOT NULL
                          AND to_regclass('public."security_policy_rule"') IS NOT NULL
                          AND to_regclass('public."security_binding"') IS NOT NULL"#,
                )
                .fetch_one(&pool)
                .await?;
                self.security_tables_ready.store(
                    if ready { 2 } else { 1 },
                    std::sync::atomic::Ordering::Release,
                );
                ready
            }
        };

        if !tables_ready {
            return Ok((None, Vec::new()));
        }

        let mut roles_lower: Vec<String> = ctx
            .roles
            .iter()
            .map(|r| r.trim().to_ascii_lowercase())
            .filter(|r| !r.is_empty())
            .collect();
        roles_lower.sort();
        roles_lower.dedup();

        let entity_trimmed = entity.trim();
        let action_trimmed = action.trim();
        let cache_key = format!(
            "{}|{}|{}|{}|{}|{}",
            ctx.tenant_id,
            ctx.company_id,
            ctx.user_id,
            roles_lower.join(","),
            entity_trimmed.to_ascii_lowercase(),
            action_trimmed.to_ascii_lowercase()
        );
        if let Some(hit) = self.dynamic_policy_cache.get(&cache_key) {
            return Ok(hit);
        }

        let pool = self.pool().await;
        let tenant_str = ctx.tenant_id.to_string();
        let company_str = ctx.company_id.to_string();
        let user_str = ctx.user_id.to_string();

        // PostgreSQL resolves table names when it parses a statement, so a `to_regclass` test inside
        // the query cannot protect a reference to a missing table. Leave those clauses out instead.
        let (has_tenant, has_company, has_user, has_group_member): (bool, bool, bool, bool) = sqlx::query_as(
            r#"SELECT to_regclass('public."_bos_tenants"') IS NOT NULL,
                      to_regclass('public."company"') IS NOT NULL,
                      to_regclass('public."user"') IS NOT NULL,
                      to_regclass('public."user_group_member"') IS NOT NULL"#,
        )
        .fetch_one(&pool)
        .await?;
        // Sessions carry the `_bos_tenants` id; the "tenant" business row has its own `_id`.
        let tenant_by_code = if has_tenant {
            r#"OR EXISTS (
                      SELECT 1 FROM "_bos_tenants" t WHERE t."tenant_id"::text = $1 AND LOWER(t."code") = LOWER(b."tenant_id")
                  )"#
        } else {
            ""
        };
        let company_by_code = if has_company {
            r#"OR EXISTS (
                      SELECT 1 FROM "company" c WHERE c."_id"::text = $2 AND LOWER(c."code") = LOWER(b."company_code")
                  )"#
        } else {
            ""
        };
        let user_by_name = if has_user {
            r#"OR EXISTS (
                              SELECT 1 FROM "user" u
                              WHERE u."_id"::text = $5 AND LOWER(u."username") = LOWER(b."subject_id")
                          )"#
        } else {
            ""
        };
        let by_user_group = if has_user && has_group_member {
            r#"OR (
                      LOWER(b."subject_type") = 'usergroup'
                      AND EXISTS (
                          SELECT 1 FROM "user_group_member" ugm
                          JOIN "user" u ON LOWER(u."username") = LOWER(ugm."username")
                          WHERE LOWER(ugm."group_code") = LOWER(b."subject_id")
                            AND (u."_id"::text = $5 OR LOWER(u."username") = LOWER($5))
                      )
                  )"#
        } else {
            ""
        };

        let sql = format!(r#"
            SELECT p."is_muting", r."actions", COALESCE(r."exclude_fields", '') AS exclude_fields
            FROM "security_binding" b
            JOIN "security_policy" p ON LOWER(p."code") = LOWER(b."policy_code")
            JOIN "security_policy_rule" r ON LOWER(r."policy_code") = LOWER(p."code")
            WHERE b."is_active" = true
              AND p."is_active" = true
              AND b."_tenant_id"::text = $1
              AND p."_tenant_id" = b."_tenant_id"
              AND r."_tenant_id" = b."_tenant_id"
              AND (
                  b."tenant_id" = '*'
                  OR LOWER(b."tenant_id") = LOWER($1)
                  {tenant_by_code}
              )
              AND (
                  b."company_code" = '*'
                  OR LOWER(b."company_code") = LOWER($2)
                  {company_by_code}
              )
              AND (b."valid_from" IS NULL OR b."valid_from" <= NOW())
              AND (b."valid_until" IS NULL OR b."valid_until" >= NOW())
              AND (
                  r."object_name" = '*'
                  OR LOWER(r."object_name") = LOWER($3)
                  OR LOWER(REPLACE(r."object_name", '_', '')) = LOWER(REPLACE($3, '_', ''))
              )
              AND (
                  (
                      LOWER(b."subject_type") = 'role'
                      AND LOWER(b."subject_id") = ANY($4)
                  )
                  OR (
                      LOWER(b."subject_type") = 'user'
                      AND (
                          LOWER(b."subject_id") = LOWER($5)
                          {user_by_name}
                      )
                  )
                  {by_user_group}
              )
        "#);

        // Row security hides every policy row from a connection without a tenant, so the lookup
        // runs in the caller's context.
        let mut tx = pool.begin_with("BEGIN READ ONLY").await?;
        self.apply_isolation_context(&mut tx, ctx).await?;
        let rows: Vec<(bool, String, String)> = sqlx::query_as(&sql)
            .bind(&tenant_str)
            .bind(&company_str)
            .bind(entity_trimmed)
            .bind(&roles_lower)
            .bind(&user_str)
            .fetch_all(&mut *tx)
            .await
            .map_err(|e| {
                // Fail closed: an unreadable policy must not look like "no policy", nor be cached.
                tracing::error!("Security policy lookup failed for '{entity_trimmed}': {e}");
                RuntimeError::from(e)
            })?;

        tx.commit().await?;

        let result = evaluate_policy_rule_rows(&rows, action_trimmed);
        self.dynamic_policy_cache.insert(cache_key, result.clone());
        Ok(result)
    }

    /// Check if user has permission on entity for given action (Read, Insert, Modify, Delete, Execute)
    pub async fn check_permission(
        &self,
        ctx: &SessionContext,
        entity: &str,
        action: &str,
    ) -> Result<bool, RuntimeError> {
        // Privileged roles bypass object-level permission checks.
        if is_privileged_role(&ctx.roles) {
            return Ok(true);
        }

        // Basic core entry-point objects (LoginPage, AuthManager, public auth config tables)
        // are granted execute/read by default without requiring an assigned permission set.
        if crate::capability::is_entry_point_object(entity, action) {
            return Ok(true);
        }

        // Dynamic runtime SecurityPolicy / SecurityBinding enforcement (including muting overrides).
        if let (Some(policy_allowed), _) = self
            .evaluate_dynamic_security_policies(ctx, entity, action)
            .await?
        {
            return Ok(policy_allowed);
        }

        let parsed_sets = self.get_cached_permission_sets().await?;

        // Grants come only from permission sets matching one of the caller's roles.
        Ok(permission_granted(&parsed_sets, &ctx.roles, entity, action))
    }

    /// Return the list of excluded (masked/redacted) fields for a given entity and security context
    pub async fn get_excluded_fields(
        &self,
        ctx: &SessionContext,
        entity: &str,
    ) -> Result<Vec<String>, RuntimeError> {
        // Privileged roles have full access without field exclusions.
        if is_privileged_role(&ctx.roles) {
            return Ok(Vec::new());
        }

        let parsed_sets = self.get_cached_permission_sets().await?;

        // Only permission sets matching one of the caller's roles contribute exclusions,
        // consistent with check_permission (no inheritance from unrelated sets).
        let active_sets: Vec<&bosc_ir::PermissionSetIR> = parsed_sets
            .iter()
            .filter(|ps| ctx.roles.iter().any(|r| r.eq_ignore_ascii_case(&ps.name)))
            .collect();

        let mut excluded = Vec::new();
        for ps in active_sets {
            for perm in &ps.permissions {
                if perm.table_name.eq_ignore_ascii_case(entity) || perm.sql_table_name.eq_ignore_ascii_case(entity) {
                    for f in &perm.exclude_fields {
                        let f_lower = f.to_lowercase();
                        if !excluded.contains(&f_lower) {
                            excluded.push(f_lower);
                        }
                    }
                }
            }
        }

        // Augment with dynamic SecurityPolicy exclusions
        let (_, policy_excluded) = self
            .evaluate_dynamic_security_policies(ctx, entity, "read")
            .await?;
        for f in policy_excluded {
            if !excluded.contains(&f) {
                excluded.push(f);
            }
        }

        // Always exclude globally sensitive security columns
        for sc in self.always_sensitive_columns(entity).await? {
            if !excluded.iter().any(|e| e.eq_ignore_ascii_case(&sc)) {
                excluded.push(sc);
            }
        }

        Ok(excluded)
    }

    /// Columns that must be stripped from every generic entity-API read regardless of
    /// the caller's role, because they hold credentials or secrets: `Secret` /
    /// `PasswordHash` typed fields plus well-known credential column names. In-engine
    /// logic and authentication read these through the sandbox Table bridge, never this
    /// reader, so redaction here never breaks sign-in or password verification.
    pub async fn always_sensitive_columns(&self, entity: &str) -> Result<Vec<String>, RuntimeError> {
        let mut out: Vec<String> = [
            "password_hash",
            "password",
            "mfa_secret",
            "totp_secret",
            "recovery_codes",
            "private_key",
            "api_secret",
            "client_secret",
            "smtp_password",
            "api_key",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();

        // Read the definition through the invalidated meta cache (cleared on schema apply)
        // to avoid a catalog round trip on every read. Fail closed: a lookup error must not
        // silently shrink the redaction set, so the error propagates to the caller.
        let def: Option<serde_json::Value> =
            self.get_meta_object(entity).await?.map(|d| d.definition);

        if let Some(cols) = def
            .as_ref()
            .and_then(|d| d.get("columns"))
            .and_then(|c| c.as_array())
        {
            for c in cols {
                let dt = c.get("data_type").and_then(|v| v.as_str()).unwrap_or("");
                let is_secret = dt.eq_ignore_ascii_case("Secret")
                    || dt.eq_ignore_ascii_case("PasswordHash")
                    || dt.starts_with("Secret(")
                    || dt.starts_with("PasswordHash(");
                if is_secret {
                    if let Some(n) = c
                        .get("sql_name")
                        .and_then(|v| v.as_str())
                        .or_else(|| c.get("name").and_then(|v| v.as_str()))
                    {
                        out.push(n.to_lowercase());
                    }
                }
            }
        }
        out.sort();
        out.dedup();
        Ok(out)
    }

    /// Strip excluded fields from a JSON record row
    pub fn mask_excluded_fields(record: &mut serde_json::Value, excluded_fields: &[String]) {
        if excluded_fields.is_empty() {
            return;
        }
        if let serde_json::Value::Object(map) = record {
            for ex in excluded_fields {
                let ex_clean = ex.to_lowercase().replace('_', "");
                map.retain(|k, _| {
                    let k_clean = k.to_lowercase().replace('_', "");
                    k_clean != ex_clean
                });
            }
        }
    }

    /// Complete field mask for a query: hardcoded credential columns + catalog `sensitive`
    /// columns + role-based excluded fields for this caller's session.
    pub async fn fields_to_mask(
        &self,
        ctx: &SessionContext,
        entity: &str,
    ) -> Result<Vec<String>, RuntimeError> {
        let mut out = self.always_sensitive_columns(entity).await?;
        out.extend(self.get_excluded_fields(ctx, entity).await?);
        out.sort();
        out.dedup();
        Ok(out)
    }

    /// Refuse report filters on fields the caller cannot read in any of the report's tables.
    pub(crate) async fn reject_masked_report_filters(
        &self,
        ctx: &SessionContext,
        report: &bosc_ir::CompiledReportIR,
        filters: &std::collections::HashMap<String, String>,
    ) -> Result<(), RuntimeError> {
        if filters.is_empty() {
            return Ok(());
        }
        for item in &report.data_items {
            let mask = self.fields_to_mask(ctx, &item.source_name).await?;
            reject_masked_fields(
                &mask,
                filters.keys().map(|k| k.rsplit('.').next().unwrap_or(k)),
            )?;
        }
        Ok(())
    }

    /// Apply multi-tenant and multi-strategy session context to the transaction
    pub async fn apply_isolation_context(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        ctx: &SessionContext,
    ) -> Result<(), RuntimeError> {
        let (tenant_s, company_s, user_s, roles_s) = crate::db_session::format_identity_params(ctx);
        sqlx::query(
            "SELECT set_config('statement_timeout', '15s', true), \
                    set_config('lock_timeout', '5s', true), \
                    set_config('idle_in_transaction_session_timeout', '30s', true), \
                    set_config('bos.current_tenant_id', $1, true), \
                    set_config('bos.current_company_id', $2, true), \
                    set_config('bos.current_user_id', $3, true), \
                    set_config('bos.current_roles', $4, true)",
        )
        .bind(tenant_s)
        .bind(company_s)
        .bind(user_s)
        .bind(roles_s)
        .execute(&mut **tx)
        .await?;

        if let Some(schema_name) = self.company_schema_on(&mut **tx, ctx).await? {
            let safe_schema = sanitize_identifier(&schema_name)?;
            let set_search_path =
                format!("SET LOCAL search_path = \"{}\", \"public\";", safe_schema);
            sqlx::query(&set_search_path).execute(&mut **tx).await?;
        }

        Ok(())
    }

    /// Check if a table is marked as an immutable ledger (sub_type == 'Ledger' or immutable == true)
    pub async fn is_immutable_ledger(&self, table: &str) -> Result<bool, RuntimeError> {
        if let Ok(Some(details)) = self.get_meta_object(table).await {
            if details.object_type.eq_ignore_ascii_case("table") || details.object_type.is_empty() {
                let ledger = details
                    .summary
                    .sub_type
                    .as_deref()
                    .map(|s| s.eq_ignore_ascii_case("ledger"))
                    .unwrap_or(false);
                let flagged = details
                    .definition
                    .get("immutable")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                return Ok(ledger || flagged);
            }
        }
        let pool = self.pool().await;
        self.is_immutable_ledger_on_pool(&pool, table).await
    }

    pub async fn is_immutable_ledger_on_pool(
        &self,
        pool: &sqlx::PgPool,
        table: &str,
    ) -> Result<bool, RuntimeError> {
        let row_opt = sqlx::query(
            "SELECT sub_type, definition FROM \"_bos_meta_objects\" WHERE object_type = 'table' AND (LOWER(object_name) = LOWER($1) OR LOWER(definition->>'sql_table_name') = LOWER($1)) LIMIT 1"
        )
        .bind(table)
        .fetch_optional(pool)
        .await
        .map_err(RuntimeError::DatabaseError)?;

        if let Some(r) = row_opt {
            let sub_type: Option<String> = r.try_get("sub_type").ok();

            if sub_type
                .as_deref()
                .map(|s| s.eq_ignore_ascii_case("ledger"))
                .unwrap_or(false)
            {
                return Ok(true);
            }

            let def: serde_json::Value = r.try_get("definition").unwrap_or_default();

            if def
                .get("immutable")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                return Ok(true);
            }

            if def
                .get("sub_type")
                .and_then(|v| v.as_str())
                .map(|s| s.eq_ignore_ascii_case("ledger"))
                .unwrap_or(false)
            {
                return Ok(true);
            }
        }

        Ok(false)
    }
}
