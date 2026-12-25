//! Versioned, checksum-verified kernel migrations (`_bos_kernel_migrations`).
//!
//! Every process runs [`run`] at connect time. The whole upgrade is one transaction holding
//! `pg_advisory_xact_lock` under a bounded `lock_timeout`, so concurrent nodes serialize and a
//! failure leaves the kernel exactly as it was. Versioned migrations are immutable: a stored
//! checksum that differs from the binary's SQL is drift and the process refuses readiness.
//! Repeatable migrations (idempotent support objects owned by other modules) are re-applied
//! whenever their checksum changes.

use std::collections::HashMap;
use std::sync::{LazyLock, RwLock};

use bosc_codegen_db::{PostgresGenerator, SCHEMA_SUPPORT_DDL};
use sha2::{Digest, Sha256};
use sqlx::{Executor, PgPool};

use crate::RuntimeError;

const KERNEL_MIGRATION_LOCK_KEY: i64 = 0x424F_535F_4B4D_4947;
const DEFAULT_LOCK_TIMEOUT_MS: u64 = 30_000;
const DEFAULT_STATEMENT_TIMEOUT_MS: u64 = 300_000;
/// Repeatable migrations are stored above this version so they never collide with versioned ones.
const REPEATABLE_VERSION_BASE: i32 = 1_000_000;

/// Released SQL of version 1. Never edit a released migration: add a new version instead,
/// otherwise every existing database reports checksum drift and refuses to start.
const V1_CATALOG_UPGRADE: &str = r#"
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = '_bos_meta_objects' AND column_name = 'table_type') THEN
        ALTER TABLE "_bos_meta_objects" RENAME COLUMN "table_type" TO "sub_type";
    END IF;
    IF EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = '_bos_meta_objects' AND column_name = 'definition_ir') THEN
        ALTER TABLE "_bos_meta_objects" RENAME COLUMN "definition_ir" TO "definition";
    END IF;
    IF EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = '_bos_meta_objects' AND column_name = 'data_per_company') THEN
        ALTER TABLE "_bos_meta_objects" DROP COLUMN "data_per_company";
    END IF;
    IF EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = '_bos_meta_objects' AND column_name = 'sql_table_name') THEN
        ALTER TABLE "_bos_meta_objects" DROP COLUMN "sql_table_name";
    END IF;
END $$;

DROP INDEX IF EXISTS "idx_bos_meta_objects_ir";
CREATE INDEX IF NOT EXISTS "idx_bos_meta_objects_def" ON "_bos_meta_objects" USING gin ("definition" jsonb_path_ops);

CREATE TABLE IF NOT EXISTS "_bos_job_queue" (
    "job_id" UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    "tenant_id" UUID,
    "company_id" UUID,
    "user_id" UUID,
    "roles" JSONB NOT NULL DEFAULT '[]'::jsonb,
    "idempotency_key" VARCHAR(255),
    "job_type" VARCHAR(100) NOT NULL,
    "codeunit_name" VARCHAR(100) NOT NULL,
    "method_name" VARCHAR(100) NOT NULL,
    "payload" JSONB NOT NULL DEFAULT '{}',
    "status" VARCHAR(50) NOT NULL DEFAULT 'ready',
    "chunk_size" INTEGER NOT NULL DEFAULT 500,
    "attempts" INTEGER NOT NULL DEFAULT 0,
    "max_attempts" INTEGER NOT NULL DEFAULT 3,
    "error_message" TEXT,
    "created_at" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "started_at" TIMESTAMPTZ,
    "completed_at" TIMESTAMPTZ
);

ALTER TABLE "_bos_job_queue" ADD COLUMN IF NOT EXISTS "tenant_id" UUID;
ALTER TABLE "_bos_job_queue" ADD COLUMN IF NOT EXISTS "company_id" UUID;
ALTER TABLE "_bos_job_queue" ADD COLUMN IF NOT EXISTS "user_id" UUID;
ALTER TABLE "_bos_job_queue" ADD COLUMN IF NOT EXISTS "roles" JSONB DEFAULT '[]'::jsonb;
ALTER TABLE "_bos_job_queue" ADD COLUMN IF NOT EXISTS "idempotency_key" VARCHAR(255);
ALTER TABLE "_bos_job_queue" ADD COLUMN IF NOT EXISTS "max_attempts" INTEGER NOT NULL DEFAULT 3;

CREATE INDEX IF NOT EXISTS "idx_bos_job_queue_status" ON "_bos_job_queue" ("status", "created_at");
CREATE INDEX IF NOT EXISTS "idx_bos_job_queue_tenant" ON "_bos_job_queue" ("tenant_id");

