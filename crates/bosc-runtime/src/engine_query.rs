//! Query Execution, SeaQuery AST Builder, and Wire-Pipelined Streaming Engine for BosEngine.
//!
//! Provides type-safe PostgreSQL AST construction via `sea-query` (`PostgresQueryBuilder`),
//! FlowField SQL subquery projection, keyset/offset pagination, and zero-copy wire-pipelined
//! JSON streaming without intermediary Serde allocations.

use crate::engine_security::reject_masked_fields;
use crate::pipelined_pg::SqlParam;
use crate::sql_helpers::{bind_json_arg, bind_named_query, PhysicalTableRef};
use crate::{
    sanitize_identifier, to_snake_case, BosEngine, EntityColumnSchema, EntityQueryParams,
    EntitySchemaResponse, PaginatedRecords, QueryRequest, RuntimeError, SessionContext,
};
use bosc_ir::sql_type_to_bos_type;
use rust_decimal::Decimal;
use sea_query::extension::postgres::PgExpr;
use sea_query::{
    Alias, Expr, ExprTrait, Func, Order, PostgresQueryBuilder, Query, SelectStatement, Value,
};
use sqlx::Row;
use uuid::Uuid;

/// Refuse filters and sorts on masked fields in a REST entity query.
fn reject_masked_entity_params(mask: &[String], params: &EntityQueryParams) -> Result<(), RuntimeError> {
    if let Some(Ok(filter)) = params
        .filter
        .as_deref()
        .map(serde_json::from_str::<serde_json::Map<String, serde_json::Value>>)
    {
        reject_masked_fields(mask, filter.keys().map(String::as_str))?;
    }
    reject_masked_fields(mask, sort_field_names(params.sort.as_deref()))
}

/// Field names in a sort list such as `-amount,name:desc,"v.code" ASC`.
fn sort_field_names(sort: Option<&str>) -> impl Iterator<Item = &str> {
    sort.unwrap_or_default().split(',').filter_map(|part| {
        part.trim()
            .trim_start_matches(['-', '+'])
            .trim_start_matches("v.")
            .split([':', ' ', '\t'])
            .find(|token| !token.is_empty())
    })
}

impl BosEngine {
    /// Resolve FlowField SQL subqueries defined on an entity table meta-object.
    pub async fn resolve_flow_fields_map(
        &self,
        table: &str,
    ) -> std::collections::HashMap<String, String> {
        let mut flow_fields_map = std::collections::HashMap::new();
        if let Ok(Some(meta)) = self.get_meta_object(table).await {
            if let Ok(table_ir) = serde_json::from_value::<bosc_ir::TableIR>(meta.definition.clone()) {
                for ff in &table_ir.flow_fields {
                    let expr = if !ff.sql_subquery.trim().is_empty() {
                        ff.sql_subquery.clone()
                    } else {
                        bosc_codegen_db::flowfield_subquery_expr(&table_ir, ff)
                    };
                    if !expr.trim().is_empty() && expr != "NULL" {
                        flow_fields_map.insert(ff.name.to_lowercase(), expr.clone());
                        flow_fields_map.insert(to_snake_case(&ff.name), expr);
                    }
                }
            } else if let Some(ff_arr) = meta.definition.get("flow_fields").and_then(|v| v.as_array()) {
                for ff in ff_arr {
                    if let (Some(name), Some(subq)) = (
                        ff.get("name").and_then(|v| v.as_str()),
                        ff.get("sql_subquery").and_then(|v| v.as_str()),
                    ) {
                        if !subq.trim().is_empty() {
                            flow_fields_map.insert(name.to_lowercase(), subq.to_string());
                            flow_fields_map.insert(to_snake_case(name), subq.to_string());
                        }
                    }
                }
            }
        }
        flow_fields_map
    }

    /// Zero-copy pipelined query execution streaming directly into raw JSON string
    /// without intermediary Serde value allocations.
    pub async fn query_records_stream_json(
        &self,
        table: &str,
        params: &EntityQueryParams,
        ctx: &SessionContext,
    ) -> Result<String, RuntimeError> {
        let mask = self.fields_to_mask(ctx, table).await?;
        reject_masked_entity_params(&mask, params)?;
        let pipelined = self.pipelined_pool().await;
        if let (true, Some(pool)) = (mask.is_empty(), pipelined) {
            let (physical_table, data_per_company) = self.resolve_table_info(table, ctx).await?;
            let limit = params.limit.unwrap_or(50).clamp(1, 1000);
            let offset = if let Some(p) = params.page {
                (p.max(1) - 1) * limit
            } else {
                params.offset.unwrap_or(0).max(0)
            };
            let effective_offset = if params
                .after
                .as_deref()
                .is_some_and(|a| Uuid::parse_str(a).is_ok())
            {
                0
            } else {
                offset
            };

            let flow_fields_map = if params.fields.as_ref().is_some_and(|f| !f.is_empty()) {
                self.resolve_flow_fields_map(table).await
            } else {
                std::collections::HashMap::new()
            };

            let projection = list_select_projection(
                params.fields.as_deref(),
                &flow_fields_map,
                &physical_table,
                table,
            );

            let (inner_sql, sea_values) = build_entity_select_sql(
                &physical_table,
                &projection,
                ctx,
                data_per_company,
                params,
                limit,
                effective_offset,
                true,
            )?;
            let sql_params = sea_values_to_sql_params(&sea_values)?;

            pool.query_json_array_col(ctx, &inner_sql, "data", &sql_params)
                .await
        } else {
            // Fallback to paginated query serialized with SIMD sonic-rs
            let paginated = self.query_records_paginated(table, params, ctx).await?;
            sonic_rs::to_string(&paginated.records)
                .map_err(|e| RuntimeError::Internal(e.to_string()))
        }
    }

    /// Enterprise paginated entity query with SeaQuery PostgreSQL AST filtering,
    /// FlowField projection, keyset `after` cursor, opt-in COUNT(*), and field masking.
    pub async fn query_records_paginated(
        &self,
        table: &str,
        params: &EntityQueryParams,
        ctx: &SessionContext,
    ) -> Result<PaginatedRecords, RuntimeError> {
        // Resolved before the transaction so the lookup does not hold a second connection.
        let mask = self.fields_to_mask(ctx, table).await?;
        reject_masked_entity_params(&mask, params)?;

        let pool = self.read_pool().await;
        let mut tx = pool.begin_with("BEGIN READ ONLY").await?;
        self.apply_isolation_context(&mut tx, ctx).await?;

        let (physical_table, data_per_company) = self.resolve_table_info(table, ctx).await?;
        let limit = params.limit.unwrap_or(50).clamp(1, 1000);
        let offset = if let Some(p) = params.page {
            (p.max(1) - 1) * limit
        } else {
            params.offset.unwrap_or(0).max(0)
        };
        let page = (offset / limit) + 1;

        // A list that does not name fields reads table columns only. FlowField
        // subqueries run for get-by-id and for an explicit field list.
        let flow_fields_map = if params.fields.as_ref().is_some_and(|fields| !fields.is_empty()) {
            self.resolve_flow_fields_map(table).await
        } else {
            std::collections::HashMap::new()
        };

        let projection = list_select_projection(
            params.fields.as_deref(),
            &flow_fields_map,
            &physical_table,
            table,
        );

        let effective_offset = if params
            .after
            .as_deref()
            .is_some_and(|a| Uuid::parse_str(a).is_ok())
        {
            0
        } else {
            offset
        };

        let (data_query, data_values) = build_entity_select_sql(
            &physical_table,
            &projection,
            ctx,
            data_per_company,
            params,
            limit,
            effective_offset,
            false,
        )?;

        let mut records = {
            let mut args = sqlx::postgres::PgArguments::default();
            bind_sea_values(&mut args, &data_values)?;
            sqlx::query_scalar_with::<_, serde_json::Value, _>(&data_query, args)
                .fetch_all(&mut *tx)
                .await?
        };

        // Total count (opt-in COUNT(*) on high volume tables)
        let total = if params.count.unwrap_or(false) {
            let (count_query, count_values) =
                build_entity_count_sql(&physical_table, ctx, data_per_company, params, false)?;
            let mut args = sqlx::postgres::PgArguments::default();
            bind_sea_values(&mut args, &count_values)?;
            sqlx::query_scalar_with::<_, i64, _>(&count_query, args)
                .fetch_one(&mut *tx)
                .await
                .unwrap_or(0)
        } else if records.len() as i64 == limit {
            (page * limit) + 1
        } else {
            effective_offset + records.len() as i64
        };

        tx.commit().await?;

        // Strip credential / secret columns and role-based exclusions from every row.
        if !mask.is_empty() {
            for record in &mut records {
                Self::mask_excluded_fields(record, &mask);
            }
        }

        let total_pages = if total == 0 {
            1
        } else {
            (total + limit - 1) / limit
        };
        let has_more = offset + (records.len() as i64) < total;

        Ok(PaginatedRecords {
            records,
            total,
            limit,
            offset,
            page,
            total_pages,
            has_more,
        })
    }

