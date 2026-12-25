use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_postgres::binary_copy::BinaryCopyInWriter;
use tokio_postgres::types::{ToSql, Type};
use tokio_postgres::{Client, NoTls, Statement};
use serde::{Deserialize, Serialize};
use crate::sql_helpers::sanitize_identifier;
use crate::{RuntimeError, SessionContext};

/// Parameter wrapper for dynamic PostgreSQL query parameters
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SqlParam {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    Json(serde_json::Value),
    Uuid(uuid::Uuid),
    Timestamp(chrono::DateTime<chrono::Utc>),
    Date(chrono::NaiveDate),
}

impl From<serde_json::Value> for SqlParam {
    fn from(v: serde_json::Value) -> Self {
        match v {
            serde_json::Value::Null => SqlParam::Null,
            serde_json::Value::Bool(b) => SqlParam::Bool(b),
            serde_json::Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    SqlParam::Int(i)
                } else if let Some(f) = n.as_f64() {
                    SqlParam::Float(f)
                } else {
                    SqlParam::Text(n.to_string())
                }
            }
            serde_json::Value::String(s) => {
                if let Ok(u) = uuid::Uuid::parse_str(&s) {
                    SqlParam::Uuid(u)
                } else {
                    SqlParam::Text(s)
                }
            }
            other => SqlParam::Json(other),
        }
    }
}

impl tokio_postgres::types::ToSql for SqlParam {
    fn to_sql(
        &self,
        ty: &tokio_postgres::types::Type,
        out: &mut tokio_postgres::types::private::BytesMut,
    ) -> Result<tokio_postgres::types::IsNull, Box<dyn std::error::Error + Sync + Send>> {
        match self {
            SqlParam::Null => Ok(tokio_postgres::types::IsNull::Yes),
            SqlParam::Bool(b) => b.to_sql(ty, out),
            SqlParam::Int(i) => {
                if *ty == tokio_postgres::types::Type::INT4 {
                    (*i as i32).to_sql(ty, out)
                } else {
                    i.to_sql(ty, out)
                }
            }
            SqlParam::Float(f) => f.to_sql(ty, out),
            SqlParam::Text(s) => s.to_sql(ty, out),
            SqlParam::Json(v) => v.to_sql(ty, out),
            SqlParam::Uuid(u) => u.to_sql(ty, out),
            SqlParam::Timestamp(dt) => dt.to_sql(ty, out),
            SqlParam::Date(d) => d.to_sql(ty, out),
        }
    }

    fn accepts(_ty: &tokio_postgres::types::Type) -> bool {
        true
    }

    tokio_postgres::types::to_sql_checked!();
}

/// A single query in a pipelined batch request
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipelinedQuery {
    pub sql: String,
    #[serde(default)]
    pub params: Vec<SqlParam>,
}

const MAX_CACHED_STATEMENTS: usize = 256;

/// A pipelined PostgreSQL client with a bounded per-connection prepared statement cache
pub struct PipelinedClient {
    pub client: Client,
    pub statements: HashMap<String, Statement>,
}

impl PipelinedClient {
    pub fn new(client: Client) -> Self {
        Self {
            client,
            statements: HashMap::new(),
        }
    }

    pub async fn get_or_prepare(&mut self, sql: &str) -> Result<Statement, tokio_postgres::Error> {
        if let Some(stmt) = self.statements.get(sql) {
            return Ok(stmt.clone());
        }
        let stmt = self.client.prepare(sql).await?;
        if self.statements.len() >= MAX_CACHED_STATEMENTS {
            self.statements.clear();
        }
        self.statements.insert(sql.to_string(), stmt.clone());
        Ok(stmt)
    }
}

/// RAII connection guard that returns the client to the pool upon drop
pub struct PipelinedPgConn {
    client: Option<PipelinedClient>,
    pool: Arc<PipelinedPgPoolInner>,
    _permit: OwnedSemaphorePermit,
}

impl PipelinedPgConn {
    pub fn try_client(&self) -> Result<&Client, RuntimeError> {
        self.client
            .as_ref()
            .map(|c| &c.client)
            .ok_or_else(|| RuntimeError::Internal("Pipelined connection already returned to pool".to_string()))
    }

