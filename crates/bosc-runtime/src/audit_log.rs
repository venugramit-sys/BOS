//! Cryptographic Audit Trail with SHA-256 Hash Chaining (ADR-0007).
//!
//! Provides tamper-evident, append-only security and forensic auditing
//! for financial ledger transactions, privilege escalations, and system mutations.
//! Every record is chained to the preceding entry using SHA-256. Any modification,
//! deletion, or sequence gap is detected immediately by `verify_chain`.

use std::fmt::Write as _;
use chrono::{DateTime, SecondsFormat, SubsecRound, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool, Row};
use uuid::Uuid;

use crate::runtime_types::RuntimeError;

fn stream_id_for(tenant_id: Option<Uuid>) -> Uuid {
    tenant_id.unwrap_or(Uuid::nil())
}

/// Input payload when recording a new audit event.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEventInput {
    pub tenant_id: Option<Uuid>,
    pub company_id: Option<Uuid>,
    pub r#type: String,
    pub outcome: String,
    pub reason: Option<String>,
    pub actor: serde_json::Value,
    pub target: serde_json::Value,
    pub details: serde_json::Value,
    pub request: serde_json::Value,
    pub profile: Option<String>,
}

/// Stored cryptographic audit event matching ADR-0007 specification.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEvent {
    pub id: Uuid,
    pub seq: i64,
    pub tenant_id: Option<Uuid>,
    pub company_id: Option<Uuid>,
    pub event_version: i32,
    pub at: DateTime<Utc>,
    pub r#type: String,
    pub outcome: String,
    pub reason: Option<String>,
    pub actor: serde_json::Value,
    pub target: serde_json::Value,
    pub details: serde_json::Value,
    pub request: serde_json::Value,
    pub profile: String,
    pub prev_hash: Option<String>,
    pub hash: String,
}

/// Canonical payload used for deterministic SHA-256 hashing.
#[derive(Serialize)]
struct CanonicalAuditPayload<'a> {
    event_version: i32,
    id: &'a Uuid,
    seq: i64,
    at: &'a str,
    r#type: &'a str,
    outcome: &'a str,
    reason: &'a Option<String>,
    actor: &'a serde_json::Value,
    tenant_id: &'a Option<Uuid>,
    company_id: &'a Option<Uuid>,
    target: &'a serde_json::Value,
    details: &'a serde_json::Value,
    request: &'a serde_json::Value,
    profile: &'a str,
}

/// Computes the SHA-256 hash for an audit event following ADR-0007:
/// `hash = SHA-256( (prev_hash | "GENESIS") || "\n" || JCS(event_canonical) )`
pub fn compute_audit_hash(
    prev_hash: Option<&str>,
    event_version: i32,
    id: &Uuid,
    seq: i64,
    at_iso: &str,
    event_type: &str,
    outcome: &str,
    reason: &Option<String>,
    actor: &serde_json::Value,
    tenant_id: &Option<Uuid>,
    company_id: &Option<Uuid>,
    target: &serde_json::Value,
    details: &serde_json::Value,
    request: &serde_json::Value,
    profile: &str,
) -> String {
    let canonical = CanonicalAuditPayload {
        event_version,
        id,
        seq,
        at: at_iso,
        r#type: event_type,
        outcome,
        reason,
        actor,
        tenant_id,
        company_id,
        target,
        details,
        request,
        profile,
    };

    // Serialize canonically: keys sorted
    let json_bytes = serde_json::to_vec(&canonical).unwrap_or_default();

    let mut hasher = Sha256::new();
    let prefix = prev_hash.unwrap_or("GENESIS");
    hasher.update(prefix.as_bytes());
    hasher.update(b"\n");
    hasher.update(&json_bytes);

    let result = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in result {
        let _ = write!(hex, "{:02x}", b);
    }
    hex
}

/// Audit verification report returned by `verify_chain`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditVerificationReport {
    pub tenant_id: Option<Uuid>,
    pub total_events: u64,
    pub valid_events: u64,
    pub is_valid: bool,
    pub broken_at: Option<Uuid>,
    pub error: Option<String>,
}

/// Audit trail manager for recording and cryptographically verifying events.
#[derive(Debug, Clone, Default)]
pub struct AuditManager;

impl AuditManager {
    pub fn new() -> Self {
        Self
    }

