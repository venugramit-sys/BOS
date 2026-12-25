use crate::RuntimeError;
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgPoolOptions;
use sqlx::{PgPool, Row};
use std::time::Instant;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseInfo {
    pub name: String,
    pub size_pretty: String,
    pub size_bytes: i64,
    pub is_current: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableStats {
    pub table_name: String,
    pub table_type: String,
    pub row_count: i64,
    pub total_size: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseDetails {
    pub name: String,
    pub size_pretty: String,
    pub size_bytes: i64,
    pub connection_count: i64,
    pub is_current: bool,
    pub is_provisioned: bool,
    pub kernel_version: Option<String>,
    pub storage_strategy: Option<String>,
    pub meta_objects_count: Option<i64>,
    pub tables: Vec<TableStats>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionTestResult {
    pub success: bool,
    pub latency_ms: u64,
    pub server_version: Option<String>,
    pub database_name: Option<String>,
    pub message: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateDatabaseRequest {
    pub name: String,
    #[serde(default = "default_true")]
    pub init_extensions: bool,
    #[serde(default = "default_true")]
    pub provision_system: bool,
    pub storage_strategy: Option<String>,
    // Optional initial tenant created at database provisioning
    pub tenant_id: Option<Uuid>,
    pub tenant_code: Option<String>,
    pub tenant_name: Option<String>,
    // Optional initial company created at database provisioning
    pub company_id: Option<Uuid>,
    pub company_code: Option<String>,
    pub company_name: Option<String>,
    // Optional base package importation at database creation
    #[serde(default = "default_true")]
    pub import_base_packages: bool,
    #[serde(default)]
    pub packages: Vec<String>,
    #[serde(default)]
    pub template: Option<String>,
    #[serde(default)]
    pub base_currency: Option<String>,
    #[serde(default)]
    pub country_code: Option<String>,
    #[serde(default)]
    pub fiscal_year_start_month: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TenantInfo {
    pub tenant_id: Uuid,
    pub code: String,
    pub name: String,
    pub is_active: bool,
    pub created_at: chrono::DateTime<chrono::Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub company_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claim_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claim_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompanyInfo {
    pub company_id: Uuid,
    pub tenant_id: Option<Uuid>,
    pub code: String,
    pub name: String,
    pub is_active: bool,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Deserialize)]
pub struct CreateTenantRequest {
    pub database: Option<String>,
    pub tenant_id: Option<Uuid>,
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub company_code: Option<String>,
    #[serde(default)]
    pub company_name: Option<String>,
    #[serde(default)]
    pub company_template: Option<String>,
    #[serde(default)]
    pub base_currency: Option<String>,
    #[serde(default)]
    pub admin_username: Option<String>,
    #[serde(default)]
    pub admin_email: Option<String>,
    #[serde(default)]
    pub admin_full_name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateCompanyRequest {
    pub database: Option<String>,
    pub company_id: Option<Uuid>,
    pub tenant_id: Option<Uuid>,
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub template: Option<String>,
    #[serde(default)]
    pub base_currency: Option<String>,
    #[serde(default)]
    pub country_code: Option<String>,
    #[serde(default)]
    pub fiscal_year_start_month: Option<i32>,
    #[serde(default)]
    pub creator_username: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CloneCompanyRequest {
    pub database: Option<String>,
    pub source_code: String,
    pub target_code: String,
    pub target_name: String,
    pub tenant_id: Option<Uuid>,
    #[serde(default)]
    pub copy_data: bool,
    #[serde(default)]
    pub creator_username: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SchemaDriftReport {
    pub status: String,
    pub total_tables: usize,
    pub unindexed_foreign_keys: Vec<String>,
    pub issues_count: usize,
    pub checked_at: String,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
pub struct SwitchDatabaseRequest {
    /// Preferred key. Clients must send an explicit target — there is no silent default.
    pub name: Option<String>,
    /// Alias accepted for older clients; same semantics as `name`.
    pub database: Option<String>,
    pub url: Option<String>,
}

impl SwitchDatabaseRequest {
    /// Resolve the switch target. Empty / whitespace-only values are treated as missing.
    pub fn target(&self) -> Option<String> {
        self.name
            .as_deref()
            .or(self.database.as_deref())
            .or(self.url.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
    }
}

#[derive(Debug, Deserialize, Default)]
pub struct TestConnectionRequest {
    pub url: Option<String>,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManageDatabaseRequest {
    pub action: String,
    pub new_name: Option<String>,
    pub table: Option<String>,
    pub sql: Option<String>,
    pub storage_strategy: Option<String>,
    pub full: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateDatabaseRequest {
    pub new_name: Option<String>,
    pub storage_strategy: Option<String>,
    pub status: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DropDatabaseQuery {
    pub force: Option<bool>,
}

pub struct DatabaseManager;

impl DatabaseManager {
    /// Connect a short-lived admin/maintenance pool with normalized `@localhost` IPv4 resolution
    /// and a 5-second acquire timeout.
    pub(crate) async fn connect_admin_pool(
        url: &str,
        max_connections: u32,
    ) -> Result<PgPool, RuntimeError> {
        let opts = crate::BosEngine::configure_pg_connect_options(url)?;
        let pool = PgPoolOptions::new()
            .acquire_timeout(std::time::Duration::from_secs(5))
            .max_connections(max_connections)
            .connect_with(opts)
            .await?;
        Ok(pool)
    }

    /// Validates database identifier name to prevent SQL injection
    pub fn validate_db_name(name: &str) -> Result<(), RuntimeError> {
        if name.is_empty() || name.len() > 63 {
            return Err(RuntimeError::DatabaseError(sqlx::Error::Configuration(
                "Database name must be between 1 and 63 characters".into(),
            )));
        }
        if !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(RuntimeError::DatabaseError(sqlx::Error::Configuration(
                "Database name must contain only alphanumeric characters, underscores, or dashes"
                    .into(),
            )));
        }
        let lower = name.to_lowercase();
        if lower == "template0" || lower == "template1" {
            return Err(RuntimeError::SecurityError(
                "Cannot modify or drop template databases".into(),
            ));
        }
        Ok(())
    }

    /// Extract database name from connection URL
    pub fn extract_database_name(url: &str) -> String {
        let clean = if let Some(q_pos) = url.find('?') {
            &url[..q_pos]
        } else {
            url
        };
        if let Some(slash_pos) = clean.rfind('/') {
            clean[slash_pos + 1..].to_string()
        } else {
            "postgres".to_string()
        }
    }

    /// Replace database name in connection URL
    pub fn replace_database_name(url: &str, new_db: &str) -> String {
        if let Some(q_pos) = url.find('?') {
            let base = &url[..q_pos];
            let query = &url[q_pos..];
            if let Some(slash_pos) = base.rfind('/') {
                format!("{}/{}{}", &base[..slash_pos], new_db, query)
            } else {
                format!("{}/{}{}", base, new_db, query)
            }
        } else if let Some(slash_pos) = url.rfind('/') {
            format!("{}/{}", &url[..slash_pos], new_db)
        } else {
            format!("{}/{}", url, new_db)
        }
    }

    /// List all databases on the PostgreSQL instance
    pub async fn list_databases(
        pool: &PgPool,
        current_db: &str,
    ) -> Result<Vec<DatabaseInfo>, RuntimeError> {
        let query = r#"
            SELECT 
                sub.name,
                CASE 
                    WHEN sub.is_cur THEN COALESCE(pg_size_pretty(sub.size_bytes), '0 bytes')
                    ELSE 'Cached'
                END as size_pretty,
                sub.size_bytes
            FROM (
                SELECT 
                    datname::text as name, 
                    (datname = current_database()) as is_cur,
                    CASE 
                        WHEN datname = current_database() THEN COALESCE(pg_database_size(datname), 0)
                        ELSE 0
                    END as size_bytes
                FROM pg_database 
                WHERE datistemplate = false 
            ) sub
            ORDER BY sub.name;
        "#;

        let rows = sqlx::query(query).fetch_all(pool).await?;
        let mut dbs = Vec::new();

        for row in rows {
            let name: String = row.try_get("name")?;
            let size_pretty: String = row
                .try_get("size_pretty")
                .unwrap_or_else(|_| "0 bytes".to_string());
            let size_bytes: i64 = row.try_get("size_bytes").unwrap_or(0);
            let is_current = name == current_db;

            dbs.push(DatabaseInfo {
                name,
                size_pretty,
                size_bytes,
                is_current,
            });
        }

        Ok(dbs)
    }

    /// Inspect details and table statistics of a specific database
    pub async fn get_database_details(
        current_url: &str,
        target_name: &str,
        current_db: &str,
        existing_pool: Option<&PgPool>,
    ) -> Result<DatabaseDetails, RuntimeError> {
        Self::validate_db_name(target_name)?;

        let mut target_pool: Option<PgPool> = None;
        let query_pool: &PgPool = match existing_pool {
            Some(p) => p,
            None => {
                let target_url = Self::replace_database_name(current_url, target_name);
                let opts = crate::BosEngine::configure_pg_connect_options(&target_url)?;
                let pool = PgPoolOptions::new()
                    .max_connections(2)
                    .connect_with(opts)
                    .await?;
                target_pool.insert(pool)
            }
        };

        // 1. Fetch size and connection count
        let meta_query = r#"
            SELECT 
                pg_size_pretty(pg_database_size($1)) as size_pretty,
                pg_database_size($1) as size_bytes,
                (SELECT count(*)::bigint FROM pg_stat_activity WHERE datname = $1) as connection_count;
        "#;

        let meta_row = sqlx::query(meta_query)
            .bind(target_name)
            .fetch_one(query_pool)
            .await?;

        let size_pretty: String = meta_row
            .try_get("size_pretty")
            .unwrap_or_else(|_| "0 bytes".to_string());
        let size_bytes: i64 = meta_row.try_get("size_bytes").unwrap_or(0);
        let connection_count: i64 = meta_row.try_get("connection_count").unwrap_or(1);

        // 2. Fetch tables with row count estimates and sizes
        let tables_query = r#"
            SELECT 
                t.table_name::text as table_name,
                t.table_type::text as table_type,
                COALESCE(s.n_live_tup, 0)::bigint as row_count,
                pg_size_pretty(pg_total_relation_size(quote_ident(t.table_name)::regclass)) as total_size
            FROM information_schema.tables t
            LEFT JOIN pg_stat_user_tables s ON s.relname = t.table_name
            WHERE t.table_schema = 'public'
            ORDER BY t.table_name;
        "#;

        let table_rows = sqlx::query(tables_query).fetch_all(query_pool).await?;
        let mut tables = Vec::new();

        for r in table_rows {
            tables.push(TableStats {
                table_name: r.try_get("table_name")?,
                table_type: r.try_get("table_type")?,
                row_count: r.try_get("row_count").unwrap_or(0),
                total_size: r
                    .try_get("total_size")
                    .unwrap_or_else(|_| "0 bytes".to_string()),
            });
        }

        let sys_status = crate::meta_manager::MetaManager::get_system_status(query_pool)
            .await
            .unwrap_or(crate::meta_manager::SystemProvisionStatus {
                is_provisioned: false,
                kernel_version: None,
                schema_version: None,
                status: None,
                storage_strategy: None,
                provisioned_at: None,
                meta_objects_count: 0,
                tenants_count: 0,
                companies_count: 0,
            });

        if let Some(pool) = target_pool {
            pool.close().await;
        }

        Ok(DatabaseDetails {
            name: target_name.to_string(),
            size_pretty,
            size_bytes,
            connection_count,
            is_current: target_name == current_db,
            is_provisioned: sys_status.is_provisioned,
            kernel_version: sys_status.kernel_version,
            storage_strategy: sys_status.storage_strategy,
            meta_objects_count: if sys_status.is_provisioned {
                Some(sys_status.meta_objects_count)
            } else {
                None
            },
            tables,
        })
    }

    /// Create a new PostgreSQL database with optional extensions and BOS system kernel provisioning
    pub async fn create_database(
        current_url: &str,
        req: &CreateDatabaseRequest,
    ) -> Result<serde_json::Value, RuntimeError> {
        let name = &req.name;
        Self::validate_db_name(name)?;

        // Connect to maintenance database 'postgres' to issue CREATE DATABASE outside transaction block
        let maint_url = Self::replace_database_name(current_url, "postgres");
        let maint_pool = Self::connect_admin_pool(&maint_url, 2).await?;

        let create_cmd = format!("CREATE DATABASE \"{}\";", name);
        sqlx::query(&create_cmd).execute(&maint_pool).await?;
        maint_pool.close().await;

        let mut created_tenant_id = None;
        let mut created_company_id = None;
        let mut packages_installed: Vec<String> = Vec::new();

        if req.init_extensions || req.provision_system {
            let new_db_url = Self::replace_database_name(current_url, name);
            let new_pool = Self::connect_admin_pool(&new_db_url, 2).await.map_err(|e| {
                RuntimeError::Internal(format!(
                    "Database '{name}' was created but connecting to it failed ({e}). Kernel/packages were not installed — drop the empty database and retry create-db."
                ))
            })?;
            {
                if req.init_extensions {
                    sqlx::query("CREATE EXTENSION IF NOT EXISTS \"uuid-ossp\";")
                        .execute(&new_pool)
                        .await?;
                    sqlx::query("CREATE EXTENSION IF NOT EXISTS \"pgcrypto\";")
                        .execute(&new_pool)
                        .await?;
                }
                if req.provision_system {
                    let strat = req.storage_strategy.as_deref().unwrap_or("shared_rls");
                    let _ = crate::meta_manager::MetaManager::provision_system_kernel(
                        &new_pool,
                        Some(strat),
                    )
                    .await?;

                    // If user specified initial tenant details, create them now
                    let has_tenant = req.tenant_code.is_some()
                        || req.tenant_name.is_some()
                        || req.tenant_id.is_some();
                    if has_tenant {
                        let t_id = req.tenant_id.unwrap_or_else(Uuid::now_v7);
                        let t_code = req
                            .tenant_code
                            .clone()
                            .unwrap_or_else(|| "DEFAULT".to_string());
                        let t_name = req
                            .tenant_name
                            .clone()
                            .unwrap_or_else(|| "Default Tenant".to_string());

                        sqlx::query(
                            "INSERT INTO \"_bos_tenants\" (\"tenant_id\", \"code\", \"name\", \"is_active\", \"created_at\") VALUES ($1, $2, $3, true, NOW()) ON CONFLICT (\"tenant_id\") DO NOTHING;"
                        )
                        .bind(t_id)
                        .bind(&t_code)
                        .bind(&t_name)
                        .execute(&new_pool)
                        .await?;
                        created_tenant_id = Some(t_id);
                    }

                    // If user specified initial company details, create them (with or without tenant)
                    let has_company = req.company_code.is_some()
                        || req.company_name.is_some()
                        || req.company_id.is_some();
                    if has_company {
                        let c_id = req.company_id.unwrap_or_else(Uuid::now_v7);
                        let c_code = req
                            .company_code
                            .clone()
                            .unwrap_or_else(|| "DEFAULT".to_string());
                        let c_name = req
                            .company_name
                            .clone()
                            .unwrap_or_else(|| "Default Company".to_string());

                        sqlx::query(
                            "INSERT INTO \"_bos_companies\" (\"company_id\", \"tenant_id\", \"code\", \"name\", \"is_active\", \"created_at\") VALUES ($1, $2, $3, $4, true, NOW()) ON CONFLICT (\"company_id\") DO NOTHING;"
                        )
                        .bind(c_id)
                        .bind(created_tenant_id)
                        .bind(&c_code)
                        .bind(&c_name)
                        .execute(&new_pool)
                        .await?;
                        created_company_id = Some(c_id);

                        if strat == "schema_per_company" {
                            let schema =
                                format!("comp_{}", c_code.to_lowercase().replace('-', "_"));
                            let safe_schema = crate::sanitize_identifier(&schema)?;
                            sqlx::raw_sql(&format!(
                                "CREATE SCHEMA IF NOT EXISTS \"{}\";",
                                safe_schema
                            ))
                            .execute(&new_pool)
                            .await
                            .map_err(|e| {
                                RuntimeError::Execution(format!(
                                    "CREATE SCHEMA for company '{c_code}' failed: {e}"
                                ))
                            })?;
                        }
                    }

                    // 4. Import base packages if requested (bos.core is mandatory here)
                    if req.import_base_packages {
                        let mut pkgs_to_install = Vec::new();
                        pkgs_to_install.push("bos.core".to_string());

                        for p in &req.packages {
                            let p_trimmed = p.trim().to_string();
                            if !p_trimmed.is_empty()
                                && !pkgs_to_install
                                    .iter()
                                    .any(|existing| existing.eq_ignore_ascii_case(&p_trimmed))
                            {
                                pkgs_to_install.push(p_trimmed);
                            }
                        }

                        for pkg_id in &pkgs_to_install {
                            let Some(bundle) = Self::load_base_package_bundle(pkg_id).await else {
                                let searched = Self::package_search_roots()
                                    .into_iter()
                                    .map(|p| p.display().to_string())
                                    .collect::<Vec<_>>()
                                    .join(", ");
                                return Err(RuntimeError::Internal(format!(
                                    "create-db requires package '{pkg_id}' but no .bospkg or packages/{pkg_id}/bos.json was found. Searched: [{searched}]. Place bos.core under packages/ next to the dist root (sibling of bin/), set BOS_PACKAGES_DIR, or run from the repo/dist root."
                                )));
                            };
                            match crate::package_manager::PackageManager::install_package_unseeded(
                                &new_pool,
                                bundle,
                                Some(strat),
                                false,
                            )
                            .await
                            {
                                Ok(res) => {
                                    tracing::info!(
                                        "Successfully imported base package '{}' ({} objects) into database '{}'",
                                        res.package_id,
                                        res.objects_installed,
                                        name
                                    );
                                    packages_installed.push(res.package_id);
                                }
                                Err(err) => {
                                    return Err(RuntimeError::Internal(format!(
                                        "create-db failed while installing required package '{pkg_id}' into '{name}': {err}"
                                    )));
                                }
                            }
                        }

                        // Ensure at least one tenant & company archetype exist when packages are imported
                        let eff_tenant_id = match created_tenant_id {
                            Some(tid) => tid,
                            None => {
                                let tid = Uuid::now_v7();
                                sqlx::query(
                                    "INSERT INTO \"_bos_tenants\" (\"tenant_id\", \"code\", \"name\", \"is_active\", \"created_at\") VALUES ($1, 'DEFAULT', 'Default Organization', true, NOW()) ON CONFLICT DO NOTHING",
                                )
                                .bind(tid)
                                .execute(&new_pool)
                                .await?;
                                created_tenant_id = Some(tid);
                                tid
                            }
                        };
                        let eff_comp_code = req
                            .company_code
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("MAIN")
                            .to_ascii_uppercase();
                        let eff_comp_name = req
                            .company_name
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("Main Company")
                            .to_string();
                        let eff_company_id = match created_company_id {
                            Some(cid) => cid,
                            None => {
                                let cid = Uuid::now_v7();
                                sqlx::query(
                                    "INSERT INTO \"_bos_companies\" (\"company_id\", \"tenant_id\", \"code\", \"name\", \"is_active\", \"created_at\") VALUES ($1, $2, $3, $4, true, NOW()) ON CONFLICT DO NOTHING",
                                )
                                .bind(cid)
                                .bind(eff_tenant_id)
                                .bind(&eff_comp_code)
                                .bind(&eff_comp_name)
                                .execute(&new_pool)
                                .await?;
                                created_company_id = Some(cid);
                                cid
                            }
                        };
                        let tmpl = req.template.as_deref().unwrap_or("business_ready");
                        let curr = req.base_currency.as_deref().unwrap_or("INR");
                        let country = req.country_code.as_deref().unwrap_or("IN");
                        let fmonth = req.fiscal_year_start_month.unwrap_or(4);
                        crate::package_manager::PackageManager::seed_company_archetype(
                            &new_pool,
                            eff_tenant_id,
                            eff_company_id,
                            &eff_comp_code,
                            &eff_comp_name,
                            tmpl,
                            curr,
                            country,
                            fmonth,
                            true,
                        )
                        .await
                        .map_err(|e| {
                            RuntimeError::Internal(format!(
                                "create-db installed packages into '{name}' but company archetype seed failed: {e}"
                            ))
                        })?;

                        // Hard gate: bos.core must leave identity tables on the wire.
                        let identity_ok: bool = sqlx::query_scalar(
                            r#"SELECT to_regclass('public."user"') IS NOT NULL
                                      AND to_regclass('public."role"') IS NOT NULL"#,
                        )
                        .fetch_one(&new_pool)
                        .await
                        .unwrap_or(false);
                        if !identity_ok {
                            return Err(RuntimeError::Internal(format!(
                                "create-db reported bos.core install for '{name}' but tables public.\"user\" / public.\"role\" are missing. Check packages/bos.core sources and package install logs, then drop '{name}' and retry."
                            )));
                        }
                        if !packages_installed
                            .iter()
                            .any(|p| p.eq_ignore_ascii_case("bos.core"))
                        {
                            return Err(RuntimeError::Internal(format!(
                                "create-db expected bos.core in packages_installed for '{name}' but got [{list}]",
                                list = packages_installed.join(", ")
                            )));
                        }
                    }
                }
                new_pool.close().await;
            }
        }

        Ok(serde_json::json!({
            "success": true,
            "name": name,
            "provisioned": req.provision_system,
            "storage_strategy": req.storage_strategy.as_deref().unwrap_or("shared_rls"),
            "tenant_id": created_tenant_id,
            "company_id": created_company_id,
            "packages_imported": req.import_base_packages,
            "packages_installed": packages_installed,
            "message": format!("Database '{}' created successfully", name)
        }))
    }

    /// Roots searched for `packages/<id>` and `packages/<id>.bospkg` (CWD, exe dist layout, env).
    pub fn package_search_roots() -> Vec<std::path::PathBuf> {
        use std::path::{Path, PathBuf};
        let mut roots: Vec<PathBuf> = Vec::new();
        let mut push_root = |p: PathBuf| {
            if p.as_os_str().is_empty() {
                return;
            }
            if !roots.iter().any(|existing| existing == &p) {
                roots.push(p);
            }
        };

        if let Ok(dir) = std::env::var("BOS_PACKAGES_DIR") {
            let p = PathBuf::from(dir.trim());
            // BOS_PACKAGES_DIR may be the packages folder itself or its parent.
            if p.file_name().and_then(|n| n.to_str()) == Some("packages") {
                if let Some(parent) = p.parent() {
                    push_root(parent.to_path_buf());
                }
            }
            push_root(p);
        }

        if let Ok(cwd) = std::env::current_dir() {
            push_root(cwd.clone());
            push_root(cwd.join(".."));
        }

        if let Ok(exe) = std::env::current_exe() {
            if let Some(exe_dir) = exe.parent() {
                // dist/bin/bosc.exe → dist/
                push_root(exe_dir.to_path_buf());
                if let Some(dist_root) = exe_dir.parent() {
                    push_root(dist_root.to_path_buf());
                    if let Some(repo_root) = dist_root.parent() {
                        push_root(repo_root.to_path_buf());
                    }
                }
            }
        }

        if let Ok(manifest_dir) = std::env::var("CARGO_MANIFEST_DIR") {
            let p = Path::new(&manifest_dir);
            if let Some(root) = p.parent().and_then(|pp| pp.parent()) {
                push_root(root.to_path_buf());
            }
        }

        roots
    }

    /// Load or compile a base package bundle for database creation
    pub async fn load_base_package_bundle(pkg_id: &str) -> Option<bosc_ir::PackageBundleIR> {
        let pkg_id_clean = pkg_id.trim();
        let roots = Self::package_search_roots();

        // 1. Prefer live package source (bos.json + *.bos). Dist ships source under packages/;
        // stale sibling .bospkg files must not win over fresher source.
        let mut pkg_dir_candidates: Vec<std::path::PathBuf> = Vec::new();
        for root in &roots {
            pkg_dir_candidates.push(root.join(pkg_id_clean));
            pkg_dir_candidates.push(root.join("packages").join(pkg_id_clean));
        }
        for dir_path in &pkg_dir_candidates {
            let manifest_path = dir_path.join("bos.json");
            if manifest_path.is_file() {
                if let Some(bundle) =
                    Self::compile_package_dir(pkg_id_clean, dir_path, &manifest_path)
                {
                    tracing::info!(
                        "Compiled base package '{}' from {}",
                        pkg_id_clean,
                        dir_path.display()
                    );
                    return Some(bundle);
                }
            }
        }

        // 2. Pre-compiled .bospkg (reseal unsigned legacy digests)
        let mut bospkg_candidates: Vec<std::path::PathBuf> = Vec::new();
        for root in &roots {
            bospkg_candidates.push(root.join(format!("{pkg_id_clean}.bospkg")));
            bospkg_candidates.push(root.join(pkg_id_clean).join(format!("{pkg_id_clean}.bospkg")));
            bospkg_candidates.push(root.join("packages").join(format!("{pkg_id_clean}.bospkg")));
            bospkg_candidates.push(
                root.join("packages")
                    .join(pkg_id_clean)
                    .join(format!("{pkg_id_clean}.bospkg")),
            );
        }

        for path in &bospkg_candidates {
            if let Ok(bytes) = std::fs::read(path) {
                if let Ok(mut bundle) = serde_json::from_slice::<bosc_ir::PackageBundleIR>(&bytes) {
                    if crate::package_manager::PackageManager::reseal_unsigned_bundle_checksum(
                        &mut bundle,
                    )
                    .is_ok()
                    {
                        tracing::info!(
                            "Loaded base package '{}' from {}",
                            pkg_id_clean,
                            path.display()
                        );
                        return Some(bundle);
                    }
                }
            }
        }

        // 3. Single-file fallback
        let pkg_suffix = pkg_id_clean.split('.').last().unwrap_or(pkg_id_clean);
        let mut package_bos_candidates: Vec<std::path::PathBuf> = Vec::new();
        for root in &roots {
            let pkg_dir = root.join("packages").join(pkg_id_clean);
            package_bos_candidates.push(pkg_dir.join(format!("{pkg_suffix}.bos")));
            package_bos_candidates.push(pkg_dir.join("package.bos"));
            package_bos_candidates.push(root.join("packages").join(format!("{pkg_id_clean}.bos")));
            package_bos_candidates.push(root.join(pkg_id_clean).join("package.bos"));
        }

        for path in &package_bos_candidates {
            if let Ok(script) = std::fs::read_to_string(path) {
                let mut lexer = bosc_syntax::lexer::Lexer::new(&script);
                if let Ok(tokens) = lexer.tokenize() {
                    let mut parser =
                        bosc_syntax::parser::Parser::with_source(tokens, script.clone());
                    if let Ok(program) = parser.parse_program() {
                        let analyzer = bosc_analyzer::SemanticAnalyzer::new(pkg_id_clean);
                        if let Ok(ir_model) = analyzer.analyze_and_lower(&program) {
                            let manifest = bosc_ir::PackageManifestIR {
                                package_id: pkg_id_clean.to_string(),
                                name: format!("BOS Package {}", pkg_id_clean),
                                version: "1.0.0".to_string(),
                                publisher: "BOS Core Kernel".to_string(),
                                dependencies: Vec::new(),
                                optional_features: Vec::new(),
                            };
                            let objects = Self::collect_model_objects(&ir_model);
                            if let Ok(bundle) = crate::package_manager::PackageManager::build_bundle(
                                manifest, objects,
                            ) {
                                tracing::info!(
                                    "Compiled base package '{}' from {}",
                                    pkg_id_clean,
                                    path.display()
                                );
                                return Some(bundle);
                            }
                        }
                    }
                }
            }
        }

        None
    }

    fn collect_model_objects(ir_model: &bosc_ir::ModelIR) -> Vec<serde_json::Value> {
        let mut objects = Vec::new();
        // Must stamp `object_type` — install_package filters DDL by that field. Untagged
        // TableIR JSON was registered into _bos_meta_objects (defaulting type to "table")
        // while schema sync saw zero tables, leaving public."user" missing after create-db.
        fn push_typed<T: serde::Serialize>(
            out: &mut Vec<serde_json::Value>,
            items: &[T],
            object_type: &str,
        ) {
            for item in items {
                if let Ok(mut val) = serde_json::to_value(item) {
                    if let Some(map) = val.as_object_mut() {
                        map.insert(
                            "object_type".to_string(),
                            serde_json::json!(object_type),
                        );
                    }
                    out.push(val);
                }
            }
        }
        push_typed(&mut objects, &ir_model.tables, "table");
        push_typed(&mut objects, &ir_model.table_extensions, "tableextension");
        push_typed(&mut objects, &ir_model.table_logics, "tablelogic");
        push_typed(
            &mut objects,
            &ir_model.table_logic_extensions,
            "tablelogicextension",
        );
        push_typed(&mut objects, &ir_model.codeunits, "codeunit");
        push_typed(&mut objects, &ir_model.pages, "page");
        push_typed(&mut objects, &ir_model.page_extensions, "pageextension");
        push_typed(&mut objects, &ir_model.views, "view");
        push_typed(&mut objects, &ir_model.queries, "query");
        push_typed(&mut objects, &ir_model.state_machines, "statemachine");
        push_typed(
            &mut objects,
            &ir_model.state_machine_extensions,
            "statemachineextension",
        );
        push_typed(&mut objects, &ir_model.permission_sets, "permissionset");
        push_typed(&mut objects, &ir_model.reports, "report");
        push_typed(&mut objects, &ir_model.report_extensions, "reportextension");
        push_typed(&mut objects, &ir_model.menus, "menu");
        push_typed(&mut objects, &ir_model.enums, "enum");
        push_typed(&mut objects, &ir_model.enum_extensions, "enumextension");
        push_typed(&mut objects, &ir_model.interfaces, "interface");
        push_typed(&mut objects, &ir_model.jobs, "job");
        push_typed(&mut objects, &ir_model.custom_metadata, "custommetadata");
        objects
    }

    fn compile_package_dir(
        pkg_id: &str,
        dir_path: &std::path::Path,
        manifest_path: &std::path::Path,
    ) -> Option<bosc_ir::PackageBundleIR> {
        let manifest_text = std::fs::read_to_string(manifest_path).ok()?;
        let manifest_json: serde_json::Value = serde_json::from_str(&manifest_text).ok()?;
        let manifest = bosc_ir::PackageManifestIR {
            package_id: manifest_json
                .get("id")
                .or_else(|| manifest_json.get("package_id"))
                .and_then(|v| v.as_str())
                .unwrap_or(pkg_id)
                .to_string(),
            name: manifest_json
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or(pkg_id)
                .to_string(),
            version: manifest_json
                .get("version")
                .and_then(|v| v.as_str())
                .unwrap_or("1.0.0")
                .to_string(),
            publisher: manifest_json
                .get("publisher")
                .and_then(|v| v.as_str())
                .unwrap_or("BOS Core Kernel")
                .to_string(),
            dependencies: Vec::new(),
            optional_features: Vec::new(),
        };

        let mut bos_files = Vec::new();
        if let Ok(entries) = std::fs::read_dir(dir_path) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("bos") {
                    bos_files.push(p);
                }
            }
        }
        bos_files.sort();
        if bos_files.is_empty() {
            return None;
        }

        let mut combined_items = Vec::new();
        for file_path in bos_files {
            let Ok(script) = std::fs::read_to_string(&file_path) else {
                continue;
            };
            let mut lexer = bosc_syntax::lexer::Lexer::new(&script);
            let Ok(tokens) = lexer.tokenize() else {
                continue;
            };
            let mut parser = bosc_syntax::parser::Parser::with_source(tokens, script);
            if let Ok(program) = parser.parse_program() {
                combined_items.extend(program.items);
            }
        }
        if combined_items.is_empty() {
            return None;
        }
        let program = bosc_syntax::ast::Program {
            items: combined_items,
            span: bosc_syntax::token::Span::default(),
        };
        let analyzer = bosc_analyzer::SemanticAnalyzer::new(&manifest.package_id);
        let ir_model = analyzer.analyze_and_lower(&program).ok()?;
        let objects = Self::collect_model_objects(&ir_model);
        crate::package_manager::PackageManager::build_bundle(manifest, objects).ok()
    }

    /// List all tenants registered in active database
    pub async fn list_tenants(pool: &PgPool) -> Result<Vec<TenantInfo>, RuntimeError> {
        let rows = match sqlx::query("SELECT tenant_id, code, name, is_active, created_at FROM \"_bos_tenants\" ORDER BY created_at")
            .fetch_all(pool)
            .await
        {
            Ok(r) => r,
            Err(sqlx::Error::Database(ref db_err)) if db_err.code().as_deref() == Some("42P01") => {
                return Ok(Vec::new());
            }
            Err(e) => return Err(RuntimeError::DatabaseError(e)),
        };
        let mut list = Vec::new();
        for r in rows {
            list.push(TenantInfo {
                tenant_id: r.try_get("tenant_id")?,
                code: r.try_get("code")?,
                name: r.try_get("name")?,
                is_active: r.try_get("is_active")?,
                created_at: r.try_get("created_at")?,
                company_code: None,
                claim_token: None,
                claim_path: None,
            });
        }
        Ok(list)
    }

    /// Create the `bos.core` "tenant" record of a kernel tenant unless its code already has one.
    /// Does nothing while `bos.core` is not installed.
    pub(crate) async fn mirror_tenant(
        pool: &PgPool,
        tenant_id: Uuid,
        code: &str,
        name: &str,
        max_users: i32,
    ) -> Result<(), sqlx::Error> {
        let installed: bool =
            sqlx::query_scalar(r#"SELECT to_regclass('public."tenant"') IS NOT NULL"#)
                .fetch_one(pool)
                .await?;
        if !installed {
            return Ok(());
        }
        crate::package_manager::PackageManager::execute_as_tenant(
            pool,
            tenant_id,
            sqlx::query(
                r#"
                INSERT INTO "tenant" ("_id", "_tenant_id", "code", "name", "status", "is_active", "tier", "max_users", "storage_quota_mb", "_created_at", "_updated_at")
                SELECT gen_random_uuid(), $1, $2, $3, 'Active', true, 'Enterprise', $4, 51200, NOW(), NOW()
                WHERE NOT EXISTS (SELECT 1 FROM "tenant" WHERE UPPER("code") = UPPER($2))
                "#,
            )
            .bind(tenant_id)
            .bind(code)
            .bind(name)
            .bind(max_users),
        )
        .await
    }

    /// Create the "tenant" record of every active kernel tenant that lacks one, for workspaces
    /// set up before the record was written.
    pub async fn mirror_missing_tenants(pool: &PgPool) -> Result<(), sqlx::Error> {
        let tenants: Vec<(Uuid, String, String)> = sqlx::query_as(
            r#"SELECT "tenant_id", "code"::text, "name"::text FROM "_bos_tenants" WHERE "is_active" = true"#,
        )
        .fetch_all(pool)
        .await?;
        for (tenant_id, code, name) in tenants {
            Self::mirror_tenant(pool, tenant_id, &code, &name, 250).await?;
        }
        Ok(())
    }

    /// Create a new tenant in active database and atomically seed its roles, singletons,
    /// initial company archetype, and optional Tenant Admin claim link.
    pub async fn create_tenant(
        pool: &PgPool,
        req: CreateTenantRequest,
    ) -> Result<TenantInfo, RuntimeError> {
        let clean_code = req.code.trim().to_ascii_uppercase();
        if clean_code.len() < 2
            || clean_code.len() > 50
            || !clean_code
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        {
            return Err(RuntimeError::Execution(
                "Tenant code must be 2-50 alphanumeric characters (dots, underscores, or hyphens allowed)."
                    .to_string(),
            ));
        }
        let clean_name = req.name.trim().to_string();
        if clean_name.is_empty() {
            return Err(RuntimeError::Execution("Tenant name is required.".to_string()));
        }

        let tenant_id = req.tenant_id.unwrap_or_else(Uuid::now_v7);
        let row = sqlx::query(
            "INSERT INTO \"_bos_tenants\" (\"tenant_id\", \"code\", \"name\", \"is_active\", \"created_at\") VALUES ($1, $2, $3, true, NOW()) RETURNING \"tenant_id\", \"code\", \"name\", \"is_active\", \"created_at\";",
        )
        .bind(tenant_id)
        .bind(&clean_code)
        .bind(&clean_name)
        .fetch_one(pool)
        .await?;

        if let Err(e) = Self::mirror_tenant(pool, tenant_id, &clean_code, &clean_name, 100).await {
            tracing::warn!(error = %e, tenant = %clean_code, "tenant record was not created");
        }

        // Seed initial company for this tenant so it is immediately usable
        let comp_code = req
            .company_code
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_uppercase())
            .unwrap_or_else(|| format!("{}_MAIN", clean_code.chars().take(12).collect::<String>()));
        let comp_name = req
            .company_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{} Primary", clean_name));
        let comp_id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO \"_bos_companies\" (\"company_id\", \"tenant_id\", \"code\", \"name\", \"is_active\", \"created_at\") VALUES ($1, $2, $3, $4, true, NOW()) ON CONFLICT DO NOTHING",
        )
        .bind(comp_id)
        .bind(tenant_id)
        .bind(&comp_code)
        .bind(&comp_name)
        .execute(pool)
        .await?;

        let base_currency = req
            .base_currency
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("INR")
            .to_ascii_uppercase();
        let template = req
            .company_template
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("business_ready");
        let fiscal_month = if base_currency == "INR" { 4 } else { 1 };
        let country_code = if base_currency == "INR" { "IN" } else { "US" };

        crate::package_manager::PackageManager::seed_company_archetype(
            pool,
            tenant_id,
            comp_id,
            &comp_code,
            &comp_name,
            template,
            &base_currency,
            country_code,
            fiscal_month,
            false, // Tenant admins never receive PLATFORM_SUPER
        )
        .await?;

        // Optional initial Tenant Admin + 24h hashed claim link
        let mut claim_token_out: Option<String> = None;
        let mut claim_path_out: Option<String> = None;
        if let Some(adm_user) = req
            .admin_username
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let adm_email = req
                .admin_email
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("admin@tenant.local")
                .to_ascii_lowercase();
            let adm_full = req
                .admin_full_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Tenant Administrator");
            let unguessable = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
            let pwd_hash = crate::hash_password_argon2(&unguessable);

            sqlx::query(
                r#"
                INSERT INTO "user" ("_id", "_tenant_id", "username", "password_hash", "email", "full_name", "user_type", "status", "is_active", "failed_attempts", "password_changed_at", "_created_at", "_updated_at")
                VALUES (gen_random_uuid(), $1, $2, $3, $4, $5, 'Internal', 'PendingVerification', true, 0, NOW(), NOW(), NOW())
                "#,
            )
            .bind(tenant_id)
            .bind(adm_user)
            .bind(&pwd_hash)
            .bind(&adm_email)
            .bind(adm_full)
            .execute(pool)
            .await?;

            for rc in ["SUPER", "ADMIN"] {
                sqlx::query(
                    r#"
                    INSERT INTO "user_role" ("_id", "_tenant_id", "username", "role_code", "assigned_by", "_created_at", "_updated_at")
                    VALUES (gen_random_uuid(), $1, $2, $3, 'TENANT_PROVISION', NOW(), NOW())
                    "#,
                )
                .bind(tenant_id)
                .bind(adm_user)
                .bind(rc)
                .execute(pool)
                .await?;
            }
            sqlx::query(
                r#"
                INSERT INTO "user_company_access" ("_id", "_tenant_id", "username", "company_code", "role_id", "is_default", "_created_at", "_updated_at")
                VALUES (gen_random_uuid(), $1, $2, $3, 'SUPER', true, NOW(), NOW())
                "#,
            )
            .bind(tenant_id)
            .bind(adm_user)
            .bind(&comp_code)
            .execute(pool)
            .await?;
            if let Err(e) = sqlx::query(
                r#"
                INSERT INTO "user_security_setting" ("_id", "_tenant_id", "username", "mfa_method", "mfa_enabled", "max_concurrent_sessions", "must_change_password", "password_expiry_days", "_created_at", "_updated_at")
                VALUES (gen_random_uuid(), $1, $2, 'None', false, 5, false, 90, NOW(), NOW())
                "#,
            )
            .bind(tenant_id)
            .bind(adm_user)
            .execute(pool)
            .await
            {
                tracing::debug!(error = %e, "optional user_security_setting insert skipped");
            }

            let raw_claim = issue_db_claim_token(pool, tenant_id, adm_user, "Invite", "SYSTEM").await?;
            claim_path_out = Some(format!("/?claim_token={raw_claim}"));
            claim_token_out = Some(raw_claim);
        }

        Ok(TenantInfo {
            tenant_id: row.try_get("tenant_id")?,
            code: row.try_get("code")?,
            name: row.try_get("name")?,
            is_active: row.try_get("is_active")?,
            created_at: row.try_get("created_at")?,
            company_code: Some(comp_code),
            claim_token: claim_token_out,
            claim_path: claim_path_out,
        })
    }

    /// List companies registered in active database (pure read; zero GET-time mutations)
    pub async fn list_companies(
        pool: &PgPool,
        tenant_id: Option<Uuid>,
    ) -> Result<Vec<CompanyInfo>, RuntimeError> {
        let res = if let Some(t_id) = tenant_id {
            sqlx::query("SELECT company_id, tenant_id, code, name, is_active, created_at FROM \"_bos_companies\" WHERE tenant_id = $1 ORDER BY created_at")
                .bind(t_id)
                .fetch_all(pool)
                .await
        } else {
            sqlx::query("SELECT company_id, tenant_id, code, name, is_active, created_at FROM \"_bos_companies\" ORDER BY created_at")
                .fetch_all(pool)
                .await
        };
        let rows = match res {
            Ok(r) => r,
            Err(sqlx::Error::Database(ref db_err)) if db_err.code().as_deref() == Some("42P01") => {
                return Ok(Vec::new());
            }
            Err(e) => return Err(RuntimeError::DatabaseError(e)),
        };
        let mut list = Vec::new();
        for r in rows {
            list.push(CompanyInfo {
                company_id: r.try_get("company_id")?,
                tenant_id: r.try_get("tenant_id").ok(),
                code: r.try_get("code")?,
                name: r.try_get("name")?,
                is_active: r.try_get("is_active")?,
                created_at: r.try_get("created_at")?,
            });
        }
        Ok(list)
    }

    /// Create a new company under a tenant with starter archetype and creator access
    pub async fn create_company(
        pool: &PgPool,
        req: CreateCompanyRequest,
        strategy_str: Option<&str>,
    ) -> Result<CompanyInfo, RuntimeError> {
        let clean_code = req.code.trim().to_ascii_uppercase();
        if clean_code.is_empty() || clean_code.len() > 30 {
            return Err(RuntimeError::Execution(
                "Company code must be 1-30 characters.".to_string(),
            ));
        }
        let clean_name = req.name.trim().to_string();
        if clean_name.is_empty() {
            return Err(RuntimeError::Execution("Company name is required.".to_string()));
        }

        let resolved_tenant = match req.tenant_id {
            Some(tid) if !tid.is_nil() => tid,
            _ => crate::auth_guard::preferred_active_tenant(pool).await,
        };

        let company_id = req.company_id.unwrap_or_else(Uuid::now_v7);
        let row = sqlx::query(
            "INSERT INTO \"_bos_companies\" (\"company_id\", \"tenant_id\", \"code\", \"name\", \"is_active\", \"created_at\") VALUES ($1, $2, $3, $4, true, NOW()) RETURNING \"company_id\", \"tenant_id\", \"code\", \"name\", \"is_active\", \"created_at\";",
        )
        .bind(company_id)
        .bind(resolved_tenant)
        .bind(&clean_code)
        .bind(&clean_name)
        .fetch_one(pool)
        .await?;

        let res = CompanyInfo {
            company_id: row.try_get("company_id")?,
            tenant_id: row.try_get("tenant_id").ok(),
            code: row.try_get("code")?,
            name: row.try_get("name")?,
            is_active: row.try_get("is_active")?,
            created_at: row.try_get("created_at")?,
        };

        if strategy_str == Some("schema_per_company") {
            let schema = format!("comp_{}", clean_code.to_lowercase().replace('-', "_"));
            let safe_schema = crate::sanitize_identifier(&schema)?;
            sqlx::raw_sql(&format!("CREATE SCHEMA IF NOT EXISTS \"{}\";", safe_schema))
                .execute(pool)
                .await
                .map_err(|e| {
                    RuntimeError::Execution(format!(
                        "CREATE SCHEMA for company '{clean_code}' failed: {e}"
                    ))
                })?;
        }

        let base_currency = req.base_currency.as_deref().unwrap_or("INR");
        let country_code = req.country_code.as_deref().unwrap_or(if base_currency.eq_ignore_ascii_case("INR") { "IN" } else { "US" });
        let fiscal_month = req
            .fiscal_year_start_month
            .unwrap_or(if base_currency.eq_ignore_ascii_case("INR") { 4 } else { 1 });
        let template = req.template.as_deref().unwrap_or("business_ready");

        if !resolved_tenant.is_nil() {
            crate::package_manager::PackageManager::seed_company_archetype(
                pool,
                resolved_tenant,
                company_id,
                &clean_code,
                &clean_name,
                template,
                base_currency,
                country_code,
                fiscal_month,
                false,
            )
            .await?;

            if let Some(creator) = req.creator_username.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if let Err(e) = sqlx::query(
                    r#"
                    INSERT INTO "user_company_access" ("_id", "_tenant_id", "username", "company_code", "role_id", "is_default", "_created_at", "_updated_at")
                    SELECT gen_random_uuid(), $1, $2, $3, 'SUPER',
                        NOT EXISTS (SELECT 1 FROM "user_company_access" WHERE "username" = $2 AND "_tenant_id" = $1),
                        NOW(), NOW()
                    WHERE NOT EXISTS (
                        SELECT 1 FROM "user_company_access" WHERE "username" = $2 AND "company_code" = $3 AND "role_id" = 'SUPER'
                    );
                    "#,
                )
                .bind(resolved_tenant)
                .bind(creator)
                .bind(&clean_code)
                .execute(pool)
                .await
                {
                    tracing::debug!(error = %e, "optional user_company_access grant skipped");
                }
            }
        }

        Ok(res)
    }

    /// Clone an existing company cleanly across shared_rls, schema_per_company, or table_per_company
    pub async fn clone_company(
        pool: &PgPool,
        req: CloneCompanyRequest,
        strategy_str: Option<&str>,
    ) -> Result<CompanyInfo, RuntimeError> {
        let target_code = req.target_code.trim().to_ascii_uppercase();
        let source_code = req.source_code.trim().to_ascii_uppercase();
        Self::validate_db_name(&target_code.to_ascii_lowercase())?;

        let source_row = sqlx::query(
            "SELECT company_id, tenant_id FROM \"_bos_companies\" WHERE UPPER(\"code\") = UPPER($1) LIMIT 1",
        )
        .bind(&source_code)
        .fetch_optional(pool)
        .await?;
        let Some(src) = source_row else {
            return Err(RuntimeError::NotFound("Company".to_string(), source_code));
        };
        let source_company_id: Uuid = src.try_get("company_id")?;
        let source_tenant_id: Option<Uuid> = src.try_get("tenant_id").ok();
        let resolved_tenant = req.tenant_id.or(source_tenant_id).unwrap_or_else(Uuid::nil);

        let new_company_id = Uuid::now_v7();

        // 1. Insert target company into _bos_companies & public."company"
        let row = sqlx::query(
            "INSERT INTO \"_bos_companies\" (\"company_id\", \"tenant_id\", \"code\", \"name\", \"is_active\", \"created_at\") VALUES ($1, $2, $3, $4, true, NOW()) RETURNING \"company_id\", \"tenant_id\", \"code\", \"name\", \"is_active\", \"created_at\";",
        )
        .bind(new_company_id)
        .bind(resolved_tenant)
        .bind(&target_code)
        .bind(req.target_name.trim())
        .fetch_one(pool)
        .await?;

        if let Err(e) = sqlx::query(
            r#"
            INSERT INTO "company" (
                "_id", "_tenant_id", "code", "name", "base_currency_code", "country_code",
                "fiscal_year_start_month", "status", "is_active", "is_default_company",
                "_created_at", "_updated_at"
            )
            SELECT $1, $2, $3, $4, COALESCE(s."base_currency_code", 'INR'), COALESCE(s."country_code", 'IN'),
                   COALESCE(s."fiscal_year_start_month", 4), 'Active', true, false, NOW(), NOW()
            FROM (SELECT 1) dummy
            LEFT JOIN "company" s ON UPPER(s."code") = UPPER($5)
            WHERE to_regclass('public."company"') IS NOT NULL
              AND NOT EXISTS (SELECT 1 FROM "company" WHERE UPPER("code") = UPPER($3));
            "#,
        )
        .bind(new_company_id)
        .bind(resolved_tenant)
        .bind(&target_code)
        .bind(req.target_name.trim())
        .bind(&source_code)
        .execute(pool)
        .await
        {
            tracing::debug!(error = %e, "optional company mirror insert skipped");
        }

        let res = CompanyInfo {
            company_id: row.try_get("company_id")?,
            tenant_id: row.try_get("tenant_id").ok(),
            code: row.try_get("code")?,
            name: row.try_get("name")?,
            is_active: row.try_get("is_active")?,
            created_at: row.try_get("created_at")?,
        };

        // 2. Physical / logical cloning based on strategy
        if strategy_str == Some("schema_per_company") {
            let src_schema = crate::sanitize_identifier(&format!(
                "comp_{}",
                source_code.to_lowercase().replace('-', "_")
            ))?;
            let tgt_schema = crate::sanitize_identifier(&format!(
                "comp_{}",
                target_code.to_lowercase().replace('-', "_")
            ))?;

            sqlx::raw_sql(&format!("CREATE SCHEMA IF NOT EXISTS \"{}\";", tgt_schema))
                .execute(pool)
                .await?;

            let tables: Vec<String> = sqlx::query_scalar(
                "SELECT table_name FROM information_schema.tables WHERE table_schema = $1 AND table_type = 'BASE TABLE';",
            )
            .bind(&src_schema)
            .fetch_all(pool)
            .await
            .unwrap_or_default();

            for tbl in tables {
                let safe_tbl = crate::sanitize_identifier(&tbl)?;
                let ddl = format!(
                    "CREATE TABLE IF NOT EXISTS \"{}\".\"{}\" (LIKE \"{}\".\"{}\" INCLUDING ALL);",
                    tgt_schema, safe_tbl, src_schema, safe_tbl
                );
                sqlx::raw_sql(&ddl).execute(pool).await?;

                if req.copy_data {
                    let copy_sql = format!(
                        "INSERT INTO \"{}\".\"{}\" SELECT * FROM \"{}\".\"{}\";",
                        tgt_schema, safe_tbl, src_schema, safe_tbl
                    );
                    let _ = sqlx::raw_sql(&copy_sql).execute(pool).await;
                }
            }
        } else if strategy_str == Some("table_per_company") {
            let src_prefix = format!("{}$", source_code.to_lowercase().replace('-', "_"));
            let tgt_prefix = format!("{}$", target_code.to_lowercase().replace('-', "_"));

            let tables: Vec<String> = sqlx::query_scalar(
                "SELECT table_name FROM information_schema.tables WHERE table_schema = 'public' AND table_name LIKE $1;",
            )
            .bind(format!("{}%", src_prefix))
            .fetch_all(pool)
            .await
            .unwrap_or_default();

            for tbl in tables {
                if let Some(suffix) = tbl.strip_prefix(&src_prefix) {
                    let safe_src = crate::sanitize_identifier(&tbl)?;
                    let safe_tgt = crate::sanitize_identifier(&format!("{}{}", tgt_prefix, suffix))?;
                    let ddl = format!(
                        "CREATE TABLE IF NOT EXISTS \"{}\" (LIKE \"{}\" INCLUDING ALL);",
                        safe_tgt, safe_src
                    );
                    sqlx::raw_sql(&ddl).execute(pool).await?;

                    if req.copy_data {
                        let copy_sql = format!(
                            "INSERT INTO \"{}\" SELECT * FROM \"{}\";",
                            safe_tgt, safe_src
                        );
                        let _ = sqlx::raw_sql(&copy_sql).execute(pool).await;
                    }
                }
            }
        } else {
            // shared_rls: copy setup/configuration tables by _company_id (resetting counters & excluding ledgers/secrets)
            if let Err(e) = sqlx::query(
                r#"
                INSERT INTO "no_series" (
                    "_id", "_tenant_id", "_company_id", "code", "description", "series_type",
                    "default_nos", "manual_nos", "date_order", "is_active", "_created_at", "_updated_at"
                )
                SELECT gen_random_uuid(), $1, $2, "code", "description", "series_type",
                       "default_nos", "manual_nos", "date_order", "is_active", NOW(), NOW()
                FROM "no_series"
                WHERE "_company_id" = $3
                  AND NOT EXISTS (SELECT 1 FROM "no_series" t WHERE t."_company_id" = $2 AND t."code" = "no_series"."code");
                "#,
            )
            .bind(resolved_tenant)
            .bind(new_company_id)
            .bind(source_company_id)
            .execute(pool)
            .await
            {
                tracing::debug!(error = %e, "optional clone no_series skipped");
            }

            if let Err(e) = sqlx::query(
                r#"
                INSERT INTO "no_series_line" (
                    "_id", "_tenant_id", "_company_id", "id", "series_code", "line_no",
                    "starting_date", "starting_no", "ending_no", "warning_no",
                    "increment_by", "last_no_used", "is_open", "_created_at", "_updated_at"
                )
                SELECT gen_random_uuid(), $1, $2, gen_random_uuid(), "series_code", "line_no",
                       "starting_date", "starting_no", "ending_no", "warning_no",
                       "increment_by", '', "is_open", NOW(), NOW()
                FROM "no_series_line"
                WHERE "_company_id" = $3
                  AND NOT EXISTS (SELECT 1 FROM "no_series_line" t WHERE t."_company_id" = $2 AND t."series_code" = "no_series_line"."series_code");
                "#,
            )
            .bind(resolved_tenant)
            .bind(new_company_id)
            .bind(source_company_id)
            .execute(pool)
            .await
            {
                tracing::debug!(error = %e, "optional clone no_series_line skipped");
            }

            if let Err(e) = sqlx::query(
                r#"
                INSERT INTO "dimension" ("_id", "_tenant_id", "_company_id", "code", "name", "is_active", "_created_at", "_updated_at")
                SELECT gen_random_uuid(), $1, $2, "code", "name", "is_active", NOW(), NOW()
                FROM "dimension"
                WHERE "_company_id" = $3
                  AND NOT EXISTS (SELECT 1 FROM "dimension" t WHERE t."_company_id" = $2 AND t."code" = "dimension"."code");
                "#,
            )
            .bind(resolved_tenant)
            .bind(new_company_id)
            .bind(source_company_id)
            .execute(pool)
            .await
            {
                tracing::debug!(error = %e, "optional clone dimension skipped");
            }

            if let Err(e) = sqlx::query(
                r#"
                INSERT INTO "dimension_value" ("_id", "_tenant_id", "_company_id", "dimension_code", "code", "name", "is_active", "_created_at", "_updated_at")
                SELECT gen_random_uuid(), $1, $2, "dimension_code", "code", "name", "is_active", NOW(), NOW()
                FROM "dimension_value"
                WHERE "_company_id" = $3
                  AND NOT EXISTS (SELECT 1 FROM "dimension_value" t WHERE t."_company_id" = $2 AND t."dimension_code" = "dimension_value"."dimension_code" AND t."code" = "dimension_value"."code");
                "#,
            )
            .bind(resolved_tenant)
            .bind(new_company_id)
            .bind(source_company_id)
            .execute(pool)
            .await
            {
                tracing::debug!(error = %e, "optional clone dimension_value skipped");
            }
        }

        if let Some(creator) = req.creator_username.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if let Err(e) = sqlx::query(
                r#"
                INSERT INTO "user_company_access" ("_id", "_tenant_id", "username", "company_code", "role_id", "is_default", "_created_at", "_updated_at")
                SELECT gen_random_uuid(), $1, $2, $3, 'SUPER', false, NOW(), NOW()
                WHERE NOT EXISTS (
                    SELECT 1 FROM "user_company_access" WHERE "username" = $2 AND "company_code" = $3 AND "role_id" = 'SUPER'
                );
                "#,
            )
            .bind(resolved_tenant)
            .bind(creator)
            .bind(&target_code)
            .execute(pool)
            .await
            {
                tracing::debug!(error = %e, "optional clone user_company_access skipped");
            }
        }

        Ok(res)
    }

    /// Archive a company as read-only inactive without deleting historical data.
    pub async fn archive_company(pool: &PgPool, code: &str) -> Result<serde_json::Value, RuntimeError> {
        let updated = sqlx::query(
            "UPDATE \"_bos_companies\" SET \"is_active\" = false WHERE UPPER(\"code\") = UPPER($1)",
        )
        .bind(code.trim())
        .execute(pool)
        .await?;
        if let Err(e) = sqlx::query(
            "UPDATE \"company\" SET \"is_active\" = false, \"status\" = 'Archived', \"_updated_at\" = NOW() WHERE UPPER(\"code\") = UPPER($1)",
        )
        .bind(code.trim())
        .execute(pool)
        .await
        {
            tracing::debug!(error = %e, "optional company table archive skipped");
        }
        if updated.rows_affected() == 0 {
            return Err(RuntimeError::NotFound("Company".to_string(), code.to_string()));
        }
        Ok(serde_json::json!({
            "success": true,
            "code": code.trim().to_ascii_uppercase(),
            "status": "Archived",
            "message": format!("Company '{}' has been archived as Read-Only.", code.trim().to_ascii_uppercase())
        }))
    }

    /// Drop a company with Smart Accounting Lock: refuses accidental deletion when
    /// business/accounting records exist unless `is_platform_super && force_code == code`.
    pub async fn drop_company_checked(
        pool: &PgPool,
        code: &str,
        strategy_str: Option<&str>,
        force_code: Option<&str>,
        is_platform_super: bool,
    ) -> Result<(), RuntimeError> {
        let clean_code = code.trim();
        let company_id: Option<Uuid> = sqlx::query_scalar(
            "SELECT \"company_id\" FROM \"_bos_companies\" WHERE UPPER(\"code\") = UPPER($1) LIMIT 1",
        )
        .bind(clean_code)
        .fetch_optional(pool)
        .await?;
        let Some(cid) = company_id else {
            return Err(RuntimeError::NotFound("Company".to_string(), clean_code.to_string()));
        };

        let company_tables: Vec<String> = sqlx::query_scalar(
            r#"
            SELECT c.table_name::text
            FROM information_schema.columns c
            JOIN information_schema.tables t
              ON t.table_schema = c.table_schema AND t.table_name = c.table_name
            WHERE c.table_schema = 'public'
              AND t.table_type = 'BASE TABLE'
              AND c.column_name = '_company_id'
              AND c.table_name NOT LIKE '_bos_%'
            ORDER BY c.table_name;
            "#,
        )
        .fetch_all(pool)
        .await
        .unwrap_or_default();

        let is_setup_only_table = |t: &str| {
            matches!(
                t,
                "no_series"
                    | "no_series_line"
                    | "dimension"
                    | "dimension_value"
                    | "no_series_setup"
                    | "dimension_setup"
            )
        };

        let mut blocking_tables = Vec::new();
        for tbl in &company_tables {
            if is_setup_only_table(tbl) {
                continue;
            }
            let safe_tbl = crate::sanitize_identifier(tbl)?;
            let count: i64 = sqlx::query_scalar(&format!(
                "SELECT COUNT(*)::bigint FROM \"{safe_tbl}\" WHERE \"_company_id\" = $1"
            ))
            .bind(cid)
            .fetch_one(pool)
            .await
            .unwrap_or(0);
            if count > 0 {
                blocking_tables.push(format!("{tbl} ({count})"));
            }
        }

        if !blocking_tables.is_empty() {
            let force_confirmed = is_platform_super
                && force_code
                    .map(|fc| fc.trim().eq_ignore_ascii_case(clean_code))
                    .unwrap_or(false);
            if !force_confirmed {
                return Err(RuntimeError::SchemaSyncBlocked(format!(
                    "COMPANY_HAS_RECORDS: Company '{}' has existing data in {}. Archive it as Read-Only instead, or confirm force-wipe as Super Owner.",
                    clean_code.to_ascii_uppercase(),
                    blocking_tables.join(", ")
                )));
            }
        }

        // Delete company-scoped rows in shared_rls tables
        for tbl in &company_tables {
            let safe_tbl = crate::sanitize_identifier(tbl)?;
            sqlx::query(&format!(
                "DELETE FROM \"{safe_tbl}\" WHERE \"_company_id\" = $1"
            ))
            .bind(cid)
            .execute(pool)
            .await?;
        }

        if let Err(e) = sqlx::query("DELETE FROM \"user_company_access\" WHERE UPPER(\"company_code\") = UPPER($1)")
            .bind(clean_code)
            .execute(pool)
            .await
        {
            tracing::debug!(error = %e, "optional user_company_access cleanup skipped");
        }
        if let Err(e) = sqlx::query("DELETE FROM \"company\" WHERE UPPER(\"code\") = UPPER($1)")
            .bind(clean_code)
            .execute(pool)
            .await
        {
            tracing::debug!(error = %e, "optional company table delete skipped");
        }
        sqlx::query("DELETE FROM \"_bos_companies\" WHERE UPPER(\"code\") = UPPER($1)")
            .bind(clean_code)
            .execute(pool)
            .await?;

        if strategy_str == Some("schema_per_company") {
            let schema = format!("comp_{}", clean_code.to_lowercase().replace('-', "_"));
            let safe_schema = crate::sanitize_identifier(&schema)?;
            let drop_sql = format!("DROP SCHEMA IF EXISTS \"{}\" CASCADE;", safe_schema);
            sqlx::raw_sql(&drop_sql)
                .execute(pool)
                .await
                .map_err(RuntimeError::DatabaseError)?;
        } else if strategy_str == Some("table_per_company") {
            let prefix = format!("{}$", clean_code.to_lowercase().replace('-', "_"));
            let tables: Vec<String> = sqlx::query_scalar(
                "SELECT table_name FROM information_schema.tables WHERE table_schema = 'public' AND table_name LIKE $1;",
            )
            .bind(format!("{}%", prefix))
            .fetch_all(pool)
            .await?;

            for tbl in tables {
                let safe_tbl = crate::sanitize_identifier(&tbl)?;
                sqlx::raw_sql(&format!("DROP TABLE IF EXISTS \"{}\" CASCADE;", safe_tbl))
                    .execute(pool)
                    .await
                    .map_err(RuntimeError::DatabaseError)?;
            }
        }

        Ok(())
    }

    /// Drop a company and its physical schemas/tables
    pub async fn drop_company(
        pool: &PgPool,
        code: &str,
        strategy_str: Option<&str>,
    ) -> Result<(), RuntimeError> {
        Self::drop_company_checked(pool, code, strategy_str, None, false).await
    }

    /// Check for schema drifts and unindexed foreign keys across PostgreSQL tables
    pub async fn check_schema_drift(pool: &PgPool) -> Result<SchemaDriftReport, RuntimeError> {
        let total_tables: i64 = sqlx::query_scalar(
            "SELECT count(*)::bigint FROM information_schema.tables WHERE table_schema NOT IN ('pg_catalog', 'information_schema') AND table_type = 'BASE TABLE';"
        )
        .fetch_one(pool)
        .await
        .unwrap_or(0);

        let unindexed_fks: Vec<String> = sqlx::query_scalar(
            r#"
            SELECT 
                format('%s (%s)', c.conrelid::regclass::text, c.conname) AS issue
            FROM pg_constraint c
            WHERE c.contype = 'f'
              AND NOT EXISTS (
                  SELECT 1 FROM pg_index i 
                  WHERE i.indrelid = c.conrelid 
                    AND (i.indkey::int2[])[0] = (c.conkey)[1]
              )
            LIMIT 20;
            "#
        )
        .fetch_all(pool)
        .await
        .unwrap_or_default();

        let issues_count = unindexed_fks.len();
        let status = if issues_count == 0 { "OPTIMAL".to_string() } else { "WARNING_UNINDEXED_FK".to_string() };

        Ok(SchemaDriftReport {
            status,
            total_tables: total_tables as usize,
            unindexed_foreign_keys: unindexed_fks,
            issues_count,
            checked_at: chrono::Utc::now().to_rfc3339(),
        })
    }

    /// Drop a PostgreSQL database (optionally with force termination of open connections)
    pub async fn drop_database(
        current_url: &str,
        name: &str,
        force: bool,
    ) -> Result<(), RuntimeError> {
        Self::validate_db_name(name)?;
        if name.to_lowercase() == "postgres" {
            return Err(RuntimeError::SecurityError(
                "Cannot drop the primary system maintenance database 'postgres'".into(),
            ));
        }

        // Connect to maintenance database 'postgres'
        let maint_url = Self::replace_database_name(current_url, "postgres");
        let maint_pool = Self::connect_admin_pool(&maint_url, 2).await?;

        let drop_cmd = if force {
            format!("DROP DATABASE \"{}\" WITH (FORCE);", name)
        } else {
            format!("DROP DATABASE \"{}\";", name)
        };

        sqlx::query(&drop_cmd).execute(&maint_pool).await?;
        maint_pool.close().await;

        Ok(())
    }

    /// Test an arbitrary database connection URL
    pub async fn test_connection(url: &str) -> ConnectionTestResult {
        let start = Instant::now();
        match PgPoolOptions::new()
            .acquire_timeout(std::time::Duration::from_secs(5))
            .max_connections(1)
            .connect(url)
            .await
        {
            Ok(pool) => {
                let latency_ms = start.elapsed().as_millis() as u64;
                let version_row = sqlx::query("SELECT version() as ver, current_database() as db;")
                    .fetch_one(&pool)
                    .await;

                pool.close().await;

                match version_row {
                    Ok(r) => {
                        let ver: Option<String> = r.try_get("ver").ok();
                        let db: Option<String> = r.try_get("db").ok();
                        ConnectionTestResult {
                            success: true,
                            latency_ms,
                            server_version: ver,
                            database_name: db,
                            message: "Connected successfully to PostgreSQL database".to_string(),
                        }
                    }
                    Err(e) => ConnectionTestResult {
                        success: false,
                        latency_ms,
                        server_version: None,
                        database_name: None,
                        message: format!("Connected but failed executing query: {}", e),
                    },
                }
            }
            Err(e) => ConnectionTestResult {
                success: false,
                latency_ms: start.elapsed().as_millis() as u64,
                server_version: None,
                database_name: None,
                message: format!("Connection failed: {}", e),
            },
        }
    }

    /// Manage database operations (rename, truncate, custom SQL)
    pub async fn manage_database(
        current_url: &str,
        target_name: &str,
        req: ManageDatabaseRequest,
    ) -> Result<serde_json::Value, RuntimeError> {
        Self::validate_db_name(target_name)?;

        match req.action.as_str() {
            "rename" => {
                let new_name = req.new_name.as_deref().ok_or_else(|| {
                    RuntimeError::DatabaseError(sqlx::Error::Configuration(
                        "new_name is required for rename action".into(),
                    ))
                })?;
                Self::validate_db_name(new_name)?;

                let maint_url = Self::replace_database_name(current_url, "postgres");
                let maint_pool = Self::connect_admin_pool(&maint_url, 2).await?;

                let rename_cmd = format!(
                    "ALTER DATABASE \"{}\" RENAME TO \"{}\";",
                    target_name, new_name
                );
                sqlx::query(&rename_cmd).execute(&maint_pool).await?;
                maint_pool.close().await;

                Ok(serde_json::json!({
                    "success": true,
                    "action": "rename",
                    "old_name": target_name,
                    "new_name": new_name,
                    "message": format!("Database '{}' renamed to '{}'", target_name, new_name)
                }))
            }
            "truncate_table" | "execute_sql" => {
                Err(RuntimeError::SecurityError(
                    "Direct SQL execution and table truncation via HTTP API are forbidden for security. Use 'bosc db exec' from secure CLI terminal.".to_string(),
                ))
            }
            "vacuum" | "vacuum_analyze" => {
                let target_url = Self::replace_database_name(current_url, target_name);
                let target_pool = Self::connect_admin_pool(&target_url, 2).await?;

                let cmd = if req.full.unwrap_or(false) {
                    "VACUUM FULL ANALYZE;"
                } else {
                    "VACUUM ANALYZE;"
                };
                sqlx::query(cmd).execute(&target_pool).await?;
                target_pool.close().await;

                Ok(serde_json::json!({
                    "success": true,
                    "action": "vacuum",
                    "database": target_name,
                    "full": req.full.unwrap_or(false),
                    "message": format!("Database '{}' vacuumed and analyzed successfully", target_name)
                }))
            }
            "reindex" => {
                let target_url = Self::replace_database_name(current_url, target_name);
                let target_pool = Self::connect_admin_pool(&target_url, 2).await?;

                let cmd = if let Some(ref t) = req.table {
                    Self::validate_db_name(t)?;
                    format!("REINDEX TABLE \"{}\";", t)
                } else {
                    "REINDEX SCHEMA public;".to_string()
                };
                sqlx::query(&cmd).execute(&target_pool).await?;
                target_pool.close().await;

                Ok(serde_json::json!({
                    "success": true,
                    "action": "reindex",
                    "database": target_name,
                    "target": req.table.as_deref().unwrap_or("schema public"),
                    "message": format!("Database '{}' reindexed successfully", target_name)
                }))
            }
            "update_strategy" => {
                let strat = req.storage_strategy.as_deref().ok_or_else(|| {
                    RuntimeError::DatabaseError(sqlx::Error::Configuration(
                        "storage_strategy is required for update_strategy action".into(),
                    ))
                })?;

                let target_url = Self::replace_database_name(current_url, target_name);
                let target_pool = Self::connect_admin_pool(&target_url, 2).await?;

                let rows = sqlx::query(
                    "UPDATE \"_bos_sys_info\" SET \"storage_strategy\" = $1 WHERE \"id\" = 'core';",
                )
                .bind(strat)
                .execute(&target_pool)
                .await?
                .rows_affected();

                target_pool.close().await;

                Ok(serde_json::json!({
                    "success": true,
                    "action": "update_strategy",
                    "database": target_name,
                    "storage_strategy": strat,
                    "updated": rows > 0,
                    "message": format!("Storage strategy updated to '{}' for database '{}'", strat, target_name)
                }))
            }
            "reset" => Err(RuntimeError::SecurityError(
                "Resetting meta tables via HTTP API is forbidden. Use CLI owner tools.".to_string(),
            )),
            unknown => Err(RuntimeError::DatabaseError(sqlx::Error::Configuration(
                format!("Unknown database management action: {}", unknown).into(),
            ))),
        }
    }

    /// Update database properties (rename, storage strategy, or status)
    pub async fn update_database(
        current_url: &str,
        target_name: &str,
        req: UpdateDatabaseRequest,
    ) -> Result<serde_json::Value, RuntimeError> {
        Self::validate_db_name(target_name)?;

        let mut actual_name = target_name.to_string();

        // 1. Handle rename if requested
        if let Some(ref new_name) = req.new_name {
            if new_name != target_name {
                Self::validate_db_name(new_name)?;
                let maint_url = Self::replace_database_name(current_url, "postgres");
                let maint_pool = Self::connect_admin_pool(&maint_url, 2).await?;

                let rename_cmd = format!(
                    "ALTER DATABASE \"{}\" RENAME TO \"{}\";",
                    target_name, new_name
                );
                sqlx::query(&rename_cmd).execute(&maint_pool).await?;
                maint_pool.close().await;
                actual_name = new_name.clone();
            }
        }

        // 2. Handle storage_strategy or status updates if provided
        if req.storage_strategy.is_some() || req.status.is_some() {
            let target_url = Self::replace_database_name(current_url, &actual_name);
            let target_pool = Self::connect_admin_pool(&target_url, 2).await?;

            sqlx::query(
                r#"
                UPDATE "_bos_sys_info"
                SET "storage_strategy" = COALESCE($1, "storage_strategy"),
                    "status" = COALESCE($2, "status")
                WHERE "id" = 'core';
                "#,
            )
            .bind(req.storage_strategy.as_deref())
            .bind(req.status.as_deref())
            .execute(&target_pool)
            .await?;

            target_pool.close().await;
        }

        Ok(serde_json::json!({
            "success": true,
            "database": actual_name,
            "old_name": target_name,
            "new_name": req.new_name,
            "storage_strategy": req.storage_strategy,
            "status": req.status,
            "message": format!("Database '{}' updated successfully", actual_name)
        }))
    }
}

/// Issue a hashed single-use Invite/Reset token in `user_claim_token` (or create table if missing).
pub(crate) async fn issue_db_claim_token(
    pool: &PgPool,
    tenant_id: Uuid,
    username: &str,
    purpose: &str,
    created_by: &str,
) -> Result<String, RuntimeError> {
    use p256::elliptic_curve::rand_core::{OsRng, RngCore};
    use sha2::{Digest, Sha256};

    let _ = sqlx::raw_sql(
        r#"
        CREATE TABLE IF NOT EXISTS "user_claim_token" (
            "_id" UUID PRIMARY KEY DEFAULT gen_random_uuid(),
            "_tenant_id" UUID,
            "_created_at" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            "_created_by" UUID,
            "_updated_at" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            "_updated_by" UUID,
            "_system_version" BIGINT NOT NULL DEFAULT 1,
            "token_id" VARCHAR(64) NOT NULL UNIQUE,
            "username" VARCHAR(50) NOT NULL,
            "token_hash" VARCHAR(64) NOT NULL UNIQUE,
            "purpose" VARCHAR(30) NOT NULL,
            "expires_at" TIMESTAMPTZ NOT NULL,
            "consumed" BOOLEAN DEFAULT FALSE,
            "created_by" VARCHAR(50)
        );
        "#,
    )
    .execute(pool)
    .await;

    let mut raw = [0u8; 32];
    OsRng.fill_bytes(&mut raw);
    let mut hex_tok = String::with_capacity(64);
    for b in raw {
        hex_tok.push_str(&format!("{b:02x}"));
    }
    let claim_token = format!("bos_claim_{hex_tok}");
    let mut hasher = Sha256::new();
    hasher.update(claim_token.as_bytes());
    let token_hash = format!("{:x}", hasher.finalize());

    let ttl_hours = if purpose.eq_ignore_ascii_case("PasswordReset") {
        1i64
    } else {
        24i64
    };
    let expires_at = chrono::Utc::now() + chrono::Duration::hours(ttl_hours);
    let token_id = Uuid::new_v4().to_string();

    sqlx::query(
        r#"UPDATE "user_claim_token" SET "consumed" = true WHERE "username" = $1 AND "purpose" = $2 AND "consumed" = false"#,
    )
    .bind(username)
    .bind(purpose)
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        INSERT INTO "user_claim_token" ("_id", "_tenant_id", "token_id", "username", "token_hash", "purpose", "expires_at", "consumed", "created_by", "_created_at", "_updated_at")
        VALUES (gen_random_uuid(), $1, $2, $3, $4, $5, $6, false, $7, NOW(), NOW())
        "#,
    )
    .bind(tenant_id)
    .bind(&token_id)
    .bind(username)
    .bind(&token_hash)
    .bind(purpose)
    .bind(expires_at)
    .bind(created_by)
    .execute(pool)
    .await?;

    Ok(claim_token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_create_database_request_defaults() {
        let json = r#"{"name": "crm_dev"}"#;
        let req: CreateDatabaseRequest = serde_json::from_str(json).expect("valid parse");
        assert_eq!(req.name, "crm_dev");
        assert!(req.init_extensions);
        assert!(req.provision_system);
        assert!(req.import_base_packages);
        assert!(req.packages.is_empty());
    }

    #[test]
    fn test_create_database_request_custom_packages() {
        let json = r#"{
            "name": "finance_db",
            "import_base_packages": true,
            "packages": ["bos.security", "bos.ledger"]
        }"#;
        let req: CreateDatabaseRequest = serde_json::from_str(json).expect("valid parse");
        assert_eq!(req.name, "finance_db");
        assert!(req.import_base_packages);
        assert_eq!(req.packages.len(), 2);
        assert_eq!(req.packages[0], "bos.security");
        assert_eq!(req.packages[1], "bos.ledger");
    }

    #[tokio::test]
    async fn test_load_base_package_bundle() {
        let bundle_opt = DatabaseManager::load_base_package_bundle("bos.security").await;
        if let Some(bundle) = bundle_opt {
            assert_eq!(bundle.manifest.package_id, "bos.security");
            assert!(!bundle.objects.is_empty(), "objects should not be empty");
        }
    }

    #[tokio::test]
    async fn bos_core_bundle_stamps_object_type_so_ddl_sees_tables() {
        let Some(bundle) = DatabaseManager::load_base_package_bundle("bos.core").await else {
            eprintln!("skip: packages/bos.core not on search path");
            return;
        };
        let table_objs: Vec<_> = bundle
            .objects
            .iter()
            .filter(|o| {
                o.get("object_type")
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| s.eq_ignore_ascii_case("table"))
            })
            .collect();
        assert!(
            !table_objs.is_empty(),
            "bos.core bundle must tag TableIR with object_type=table for schema sync"
        );
        assert!(
            table_objs.iter().any(|o| {
                o.get("name")
                    .and_then(|v| v.as_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case("User"))
            }),
            "bos.core must include User table object"
        );
    }
}