    pub fn try_client_mut(&mut self) -> Result<&mut Client, RuntimeError> {
        self.client
            .as_mut()
            .map(|c| &mut c.client)
            .ok_or_else(|| RuntimeError::Internal("Pipelined connection already returned to pool".to_string()))
    }

    pub async fn prepare(&mut self, sql: &str) -> Result<Statement, RuntimeError> {
        let client = self
            .client
            .as_mut()
            .ok_or_else(|| RuntimeError::Internal("Pipelined connection already returned to pool".to_string()))?;
        client
            .get_or_prepare(sql)
            .await
            .map_err(RuntimeError::PipelinedDbError)
    }
}

impl Drop for PipelinedPgConn {
    fn drop(&mut self) {
        // Synchronously push the idle client back BEFORE `_permit` is dropped (struct fields
        // drop after `Drop::drop` returns), preventing `acquire()` from racing to spawn new conns.
        if let Some(c) = self.client.take() {
            if !c.client.is_closed() {
                if let Ok(mut idle) = self.pool.idle_connections.lock() {
                    idle.push(c);
                }
            }
        }
    }
}

struct PipelinedPgPoolInner {
    url: String,
    idle_connections: StdMutex<Vec<PipelinedClient>>,
    semaphore: Arc<Semaphore>,
}

/// High-performance pipelined PostgreSQL connection pool
#[derive(Clone)]
pub struct PipelinedPgPool {
    inner: Arc<PipelinedPgPoolInner>,
}

impl PipelinedPgPool {
    pub fn new(url: &str, max_connections: usize) -> Result<Self, RuntimeError> {
        let normalized = url
            .replace("@localhost:", "@127.0.0.1:")
            .replace("@localhost/", "@127.0.0.1/");

        let config: tokio_postgres::Config = normalized.parse().map_err(|e: tokio_postgres::Error| {
            RuntimeError::Internal(format!("Invalid PostgreSQL URL for pipelined pool: {e}"))
        })?;

        if matches!(config.get_ssl_mode(), tokio_postgres::config::SslMode::Require) {
            return Err(RuntimeError::Internal(
                "PipelinedPgPool does not configure a TLS connector; sslmode=require is refused instead of silently downgrading".to_string(),
            ));
        }

        let max_conn = max_connections.max(2);
        let inner = PipelinedPgPoolInner {
            url: normalized,
            idle_connections: StdMutex::new(Vec::with_capacity(max_conn)),
            semaphore: Arc::new(Semaphore::new(max_conn)),
        };

        Ok(Self {
            inner: Arc::new(inner),
        })
    }

    /// Acquire a pipelined connection from the pool or spawn a new one
    pub async fn acquire(&self) -> Result<PipelinedPgConn, RuntimeError> {
        let permit = self
            .inner
            .semaphore
            .clone()
            .acquire_owned()
            .await
            .map_err(|e| RuntimeError::Internal(format!("Pipelined pool semaphore acquire error: {e}")))?;

        // Try getting an idle connection synchronously (lock is never held across `.await`)
        {
            let mut idle = self
                .inner
                .idle_connections
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            while let Some(c) = idle.pop() {
                if !c.client.is_closed() {
                    return Ok(PipelinedPgConn {
                        client: Some(c),
                        pool: self.inner.clone(),
                        _permit: permit,
                    });
                }
            }
        }

        // Connect a fresh connection
        let config: tokio_postgres::Config = self.inner.url.parse().map_err(|e: tokio_postgres::Error| {
            RuntimeError::Internal(format!("Invalid PostgreSQL URL: {e}"))
        })?;
        if matches!(config.get_ssl_mode(), tokio_postgres::config::SslMode::Require) {
            return Err(RuntimeError::Internal(
                "PipelinedPgPool does not configure a TLS connector; sslmode=require is refused".to_string(),
            ));
        }

        let (client, connection) = config.connect(NoTls).await.map_err(RuntimeError::PipelinedDbError)?;

        // Drive the connection in a background task
        tokio::spawn(async move {
            if let Err(e) = connection.await {
                tracing::debug!("Pipelined PostgreSQL connection closed: {e}");
            }
        });

        Ok(PipelinedPgConn {
            client: Some(PipelinedClient::new(client)),
            pool: self.inner.clone(),
            _permit: permit,
        })
    }

