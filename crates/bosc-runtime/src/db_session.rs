use std::future::Future;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex as StdMutex};

use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use tokio::sync::{Mutex, OwnedMappedMutexGuard, OwnedMutexGuard};

use crate::{RuntimeError, SessionContext};

type TxSlot = Option<Transaction<'static, Postgres>>;

/// One PostgreSQL transaction shared by every statement of a single unit of work
/// (an API write, a codeunit run, a test method, an outbox event).
///
/// Triggers, event subscribers, nested codeunit calls and script host functions all
/// receive a clone of the same session, so the whole operation commits or rolls back
/// as one. The first database error poisons the session: PostgreSQL has already
/// aborted the transaction, so `commit` rolls back and reports that root cause even if
/// a script caught the exception and carried on.
#[derive(Clone)]
pub struct DbSession {
    tx: Arc<Mutex<TxSlot>>,
    pool: PgPool,
    failure: Arc<StdMutex<Option<String>>>,
    statement_count: Arc<std::sync::atomic::AtomicUsize>,
    max_statements: usize,
}

/// Exclusive access to the session connection. Hold it only for the statements being
/// executed: triggers and nested codeunits need to acquire it themselves.
pub struct SessionConn(OwnedMappedMutexGuard<TxSlot, Transaction<'static, Postgres>>);

impl Deref for SessionConn {
    type Target = PgConnection;
    fn deref(&self) -> &PgConnection {
        &self.0
    }
}

impl DerefMut for SessionConn {
    fn deref_mut(&mut self) -> &mut PgConnection {
        &mut self.0
    }
}

fn default_max_statements() -> usize {
    std::env::var("BOS_MAX_SQL_STATEMENTS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(100)
}

pub(crate) fn format_identity_params(ctx: &SessionContext) -> (String, String, String, String) {
    let tenant_s = if ctx.tenant_id.is_nil() {
        String::new()
    } else {
        ctx.tenant_id.to_string()
    };
    let company_s = if ctx.company_id.is_nil() {
        String::new()
    } else {
        ctx.company_id.to_string()
    };
    let user_s = if ctx.user_id.is_nil() {
        String::new()
    } else {
        ctx.user_id.to_string()
    };
    let roles_s = ctx
        .roles
        .iter()
        .map(|r| r.trim().to_ascii_lowercase())
        .filter(|r| !r.is_empty())
        .collect::<Vec<_>>()
        .join(",");
    (tenant_s, company_s, user_s, roles_s)
}

impl DbSession {
    pub async fn begin(pool: &PgPool) -> Result<Self, RuntimeError> {
        let mut tx = pool.begin().await?;
        sqlx::query(
            "SELECT set_config('statement_timeout', '15s', true), \
                    set_config('lock_timeout', '5s', true), \
                    set_config('idle_in_transaction_session_timeout', '30s', true)",
        )
        .execute(&mut *tx)
        .await?;

        Ok(Self {
            tx: Arc::new(Mutex::new(Some(tx))),
            pool: pool.clone(),
            failure: Arc::new(StdMutex::new(None)),
            statement_count: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            max_statements: default_max_statements(),
        })
    }

    /// Begin a session and publish the caller identity as transaction-local settings
    /// (`bos.current_tenant_id`, `bos.current_company_id`, `bos.current_user_id`, `bos.current_roles`) for RLS policies
    /// together with transaction timeouts in a single SQL roundtrip.
    pub async fn begin_with_context(
        pool: &PgPool,
        ctx: &SessionContext,
    ) -> Result<Self, RuntimeError> {
        let mut tx = pool.begin().await?;
        let (tenant_s, company_s, user_s, roles_s) = format_identity_params(ctx);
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
        .execute(&mut *tx)
        .await?;

        Ok(Self {
            tx: Arc::new(Mutex::new(Some(tx))),
            pool: pool.clone(),
            failure: Arc::new(StdMutex::new(None)),
            statement_count: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            max_statements: default_max_statements(),
        })
    }

    pub async fn apply_identity(&self, ctx: &SessionContext) -> Result<(), RuntimeError> {
        let mut conn = self.conn().await?;
        let (tenant_s, company_s, user_s, roles_s) = format_identity_params(ctx);
        let res = sqlx::query(
            "SELECT set_config('bos.current_tenant_id', $1, true), set_config('bos.current_company_id', $2, true), set_config('bos.current_user_id', $3, true), set_config('bos.current_roles', $4, true)",
        )
        .bind(tenant_s)
        .bind(company_s)
        .bind(user_s)
        .bind(roles_s)
        .execute(&mut *conn)
        .await;
        self.track(res).map(|_| ())
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// Acquire the session connection. Fails fast with the original root cause once the
    /// session has been poisoned by an earlier database error.
    pub fn check_statement_budget(&self, table_hint: Option<&str>) -> Result<usize, RuntimeError> {
        let current = self.statement_count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        crate::server::TOTAL_SQL_STATEMENTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if current > self.max_statements {
            let hint = table_hint.map(|t| format!(" on table '{}'", t)).unwrap_or_default();
            let msg = format!(
                "SQL statement governor exceeded limit: {} statements executed in single request/scope (limit: {}){}. Optimize with batch operations or FlowFields.",
                current, self.max_statements, hint
            );
            self.mark_failed(&msg);
            return Err(RuntimeError::Execution(msg));
        }
        Ok(current)
    }

    pub fn statement_count(&self) -> usize {
        self.statement_count.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn max_statements(&self) -> usize {
        self.max_statements
    }

    pub async fn conn(&self) -> Result<SessionConn, RuntimeError> {
        if let Some(msg) = self.failure() {
            return Err(RuntimeError::TransactionAborted(msg));
        }
        self.check_statement_budget(None)?;
        self.raw_conn().await
    }

    async fn raw_conn(&self) -> Result<SessionConn, RuntimeError> {
        let guard = self.tx.clone().lock_owned().await;
        OwnedMutexGuard::try_map(guard, |slot| slot.as_mut())
            .map(SessionConn)
            .map_err(|_| {
                RuntimeError::Internal(
                    "Database session has already been committed or rolled back".to_string(),
                )
            })
    }

    /// Convert a sqlx result into a runtime result, poisoning the session on error.
    pub fn track<T>(&self, res: Result<T, sqlx::Error>) -> Result<T, RuntimeError> {
        res.map_err(|e| {
            self.mark_failed(e.to_string());
            RuntimeError::DatabaseError(e)
        })
    }

    pub fn mark_failed(&self, msg: impl Into<String>) {
        let mut slot = self.failure.lock().unwrap_or_else(|p| p.into_inner());
        if slot.is_none() {
            *slot = Some(msg.into());
        }
    }

    pub fn failure(&self) -> Option<String> {
        self.failure
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    fn clear_failure(&self) {
        *self.failure.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }

    pub async fn commit(&self) -> Result<(), RuntimeError> {
        let tx = self.tx.lock().await.take();
        let Some(tx) = tx else {
            return Err(RuntimeError::Internal(
                "Database session has already been committed or rolled back".to_string(),
            ));
        };
        if let Some(msg) = self.failure() {
            tx.rollback().await?;
            return Err(RuntimeError::TransactionAborted(msg));
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn rollback(&self) -> Result<(), RuntimeError> {
        if let Some(tx) = self.tx.lock().await.take() {
            tx.rollback().await?;
        }
        Ok(())
    }

    /// Returns true if an active PostgreSQL transaction is currently open on this session.
    pub fn has_open_transaction(&self) -> bool {
        if let Ok(guard) = self.tx.try_lock() {
            guard.is_some()
        } else {
            true
        }
    }

    /// Commit when `outcome` succeeded, otherwise roll back and return the original error.
    pub async fn finish<T>(&self, outcome: Result<T, RuntimeError>) -> Result<T, RuntimeError> {
        match outcome {
            Ok(value) => {
                self.commit().await?;
                Ok(value)
            }
            Err(e) => {
                if let Err(rb) = self.rollback().await {
                    tracing::error!(target: "bos::tx", "Rollback failed after error '{}': {}", e, rb);
                }
                Err(e)
            }
        }
    }

    pub async fn savepoint(&self, name: &str) -> Result<(), RuntimeError> {
        let ident = crate::sanitize_identifier(name)?;
        let mut conn = self.conn().await?;
        let res = sqlx::query(&format!("SAVEPOINT \"{}\"", ident))
            .execute(&mut *conn)
            .await;
        self.track(res).map(|_| ())
    }

    pub async fn release_savepoint(&self, name: &str) -> Result<(), RuntimeError> {
        let ident = crate::sanitize_identifier(name)?;
        let mut conn = self.conn().await?;
        let res = sqlx::query(&format!("RELEASE SAVEPOINT \"{}\"", ident))
            .execute(&mut *conn)
            .await;
        self.track(res).map(|_| ())
    }

    /// Undo everything since `savepoint(name)` and make the session usable again.
    pub async fn rollback_to_savepoint(&self, name: &str) -> Result<(), RuntimeError> {
        let ident = crate::sanitize_identifier(name)?;
        let mut conn = self.raw_conn().await?;
        sqlx::query(&format!("ROLLBACK TO SAVEPOINT \"{}\"", ident))
            .execute(&mut *conn)
            .await?;
        drop(conn);
        self.clear_failure();
        Ok(())
    }
}

/// Drive an async database call to completion from synchronous QuickJS host code.
///
/// Script execution already runs on `spawn_blocking`, so this waits on that
/// blocking thread and leaves the request workers free. The session keeps its
/// transaction connection until the script returns.
pub fn run_blocking<F: Future>(fut: F) -> Result<F::Output, RuntimeError> {
    let handle = tokio::runtime::Handle::try_current().map_err(|_| {
        RuntimeError::Internal("No Tokio runtime available for database access".to_string())
    })?;
    Ok(handle.block_on(fut))
}
