use anyhow::{bail, Result};
use bosc_runtime::audit_log::AuditManager;
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

pub async fn run_audit_verify(db_url: &str, tenant_id: Option<Uuid>, all_tenants: bool) -> Result<()> {
    println!("Connecting to database: {}", crate::redact::mask_db_url(db_url));
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(db_url)
        .await
        .map_err(|e| anyhow::anyhow!("Failed to connect to database: {e}"))?;

    let audit_mgr = AuditManager::new();
    audit_mgr.ensure_table(&pool).await
        .map_err(|e| anyhow::anyhow!("Failed to ensure audit log table: {e}"))?;

    let mut targets = Vec::new();
    if all_tenants {
        let tenant_rows: Vec<(Option<Uuid>,)> = sqlx::query_as(
            r#"SELECT DISTINCT "tenant_id" FROM "_bos_audit_log""#
        )
        .fetch_all(&pool)
        .await
        .unwrap_or_default();

        if tenant_rows.is_empty() {
            targets.push(None);
        } else {
            for (t,) in tenant_rows {
                targets.push(t);
            }
        }
    } else {
        targets.push(tenant_id);
    }

    let mut total_verified = 0u64;
    let mut any_failed = false;

    for target in targets {
        let label = match target {
            Some(tid) => format!("tenant {tid}"),
            None => "platform / global stream".to_string(),
        };

        println!("\nVerifying cryptographic hash chain for {label}...");
        let report = audit_mgr.verify_chain(&pool, target).await
            .map_err(|e| anyhow::anyhow!("Audit verification failed to run: {e}"))?;

        if report.is_valid {
            println!(
                "  [OK] Hash chain verified: {} events checked, 0 errors, SHA-256 continuous.",
                report.valid_events
            );
            total_verified += report.valid_events;
        } else {
            any_failed = true;
            eprintln!("  [FAILED] Cryptographic integrity violation detected!");
            if let Some(broken) = report.broken_at {
                eprintln!("    Broken at Event ID: {broken}");
            }
            if let Some(err) = report.error {
                eprintln!("    Error: {err}");
            }
            eprintln!("    Valid entries prior to breach: {}", report.valid_events);
        }
    }

    if any_failed {
        bail!("Cryptographic audit log verification failed. Potential tampering or data corruption detected.");
    }

    println!("\nAudit verification completed successfully. Total valid events: {total_verified}.");
    Ok(())
}