    /// Execute a raw pipelined SQL batch in a single TCP round-trip
    pub async fn execute_batch_sql(
        &self,
        ctx: &SessionContext,
        sql_batch: &str,
    ) -> Result<(), RuntimeError> {
        let conn = self.acquire().await?;
        Self::begin_isolated_tx(&conn, ctx).await?;
        let client = conn.try_client()?;

        if let Err(e) = client.batch_execute(sql_batch).await {
            let _ = client.batch_execute("ROLLBACK;").await;
            return Err(RuntimeError::PipelinedDbError(e));
        }

        client
            .batch_execute("COMMIT;")
            .await
            .map_err(RuntimeError::PipelinedDbError)?;

        Ok(())
    }

    /// Execute a batch of parameterized queries inside a single pipelined transaction
    pub async fn execute_pipelined_batch(
        &self,
        ctx: &SessionContext,
        queries: &[PipelinedQuery],
    ) -> Result<Vec<serde_json::Value>, RuntimeError> {
        let mut conn = self.acquire().await?;
        Self::begin_isolated_tx(&conn, ctx).await?;

        let mut results = Vec::with_capacity(queries.len());

        for q in queries {
            let trimmed = q.sql.trim_start();
            let is_select = trimmed.starts_with("SELECT")
                || trimmed.starts_with("select")
                || trimmed.starts_with("WITH")
                || trimmed.starts_with("with");

            let stmt = match conn.prepare(&q.sql).await {
                Ok(s) => s,
                Err(e) => {
                    if let Ok(c) = conn.try_client() {
                        let _ = c.batch_execute("ROLLBACK;").await;
                    }
                    return Err(e);
                }
            };

            let params: Vec<&(dyn ToSql + Sync)> = q
                .params
                .iter()
                .map(|p| p as &(dyn ToSql + Sync))
                .collect();

            if is_select {
                let client = conn.try_client()?;
                let rows = match client.query(&stmt, &params[..]).await {
                    Ok(r) => r,
                    Err(e) => {
                        let _ = client.batch_execute("ROLLBACK;").await;
                        return Err(RuntimeError::PipelinedDbError(e));
                    }
                };
                let mut json_rows = Vec::with_capacity(rows.len());
                for row in rows {
                    let mut obj = serde_json::Map::new();
                    for (idx, col) in row.columns().iter().enumerate() {
                        let col_name = col.name();
                        let val = decode_pg_column(&row, idx);
                        obj.insert(col_name.to_string(), val);
                    }
                    json_rows.push(serde_json::Value::Object(obj));
                }
                results.push(serde_json::Value::Array(json_rows));
            } else {
                let client = conn.try_client()?;
                let affected = match client.execute(&stmt, &params[..]).await {
                    Ok(a) => a,
                    Err(e) => {
                        let _ = client.batch_execute("ROLLBACK;").await;
                        return Err(RuntimeError::PipelinedDbError(e));
                    }
                };
                let mut obj = serde_json::Map::new();
                obj.insert("affected_rows".to_string(), serde_json::Value::Number(affected.into()));
                results.push(serde_json::Value::Object(obj));
            }
        }

        conn.try_client()?
            .batch_execute("COMMIT;")
            .await
            .map_err(RuntimeError::PipelinedDbError)?;

        Ok(results)
    }