    /// Ensures the `_bos_audit_log` table, indexes, and immutability triggers exist.
    pub async fn ensure_table(&self, pool: &PgPool) -> Result<(), RuntimeError> {
        let exists: bool = sqlx::query_scalar(
            r#"SELECT to_regclass('public."_bos_audit_log"') IS NOT NULL"#,
        )
        .fetch_one(pool)
        .await
        .unwrap_or(false);
        if exists {
            return Ok(());
        }

        let ddl = r#"
        CREATE TABLE IF NOT EXISTS "_bos_audit_log" (
            "id" UUID PRIMARY KEY,
            "seq" BIGINT NOT NULL,
            "tenant_id" UUID,
            "company_id" UUID,
            "event_version" INT NOT NULL DEFAULT 1,
            "at" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            "type" VARCHAR(128) NOT NULL,
            "outcome" VARCHAR(32) NOT NULL DEFAULT 'success',
            "reason" TEXT,
            "actor" JSONB NOT NULL DEFAULT '{}',
            "target" JSONB NOT NULL DEFAULT '{}',
            "details" JSONB NOT NULL DEFAULT '{}',
            "request" JSONB NOT NULL DEFAULT '{}',
            "profile" VARCHAR(32) NOT NULL DEFAULT 'production',
            "prev_hash" VARCHAR(64),
            "hash" VARCHAR(64) NOT NULL
        );

        CREATE INDEX IF NOT EXISTS "idx_bos_audit_log_tenant_seq" 
            ON "_bos_audit_log" ("tenant_id", "seq");
        CREATE INDEX IF NOT EXISTS "idx_bos_audit_log_at" 
            ON "_bos_audit_log" ("at");

        CREATE OR REPLACE FUNCTION _bos_audit_log_immutable() RETURNS TRIGGER AS $$
        BEGIN
            RAISE EXCEPTION 'Table _bos_audit_log is append-only: updates and deletes are prohibited';
        END;
        $$ LANGUAGE plpgsql;

        DO $$
        BEGIN
            IF NOT EXISTS (SELECT 1 FROM pg_trigger WHERE tgname = 'trg_bos_audit_log_immutable') THEN
                CREATE TRIGGER trg_bos_audit_log_immutable
                BEFORE UPDATE OR DELETE ON "_bos_audit_log"
                FOR EACH ROW EXECUTE FUNCTION _bos_audit_log_immutable();
            END IF;
        END $$;
        "#;

        sqlx::raw_sql(ddl).execute(pool).await?;
        Ok(())
    }

    /// Appends a new audit event into the cryptographic hash chain (own transaction).
    pub async fn append_event(
        &self,
        pool: &PgPool,
        input: AuditEventInput,
    ) -> Result<AuditEvent, RuntimeError> {
        let mut tx = pool.begin().await?;
        let event = self.append_event_on(&mut *tx, input).await?;
        tx.commit().await?;
        Ok(event)
    }

