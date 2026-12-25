use bosc_ir::AotPreparedStatementIR;
use dashmap::DashMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use tracing::{info, warn};
use crate::RuntimeError;

fn normalize_key_part(s: &str) -> String {
    s.bytes()
        .filter(|b| !matches!(b, b'"' | b'_' | b' '))
        .map(|b| (b as char).to_ascii_lowercase())
        .collect()
}

/// High-Performance In-Memory AOT Prepared SQL Statement Registry
#[derive(Clone, Default)]
pub struct PreparedStatementRegistry {
    /// In-memory cache of AOT prepared SQL statements keyed by query name (lowercase)
    statements: Arc<DashMap<String, Arc<AotPreparedStatementIR>>>,
    /// O(1) secondary index keyed by normalized `(table, kind)`
    by_table_kind: Arc<DashMap<(String, String), Arc<AotPreparedStatementIR>>>,
}

impl PreparedStatementRegistry {
    pub fn new() -> Self {
        Self {
            statements: Arc::new(DashMap::new()),
            by_table_kind: Arc::new(DashMap::new()),
        }
    }

    /// Register a verified AOT prepared statement
    pub fn register(&self, stmt: AotPreparedStatementIR) {
        let key = stmt.name.to_ascii_lowercase();
        let tk = (normalize_key_part(&stmt.table), normalize_key_part(&stmt.kind));
        let shared = Arc::new(stmt);
        self.by_table_kind.insert(tk, Arc::clone(&shared));
        self.statements.insert(key, shared);
    }

    /// Lookup a prepared statement by exact name (zero-clone Arc handle)
    pub fn get(&self, name: &str) -> Option<Arc<AotPreparedStatementIR>> {
        let key = name.to_ascii_lowercase();
        self.statements.get(&key).map(|v| Arc::clone(v.value()))
    }

    /// Lookup a prepared statement by table name and kind (e.g. "User", "get_by_id" or "insert")
    pub fn get_table_kind(&self, table: &str, kind: &str) -> Option<Arc<AotPreparedStatementIR>> {
        let tk = (normalize_key_part(table), normalize_key_part(kind));
        self.by_table_kind.get(&tk).map(|v| Arc::clone(v.value()))
    }

    /// Check if a prepared statement exists in registry
    pub fn contains(&self, name: &str) -> bool {
        self.statements.contains_key(&name.to_ascii_lowercase())
    }

    /// Total count of loaded prepared statements
    pub fn count(&self) -> usize {
        self.statements.len()
    }

    /// Clear all cached AOT prepared statements (e.g. on database switch).
    pub fn clear(&self) {
        self.statements.clear();
        self.by_table_kind.clear();
    }

    /// Remove cached AOT prepared statements for a single table (e.g. before drop/alter).
    pub fn invalidate_table(&self, table: &str) {
        let norm = normalize_key_part(table);
        self.by_table_kind.retain(|(t, _), _| t != &norm);
        self.statements.retain(|_, stmt| normalize_key_part(&stmt.table) != norm);
    }

    /// Regenerate and register AOT prepared statements for a slice of compiled tables.
    pub fn register_tables(
        &self,
        generator: &bosc_codegen_db::PostgresGenerator,
        tables: &[bosc_ir::TableIR],
    ) -> usize {
        for table in tables {
            self.invalidate_table(&table.name);
        }
        let stmts = generator.generate_aot_prepared_queries(tables);
        let count = stmts.len();
        for stmt in stmts {
            self.register(stmt);
        }
        count
    }

    /// Scan directory, load all prepared_queries.json files, and register statements into memory
    pub fn load_from_dir(&self, dir: &Path) -> Result<usize, RuntimeError> {
        if !dir.exists() {
            return Ok(0);
        }

        let mut loaded_count = 0;
        let entries = fs::read_dir(dir).map_err(|e| {
            RuntimeError::Internal(format!("Failed to read prepared queries directory {:?}: {}", dir, e))
        })?;

        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && path.file_name().and_then(|s| s.to_str()) == Some("prepared_queries.json") {
                match fs::read_to_string(&path) {
                    Ok(content) => match serde_json::from_str::<Vec<AotPreparedStatementIR>>(&content) {
                        Ok(stmts) => {
                            for stmt in stmts {
                                info!(
                                    "[PREPARED STMTS] Registered AOT query: {} (table: {}, kind: {})",
                                    stmt.name, stmt.table, stmt.kind
                                );
                                self.register(stmt);
                                loaded_count += 1;
                            }
                        }
                        Err(e) => {
                            warn!("[PREPARED STMTS] Failed to parse {:?}: {}", path, e);
                        }
                    },
                    Err(e) => {
                        warn!("[PREPARED STMTS] Failed to read {:?}: {}", path, e);
                    }
                }
            } else if path.is_dir() {
                // Recursively scan subdirectories (e.g. dist/packages/<pkg>/schema/)
                if let Ok(count) = self.load_from_dir(&path) {
                    loaded_count += count;
                }
            }
        }

        Ok(loaded_count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_register_and_lookup() {
        let registry = PreparedStatementRegistry::new();
        let stmt = AotPreparedStatementIR {
            name: "Customer_GetById".to_string(),
            table: "Customer".to_string(),
            kind: "get_by_id".to_string(),
            sql: "SELECT * FROM \"customer\" WHERE \"id\" = $1;".to_string(),
            param_names: vec!["id".to_string()],
        };
        registry.register(stmt);
        assert_eq!(registry.count(), 1);
        assert!(registry.contains("Customer_GetById"));

        let found = registry.get_table_kind("Customer", "get_by_id").expect("found");
        assert_eq!(found.name, "Customer_GetById");
        assert_eq!(found.sql, "SELECT * FROM \"customer\" WHERE \"id\" = $1;");
    }
}