    /// Zero-copy raw JSON query: PostgreSQL formats JSONB directly via json_agg(row_to_json(t))
    /// Returns the raw JSON string without Rust struct serialization overhead.
    pub async fn query_json_raw(
        &self,
        ctx: &SessionContext,
        inner_sql: &str,
        params: &[SqlParam],
    ) -> Result<String, RuntimeError> {
        let mut conn = self.acquire().await?;
        Self::begin_isolated_tx(&conn, ctx).await?;

        let wrapped_sql = format!(
            "SELECT COALESCE(json_agg(row_to_json(t))::text, '[]') FROM ({inner_sql}) t"
        );

        let stmt = match conn.prepare(&wrapped_sql).await {
            Ok(s) => s,
            Err(e) => {
                if let Ok(c) = conn.try_client() {
                    let _ = c.batch_execute("ROLLBACK;").await;
                }
                return Err(e);
            }
        };

        let slice_params: Vec<&(dyn ToSql + Sync)> = params
            .iter()
            .map(|p| p as &(dyn ToSql + Sync))
            .collect();

        let client = conn.try_client()?;
        let row = match client.query_one(&stmt, &slice_params[..]).await {
            Ok(r) => r,
            Err(e) => {
                let _ = client.batch_execute("ROLLBACK;").await;
                return Err(RuntimeError::PipelinedDbError(e));
            }
        };

        client
            .batch_execute("COMMIT;")
            .await
            .map_err(RuntimeError::PipelinedDbError)?;

        let json_text: String = row.get(0);
        Ok(json_text)
    }

    /// Zero-copy raw JSON array query from a single JSONB column (e.g. `t."data"`),
    /// executing inside `BEGIN READ ONLY` with full RLS isolation.
    pub async fn query_json_array_col(
        &self,
        ctx: &SessionContext,
        inner_sql: &str,
        col: &str,
        params: &[SqlParam],
    ) -> Result<String, RuntimeError> {
        let safe_col = sanitize_identifier(col)?;
        let mut conn = self.acquire().await?;
        Self::begin_isolated_readonly_tx(&conn, ctx).await?;

        let wrapped_sql = format!(
            "SELECT COALESCE(json_agg(t.\"{safe_col}\")::text, '[]') FROM ({inner_sql}) t"
        );

        let stmt = match conn.prepare(&wrapped_sql).await {
            Ok(s) => s,
            Err(e) => {
                if let Ok(c) = conn.try_client() {
                    let _ = c.batch_execute("ROLLBACK;").await;
                }
                return Err(e);
            }
        };

        let slice_params: Vec<&(dyn ToSql + Sync)> = params
            .iter()
            .map(|p| p as &(dyn ToSql + Sync))
            .collect();

        let client = conn.try_client()?;
        let row = match client.query_one(&stmt, &slice_params[..]).await {
            Ok(r) => r,
            Err(e) => {
                let _ = client.batch_execute("ROLLBACK;").await;
                return Err(RuntimeError::PipelinedDbError(e));
            }
        };

        client
            .batch_execute("COMMIT;")
            .await
            .map_err(RuntimeError::PipelinedDbError)?;

        let json_text: String = row.get(0);
        Ok(json_text)
    }

    /// Build a validated PostgreSQL `COPY ... FROM STDIN BINARY` statement.
    pub fn build_copy_in_sql(
        physical_table: &str,
        columns: &[String],
    ) -> Result<String, RuntimeError> {
        if columns.is_empty() {
            return Err(RuntimeError::Internal(
                "COPY BINARY requires at least one column".to_string(),
            ));
        }
        let safe_table = sanitize_identifier(physical_table)?;
        let safe_cols: Vec<String> = columns
            .iter()
            .map(|c| sanitize_identifier(c).map(|s| format!("\"{s}\"")))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(format!(
            "COPY \"{safe_table}\" ({}) FROM STDIN BINARY",
            safe_cols.join(", ")
        ))
    }

