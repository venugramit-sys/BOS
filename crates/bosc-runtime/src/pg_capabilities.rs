//! PostgreSQL 18 Engine & Extension Capability Auto-Detection (`pg_ivm`, `pg_duckdb`, Async I/O).
//!
//! Probes the connected PostgreSQL cluster at boot/connect time to unlock
//! hardware-accelerated execution paths gracefully without breaking compatibility
//! on older PostgreSQL 15/16/17 instances.

use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::sql_helpers::sanitize_identifier;

/// Detected capabilities of the live PostgreSQL cluster.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PgCapabilities {
    /// PostgreSQL major version (e.g. 16, 17, 18).
    pub major_version: u32,
    /// PostgreSQL 18+ Asynchronous I/O method (`worker`, `io_uring`, `sync`) if supported.
    pub io_method: Option<String>,
    /// True when `pg_ivm` (Incremental View Maintenance) is installed for O(Delta) SIFT FlowFields.
    pub has_pg_ivm: bool,
    /// True when `pg_duckdb` is installed for in-DB vectorized columnar OLAP analytics.
    pub has_pg_duckdb: bool,
    /// True when `pg_mooncake` is installed for real-time Iceberg/columnar table mirrors.
    pub has_pg_mooncake: bool,
}

impl PgCapabilities {
    /// Probe the active PostgreSQL pool for engine version, Async I/O mode, and extensions.
    /// Fails soft (returns safe defaults) when probing against a lazy/offline test pool.
    pub async fn probe(pool: &PgPool) -> Self {
        let version_num: i32 = sqlx::query_scalar::<_, String>("SHOW server_version_num")
            .fetch_one(pool)
            .await
            .ok()
            .and_then(|s| s.trim().parse::<i32>().ok())
            .unwrap_or(0);

        let major_version = if version_num > 0 {
            (version_num / 10_000) as u32
        } else {
            0
        };

        let io_method = if major_version >= 18 {
            sqlx::query_scalar::<_, String>("SHOW io_method")
                .fetch_one(pool)
                .await
                .ok()
                .map(|s| s.trim().to_string())
        } else {
            None
        };

        let exts: Vec<String> = sqlx::query_scalar(
            "SELECT extname::text FROM pg_extension WHERE extname IN ('pg_ivm', 'pg_duckdb', 'pg_mooncake')",
        )
        .fetch_all(pool)
        .await
        .unwrap_or_default();

        let has_pg_ivm = exts.iter().any(|e| e == "pg_ivm");
        let has_pg_duckdb = exts.iter().any(|e| e == "pg_duckdb");
        let has_pg_mooncake = exts.iter().any(|e| e == "pg_mooncake");

        tracing::info!(
            major_version = major_version,
            io_method = ?io_method,
            has_pg_ivm = has_pg_ivm,
            has_pg_duckdb = has_pg_duckdb,
            has_pg_mooncake = has_pg_mooncake,
            "Probed PostgreSQL cluster capabilities"
        );

        Self {
            major_version,
            io_method,
            has_pg_ivm,
            has_pg_duckdb,
            has_pg_mooncake,
        }
    }

    /// True if running on PostgreSQL 18 or newer with native Async I/O support.
    pub fn supports_async_io(&self) -> bool {
        self.major_version >= 18
    }

    /// Optimal storage strategy summary string for diagnostics and `/api/health`.
    pub fn summary(&self) -> serde_json::Value {
        serde_json::json!({
            "major_version": self.major_version,
            "async_io_supported": self.supports_async_io(),
            "io_method": self.io_method,
            "pg_ivm": self.has_pg_ivm,
            "pg_duckdb": self.has_pg_duckdb,
            "pg_mooncake": self.has_pg_mooncake,
        })
    }
}

/// Generates DDL for SIFT FlowField views:
/// - When `use_ivm` is `true` (`pg_ivm` available), uses `pgivm.create_immv(...)` for real-time O(Delta) maintenance.
/// - Otherwise emits standard `CREATE OR REPLACE VIEW ...`.
pub fn generate_sift_view_ddl(
    view_name: &str,
    select_sql: &str,
    use_ivm: bool,
) -> Result<String, crate::RuntimeError> {
    let safe_name = sanitize_identifier(view_name)?;
    let trimmed_select = select_sql.trim().trim_end_matches(';');
    if use_ivm {
        let escaped_select = trimmed_select.replace('\'', "''");
        Ok(format!(
            "SELECT pgivm.create_immv('{}', '{}');",
            safe_name, escaped_select
        ))
    } else {
        Ok(format!(
            "CREATE OR REPLACE VIEW \"{}\" AS {};",
            safe_name, trimmed_select
        ))
    }
}

/// Returns the SQL session prefix required to push read-only analytical OLAP scans into DuckDB when available.
pub fn analytical_session_prefix(has_duckdb: bool) -> &'static str {
    if has_duckdb {
        "SET LOCAL duckdb.force_execution = true;"
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pg18_async_io_and_summary() {
        let caps18 = PgCapabilities {
            major_version: 18,
            io_method: Some("io_uring".to_string()),
            has_pg_ivm: true,
            has_pg_duckdb: true,
            has_pg_mooncake: false,
        };
        assert!(caps18.supports_async_io());
        assert_eq!(caps18.summary()["pg_ivm"], serde_json::json!(true));
        assert_eq!(caps18.summary()["io_method"], serde_json::json!("io_uring"));

        let caps16 = PgCapabilities {
            major_version: 16,
            io_method: None,
            has_pg_ivm: false,
            has_pg_duckdb: false,
            has_pg_mooncake: false,
        };
        assert!(!caps16.supports_async_io());
    }

    #[test]
    fn test_generate_sift_view_ddl_ivm_vs_standard() {
        let select_sql = "SELECT customer_id, SUM(amount) AS total_sales FROM sales_line GROUP BY customer_id";

        let ivm_ddl = generate_sift_view_ddl("cust_sift_sales", select_sql, true).unwrap();
        assert!(ivm_ddl.starts_with("SELECT pgivm.create_immv('cust_sift_sales',"));
        assert!(ivm_ddl.contains("GROUP BY customer_id"));

        let std_ddl = generate_sift_view_ddl("cust_sift_sales", select_sql, false).unwrap();
        assert_eq!(
            std_ddl,
            "CREATE OR REPLACE VIEW \"cust_sift_sales\" AS SELECT customer_id, SUM(amount) AS total_sales FROM sales_line GROUP BY customer_id;"
        );

        assert_eq!(
            analytical_session_prefix(true),
            "SET LOCAL duckdb.force_execution = true;"
        );
        assert_eq!(analytical_session_prefix(false), "");
    }
}