    /// Append on an existing connection/transaction (ledger writes must share the unit of work).
    /// Locks `_bos_audit_chain_head` `FOR UPDATE` so concurrent appends serialize even on an empty stream.
    pub async fn append_event_on(
        &self,
        conn: &mut PgConnection,
        input: AuditEventInput,
    ) -> Result<AuditEvent, RuntimeError> {
        let stream_id = stream_id_for(input.tenant_id);

        sqlx::query(
            r#"
            INSERT INTO "_bos_audit_chain_head" ("stream_id", "seq", "hash")
            VALUES ($1, 0, NULL)
            ON CONFLICT ("stream_id") DO NOTHING
            "#,
        )
        .bind(stream_id)
        .execute(&mut *conn)
        .await?;

        let head = sqlx::query(
            r#"
            SELECT "seq", "hash"
            FROM "_bos_audit_chain_head"
            WHERE "stream_id" = $1
            FOR UPDATE
            "#,
        )
        .bind(stream_id)
        .fetch_one(&mut *conn)
        .await?;

        let head_seq: i64 = head.try_get("seq")?;
        let head_hash: Option<String> = head.try_get("hash")?;
        let (seq, prev_hash) = if head_seq <= 0 || head_hash.is_none() {
            (1i64, None)
        } else {
            (head_seq + 1, head_hash)
        };

        let id = Uuid::new_v4();
        let at = Utc::now().trunc_subsecs(6);
        let at_iso = at.to_rfc3339_opts(SecondsFormat::Micros, true);
        let profile = input.profile.unwrap_or_else(|| "production".to_string());
        let event_version = 1;

        let hash = compute_audit_hash(
            prev_hash.as_deref(),
            event_version,
            &id,
            seq,
            &at_iso,
            &input.r#type,
            &input.outcome,
            &input.reason,
            &input.actor,
            &input.tenant_id,
            &input.company_id,
            &input.target,
            &input.details,
            &input.request,
            &profile,
        );

        sqlx::query(
            r#"
            INSERT INTO "_bos_audit_log" (
                "id", "seq", "tenant_id", "company_id", "event_version", "at",
                "type", "outcome", "reason", "actor", "target", "details",
                "request", "profile", "prev_hash", "hash"
            ) VALUES (
                $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16
            )
            "#,
        )
        .bind(id)
        .bind(seq)
        .bind(input.tenant_id)
        .bind(input.company_id)
        .bind(event_version)
        .bind(at)
        .bind(&input.r#type)
        .bind(&input.outcome)
        .bind(&input.reason)
        .bind(&input.actor)
        .bind(&input.target)
        .bind(&input.details)
        .bind(&input.request)
        .bind(&profile)
        .bind(&prev_hash)
        .bind(&hash)
        .execute(&mut *conn)
        .await?;

        sqlx::query(
            r#"
            UPDATE "_bos_audit_chain_head"
            SET "seq" = $2, "hash" = $3, "updated_at" = NOW()
            WHERE "stream_id" = $1
            "#,
        )
        .bind(stream_id)
        .bind(seq)
        .bind(&hash)
        .execute(&mut *conn)
        .await?;

        Ok(AuditEvent {
            id,
            seq,
            tenant_id: input.tenant_id,
            company_id: input.company_id,
            event_version,
            at,
            r#type: input.r#type,
            outcome: input.outcome,
            reason: input.reason,
            actor: input.actor,
            target: input.target,
            details: input.details,
            request: input.request,
            profile,
            prev_hash,
            hash,
        })
    }

    /// Verifies the entire cryptographic hash chain for a tenant or platform stream.
    /// Recomputes each hash and confirms continuous sequence and tamper-free linkage.
    pub async fn verify_chain(
        &self,
        pool: &PgPool,
        tenant_id: Option<Uuid>,
    ) -> Result<AuditVerificationReport, RuntimeError> {
        let rows = sqlx::query(
            r#"
            SELECT "id", "seq", "tenant_id", "company_id", "event_version", "at",
                   "type", "outcome", "reason", "actor", "target", "details",
                   "request", "profile", "prev_hash", "hash"
            FROM "_bos_audit_log"
            WHERE "tenant_id" IS NOT DISTINCT FROM $1
            ORDER BY "seq" ASC
            "#,
        )
        .bind(tenant_id)
        .fetch_all(pool)
        .await?;

        let mut expected_seq = 1i64;
        let mut expected_prev_hash: Option<String> = None;
        let mut valid_events = 0u64;

        for row in rows {
            let id: Uuid = row.try_get("id")?;
            let seq: i64 = row.try_get("seq")?;
            let event_tenant: Option<Uuid> = row.try_get("tenant_id")?;
            let event_company: Option<Uuid> = row.try_get("company_id")?;
            let event_version: i32 = row.try_get("event_version")?;
            let at: DateTime<Utc> = row.try_get("at")?;
            let event_type: String = row.try_get("type")?;
            let outcome: String = row.try_get("outcome")?;
            let reason: Option<String> = row.try_get("reason")?;
            let actor: serde_json::Value = row.try_get("actor")?;
            let target: serde_json::Value = row.try_get("target")?;
            let details: serde_json::Value = row.try_get("details")?;
            let request: serde_json::Value = row.try_get("request")?;
            let profile: String = row.try_get("profile")?;
            let prev_hash: Option<String> = row.try_get("prev_hash")?;
            let hash: String = row.try_get("hash")?;

            // 1. Check sequence monotonicity
            if seq != expected_seq {
                return Ok(AuditVerificationReport {
                    tenant_id,
                    total_events: (seq as u64).max(valid_events),
                    valid_events,
                    is_valid: false,
                    broken_at: Some(id),
                    error: Some(format!(
                        "Audit sequence gap detected at event {id}: expected seq {expected_seq}, found {seq}"
                    )),
                });
            }

            // 2. Check previous hash continuity
            if prev_hash != expected_prev_hash {
                return Ok(AuditVerificationReport {
                    tenant_id,
                    total_events: valid_events + 1,
                    valid_events,
                    is_valid: false,
                    broken_at: Some(id),
                    error: Some(format!(
                        "Hash chain broken at event {id} (seq {seq}): prev_hash mismatch. Expected '{:?}', found '{:?}'",
                        expected_prev_hash, prev_hash
                    )),
                });
            }

            // 3. Recompute and verify SHA-256 hash
            let computed_hash = compute_audit_hash(
                prev_hash.as_deref(),
                event_version,
                &id,
                seq,
                &at.trunc_subsecs(6).to_rfc3339_opts(SecondsFormat::Micros, true),
                &event_type,
                &outcome,
                &reason,
                &actor,
                &event_tenant,
                &event_company,
                &target,
                &details,
                &request,
                &profile,
            );

            if computed_hash != hash {
                return Ok(AuditVerificationReport {
                    tenant_id,
                    total_events: valid_events + 1,
                    valid_events,
                    is_valid: false,
                    broken_at: Some(id),
                    error: Some(format!(
                        "Hash verification failed for event {id} (seq {seq}): stored hash '{hash}' does not match recomputed hash '{computed_hash}'"
                    )),
                });
            }

            expected_prev_hash = Some(hash);
            expected_seq += 1;
            valid_events += 1;
        }

        Ok(AuditVerificationReport {
            tenant_id,
            total_events: valid_events,
            valid_events,
            is_valid: true,
            broken_at: None,
            error: None,
        })
    }

    /// Publish the current chain-head hash to an external anchor (HTTP webhook or local file).
    /// Configure with `BOS_AUDIT_ANCHOR_URL` (`https://...` or `file:///path`).
    pub async fn publish_external_anchor(
        &self,
        pool: &PgPool,
        tenant_id: Option<Uuid>,
    ) -> Result<Option<String>, RuntimeError> {
        let Some(target) = std::env::var("BOS_AUDIT_ANCHOR_URL")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        else {
            return Ok(None);
        };

        let stream_id = stream_id_for(tenant_id);
        let row = sqlx::query(
            r#"SELECT "seq", "hash", "updated_at" FROM "_bos_audit_chain_head" WHERE "stream_id" = $1"#,
        )
        .bind(stream_id)
        .fetch_optional(pool)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let seq: i64 = row.try_get("seq")?;
        let hash: Option<String> = row.try_get("hash")?;
        let Some(hash) = hash.filter(|h| !h.is_empty()) else {
            return Ok(None);
        };
        let payload = serde_json::json!({
            "stream_id": stream_id,
            "tenant_id": tenant_id,
            "seq": seq,
            "hash": hash,
            "anchored_at": Utc::now().to_rfc3339(),
            "node": std::env::var("BOS_NODE_NAME").unwrap_or_else(|_| "bos".to_string()),
        });
        let body = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string());

        if let Some(path) = target.strip_prefix("file://") {
            let path = path.trim_start_matches('/');
            if let Some(parent) = std::path::Path::new(path).parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(path, &body).map_err(|e| {
                RuntimeError::Internal(format!("audit anchor file write failed: {e}"))
            })?;
            return Ok(Some(hash));
        }

        if target.starts_with("http://") || target.starts_with("https://") {
            let client = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .map_err(|e| RuntimeError::Internal(format!("audit anchor client: {e}")))?;
            let res = client
                .post(&target)
                .header("content-type", "application/json")
                .body(body)
                .send()
                .await
                .map_err(|e| RuntimeError::Internal(format!("audit anchor POST failed: {e}")))?;
            if !res.status().is_success() {
                return Err(RuntimeError::Internal(format!(
                    "audit anchor POST returned {}",
                    res.status()
                )));
            }
            return Ok(Some(hash));
        }

        Err(RuntimeError::Internal(format!(
            "BOS_AUDIT_ANCHOR_URL must be https://... or file://... (got {target})"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_audit_hash_deterministic() {
        let id = Uuid::parse_str("018b3f11-0000-7000-8000-000000000001").unwrap();
        let actor = serde_json::json!({ "user": "admin", "role": "SuperAdmin" });
        let target = serde_json::json!({ "entity": "Customer", "id": "C1000" });
        let details = serde_json::json!({ "field": "credit_limit", "old": 1000, "new": 5000 });
        let request = serde_json::json!({ "ip": "127.0.0.1" });

        let hash1 = compute_audit_hash(
            None,
            1,
            &id,
            1,
            "2026-10-24T05:00:00Z",
            "entity.modify",
            "success",
            &None,
            &actor,
            &None,
            &None,
            &target,
            &details,
            &request,
            "production",
        );

        let hash2 = compute_audit_hash(
            None,
            1,
            &id,
            1,
            "2026-10-24T05:00:00Z",
            "entity.modify",
            "success",
            &None,
            &actor,
            &None,
            &None,
            &target,
            &details,
            &request,
            "production",
        );

        assert_eq!(hash1, hash2);
        assert_eq!(hash1.len(), 64);
    }

    #[test]
    fn test_audit_chain_tamper_detection() {
        let id1 = Uuid::new_v4();
        let id2 = Uuid::new_v4();
        let actor = serde_json::json!({ "user": "audit_tester" });
        let target = serde_json::json!({ "order": "SO-101" });
        let details = serde_json::json!({ "amount": 99.95 });
        let request = serde_json::json!({});

        let hash1 = compute_audit_hash(
            None,
            1,
            &id1,
            1,
            "2026-10-24T05:00:00Z",
            "order.create",
            "success",
            &None,
            &actor,
            &None,
            &None,
            &target,
            &details,
            &request,
            "production",
        );

        let hash2 = compute_audit_hash(
            Some(&hash1),
            1,
            &id2,
            2,
            "2026-10-24T05:01:00Z",
            "order.post",
            "success",
            &None,
            &actor,
            &None,
            &None,
            &target,
            &details,
            &request,
            "production",
        );

        // Tampering with payload 1 breaks hash 1
        let tampered_hash1 = compute_audit_hash(
            None,
            1,
            &id1,
            1,
            "2026-10-24T05:00:00Z",
            "order.create",
            "success",
            &None,
            &actor,
            &None,
            &None,
            &target,
            &serde_json::json!({ "amount": 99999.95 }), // Tampered amount
            &request,
            "production",
        );

        assert_ne!(hash1, tampered_hash1);

        // Chain validation failure when tampered hash is supplied as prev_hash
        let tampered_hash2 = compute_audit_hash(
            Some(&tampered_hash1),
            1,
            &id2,
            2,
            "2026-10-24T05:01:00Z",
            "order.post",
            "success",
            &None,
            &actor,
            &None,
            &None,
            &target,
            &details,
            &request,
            "production",
        );

        assert_ne!(hash2, tampered_hash2);
    }

    #[test]
    fn test_audit_hash_microsecond_round_trip() {
        let id = Uuid::new_v4();
        let actor = serde_json::json!({ "user": "audit_tester" });
        let target = serde_json::json!({});
        let details = serde_json::json!({});
        let request = serde_json::json!({});

        // Simulate Windows 100ns timestamp with non-zero sub-microsecond digits
        let raw_at = DateTime::parse_from_rfc3339("2026-12-18T12:05:11.123456700Z")
            .expect("valid timestamp")
            .with_timezone(&Utc);
        let write_at = raw_at.trunc_subsecs(6);
        let write_iso = write_at.to_rfc3339_opts(SecondsFormat::Micros, true);

        // Simulate PostgreSQL TIMESTAMPTZ read-back (microsecond precision)
        let pg_micros = write_at.timestamp_micros();
        let read_at = DateTime::from_timestamp_micros(pg_micros).expect("valid pg micros");
        let read_iso = read_at
            .trunc_subsecs(6)
            .to_rfc3339_opts(SecondsFormat::Micros, true);

        assert_eq!(write_iso, read_iso);

        let write_hash = compute_audit_hash(
            None,
            1,
            &id,
            1,
            &write_iso,
            "system.boot",
            "success",
            &None,
            &actor,
            &None,
            &None,
            &target,
            &details,
            &request,
            "production",
        );
        let read_hash = compute_audit_hash(
            None,
            1,
            &id,
            1,
            &read_iso,
            "system.boot",
            "success",
            &None,
            &actor,
            &None,
            &None,
            &target,
            &details,
            &request,
            "production",
        );

        assert_eq!(write_hash, read_hash);
    }
}