    /// Query records (unpaginated wrapper forwarding to query_records_paginated).
    pub async fn query_records(
        &self,
        table: &str,
        fields: Option<&[String]>,
        ctx: &SessionContext,
    ) -> Result<Vec<serde_json::Value>, RuntimeError> {
        let params = EntityQueryParams {
            fields: fields.map(|f| f.to_vec()),
            limit: Some(100),
            ..Default::default()
        };
        let paginated = self.query_records_paginated(table, &params, ctx).await?;
        Ok(paginated.records)
    }

    /// Get single record by ID with tenant isolation, strategy routing, and partial record projection (LoadFields).
    pub async fn get_record(
        &self,
        table: &str,
        id: Uuid,
        fields: Option<&[String]>,
        ctx: &SessionContext,
    ) -> Result<Option<serde_json::Value>, RuntimeError> {
        let pool = self.read_pool().await;

        // Credential / secret columns + role-based exclusions, resolved before opening the
        // transaction so the mask lookups do not hold a second pooled connection.
        let mask = self.fields_to_mask(ctx, table).await?;

        let mut tx = pool.begin_with("BEGIN READ ONLY").await?;
        self.apply_isolation_context(&mut tx, ctx).await?;

        // Fast path: AOT Prepared Statement for full record lookup (only if keyed on _id/id)
        let is_full_record = fields.map(|f| f.is_empty()).unwrap_or(true);
        if is_full_record {
            if let Some(stmt) = self.prepared_statements.get_table_kind(table, "get_by_id") {
                let first_param = stmt.param_names.first().map(|s| s.as_str());
                if first_param == Some("_id") {
                    let sql = format!(
                        "SELECT to_jsonb(t.*) FROM ({}) t",
                        stmt.sql.trim_end_matches(';')
                    );
                    let mut q = sqlx::query_scalar::<_, serde_json::Value>(&sql);
                    for p in &stmt.param_names {
                        if p == "_id" {
                            q = q.bind(id);
                        } else if p == "_tenant_id" {
                            if ctx.tenant_id.is_nil() {
                                q = q.bind(Option::<Uuid>::None);
                            } else {
                                q = q.bind(Some(ctx.tenant_id));
                            }
                        } else if p == "_company_id" {
                            if ctx.company_id.is_nil() {
                                q = q.bind(Option::<Uuid>::None);
                            } else {
                                q = q.bind(Some(ctx.company_id));
                            }
                        } else {
                            q = q.bind(id.to_string());
                        }
                    }
                    let mut row = q.fetch_optional(&mut *tx).await?;
                    tx.commit().await?;
                    if let Some(ref mut record) = row {
                        Self::mask_excluded_fields(record, &mask);
                    }
                    return Ok(row);
                }
            }
        }

        let physical_table = self.resolve_physical_table(table, ctx).await?;
        let flow_fields_map = self.resolve_flow_fields_map(table).await;

        let full_with_flow_fields = || -> String {
            if flow_fields_map.is_empty() {
                "to_jsonb(t.*)".to_string()
            } else {
                let ff_pairs: Vec<String> = flow_fields_map
                    .iter()
                    .map(|(name, subq)| {
                        let rewritten = rewrite_flow_subquery(subq, &physical_table, table);
                        format!("'{}', {}", name, rewritten)
                    })
                    .collect();
                format!("to_jsonb(t.*) || jsonb_build_object({})", ff_pairs.join(", "))
            }
        };

        let projection = match fields {
            Some(f) if !f.is_empty() => {
                let valid_fields: Vec<&String> = f
                    .iter()
                    .filter(|s| {
                        !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    })
                    .collect();

                if valid_fields.is_empty() {
                    full_with_flow_fields()
                } else {
                    list_select_projection(Some(f), &flow_fields_map, &physical_table, table)
                }
            }
            _ => full_with_flow_fields(),
        };

        let phys_ref = PhysicalTableRef::parse(&physical_table)?;
        let query = format!(
            "SELECT {} as data FROM {} t WHERE \"_id\" = $1;",
            projection,
            phys_ref.quoted()
        );

        let mut row = sqlx::query_scalar::<_, serde_json::Value>(&query)
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;

        tx.commit().await?;

        if let Some(ref mut record) = row {
            Self::mask_excluded_fields(record, &mask);
        }

        Ok(row)
    }

    /// Compute FlowField live via generated subquery with exact decimal arithmetic.
    pub async fn calculate_flowfield(
        &self,
        table: &str,
        record_id: Uuid,
        computed_subquery: &str,
    ) -> Result<Decimal, RuntimeError> {
        self.calculate_flowfield_with_ctx(
            table,
            record_id,
            computed_subquery,
            &SessionContext::default(),
        )
        .await
    }

    /// Compute FlowField live inside a `BEGIN READ ONLY` RLS-isolated transaction.
    pub async fn calculate_flowfield_with_ctx(
        &self,
        table: &str,
        record_id: Uuid,
        computed_subquery: &str,
        ctx: &SessionContext,
    ) -> Result<Decimal, RuntimeError> {
        let pool = self.read_pool().await;
        let mut tx = pool.begin_with("BEGIN READ ONLY").await?;
        self.apply_isolation_context(&mut tx, ctx).await?;
        let physical_table = self.resolve_physical_table(table, ctx).await?;
        let phys_ref = PhysicalTableRef::parse(&physical_table)?;
        let query = format!(
            "SELECT COALESCE(({}), 0) as val FROM {} t WHERE \"_id\" = $1;",
            computed_subquery,
            phys_ref.quoted()
        );
        let row = sqlx::query(&query)
            .bind(record_id)
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        let val: Option<Decimal> = row.try_get("val").ok();
        Ok(val.unwrap_or(Decimal::ZERO))
    }

    /// Execute a BOS View by name inside a `BEGIN READ ONLY` RLS transaction with parameterized filters.
    pub async fn execute_view(
        &self,
        view_name: &str,
        filter: Option<serde_json::Value>,
        order_by: Option<&str>,
        limit: i64,
        offset: i64,
        ctx: &SessionContext,
    ) -> Result<Vec<serde_json::Value>, RuntimeError> {
        let mask = self.fields_to_mask(ctx, view_name).await?;
        if let Some(obj) = filter.as_ref().and_then(|f| f.as_object()) {
            reject_masked_fields(&mask, obj.keys().map(String::as_str))?;
        }
        reject_masked_fields(&mask, sort_field_names(order_by))?;

        let pool = self.read_pool_fast();
        let mut tx = pool.begin_with("BEGIN READ ONLY").await?;
        self.apply_isolation_context(&mut tx, ctx).await?;

        let sql_view = sanitize_identifier(&to_snake_case(view_name))?;
        let mut args = sqlx::postgres::PgArguments::default();
        let mut param_idx = 0usize;
        let mut conditions = Vec::new();

        if let Some(f) = filter {
            if let Some(obj) = f.as_object() {
                for (k, v) in obj {
                    let col_name = sanitize_identifier(&to_snake_case(k))?;
                    if v.is_null() {
                        conditions.push(format!("v.\"{}\" IS NULL", col_name));
                    } else {
                        param_idx += 1;
                        bind_json_arg(&mut args, v)?;
                        conditions.push(format!("v.\"{}\" = ${}", col_name, param_idx));
                    }
                }
            }
        }

        let mut sql = format!("SELECT to_jsonb(v.*) AS json_data FROM \"{}\" v", sql_view);
        if !conditions.is_empty() {
            sql.push_str(&format!(" WHERE {}", conditions.join(" AND ")));
        }

        if let Some(ord) = order_by {
            let mut order_parts = Vec::new();
            for clause in ord.split(',') {
                let trimmed = clause.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let mut tokens = trimmed.split_whitespace();
                if let Some(raw_col) = tokens.next() {
                    let clean_col = raw_col.trim_start_matches("v.").trim_matches('"');
                    let safe_col = sanitize_identifier(&to_snake_case(clean_col))?;
                    let dir = match tokens.next().map(|d| d.to_ascii_uppercase()).as_deref() {
                        Some("DESC") => "DESC",
                        Some("ASC") | None => "ASC",
                        Some(other) => {
                            return Err(RuntimeError::SecurityError(format!(
                                "Invalid ORDER BY direction: '{}'",
                                other
                            )));
                        }
                    };
                    if tokens.next().is_some() {
                        return Err(RuntimeError::SecurityError(format!(
                            "Invalid ORDER BY clause: '{}'",
                            trimmed
                        )));
                    }
                    order_parts.push(format!("v.\"{}\" {}", safe_col, dir));
                }
            }
            if !order_parts.is_empty() {
                sql.push_str(&format!(" ORDER BY {}", order_parts.join(", ")));
            }
        }

        use sqlx::Arguments;
        param_idx += 1;
        args.add(limit.clamp(1, 10_000))
            .map_err(|e| RuntimeError::Internal(e.to_string()))?;
        let limit_ph = param_idx;
        param_idx += 1;
        args.add(offset.max(0))
            .map_err(|e| RuntimeError::Internal(e.to_string()))?;
        let offset_ph = param_idx;
        sql.push_str(&format!(" LIMIT ${limit_ph} OFFSET ${offset_ph}"));

        let rows = sqlx::query_with(&sql, args).fetch_all(&mut *tx).await?;
        let mut results: Vec<serde_json::Value> = rows
            .iter()
            .map(|r| {
                r.try_get::<serde_json::Value, _>("json_data")
                    .unwrap_or(serde_json::Value::Null)
            })
            .collect();

        tx.commit().await?;

        if !mask.is_empty() {
            for row in &mut results {
                Self::mask_excluded_fields(row, &mask);
            }
        }

        Ok(results)
    }