    /// Bulk-insert rows over PostgreSQL wire `COPY ... FROM STDIN BINARY` protocol
    /// within an isolated transaction holding all tenant/company RLS GUCs.
    pub async fn copy_insert_rows(
        &self,
        ctx: &SessionContext,
        physical_table: &str,
        columns: &[String],
        col_types: &[Type],
        rows: &[Vec<SqlParam>],
    ) -> Result<u64, RuntimeError> {
        if columns.len() != col_types.len() {
            return Err(RuntimeError::Internal(format!(
                "COPY BINARY column count ({}) does not match type count ({})",
                columns.len(),
                col_types.len()
            )));
        }
        if rows.is_empty() {
            return Ok(0);
        }

        let copy_sql = Self::build_copy_in_sql(physical_table, columns)?;
        let conn = self.acquire().await?;
        Self::begin_isolated_tx(&conn, ctx).await?;
        let client = conn.try_client()?;

        let sink = match client.copy_in(&copy_sql).await {
            Ok(s) => s,
            Err(e) => {
                let _ = client.batch_execute("ROLLBACK;").await;
                return Err(RuntimeError::PipelinedDbError(e));
            }
        };

        let writer = BinaryCopyInWriter::new(sink, col_types);
        tokio::pin!(writer);

        for row in rows {
            if row.len() != col_types.len() {
                let _ = client.batch_execute("ROLLBACK;").await;
                return Err(RuntimeError::Internal(format!(
                    "COPY BINARY row column count ({}) does not match expected ({})",
                    row.len(),
                    col_types.len()
                )));
            }
            let slice_params: Vec<&(dyn ToSql + Sync)> = row
                .iter()
                .map(|p| p as &(dyn ToSql + Sync))
                .collect();
            if let Err(e) = writer.as_mut().write(&slice_params).await {
                let _ = client.batch_execute("ROLLBACK;").await;
                return Err(RuntimeError::PipelinedDbError(e));
            }
        }

        let inserted = match writer.finish().await {
            Ok(n) => n,
            Err(e) => {
                let _ = client.batch_execute("ROLLBACK;").await;
                return Err(RuntimeError::PipelinedDbError(e));
            }
        };

        client
            .batch_execute("COMMIT;")
            .await
            .map_err(RuntimeError::PipelinedDbError)?;

        Ok(inserted)
    }

    async fn begin_isolated_tx_mode(
        conn: &PipelinedPgConn,
        ctx: &SessionContext,
        begin_sql: &str,
    ) -> Result<(), RuntimeError> {
        let client = conn.try_client()?;
        client
            .batch_execute(begin_sql)
            .await
            .map_err(RuntimeError::PipelinedDbError)?;

        let iso_sql = "SELECT \
            set_config('statement_timeout', '15s', true), \
            set_config('lock_timeout', '5s', true), \
            set_config('idle_in_transaction_session_timeout', '30s', true), \
            set_config('bos.current_tenant_id', $1, true), \
            set_config('bos.current_company_id', $2, true), \
            set_config('bos.current_user_id', $3, true), \
            set_config('bos.current_roles', $4, true), \
            set_config('bos.tenant_id', $1, true), \
            set_config('bos.company_id', $2, true);";
        let (tenant_str, company_str, user_str, roles_str) =
            crate::db_session::format_identity_params(ctx);

        if let Err(e) = client
            .execute(iso_sql, &[&tenant_str, &company_str, &user_str, &roles_str])
            .await
        {
            let _ = client.batch_execute("ROLLBACK;").await;
            return Err(RuntimeError::PipelinedDbError(e));
        }

        Ok(())
    }

    async fn begin_isolated_tx(
        conn: &PipelinedPgConn,
        ctx: &SessionContext,
    ) -> Result<(), RuntimeError> {
        Self::begin_isolated_tx_mode(conn, ctx, "BEGIN;").await
    }

    async fn begin_isolated_readonly_tx(
        conn: &PipelinedPgConn,
        ctx: &SessionContext,
    ) -> Result<(), RuntimeError> {
        Self::begin_isolated_tx_mode(conn, ctx, "BEGIN READ ONLY;").await
    }
}

struct RawPgNumeric(String);

impl<'a> tokio_postgres::types::FromSql<'a> for RawPgNumeric {
    fn from_sql(
        _ty: &Type,
        raw: &'a [u8],
    ) -> Result<Self, Box<dyn std::error::Error + Sync + Send>> {
        decode_pg_numeric_bytes(raw)
            .map(RawPgNumeric)
            .ok_or_else(|| "invalid PostgreSQL NUMERIC binary payload".into())
    }

    fn accepts(ty: &Type) -> bool {
        *ty == Type::NUMERIC
    }
}