CREATE TABLE IF NOT EXISTS "_bos_passkeys" (
    "credential_id" VARCHAR(255) PRIMARY KEY,
    "username" VARCHAR(100) NOT NULL,
    "public_key" TEXT NOT NULL,
    "sign_count" BIGINT NOT NULL DEFAULT 0,
    "created_at" TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
ALTER TABLE "_bos_passkeys" ADD COLUMN IF NOT EXISTS "sign_count" BIGINT NOT NULL DEFAULT 0;
"#;

const KERNEL_MIGRATIONS_TABLE_DDL: &str = r#"
CREATE TABLE IF NOT EXISTS "_bos_kernel_migrations" (
    "version" INT PRIMARY KEY,
    "name" VARCHAR(200) NOT NULL,
    "checksum" CHAR(64) NOT NULL,
    "applied_at" TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
"#;

#[derive(Debug, Clone)]
pub struct KernelMigration {
    pub version: i32,
    pub name: &'static str,
    pub sql: String,
    pub repeatable: bool,
}

impl KernelMigration {
    pub fn checksum(&self) -> String {
        format!("{:x}", Sha256::digest(self.sql.as_bytes()))
    }
}

/// Every migration this binary knows, in apply order.
pub fn kernel_migrations() -> Vec<KernelMigration> {
    vec![
        KernelMigration {
            version: 1,
            name: "catalog_upgrade_job_queue_passkeys",
            sql: V1_CATALOG_UPGRADE.to_string(),
            repeatable: false,
        },
        KernelMigration {
            version: 2,
            name: "audit_log_chain_head",
            sql: PostgresGenerator::audit_log_ddl().to_string(),
            repeatable: false,
        },
        KernelMigration {
            version: 3,
            name: "job_queue_leases_dlq",
            sql: r#"
ALTER TABLE "_bos_job_queue" ADD COLUMN IF NOT EXISTS "lease_until" TIMESTAMPTZ;
ALTER TABLE "_bos_job_queue" ADD COLUMN IF NOT EXISTS "leased_by" VARCHAR(200);
CREATE INDEX IF NOT EXISTS "idx_bos_job_queue_lease"
    ON "_bos_job_queue" ("status", "lease_until")
    WHERE "status" = 'running';
"#
            .to_string(),
            repeatable: false,
        },
        KernelMigration {
            version: 4,
            name: "setup_claim_columns",
            sql: r#"
ALTER TABLE "_bos_sys_info" ADD COLUMN IF NOT EXISTS "setup_claimed_at" TIMESTAMPTZ;
ALTER TABLE "_bos_sys_info" ADD COLUMN IF NOT EXISTS "setup_token_hash" CHAR(64);
ALTER TABLE "_bos_sys_info" ADD COLUMN IF NOT EXISTS "setup_token_expires_at" TIMESTAMPTZ;
"#
            .to_string(),
            repeatable: false,
        },
        KernelMigration {
            version: REPEATABLE_VERSION_BASE + 1,
            name: "repeatable:schema_support",
            sql: format!(
                "{SCHEMA_SUPPORT_DDL}\n{}",
                PostgresGenerator::schema_journal_extensions_ddl()
            ),
            repeatable: true,
        },
    ]
}

/// Outcome of a kernel migration run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KernelStatus {
    /// The database has no BOS kernel yet; provisioning creates a current one.
    NotProvisioned,
    /// Every migration is applied and every checksum matches.
    Current { applied: Vec<i32> },
}

#[derive(Debug, Clone)]
struct ReadinessEntry {
    error: Option<String>,
}

static READINESS: LazyLock<RwLock<HashMap<String, ReadinessEntry>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

static PROCESS_MUTEX: LazyLock<tokio::sync::Mutex<()>> =
    LazyLock::new(|| tokio::sync::Mutex::new(()));

/// Identity of the database a pool talks to (host, port, database), independent of the role.
pub(crate) fn database_key(pool: &PgPool) -> String {
    let opts = pool.connect_options();
    format!(
        "{}:{}/{}",
        opts.get_host(),
        opts.get_port(),
        opts.get_database().unwrap_or("")
    )
}

fn record(pool: &PgPool, error: Option<String>) {
    let mut map = READINESS.write().unwrap_or_else(|p| p.into_inner());
    map.insert(database_key(pool), ReadinessEntry { error });
}

/// `None` when the kernel of the pool's database is ready (or was never checked by this
/// process), `Some(reason)` when the last migration run failed.
pub(crate) fn readiness_error(pool: &PgPool) -> Option<String> {
    let map = READINESS.read().unwrap_or_else(|p| p.into_inner());
    map.get(&database_key(pool)).and_then(|e| e.error.clone())
}

fn env_ms(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(default)
}

/// Apply pending kernel migrations and record the outcome for readiness probes.
pub async fn run(pool: &PgPool) -> Result<KernelStatus, RuntimeError> {
    // Clone so `run_inner` owns the pool (no lifetime tied to the caller's borrow).
    // Multi-statement DDL must use `tx.execute(raw_sql(...))` — not
    // `raw_sql(...).execute(&mut *tx)` — or sqlx HRTB makes the future !Send and every
    // axum handler that reaches `switch_database` fails to compile.
    let pool = pool.clone();
    let result = run_inner(pool.clone()).await;
    match &result {
        Ok(_) => record(&pool, None),
        Err(err) => {
            tracing::error!("kernel migration failed; this node refuses readiness: {err}");
            record(&pool, Some(err.to_string()));
        }
    }
    result
}

async fn run_inner(pool: PgPool) -> Result<KernelStatus, RuntimeError> {
    let migrations = kernel_migrations();

    let (provisioned, journal_exists): (bool, bool) = sqlx::query_as(
        "SELECT to_regclass('public.\"_bos_sys_info\"') IS NOT NULL,
                to_regclass('public.\"_bos_kernel_migrations\"') IS NOT NULL",
    )
    .fetch_one(&pool)
    .await?;
    if !provisioned {
        return Ok(KernelStatus::NotProvisioned);
    }
    if journal_exists {
        let applied = load_applied(&pool).await?;
        if plan(&migrations, &applied)?.is_empty() {
            return Ok(KernelStatus::Current {
                applied: applied.keys().copied().collect(),
            });
        }
    }

    let lock_timeout = env_ms("BOS_KERNEL_MIGRATION_LOCK_TIMEOUT_MS", DEFAULT_LOCK_TIMEOUT_MS);
    let statement_timeout =
        env_ms("BOS_KERNEL_MIGRATION_STATEMENT_TIMEOUT_MS", DEFAULT_STATEMENT_TIMEOUT_MS);

    // Own every SQL string before the transaction so the transaction future does not borrow
    // `migrations` (avoids sqlx Executor HRTB / !Send issues that break axum Handlers).
    let planned = {
        let applied_preview = if journal_exists {
            load_applied(&pool).await?
        } else {
            HashMap::new()
        };
        plan(&migrations, &applied_preview)?
            .into_iter()
            .map(|m| (m.version, m.name.to_string(), m.sql.clone(), m.checksum()))
            .collect::<Vec<_>>()
    };

    let applied_versions = {
        let _process_guard = PROCESS_MUTEX.lock().await;
        let mut tx = pool.begin().await?;
        sqlx::query(
            "SELECT set_config('lock_timeout', $1, true),
                    set_config('statement_timeout', $2, true),
                    set_config('idle_in_transaction_session_timeout', $2, true)",
        )
        .bind(format!("{lock_timeout}ms"))
        .bind(format!("{statement_timeout}ms"))
        .execute(&mut *tx)
        .await?;
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(KERNEL_MIGRATION_LOCK_KEY)
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                RuntimeError::Internal(format!(
                    "could not acquire the kernel migration lock within {lock_timeout} ms: {e}"
                ))
            })?;
        // Prefer `Executor::execute` on the transaction over `raw_sql(...).execute(&mut *tx)`
        // so the future stays Send (sqlx #3581).
        tx.execute(sqlx::raw_sql(KERNEL_MIGRATIONS_TABLE_DDL)).await?;

        // Re-read under the lock; another node may have applied meanwhile.
        let applied_rows: Vec<(i32, String)> = sqlx::query_as(
            r#"SELECT "version", "checksum" FROM "_bos_kernel_migrations""#,
        )
        .fetch_all(&mut *tx)
        .await?;
        let mut applied: HashMap<i32, String> = applied_rows
            .into_iter()
            .map(|(v, c)| (v, c.trim().to_string()))
            .collect();

        for (version, name, sql, checksum) in &planned {
            if let Some(existing) = applied.get(version) {
                if existing == checksum {
                    continue;
                }
                if *version < REPEATABLE_VERSION_BASE {
                    return Err(RuntimeError::Internal(format!(
                        "kernel migration {version} ({name}) checksum drift: database has {existing}, binary has {checksum}"
                    )));
                }
            }
            tx.execute(sqlx::raw_sql(sql.as_str())).await.map_err(|e| {
                RuntimeError::Internal(format!(
                    "kernel migration {version} ({name}) failed: {e}"
                ))
            })?;
            sqlx::query(
                r#"INSERT INTO "_bos_kernel_migrations" ("version", "name", "checksum", "applied_at")
                   VALUES ($1, $2, $3, NOW())
                   ON CONFLICT ("version") DO UPDATE
                   SET "checksum" = EXCLUDED."checksum", "name" = EXCLUDED."name", "applied_at" = NOW()"#,
            )
            .bind(version)
            .bind(name)
            .bind(checksum)
            .execute(&mut *tx)
            .await?;
            applied.insert(*version, checksum.clone());
            tracing::info!("applied kernel migration {version} ({name})");
        }
        tx.commit().await?;
        let mut versions: Vec<i32> = applied.keys().copied().collect();
        versions.sort_unstable();
        versions
    };

    crate::EventRegistry::init_table(&pool).await.map_err(|e| {
        RuntimeError::Internal(format!("could not install event outbox support objects: {e}"))
    })?;

    Ok(KernelStatus::Current {
        applied: applied_versions,
    })
}