    /// Refresh a Materialized View safely.
    pub async fn refresh_view(
        &self,
        view_name: &str,
        concurrently: bool,
    ) -> Result<(), RuntimeError> {
        let pool = self.pool_fast();
        let sql_view = sanitize_identifier(&to_snake_case(view_name))?;
        let conc_str = if concurrently { "CONCURRENTLY " } else { "" };
        let sql = format!("REFRESH MATERIALIZED VIEW {}\"{}\";", conc_str, sql_view);
        sqlx::query(&sql).execute(&pool).await?;
        Ok(())
    }

    /// Execute a registered Query meta-object by name with dynamic parameters.
    pub async fn execute_named_query(
        &self,
        query_name: &str,
        params: serde_json::Value,
        ctx: &SessionContext,
    ) -> Result<Vec<serde_json::Value>, RuntimeError> {
        let meta = self
            .get_meta_object(query_name)
            .await?
            .ok_or_else(|| RuntimeError::NotFound("Query".to_string(), query_name.to_string()))?;

        let query_ir: bosc_ir::QueryIR = serde_json::from_value(meta.definition).map_err(|e| {
            RuntimeError::Internal(format!("Failed to parse query definition: {}", e))
        })?;

        let pool = self.read_pool_fast();
        let mut tx = pool.begin_with("BEGIN READ ONLY").await?;
        self.apply_isolation_context(&mut tx, ctx).await?;

        let (final_sql, bound) = bind_named_query(&query_ir.sql_query, &params)?;
        let wrapped_sql = format!("SELECT to_jsonb(q.*) AS json_data FROM ({}) q", final_sql);
        let mut query = sqlx::query(&wrapped_sql);

        for value in &bound {
            query = match value {
                serde_json::Value::String(s) => query.bind(s.clone()),
                serde_json::Value::Number(n) if n.is_i64() => query.bind(n.as_i64()),
                serde_json::Value::Number(n) => {
                    let s = n.to_string();
                    if let Ok(dec) = s.parse::<rust_decimal::Decimal>() {
                        query.bind(dec)
                    } else {
                        query.bind(s)
                    }
                }
                serde_json::Value::Bool(b) => query.bind(*b),
                serde_json::Value::Null => query.bind(Option::<String>::None),
                other => query.bind(other.to_string()),
            };
        }

        let rows = query.fetch_all(&mut *tx).await?;
        let mut results: Vec<serde_json::Value> = rows
            .iter()
            .map(|r| {
                r.try_get::<serde_json::Value, _>("json_data")
                    .unwrap_or(serde_json::Value::Null)
            })
            .collect();

        tx.commit().await?;

        let mask = self.fields_to_mask(ctx, query_name).await?;
        if !mask.is_empty() {
            for row in &mut results {
                Self::mask_excluded_fields(row, &mask);
            }
        }

        Ok(results)
    }

    async fn resolve_company_code_cached(&self, company_id: Uuid) -> String {
        if let Some(cached) = self.company_code_cache.get(&company_id) {
            return cached;
        }
        let pool = self.pool_fast();
        let comp_code: Option<String> = sqlx::query_scalar(
            "SELECT code FROM \"_bos_companies\" WHERE company_id = $1 LIMIT 1",
        )
        .bind(company_id)
        .fetch_optional(&pool)
        .await
        .unwrap_or(None);

        let resolved = comp_code
            .unwrap_or_else(|| "default".to_string())
            .to_lowercase();
        if !company_id.is_nil() {
            self.company_code_cache.insert(company_id, resolved.clone());
        }
        resolved
    }

    /// Resolve physical table target and company isolation requirement (with L1 Moka cache).
    pub async fn resolve_table_info(
        &self,
        table: &str,
        ctx: &SessionContext,
    ) -> Result<(String, bool), RuntimeError> {
        let strat_now = self.get_storage_strategy().await;
        let cache_key = format!(
            "{}::{}::{}",
            table.to_ascii_lowercase(),
            strat_now,
            if strat_now == "shared_rls" {
                Uuid::nil()
            } else {
                ctx.company_id
            }
        );
        if let Some(cached) = self.table_info_cache.get(&cache_key) {
            return Ok(cached);
        }

        let pool = self.pool_fast();
        let cached_def: Option<serde_json::Value> = match self.get_meta_object(table).await {
            Ok(Some(d))
                if (d.object_type.eq_ignore_ascii_case("table") || d.object_type.is_empty())
                    && d.definition
                        .get("columns")
                        .map(|c| c.is_array())
                        .unwrap_or(false) =>
            {
                Some(d.definition)
            }
            _ => None,
        };

        let meta_def: Option<serde_json::Value> = if cached_def.is_some() {
            cached_def
        } else {
            sqlx::query_scalar::<_, serde_json::Value>(
                "SELECT definition FROM \"_bos_meta_objects\" WHERE object_type = 'table' AND (LOWER(object_name) = LOWER($1) OR LOWER(definition->>'sql_table_name') = LOWER($1)) LIMIT 1",
            )
            .bind(table)
            .fetch_optional(&pool)
            .await?
        };

        let (base_table, data_per_company) = match meta_def {
            Some(def) => {
                let sql_name = def
                    .get("sql_table_name")
                    .and_then(|v| v.as_str())
                    .unwrap_or(table)
                    .to_lowercase();

                let dpc = def
                    .get("data_per_company")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);

                if strat_now == "shared_rls" {
                    let res = (sql_name, dpc);
                    self.table_info_cache.insert(cache_key, res.clone());
                    return Ok(res);
                }

                let has_company_col: bool = if dpc {
                    sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = $1 AND column_name = '_company_id')",
                    )
                    .bind(&sql_name)
                    .fetch_one(&pool)
                    .await
                    .unwrap_or(true)
                } else {
                    false
                };