fn decode_pg_numeric_bytes(raw: &[u8]) -> Option<String> {
    if raw.len() < 8 {
        return None;
    }
    let ndigits = u16::from_be_bytes([raw[0], raw[1]]) as usize;
    let weight = i16::from_be_bytes([raw[2], raw[3]]) as i32;
    let sign = u16::from_be_bytes([raw[4], raw[5]]);
    let dscale = u16::from_be_bytes([raw[6], raw[7]]) as usize;
    if sign == 0xC000 || sign == 0xD000 || sign == 0xF000 || raw.len() < 8 + ndigits * 2 {
        return None;
    }
    if ndigits == 0 {
        return if dscale == 0 {
            Some("0".to_string())
        } else {
            Some(format!("0.{}", "0".repeat(dscale)))
        };
    }

    let mut digits = Vec::with_capacity(ndigits);
    for i in 0..ndigits {
        let off = 8 + i * 2;
        digits.push(u16::from_be_bytes([raw[off], raw[off + 1]]));
    }

    let mut out = String::new();
    if sign == 0x4000 {
        out.push('-');
    }

    // Integer part: groups from weight down to 0
    if weight < 0 {
        out.push('0');
    } else {
        for g in 0..=weight as usize {
            let val = digits.get(g).copied().unwrap_or(0);
            if g == 0 {
                out.push_str(&val.to_string());
            } else {
                out.push_str(&format!("{:04}", val));
            }
        }
    }

    if dscale > 0 {
        out.push('.');
        let mut frac = String::new();
        let start_group = if weight < 0 { 0 } else { (weight + 1) as usize };
        let leading_zero_groups = if weight < -1 { (-weight - 1) as usize } else { 0 };
        for _ in 0..leading_zero_groups {
            frac.push_str("0000");
        }
        for g in start_group..digits.len() {
            frac.push_str(&format!("{:04}", digits[g]));
        }
        while frac.len() < dscale {
            frac.push('0');
        }
        out.push_str(&frac[..dscale]);
    }
    Some(out)
}