async fn load_applied(pool: &PgPool) -> Result<HashMap<i32, String>, RuntimeError> {
    let rows: Vec<(i32, String)> =
        sqlx::query_as(r#"SELECT "version", "checksum" FROM "_bos_kernel_migrations""#)
            .fetch_all(pool)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(v, c)| (v, c.trim().to_string()))
        .collect())
}

/// Migrations still to apply. Fails on checksum drift of an applied versioned migration.
pub fn plan<'a>(
    migrations: &'a [KernelMigration],
    applied: &HashMap<i32, String>,
) -> Result<Vec<&'a KernelMigration>, RuntimeError> {
    let mut pending = Vec::new();
    for m in migrations {
        match applied.get(&m.version) {
            None => pending.push(m),
            Some(stored) if *stored == m.checksum() => {}
            Some(stored) if m.repeatable => {
                tracing::info!(
                    "repeatable kernel migration {} changed ({} -> {}); re-applying",
                    m.name,
                    stored,
                    m.checksum()
                );
                pending.push(m);
            }
            Some(stored) => {
                return Err(RuntimeError::Internal(format!(
                    "kernel migration {} ({}) checksum drift: database has {stored}, this binary has {}. \
                     A released migration was edited; restore it and add a new version.",
                    m.version,
                    m.name,
                    m.checksum()
                )));
            }
        }
    }
    let known: Vec<i32> = migrations.iter().map(|m| m.version).collect();
    for version in applied.keys().filter(|v| !known.contains(v)) {
        tracing::warn!(
            "database has kernel migration {version} that this binary does not know (newer release?)"
        );
    }
    Ok(pending)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_unique_and_ordered() {
        let all = kernel_migrations();
        let mut versions: Vec<i32> = all.iter().map(|m| m.version).collect();
        let sorted = {
            let mut v = versions.clone();
            v.sort_unstable();
            v
        };
        assert_eq!(versions, sorted);
        versions.dedup();
        assert_eq!(versions.len(), all.len());
        assert!(all.iter().all(|m| m.repeatable == (m.version >= REPEATABLE_VERSION_BASE)));
    }

    #[test]
    fn drift_in_a_versioned_migration_is_refused() {
        let all = kernel_migrations();
        let mut applied: HashMap<i32, String> =
            all.iter().map(|m| (m.version, m.checksum())).collect();
        assert!(plan(&all, &applied).expect("current").is_empty());

        applied.insert(1, "0".repeat(64));
        let err = plan(&all, &applied).expect_err("drift");
        assert!(err.to_string().contains("checksum drift"), "{err}");
    }

    #[test]
    fn changed_repeatable_migration_is_reapplied() {
        let all = kernel_migrations();
        let mut applied: HashMap<i32, String> =
            all.iter().map(|m| (m.version, m.checksum())).collect();
        let repeatable = all.iter().find(|m| m.repeatable).expect("repeatable");
        applied.insert(repeatable.version, "f".repeat(64));
        let pending = plan(&all, &applied).expect("repeatable change is not drift");
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].version, repeatable.version);

        applied.remove(&2);
        let pending = plan(&all, &applied).expect("missing version");
        assert!(pending.iter().any(|m| m.version == 2));
    }
}