                (sql_name, has_company_col)
            }
            None => {
                let snake = to_snake_case(table);
                let exists_snake: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = $1)",
                )
                .bind(&snake)
                .fetch_one(&pool)
                .await
                .unwrap_or(false);

                let resolved_name = if exists_snake {
                    snake
                } else {
                    table.to_lowercase()
                };

                let has_company_id: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = $1 AND column_name = '_company_id')",
                )
                .bind(&resolved_name)
                .fetch_one(&pool)
                .await
                .unwrap_or(false);

                (resolved_name, has_company_id)
            }
        };

        let resolved = if strat_now == "table_per_company" && data_per_company {
            let prefix = self.resolve_company_code_cached(ctx.company_id).await;
            let safe_tbl = sanitize_identifier(&format!("{}${}", prefix.replace('-', "_"), base_table))?;
            (safe_tbl, data_per_company)
        } else if strat_now == "schema_per_company" && data_per_company {
            let comp_code = self.resolve_company_code_cached(ctx.company_id).await;
            let safe_schema = sanitize_identifier(&format!("comp_{}", comp_code.replace('-', "_")))?;
            let safe_base = sanitize_identifier(&base_table)?;
            (format!("\"{}\".\"{}\"", safe_schema, safe_base), data_per_company)
        } else {
            (base_table, data_per_company)
        };

        self.table_info_cache.insert(cache_key, resolved.clone());
        Ok(resolved)
    }

    /// Resolve physical table target according to active multi-company storage strategy.
    pub async fn resolve_physical_table(
        &self,
        table: &str,
        ctx: &SessionContext,
    ) -> Result<String, RuntimeError> {
        let (tbl, _) = self.resolve_table_info(table, ctx).await?;
        Ok(tbl)
    }

    /// Introspect complete table schema, combining BOS meta catalog with physical PostgreSQL columns.
    pub async fn get_entity_schema(
        &self,
        table: &str,
        ctx: &SessionContext,
    ) -> Result<EntitySchemaResponse, RuntimeError> {
        let pool = self.pool_fast();
        let (physical_table, data_per_company) = self.resolve_table_info(table, ctx).await?;
        let phys_ref = PhysicalTableRef::parse(&physical_table)?;
        let phys_schema = phys_ref.schema.as_deref().unwrap_or("public");

        let meta_row = sqlx::query(
            "SELECT object_name, package_name, caption, definition FROM \"_bos_meta_objects\" WHERE object_type = 'table' AND (LOWER(object_name) = LOWER($1) OR LOWER(definition->>'sql_table_name') = LOWER($2) OR LOWER(object_name) = LOWER($2)) LIMIT 1",
        )
        .bind(table)
        .bind(&phys_ref.table)
        .fetch_optional(&pool)
        .await
        .unwrap_or(None);

        let phys_cols: Vec<(String, String, String, Option<String>)> = sqlx::query_as(
            "SELECT column_name, data_type, is_nullable, column_default FROM information_schema.columns WHERE table_schema = $1 AND table_name = $2 ORDER BY ordinal_position",
        )
        .bind(phys_schema)
        .bind(&phys_ref.table)
        .fetch_all(&pool)
        .await
        .unwrap_or_default();

        let mut columns = Vec::new();
        let mut table_name = table.to_string();
        let mut package_name = None;
        let mut caption = None;
        let mut state_machine = None;

        if let Some(r) = meta_row {
            table_name = r
                .try_get("object_name")
                .unwrap_or_else(|_| table.to_string());
            package_name = r.try_get("package_name").ok();
            caption = r.try_get("caption").ok();
            let def: serde_json::Value = r.try_get("definition").unwrap_or_default();
            state_machine = def.get("state_machine").cloned();

            if let Some(meta_cols) = def.get("columns").and_then(|c| c.as_array()) {
                for mc in meta_cols {
                    let col_name = mc
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let sql_name = mc
                        .get("sql_name")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| to_snake_case(&col_name));
                    let data_type = mc
                        .get("data_type")
                        .or_else(|| mc.get("sql_type"))
                        .and_then(|v| v.as_str())
                        .map(sql_type_to_bos_type)
                        .unwrap_or_else(|| "String(50)".to_string());
                    let is_nullable = mc
                        .get("is_nullable")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true);
                    let is_pk = mc
                        .get("is_primary_key")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let is_unique = mc
                        .get("is_unique")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let def_val = mc
                        .get("default_val")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    let col_caption = mc
                        .get("caption")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());

                    columns.push(EntityColumnSchema {
                        name: col_name,
                        sql_name,
                        data_type,
                        is_nullable,
                        is_primary_key: is_pk,
                        is_unique,
                        default_val: def_val,
                        caption: col_caption,
                    });
                }
            }
        }

        if columns.is_empty() {
            for (c_name, d_type, is_null, c_def) in &phys_cols {
                if c_name.starts_with('_') {
                    continue;
                }
                columns.push(EntityColumnSchema {
                    name: c_name.clone(),
                    sql_name: c_name.clone(),
                    data_type: sql_type_to_bos_type(d_type),
                    is_nullable: is_null == "YES",
                    is_primary_key: false,
                    is_unique: false,
                    default_val: c_def.clone(),
                    caption: Some(c_name.clone()),
                });
            }
        }

        let mut sample_create_map = serde_json::Map::new();
        let mut sample_update_map = serde_json::Map::new();

        for col in &columns {
            if col.name.starts_with('_') || col.sql_name.starts_with('_') || col.is_primary_key {
                continue;
            }
            let key = if !col.name.is_empty() {
                col.name.clone()
            } else {
                col.sql_name.clone()
            };
            let dt = col.data_type.to_lowercase();
            let sample_val = if dt.contains("int") || dt.contains("serial") {
                serde_json::json!(1)
            } else if dt.contains("numeric")
                || dt.contains("decimal")
                || dt.contains("float")
                || dt.contains("double")
                || dt.contains("real")
            {
                serde_json::json!(100.0)
            } else if dt.contains("bool") {
                serde_json::json!(true)
            } else if dt.contains("uuid") {
                serde_json::json!(Uuid::new_v4().to_string())
            } else if dt.contains("json") {
                serde_json::json!({})
            } else if dt.contains("date") || dt.contains("time") {
                serde_json::json!("2026-10-10T12:00:00Z")
            } else {
                serde_json::json!(format!("Sample {}", key))
            };
            sample_create_map.insert(key.clone(), sample_val.clone());
            if !col.is_unique {
                sample_update_map.insert(key, sample_val);
            }
        }

        let sample_create_payload = serde_json::Value::Object(sample_create_map.clone());
        let sample_update_payload = serde_json::Value::Object(sample_update_map);
        let sample_batch_payload = vec![
            serde_json::Value::Object(sample_create_map.clone()),
            serde_json::Value::Object(sample_create_map),
        ];

        Ok(EntitySchemaResponse {
            table_name,
            physical_table,
            package_name,
            caption,
            data_per_company,
            columns,
            state_machine,
            sample_create_payload,
            sample_batch_payload,
            sample_update_payload,
        })
    }

    /// GraphQL-like Base Query Protocol Engine with Native SIFT, FlowField Pushdown, and Deep Relation Masking.
    pub async fn execute_query(
        &self,
        req: &QueryRequest,
        ctx: &SessionContext,
    ) -> Result<Vec<serde_json::Value>, RuntimeError> {
        let mask = self.fields_to_mask(ctx, &req.entity).await?;
        if let Some(obj) = req.filter.as_ref().and_then(|f| f.as_object()) {
            reject_masked_fields(&mask, obj.keys().map(String::as_str))?;
        }
        reject_masked_fields(&mask, req.order_by.iter().flatten().map(|o| o.field.as_str()))?;

        let pool = self.read_pool_fast();
        let mut tx = pool.begin_with("BEGIN READ ONLY").await?;
        self.apply_isolation_context(&mut tx, ctx).await?;

        let physical_table = self.resolve_physical_table(&req.entity, ctx).await?;
        let phys_ref = PhysicalTableRef::parse(&physical_table)?;
        let flow_fields_map = self.resolve_flow_fields_map(&req.entity).await;
        let col_types = self.resolve_column_types_map(&req.entity).await;

        let mut projections = Vec::new();
        match &req.select {
            Some(fields) if !fields.is_empty() => {
                let mut has_id = false;
                for f in fields {
                    let f_snake = to_snake_case(f);
                    let safe_f = sanitize_identifier(&f_snake)?;
                    if safe_f == "_id" || safe_f == "id" {
                        has_id = true;
                    }
                    if let Some(subquery) = flow_fields_map
                        .get(&f.to_lowercase())
                        .or_else(|| flow_fields_map.get(&f_snake))
                    {
                        let rewritten_sub = rewrite_flow_subquery(subquery, &physical_table, &req.entity);
                        projections.push(format!("'{}', {}", safe_f, rewritten_sub));
                    } else {
                        projections.push(format!("'{}', t.\"{}\"", safe_f, safe_f));
                    }
                }
                if !has_id {
                    projections.push("'_id', t.\"_id\"".to_string());
                }
            }
            _ => {
                projections.push("'_id', t.\"_id\"".to_string());
                for (name, subq) in &flow_fields_map {
                    let rewritten_sub = rewrite_flow_subquery(subq, &physical_table, &req.entity);
                    projections.push(format!("'{}', {}", name, rewritten_sub));
                }
            }
        }

        let mut include_masks: Vec<(String, Vec<String>)> = Vec::new();
        if let Some(includes) = &req.include {
            for inc in includes {
                let rel_entity = inc.entity.as_deref().unwrap_or(&inc.relation);
                let (rel_physical, _) = self.resolve_table_info(rel_entity, ctx).await?;
                let rel_phys_ref = PhysicalTableRef::parse(&rel_physical)?;
                let rel_alias = sanitize_identifier(&inc.relation)?;
                let fk_col = inc
                    .foreign_key
                    .as_deref()
                    .map(to_snake_case)
                    .unwrap_or_else(|| format!("{}_id", to_snake_case(&req.entity)));
                let safe_fk = sanitize_identifier(&fk_col)?;
                let rel_limit = inc.limit.unwrap_or(100);

                let rel_select = match &inc.select {
                    Some(s_cols) if !s_cols.is_empty() => {
                        let pairs: Vec<String> = s_cols
                            .iter()
                            .filter_map(|c| sanitize_identifier(&to_snake_case(c)).ok())
                            .map(|sc| format!("'{}', rel.\"{}\"", sc, sc))
                            .collect();
                        format!("jsonb_build_object({})", pairs.join(", "))
                    }
                    _ => "to_jsonb(rel.*)".to_string(),
                };

                let parent_join_col = if safe_fk.ends_with("_code") {
                    "\"code\""
                } else {
                    "\"_id\""
                };

                let rel_subquery = format!(
                    "COALESCE((SELECT jsonb_agg(sub.item) FROM (SELECT {} AS item FROM {} rel WHERE rel.\"{}\" = t.{} LIMIT {}) sub), '[]'::jsonb)",
                    rel_select, rel_phys_ref.quoted(), safe_fk, parent_join_col, rel_limit
                );
                projections.push(format!("'{}', {}", rel_alias, rel_subquery));

                let rel_mask = self.fields_to_mask(ctx, rel_entity).await?;
                reject_masked_fields(&rel_mask, [safe_fk.as_str()])?;
                if !rel_mask.is_empty() {
                    include_masks.push((rel_alias, rel_mask));
                }
            }
        }

        let select_expr = if projections.is_empty() || req.select.is_none() {
            if flow_fields_map.is_empty() && req.include.is_none() {
                "to_jsonb(t.*)".to_string()
            } else {
                format!(
                    "to_jsonb(t.*) || jsonb_build_object({})",
                    projections.join(", ")
                )
            }
        } else {
            format!("jsonb_build_object({})", projections.join(", "))
        };

        use sqlx::Arguments;
        let mut args = sqlx::postgres::PgArguments::default();
        let mut param_idx: usize = 0;
        let mut where_clauses = vec!["TRUE".to_string()];

        if let Some(filter_val) = &req.filter {
            if let Some(obj) = filter_val.as_object() {
                for (k, v) in obj {
                    let safe_col = sanitize_identifier(&to_snake_case(k))?;
                    let col_ty = col_types.get(&safe_col).map(|s| s.as_str());

                    match v {
                        serde_json::Value::Null => {
                            where_clauses.push(format!("t.\"{}\" IS NULL", safe_col));
                        }
                        serde_json::Value::String(_)
                        | serde_json::Value::Number(_)
                        | serde_json::Value::Bool(_) => {
                            let (lhs, rhs) = bind_query_filter_param(
                                &mut args,
                                &mut param_idx,
                                &safe_col,
                                col_ty,
                                v,
                            )?;
                            where_clauses.push(format!("{} = {}", lhs, rhs));
                        }
                        serde_json::Value::Object(op_map) => {
                            for (op, val) in op_map {
                                match op.as_str() {
                                    "$gt" | "$gte" | "$lt" | "$lte" | "$ne" | "$eq" => {
                                        if val.is_null() {
                                            match op.as_str() {
                                                "$eq" => where_clauses
                                                    .push(format!("t.\"{}\" IS NULL", safe_col)),
                                                "$ne" => where_clauses
                                                    .push(format!("t.\"{}\" IS NOT NULL", safe_col)),
                                                _ => {}
                                            }
                                        } else {
                                            let sql_op = match op.as_str() {
                                                "$gt" => ">",
                                                "$gte" => ">=",
                                                "$lt" => "<",
                                                "$lte" => "<=",
                                                "$ne" => "!=",
                                                _ => "=",
                                            };
                                            let (lhs, rhs) = bind_query_filter_param(
                                                &mut args,
                                                &mut param_idx,
                                                &safe_col,
                                                col_ty,
                                                val,
                                            )?;
                                            where_clauses.push(format!("{} {} {}", lhs, sql_op, rhs));
                                        }
                                    }
                                    "$in" => {
                                        let items: Vec<String> = val
                                            .as_array()
                                            .map(|a| {
                                                a.iter()
                                                    .filter(|item| !item.is_null())
                                                    .map(|item| match item {
                                                        serde_json::Value::String(s) => s.clone(),
                                                        other => other.to_string(),
                                                    })
                                                    .collect()
                                            })
                                            .unwrap_or_default();
                                        if items.is_empty() {
                                            where_clauses.push("FALSE".to_string());
                                        } else {
                                            param_idx += 1;
                                            args.add(items)
                                                .map_err(|e| RuntimeError::Internal(e.to_string()))?;
                                            where_clauses.push(format!(
                                                "t.\"{}\"::text = ANY(${})",
                                                safe_col, param_idx
                                            ));
                                        }
                                    }
                                    "$like" => {
                                        if let Some(pat) = val.as_str() {
                                            param_idx += 1;
                                            args.add(pat.to_string())
                                                .map_err(|e| RuntimeError::Internal(e.to_string()))?;
                                            where_clauses.push(format!(
                                                "t.\"{}\"::text LIKE ${}",
                                                safe_col, param_idx
                                            ));
                                        }
                                    }
                                    "$ilike" => {
                                        if let Some(pat) = val.as_str() {
                                            param_idx += 1;
                                            args.add(pat.to_string())
                                                .map_err(|e| RuntimeError::Internal(e.to_string()))?;
                                            where_clauses.push(format!(
                                                "t.\"{}\"::text ILIKE ${}",
                                                safe_col, param_idx
                                            ));
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        let order_clause = if let Some(order_by) = &req.order_by {
            let mut parts = Vec::new();
            for ob in order_by {
                let safe_col = sanitize_identifier(&to_snake_case(&ob.field))?;
                let dir = if ob.desc { "DESC" } else { "ASC" };
                parts.push(format!("t.\"{}\" {}", safe_col, dir));
            }
            if parts.is_empty() {
                String::new()
            } else {
                format!("ORDER BY {}", parts.join(", "))
            }
        } else {
            "ORDER BY t.\"_id\" ASC".to_string()
        };

        param_idx += 1;
        let limit_val = i64::try_from(req.limit.unwrap_or(100)).unwrap_or(100).clamp(1, 10_000);
        args.add(limit_val)
            .map_err(|e| RuntimeError::Internal(e.to_string()))?;
        let limit_clause = format!("LIMIT ${}", param_idx);

        let offset_clause = if let Some(o) = req.offset {
            param_idx += 1;
            let off_val = i64::try_from(o).unwrap_or(0).max(0);
            args.add(off_val)
                .map_err(|e| RuntimeError::Internal(e.to_string()))?;
            format!("OFFSET ${}", param_idx)
        } else {
            String::new()
        };

        let full_sql = format!(
            "SELECT {} as data FROM {} t WHERE {} {} {} {};",
            select_expr,
            phys_ref.quoted(),
            where_clauses.join(" AND "),
            order_clause,
            limit_clause,
            offset_clause
        );

        let mut rows = sqlx::query_scalar_with::<_, serde_json::Value, _>(&full_sql, args)
            .fetch_all(&mut *tx)
            .await?;

        tx.commit().await?;

        if !mask.is_empty() || !include_masks.is_empty() {
            for row in &mut rows {
                if !mask.is_empty() {
                    Self::mask_excluded_fields(row, &mask);
                }
                for (rel_alias, rel_mask) in &include_masks {
                    if let Some(arr) = row.get_mut(rel_alias).and_then(|v| v.as_array_mut()) {
                        for item in arr {
                            Self::mask_excluded_fields(item, rel_mask);
                        }
                    }
                }
            }
        }

        Ok(rows)
    }

    async fn resolve_column_types_map(
        &self,
        entity: &str,
    ) -> std::collections::HashMap<String, String> {
        let mut map = std::collections::HashMap::new();
        for sys in ["_id", "_tenant_id", "_company_id", "_created_by", "_updated_by"] {
            map.insert(sys.to_string(), "uuid".to_string());
        }
        map.insert("_created_at".to_string(), "timestamptz".to_string());
        map.insert("_updated_at".to_string(), "timestamptz".to_string());
        map.insert("_system_version".to_string(), "bigint".to_string());

        if let Ok(Some(meta)) = self.get_meta_object(entity).await {
            for f in &meta.fields {
                let ty = f.sql_type.to_ascii_lowercase();
                map.insert(to_snake_case(&f.field_name), ty.clone());
                map.insert(f.field_name.to_ascii_lowercase(), ty);
            }
            if let Some(cols) = meta.definition.get("columns").and_then(|v| v.as_array()) {
                for c in cols {
                    if let (Some(name), Some(ty)) = (
                        c.get("sql_name")
                            .or_else(|| c.get("name"))
                            .and_then(|v| v.as_str()),
                        c.get("sql_type").and_then(|v| v.as_str()),
                    ) {
                        map.insert(to_snake_case(name), ty.to_ascii_lowercase());
                    }
                }
            }
        }
        map
    }
}

fn bind_query_filter_param(
    args: &mut sqlx::postgres::PgArguments,
    param_idx: &mut usize,
    safe_col: &str,
    col_ty: Option<&str>,
    val: &serde_json::Value,
) -> Result<(String, String), RuntimeError> {
    use sqlx::Arguments;

    let lhs = format!("t.\"{}\"", safe_col);
    *param_idx += 1;
    let ph = format!("${}", *param_idx);

    match val {
        serde_json::Value::String(s) => {
            if col_ty.is_some_and(|t| t == "uuid")
                || (col_ty.is_none() && Uuid::parse_str(s).is_ok())
            {
                if let Ok(u) = Uuid::parse_str(s) {
                    args.add(u)
                        .map_err(|e| RuntimeError::Internal(e.to_string()))?;
                    return Ok((lhs, ph));
                }
            }
            if col_ty.is_some_and(|t| t.contains("timestamp")) {
                if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(s) {
                    args.add(dt.with_timezone(&chrono::Utc))
                        .map_err(|e| RuntimeError::Internal(e.to_string()))?;
                    return Ok((lhs, ph));
                }
            }
            if col_ty.is_some_and(|t| t == "date") {
                if let Ok(d) = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d") {
                    args.add(d)
                        .map_err(|e| RuntimeError::Internal(e.to_string()))?;
                    return Ok((lhs, ph));
                }
            }
            if col_ty.is_some_and(|t| t == "integer" || t == "smallint" || t == "bigint") {
                if let Ok(n) = s.trim().parse::<i64>() {
                    args.add(n)
                        .map_err(|e| RuntimeError::Internal(e.to_string()))?;
                    return Ok((lhs, ph));
                }
            }
            if col_ty.is_some_and(|t| t.starts_with("numeric") || t.starts_with("decimal")) {
                if let Ok(d) = s.trim().parse::<Decimal>() {
                    args.add(d)
                        .map_err(|e| RuntimeError::Internal(e.to_string()))?;
                    return Ok((lhs, ph));
                }
            }
            args.add(s.clone())
                .map_err(|e| RuntimeError::Internal(e.to_string()))?;
            let effective_lhs = match col_ty {
                Some(t) if t == "text" || t.starts_with("character") || t == "bpchar" => lhs,
                _ => format!("t.\"{}\"::text", safe_col),
            };
            Ok((effective_lhs, ph))
        }
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                args.add(i)
                    .map_err(|e| RuntimeError::Internal(e.to_string()))?;
            } else if let Ok(d) = n.to_string().parse::<Decimal>() {
                args.add(d)
                    .map_err(|e| RuntimeError::Internal(e.to_string()))?;
            } else if let Some(f) = n.as_f64() {
                args.add(f)
                    .map_err(|e| RuntimeError::Internal(e.to_string()))?;
            } else {
                args.add(n.to_string())
                    .map_err(|e| RuntimeError::Internal(e.to_string()))?;
            }
            Ok((lhs, ph))
        }
        serde_json::Value::Bool(b) => {
            args.add(*b)
                .map_err(|e| RuntimeError::Internal(e.to_string()))?;
            Ok((lhs, ph))
        }
        other => {
            args.add(other.to_string())
                .map_err(|e| RuntimeError::Internal(e.to_string()))?;
            Ok((format!("t.\"{}\"::text", safe_col), ph))
        }
    }
}

fn rewrite_flow_subquery(subq: &str, physical_table: &str, table: &str) -> String {
    let bare_phys = physical_table
        .rsplit('.')
        .next()
        .unwrap_or(physical_table)
        .trim_matches('"');
    subq.replace(&format!("\"{}\".", physical_table), "t.")
        .replace(&format!("\"{}\".", bare_phys), "t.")
        .replace(&format!("\"{}\".", table.to_lowercase()), "t.")
        .replace(&format!("\"{}\".", to_snake_case(table)), "t.")
        .replace(&format!("\"{}\".", table), "t.")
}

/// One list projection. An unnamed list is table columns only. A named field
/// list includes a FlowField when that field was requested.
pub(crate) fn list_select_projection(
    fields: Option<&[String]>,
    flow_fields_map: &std::collections::HashMap<String, String>,
    physical_table: &str,
    table: &str,
) -> String {
    match fields {
        Some(f) if !f.is_empty() => {
            let valid_fields: Vec<&String> = f
                .iter()
                .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
                .collect();

            if valid_fields.is_empty() {
                "to_jsonb(t.*)".to_string()
            } else {
                let mut pairs = Vec::new();
                let mut has_id = false;

                for col in &valid_fields {
                    let col_snake = to_snake_case(col);
                    let safe_col =
                        sanitize_identifier(&col_snake).unwrap_or_else(|_| (*col).clone());
                    if safe_col == "_id" || safe_col == "id" {
                        has_id = true;
                    }

                    if let Some(subquery) = flow_fields_map
                        .get(&col.to_lowercase())
                        .or_else(|| flow_fields_map.get(&col_snake))
                    {
                        let rewritten_sub =
                            rewrite_flow_subquery(subquery, physical_table, table);
                        pairs.push(format!("'{}', {}", safe_col, rewritten_sub));
                    } else {
                        pairs.push(format!("'{}', t.\"{}\"", safe_col, safe_col));
                    }
                }

                if !has_id {
                    pairs.push("'_id', t.\"_id\"".to_string());
                }

                format!("jsonb_build_object({})", pairs.join(", "))
            }
        }
        _ => "to_jsonb(t.*)".to_string(),
    }
}

/// Build a parameterized PostgreSQL `SELECT` statement using `sea-query` AST.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_entity_select_sql(
    physical_table: &str,
    projection: &str,
    ctx: &SessionContext,
    data_per_company: bool,
    params: &EntityQueryParams,
    limit: i64,
    offset: i64,
    cast_decimal_via_text: bool,
) -> Result<(String, sea_query::Values), RuntimeError> {
    let phys_ref = PhysicalTableRef::parse(physical_table)?;
    let mut select = Query::select();
    select.expr_as(Expr::cust(projection.to_string()), Alias::new("data"));
    if let Some(schema) = phys_ref.schema {
        select.from_as((Alias::new(schema), Alias::new(phys_ref.table)), Alias::new("t"));
    } else {
        select.from_as(Alias::new(phys_ref.table), Alias::new("t"));
    }

    apply_entity_filters(
        &mut select,
        ctx,
        data_per_company,
        params,
        cast_decimal_via_text,
    );
    let has_cursor = params
        .after
        .as_deref()
        .is_some_and(|a| Uuid::parse_str(a).is_ok());
    apply_entity_sorts(&mut select, params.sort.as_deref(), has_cursor)?;

    select
        .limit(limit.max(0) as u64)
        .offset(offset.max(0) as u64);

    Ok(select.build(PostgresQueryBuilder))
}

/// Build a parameterized PostgreSQL `COUNT(*)` statement using `sea-query` AST.
pub(crate) fn build_entity_count_sql(
    physical_table: &str,
    ctx: &SessionContext,
    data_per_company: bool,
    params: &EntityQueryParams,
    cast_decimal_via_text: bool,
) -> Result<(String, sea_query::Values), RuntimeError> {
    let phys_ref = PhysicalTableRef::parse(physical_table)?;
    let mut select = Query::select();
    select.expr(Func::count(Expr::cust("*")).cast_as(Alias::new("bigint")));
    if let Some(schema) = phys_ref.schema {
        select.from_as((Alias::new(schema), Alias::new(phys_ref.table)), Alias::new("t"));
    } else {
        select.from_as(Alias::new(phys_ref.table), Alias::new("t"));
    }

    apply_entity_filters(
        &mut select,
        ctx,
        data_per_company,
        params,
        cast_decimal_via_text,
    );

    Ok(select.build(PostgresQueryBuilder))
}

fn decimal_expr(dec: Decimal, cast_decimal_via_text: bool) -> sea_query::SimpleExpr {
    if cast_decimal_via_text {
        Expr::val(dec.to_string())
            .cast_as(Alias::new("text"))
            .cast_as(Alias::new("numeric"))
    } else {
        Expr::val(dec).into()
    }
}

fn apply_entity_filters(
    select: &mut SelectStatement,
    ctx: &SessionContext,
    data_per_company: bool,
    params: &EntityQueryParams,
    cast_decimal_via_text: bool,
) {
    let t_alias = Alias::new("t");

    if !ctx.tenant_id.is_nil() {
        select.and_where(Expr::col((t_alias.clone(), Alias::new("_tenant_id"))).eq(ctx.tenant_id));
    } else {
        select.and_where(Expr::col((t_alias.clone(), Alias::new("_tenant_id"))).is_null());
    }

    if data_per_company {
        if !ctx.company_id.is_nil() {
            select.and_where(
                Expr::col((t_alias.clone(), Alias::new("_company_id"))).eq(ctx.company_id),
            );
        } else {
            select.and_where(Expr::col((t_alias.clone(), Alias::new("_company_id"))).is_null());
        }
    }

    if let Some(f_str) = &params.filter {
        if let Ok(filter_obj) =
            serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(f_str)
        {
            for (k, v) in filter_obj {
                let col_name = if k.starts_with('_') {
                    k.clone()
                } else {
                    to_snake_case(&k)
                };

                let Ok(safe_col) = sanitize_identifier(&col_name) else {
                    continue;
                };
                let col_ref = (t_alias.clone(), Alias::new(safe_col));

                match v {
                    serde_json::Value::String(s) => {
                        let needle = s.replace(['%', '_', '\\'], "");
                        select.and_where(
                            Expr::col(col_ref)
                                .cast_as(Alias::new("text"))
                                .ilike(format!("%{needle}%")),
                        );
                    }
                    serde_json::Value::Number(n) => {
                        match n.to_string().parse::<Decimal>() {
                            Ok(dec) => {
                                select.and_where(
                                    Expr::col(col_ref).eq(decimal_expr(dec, cast_decimal_via_text)),
                                );
                            }
                            Err(_) => {
                                select.and_where(Expr::col(col_ref).eq(n.to_string()));
                            }
                        }
                    }
                    serde_json::Value::Bool(b) => {
                        select.and_where(Expr::col(col_ref).eq(b));
                    }
                    serde_json::Value::Null => {
                        select.and_where(Expr::col(col_ref).is_null());
                    }
                    serde_json::Value::Object(op) => {
                        for (op_key, op_val) in &op {
                            if op_key == "$contains" {
                                if let serde_json::Value::String(s) = op_val {
                                    let needle = s.replace(['%', '_', '\\'], "");
                                    select.and_where(
                                        Expr::col(col_ref.clone())
                                            .cast_as(Alias::new("text"))
                                            .ilike(format!("%{needle}%")),
                                    );
                                }
                                continue;
                            }

                            if matches!(op_val, serde_json::Value::Null) {
                                match op_key.as_str() {
                                    "$eq" => {
                                        select.and_where(Expr::col(col_ref.clone()).is_null());
                                    }
                                    "$ne" => {
                                        select.and_where(Expr::col(col_ref.clone()).is_not_null());
                                    }
                                    _ => {}
                                }
                                continue;
                            }

                            let apply_cmp = |lhs: sea_query::SimpleExpr,
                                             rhs: sea_query::SimpleExpr|
                             -> Option<sea_query::SimpleExpr> {
                                match op_key.as_str() {
                                    "$eq" => Some(lhs.eq(rhs)),
                                    "$ne" => Some(lhs.ne(rhs)),
                                    "$gt" => Some(lhs.gt(rhs)),
                                    "$gte" => Some(lhs.gte(rhs)),
                                    "$lt" => Some(lhs.lt(rhs)),
                                    "$lte" => Some(lhs.lte(rhs)),
                                    _ => None,
                                }
                            };

                            match op_val {
                                serde_json::Value::String(s) => {
                                    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(s) {
                                        if let Some(pred) = apply_cmp(
                                            Expr::col(col_ref.clone()).into(),
                                            Expr::val(dt.with_timezone(&chrono::Utc)).into(),
                                        ) {
                                            select.and_where(pred);
                                        }
                                    } else if let Ok(d) =
                                        chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
                                    {
                                        if let Some(pred) = apply_cmp(
                                            Expr::col(col_ref.clone()).into(),
                                            Expr::val(d).into(),
                                        ) {
                                            select.and_where(pred);
                                        }
                                    } else if let Some(pred) = apply_cmp(
                                        Expr::col(col_ref.clone()).cast_as(Alias::new("text")),
                                        Expr::val(s.clone()).into(),
                                    ) {
                                        select.and_where(pred);
                                    }
                                }
                                serde_json::Value::Number(n) => {
                                    let rhs = match n.to_string().parse::<Decimal>() {
                                        Ok(dec) => decimal_expr(dec, cast_decimal_via_text),
                                        Err(_) => Expr::val(n.to_string()).into(),
                                    };
                                    if let Some(pred) =
                                        apply_cmp(Expr::col(col_ref.clone()).into(), rhs)
                                    {
                                        select.and_where(pred);
                                    }
                                }
                                serde_json::Value::Bool(b) => {
                                    if let Some(pred) = apply_cmp(
                                        Expr::col(col_ref.clone()).into(),
                                        Expr::val(*b).into(),
                                    ) {
                                        select.and_where(pred);
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    if let Some(after) = &params.after {
        if let Ok(after_id) = Uuid::parse_str(after) {
            select.and_where(Expr::col((t_alias, Alias::new("_id"))).gt(after_id));
        }
    }
}

fn apply_entity_sorts(
    select: &mut SelectStatement,
    sort: Option<&str>,
    has_cursor: bool,
) -> Result<(), RuntimeError> {
    let t_alias = Alias::new("t");
    let mut added = false;
    let mut has_id_sort = false;

    if let Some(s) = sort {
        for p in s.split(',') {
            let trimmed = p.trim();
            if trimmed.is_empty() {
                continue;
            }

            let (col, order) = if let Some(stripped) = trimmed.strip_prefix('-') {
                (stripped.trim(), Order::Desc)
            } else if let Some(stripped) = trimmed.strip_prefix('+') {
                (stripped.trim(), Order::Asc)
            } else if let Some((c, d)) = trimmed.split_once(':') {
                (
                    c.trim(),
                    if d.trim().eq_ignore_ascii_case("desc") {
                        Order::Desc
                    } else {
                        Order::Asc
                    },
                )
            } else if let Some((c, d)) = trimmed.split_once(' ') {
                (
                    c.trim(),
                    if d.trim().eq_ignore_ascii_case("desc") {
                        Order::Desc
                    } else {
                        Order::Asc
                    },
                )
            } else {
                (trimmed, Order::Asc)
            };

            let col_name = if col.starts_with('_') {
                col.to_string()
            } else {
                to_snake_case(col)
            };
            let safe_col = sanitize_identifier(&col_name)?;
            if safe_col == "_id" {
                has_id_sort = true;
            }
            select.order_by((t_alias.clone(), Alias::new(safe_col)), order);
            added = true;
        }
    }

    if !added {
        if has_cursor {
            select.order_by((t_alias, Alias::new("_id")), Order::Asc);
        } else {
            select.order_by((t_alias, Alias::new("_created_at")), Order::Desc);
        }
    } else if has_cursor && !has_id_sort {
        select.order_by((t_alias, Alias::new("_id")), Order::Asc);
    }

    Ok(())
}

/// Bind `sea_query::Values` into `sqlx::postgres::PgArguments`.
pub(crate) fn bind_sea_values(
    args: &mut sqlx::postgres::PgArguments,
    values: &sea_query::Values,
) -> Result<(), RuntimeError> {
    use sqlx::Arguments;
    for val in &values.0 {
        let added = match val {
            Value::Bool(v) => args.add(*v),
            Value::TinyInt(v) => args.add(v.map(i16::from)),
            Value::SmallInt(v) => args.add(*v),
            Value::Int(v) => args.add(*v),
            Value::BigInt(v) => args.add(*v),
            Value::TinyUnsigned(v) => args.add(v.map(i32::from)),
            Value::SmallUnsigned(v) => args.add(v.map(i32::from)),
            Value::Unsigned(v) => args.add(v.map(i64::from)),
            Value::BigUnsigned(v) => args.add(v.map(|u| u as i64)),
            Value::Float(v) => args.add(*v),
            Value::Double(v) => args.add(*v),
            Value::String(v) => args.add(v.as_deref().cloned()),
            Value::Char(v) => args.add(v.map(|c| c.to_string())),
            Value::Bytes(v) => args.add(v.as_deref().cloned()),
            Value::Json(v) => args.add(v.as_deref().cloned()),
            Value::ChronoDate(v) => args.add(v.as_deref().copied()),
            Value::ChronoTime(v) => args.add(v.as_deref().copied()),
            Value::ChronoDateTime(v) => args.add(v.as_deref().copied()),
            Value::ChronoDateTimeUtc(v) => args.add(v.as_deref().copied()),
            Value::ChronoDateTimeLocal(v) => {
                args.add(v.as_deref().map(|d| d.with_timezone(&chrono::Utc)))
            }
            Value::ChronoDateTimeWithTimeZone(v) => {
                args.add(v.as_deref().map(|d| d.with_timezone(&chrono::Utc)))
            }
            Value::Uuid(v) => args.add(v.as_deref().copied()),
            Value::Decimal(v) => args.add(v.as_deref().copied()),
        };
        added.map_err(|e| RuntimeError::Internal(e.to_string()))?;
    }
    Ok(())
}

/// Convert `sea_query::Values` into `tokio-postgres` `SqlParam` slices.
pub(crate) fn sea_values_to_sql_params(
    values: &sea_query::Values,
) -> Result<Vec<SqlParam>, RuntimeError> {
    let mut out = Vec::with_capacity(values.0.len());
    for val in &values.0 {
        let param = match val {
            Value::Bool(Some(b)) => SqlParam::Bool(*b),
            Value::TinyInt(Some(i)) => SqlParam::Int(i64::from(*i)),
            Value::SmallInt(Some(i)) => SqlParam::Int(i64::from(*i)),
            Value::Int(Some(i)) => SqlParam::Int(i64::from(*i)),
            Value::BigInt(Some(i)) => SqlParam::Int(*i),
            Value::TinyUnsigned(Some(u)) => SqlParam::Int(i64::from(*u)),
            Value::SmallUnsigned(Some(u)) => SqlParam::Int(i64::from(*u)),
            Value::Unsigned(Some(u)) => SqlParam::Int(i64::from(*u)),
            Value::BigUnsigned(Some(u)) => SqlParam::Int(*u as i64),
            Value::Float(Some(f)) => SqlParam::Float(f64::from(*f)),
            Value::Double(Some(d)) => SqlParam::Float(*d),
            Value::String(Some(s)) => SqlParam::Text((**s).clone()),
            Value::Char(Some(c)) => SqlParam::Text(c.to_string()),
            Value::Json(Some(j)) => SqlParam::Json((**j).clone()),
            Value::Uuid(Some(u)) => SqlParam::Uuid(**u),
            Value::ChronoDate(Some(d)) => SqlParam::Date(**d),
            Value::ChronoDateTimeUtc(Some(dt)) => SqlParam::Timestamp(**dt),
            Value::Decimal(Some(dec)) => SqlParam::Text(dec.to_string()),
            Value::Bool(None)
            | Value::TinyInt(None)
            | Value::SmallInt(None)
            | Value::Int(None)
            | Value::BigInt(None)
            | Value::TinyUnsigned(None)
            | Value::SmallUnsigned(None)
            | Value::Unsigned(None)
            | Value::BigUnsigned(None)
            | Value::Float(None)
            | Value::Double(None)
            | Value::String(None)
            | Value::Char(None)
            | Value::Json(None)
            | Value::Uuid(None)
            | Value::ChronoDate(None)
            | Value::ChronoDateTimeUtc(None)
            | Value::Decimal(None) => SqlParam::Null,
            other => {
                return Err(RuntimeError::Internal(format!(
                    "Unsupported SeaQuery pipelined parameter: {other:?}"
                )));
            }
        };
        out.push(param);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_ctx() -> SessionContext {
        SessionContext {
            tenant_id: Uuid::parse_str("11111111-1111-1111-1111-111111111111").unwrap(),
            company_id: Uuid::parse_str("22222222-2222-2222-2222-222222222222").unwrap(),
            user_id: Uuid::nil(),
            roles: vec!["admin".to_string()],
        }
    }

    #[test]
    fn test_sea_query_select_ast_filters_sort_cursor() {
        let ctx = test_ctx();
        let params = EntityQueryParams {
            filter: Some(
                serde_json::json!({
                    "name": "Acme",
                    "amount": { "$gte": 100.50 },
                    "postingDate": { "$eq": "2026-04-01" },
                    "memo": { "$contains": "inv" }
                })
                .to_string(),
            ),
            sort: Some("-amount,name:asc".to_string()),
            after: Some("33333333-3333-3333-3333-333333333333".to_string()),
            ..Default::default()
        };

        let (sql, values) = build_entity_select_sql(
            "sales_invoice",
            "to_jsonb(t.*)",
            &ctx,
            true,
            &params,
            25,
            0,
            false,
        )
        .expect("select SQL builds");

        assert!(sql.contains(r#"FROM "sales_invoice" AS "t""#), "sql={sql}");
        assert!(sql.contains(r#""t"."_tenant_id" = $1"#), "sql={sql}");
        assert!(sql.contains(r#""t"."_company_id" = $2"#), "sql={sql}");
        assert!(sql.contains("ILIKE"), "sql={sql}");
        assert!(sql.contains(r#"ORDER BY "t"."amount" DESC, "t"."name" ASC"#), "sql={sql}");
        assert!(sql.contains("LIMIT"), "sql={sql}");
        assert!(sql.contains("OFFSET"), "sql={sql}");

        let mut pg_args = sqlx::postgres::PgArguments::default();
        bind_sea_values(&mut pg_args, &values).expect("sqlx binds succeed");
    }

    #[test]
    fn test_sea_query_count_ast_and_pipelined_decimal_cast() {
        let ctx = test_ctx();
        let params = EntityQueryParams {
            filter: Some(r#"{"total": {"$gt": 42.25}, "active": true}"#.to_string()),
            ..Default::default()
        };

        let (count_sql, count_vals) =
            build_entity_count_sql("gl_entry", &ctx, false, &params, false)
                .expect("count SQL builds");
        assert!(count_sql.contains(r#"COUNT(*)"#), "count_sql={count_sql}");
        assert!(count_sql.contains(r#"FROM "gl_entry" AS "t""#), "count_sql={count_sql}");
        assert!(!count_sql.contains("_company_id"), "count_sql={count_sql}");

        let mut pg_args = sqlx::postgres::PgArguments::default();
        bind_sea_values(&mut pg_args, &count_vals).expect("count binds succeed");

        let (stream_sql, stream_vals) = build_entity_select_sql(
            "gl_entry",
            "to_jsonb(t.*)",
            &ctx,
            false,
            &params,
            50,
            0,
            true,
        )
        .expect("stream SQL builds");
        assert!(
            stream_sql.contains("CAST(CAST(") && stream_sql.contains("AS numeric)"),
            "stream_sql={stream_sql}"
        );
        let sql_params = sea_values_to_sql_params(&stream_vals).expect("SqlParam mapping");
        assert!(sql_params.len() >= 5);
    }

    #[test]
    fn test_schema_per_company_table_and_cursor_tiebreaker_sort() {
        let ctx = test_ctx();
        let params = EntityQueryParams {
            sort: Some("-amount".to_string()),
            after: Some("33333333-3333-3333-3333-333333333333".to_string()),
            ..Default::default()
        };
        let (sql, _) = build_entity_select_sql(
            "\"comp_acme\".\"sales_invoice\"",
            "to_jsonb(t.*)",
            &ctx,
            true,
            &params,
            25,
            0,
            false,
        )
        .expect("schema-qualified SeaQuery builds");
        assert!(sql.contains(r#"FROM "comp_acme"."sales_invoice" AS "t""#), "{sql}");
        assert!(sql.contains(r#"ORDER BY "t"."amount" DESC, "t"."_id" ASC"#), "{sql}");
    }
}
