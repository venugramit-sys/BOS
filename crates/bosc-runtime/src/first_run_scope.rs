//! Database access for first-run provisioning.
//!
//! Provisioning writes the rows of a tenant that was created a moment ago. A role that bypasses
//! row security can do that on any connection. Every other role needs the new tenant published as
//! the session tenant, so it gets a short-lived pool whose connections start with that context.

use crate::RuntimeError;
use sqlx::{PgPool, postgres::PgPoolOptions};
use uuid::Uuid;

const MAX_CONNECTIONS: u32 = 4;
const ACQUIRE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// True when the pool's role is not subject to row security.
pub(crate) async fn bypasses_row_security(pool: &PgPool) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT rolsuper OR rolbypassrls FROM pg_roles WHERE rolname = current_user",
    )
    .fetch_one(pool)
    .await
}

/// Pool to provision `tenant_id` / `company_id` with: `owner` itself when its role bypasses row
/// security, otherwise a pool bound to that tenant.
///
/// The context is sent as a startup option. A transaction pooler rejects such an option, so the
/// tenant can never stick to a connection that other sessions share.
pub(crate) async fn provisioning_pool(
    owner: &PgPool,
    tenant_id: Uuid,
    company_id: Uuid,
) -> Result<PgPool, RuntimeError> {
    if bypasses_row_security(owner).await? {
        return Ok(owner.clone());
    }
    claim_placeholder_rows(owner, tenant_id, company_id).await?;
    let options = owner.connect_options().as_ref().clone().options([
        ("bos.current_tenant_id", tenant_id.to_string()),
        ("bos.current_company_id", company_id.to_string()),
    ]);
    PgPoolOptions::new()
        .max_connections(MAX_CONNECTIONS)
        .acquire_timeout(ACQUIRE_TIMEOUT)
        .connect_with(options)
        .await
        .map_err(|e| {
            RuntimeError::Execution(format!(
                "First-run setup could not open a tenant connection: {e}. When the database is \
                 behind a connection pooler, set [database].owner_url to a direct connection."
            ))
        })
}

/// Give rows seeded before any tenant existed (nil tenant) to the first tenant.
///
/// Row security allows no role to move a row between tenants, so the table owner lifts FORCE for
/// the one statement. `ALTER TABLE` locks the table and is transactional: no other session can
/// use the table while FORCE is off, and a failure leaves it on.
async fn claim_placeholder_rows(
    owner: &PgPool,
    tenant_id: Uuid,
    company_id: Uuid,
) -> Result<(), RuntimeError> {
    let tables: Vec<(String, bool)> = sqlx::query_as(
        r#"
        SELECT format('%I.%I', n.nspname, c.relname),
               EXISTS (SELECT 1 FROM pg_attribute a
                       WHERE a.attrelid = c.oid AND a.attname = '_company_id' AND NOT a.attisdropped)
        FROM pg_class c
        JOIN pg_namespace n ON n.oid = c.relnamespace
        WHERE n.nspname = 'public'
          AND c.relkind IN ('r', 'p')
          AND NOT c.relispartition
          AND c.relforcerowsecurity
          AND pg_has_role(c.relowner, 'USAGE')
          AND EXISTS (SELECT 1 FROM pg_attribute a
                      WHERE a.attrelid = c.oid AND a.attname = '_tenant_id' AND NOT a.attisdropped)
        ORDER BY 1
        "#,
    )
    .fetch_all(owner)
    .await?;

    let nil = Uuid::nil();
    for (table, has_company) in tables {
        let mut tx = owner.begin().await?;
        sqlx::query(
            "SELECT set_config('bos.current_tenant_id', $1, true), set_config('bos.current_company_id', $1, true)",
        )
        .bind(nil.to_string())
        .execute(&mut *tx)
        .await?;
        let has_placeholders: bool = sqlx::query_scalar(&format!(
            r#"SELECT EXISTS (SELECT 1 FROM {table} WHERE "_tenant_id" = $1)"#
        ))
        .bind(nil)
        .fetch_one(&mut *tx)
        .await?;
        if !has_placeholders {
            continue;
        }
        sqlx::query(&format!("ALTER TABLE {table} NO FORCE ROW LEVEL SECURITY"))
            .execute(&mut *tx)
            .await?;
        sqlx::query(&format!(r#"UPDATE {table} SET "_tenant_id" = $1 WHERE "_tenant_id" = $2"#))
            .bind(tenant_id)
            .bind(nil)
            .execute(&mut *tx)
            .await?;
        if has_company {
            sqlx::query(&format!(
                r#"UPDATE {table} SET "_company_id" = $1 WHERE "_tenant_id" = $2 AND "_company_id" = $3"#
            ))
            .bind(company_id)
            .bind(tenant_id)
            .bind(nil)
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query(&format!("ALTER TABLE {table} FORCE ROW LEVEL SECURITY"))
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
    }
    Ok(())
}