fn decode_pg_column(row: &tokio_postgres::Row, idx: usize) -> serde_json::Value {
    if let Ok(s) = row.try_get::<_, Option<String>>(idx) {
        s.map(serde_json::Value::String).unwrap_or(serde_json::Value::Null)
    } else if let Ok(n) = row.try_get::<_, Option<RawPgNumeric>>(idx) {
        match n {
            Some(RawPgNumeric(dec_str)) => serde_json::from_str::<serde_json::Value>(&dec_str)
                .unwrap_or(serde_json::Value::String(dec_str)),
            None => serde_json::Value::Null,
        }
    } else if let Ok(i) = row.try_get::<_, Option<i64>>(idx) {
        i.map(|v| serde_json::Value::Number(v.into())).unwrap_or(serde_json::Value::Null)
    } else if let Ok(i) = row.try_get::<_, Option<i32>>(idx) {
        i.map(|v| serde_json::Value::Number(v.into())).unwrap_or(serde_json::Value::Null)
    } else if let Ok(i) = row.try_get::<_, Option<i16>>(idx) {
        i.map(|v| serde_json::Value::Number(v.into())).unwrap_or(serde_json::Value::Null)
    } else if let Ok(f) = row.try_get::<_, Option<f64>>(idx) {
        f.and_then(serde_json::Number::from_f64)
            .map(serde_json::Value::Number)
            .unwrap_or(serde_json::Value::Null)
    } else if let Ok(b) = row.try_get::<_, Option<bool>>(idx) {
        b.map(serde_json::Value::Bool).unwrap_or(serde_json::Value::Null)
    } else if let Ok(v) = row.try_get::<_, Option<serde_json::Value>>(idx) {
        v.unwrap_or(serde_json::Value::Null)
    } else if let Ok(u) = row.try_get::<_, Option<uuid::Uuid>>(idx) {
        u.map(|uid| serde_json::Value::String(uid.to_string())).unwrap_or(serde_json::Value::Null)
    } else if let Ok(dt) = row.try_get::<_, Option<chrono::DateTime<chrono::Utc>>>(idx) {
        dt.map(|v| serde_json::Value::String(v.to_rfc3339())).unwrap_or(serde_json::Value::Null)
    } else if let Ok(ndt) = row.try_get::<_, Option<chrono::NaiveDateTime>>(idx) {
        ndt.map(|v| serde_json::Value::String(v.to_string())).unwrap_or(serde_json::Value::Null)
    } else if let Ok(d) = row.try_get::<_, Option<chrono::NaiveDate>>(idx) {
        d.map(|v| serde_json::Value::String(v.to_string())).unwrap_or(serde_json::Value::Null)
    } else {
        serde_json::Value::Null
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_copy_in_sql_and_reject_invalid() {
        let cols = vec!["_id".to_string(), "code".to_string(), "amount".to_string()];
        let sql = PipelinedPgPool::build_copy_in_sql("gl_entry", &cols)
            .expect("valid COPY BINARY SQL");
        assert_eq!(
            sql,
            "COPY \"gl_entry\" (\"_id\", \"code\", \"amount\") FROM STDIN BINARY"
        );

        assert!(PipelinedPgPool::build_copy_in_sql("gl_entry", &[]).is_err());
        assert!(
            PipelinedPgPool::build_copy_in_sql("gl_entry; DROP TABLE users", &cols).is_err()
        );
        assert!(
            PipelinedPgPool::build_copy_in_sql("gl_entry", &["bad\"col".to_string()]).is_err()
        );
    }

    #[test]
    fn test_format_roles_guc_normalizes_case() {
        let ctx = SessionContext {
            roles: vec![" Admin ".to_string(), "".to_string(), "FINANCE_MGR".to_string()],
            ..Default::default()
        };
        let (_, _, _, roles) = crate::db_session::format_identity_params(&ctx);
        assert_eq!(roles, "admin,finance_mgr");
    }

    #[test]
    fn test_pipelined_pool_rejects_sslmode_require() {
        let res = PipelinedPgPool::new("postgres://user:pass@127.0.0.1:5432/db?sslmode=require", 4);
        assert!(res.is_err(), "sslmode=require must not silently downgrade to NoTls");

        let ok = PipelinedPgPool::new("postgres://user:pass@127.0.0.1:5432/db?sslmode=disable", 4);
        assert!(ok.is_ok());
    }

    #[test]
    fn test_format_identity_params_maps_nil_uuid_to_empty() {
        let ctx = SessionContext {
            tenant_id: uuid::Uuid::nil(),
            company_id: uuid::Uuid::nil(),
            user_id: uuid::Uuid::nil(),
            roles: vec![" Admin ".to_string(), "FINANCE".to_string()],
        };
        let (t, c, u, r) = crate::db_session::format_identity_params(&ctx);
        assert_eq!(t, "");
        assert_eq!(c, "");
        assert_eq!(u, "");
        assert_eq!(r, "admin,finance");
        assert_eq!(MAX_CACHED_STATEMENTS, 256);
    }

    #[test]
    fn test_decode_pg_numeric_bytes_exact_decimal() {
        // -12345.67 => ndigits=3, weight=1, sign=0x4000, dscale=2, digits=[1, 2345, 6700]
        let mut raw = Vec::new();
        raw.extend_from_slice(&3u16.to_be_bytes());
        raw.extend_from_slice(&1i16.to_be_bytes());
        raw.extend_from_slice(&0x4000u16.to_be_bytes());
        raw.extend_from_slice(&2u16.to_be_bytes());
        raw.extend_from_slice(&1u16.to_be_bytes());
        raw.extend_from_slice(&2345u16.to_be_bytes());
        raw.extend_from_slice(&6700u16.to_be_bytes());
        assert_eq!(decode_pg_numeric_bytes(&raw).as_deref(), Some("-12345.67"));

        // 0.05 => ndigits=1, weight=-1, sign=0x0000, dscale=2, digits=[500]
        let mut small = Vec::new();
        small.extend_from_slice(&1u16.to_be_bytes());
        small.extend_from_slice(&(-1i16).to_be_bytes());
        small.extend_from_slice(&0x0000u16.to_be_bytes());
        small.extend_from_slice(&2u16.to_be_bytes());
        small.extend_from_slice(&500u16.to_be_bytes());
        assert_eq!(decode_pg_numeric_bytes(&small).as_deref(), Some("0.05"));
    }
}
