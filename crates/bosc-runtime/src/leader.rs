//! Cluster leader election over a PostgreSQL session advisory lock.
//!
//! Every node runs the same background loops. Work that must run on exactly one node at a time
//! (cron scheduling, the job lease reaper, the audit verifier, kernel migration) asks
//! [`LeaderElection::is_leader`] first. Leadership is a session-level `pg_try_advisory_lock` held
//! on a dedicated connection that is never returned to the pool. The renew loop probes that
//! connection; if the probe fails (network partition, Postgres restart, connection killed) the
//! node drops leadership immediately, because Postgres released the lock with the session.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sqlx::{Connection, PgConnection, PgPool};
use tokio::sync::Mutex;

use crate::RuntimeError;

/// Advisory lock key for the cluster-wide background leader (`'BOSLEADR'` as big-endian bytes).
pub const BACKGROUND_LEADER_LOCK: i64 = 0x424F_534C_4541_4452;

/// How often the holder probes its lock connection and non-holders retry the lock.
pub const DEFAULT_RENEW_INTERVAL: Duration = Duration::from_secs(5);

/// Probe timeout; a leader whose connection does not answer in this time steps down.
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

/// One contender for one advisory lock key.
pub struct LeaderElection {
    pool: PgPool,
    key: i64,
    conn: Mutex<Option<PgConnection>>,
    leader: AtomicBool,
}

impl LeaderElection {
    pub fn new(pool: PgPool, key: i64) -> Arc<Self> {
        Arc::new(Self {
            pool,
            key,
            conn: Mutex::new(None),
            leader: AtomicBool::new(false),
        })
    }

    /// Whether this node held the lock at the last renew. Cheap; call it before each leader-only tick.
    pub fn is_leader(&self) -> bool {
        self.leader.load(Ordering::SeqCst)
    }

    /// Try to take or keep the lock once. Returns the leadership state after the attempt.
    pub async fn renew(&self) -> Result<bool, RuntimeError> {
        let mut slot = self.conn.lock().await;
        if self.leader.load(Ordering::SeqCst) {
            let healthy = match slot.as_mut() {
                Some(conn) => matches!(
                    tokio::time::timeout(
                        PROBE_TIMEOUT,
                        sqlx::query_scalar::<_, bool>(
                            "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE locktype = 'advisory' \
                             AND pid = pg_backend_pid() AND granted \
                             AND ((classid::bigint << 32) | objid::bigint) = $1)",
                        )
                        .bind(self.key)
                        .fetch_one(&mut *conn),
                    )
                    .await,
                    Ok(Ok(true))
                ),
                None => false,
            };
            if healthy {
                return Ok(true);
            }
            tracing::warn!(target: "bos::leader", key = self.key, "leader lock connection lost; stepping down");
            self.leader.store(false, Ordering::SeqCst);
            if let Some(conn) = slot.take() {
                let _ = tokio::time::timeout(PROBE_TIMEOUT, conn.close()).await;
            }
        }

        if slot.is_none() {
            let options = self.pool.connect_options();
            let conn = PgConnection::connect_with(&options).await?;
            *slot = Some(conn);
        }
        let Some(conn) = slot.as_mut() else {
            return Ok(false);
        };
        let acquired = sqlx::query_scalar::<_, bool>("SELECT pg_try_advisory_lock($1)")
            .bind(self.key)
            .fetch_one(&mut *conn)
            .await;
        match acquired {
            Ok(true) => {
                tracing::info!(target: "bos::leader", key = self.key, "acquired background leadership");
                self.leader.store(true, Ordering::SeqCst);
                Ok(true)
            }
            Ok(false) => Ok(false),
            Err(e) => {
                *slot = None;
                Err(e.into())
            }
        }
    }

    /// Release the lock (graceful shutdown or tests).
    pub async fn resign(&self) -> Result<(), RuntimeError> {
        let mut slot = self.conn.lock().await;
        if self.leader.swap(false, Ordering::SeqCst) {
            if let Some(conn) = slot.as_mut() {
                sqlx::query_scalar::<_, bool>("SELECT pg_advisory_unlock($1)")
                    .bind(self.key)
                    .fetch_one(&mut *conn)
                    .await?;
            }
        }
        if let Some(conn) = slot.take() {
            conn.close().await?;
        }
        Ok(())
    }

    /// Spawn the renew loop. Leadership is re-evaluated every `interval` until `shutdown` fires.
    pub fn spawn_renew_loop(
        self: &Arc<Self>,
        interval: Duration,
        mut shutdown: tokio::sync::watch::Receiver<bool>,
    ) -> tokio::task::JoinHandle<()> {
        let this = self.clone();
        tokio::spawn(async move {
            loop {
                if let Err(e) = this.renew().await {
                    tracing::warn!(target: "bos::leader", "leader renew failed: {e}");
                }
                tokio::select! {
                    _ = tokio::time::sleep(interval) => {}
                    changed = shutdown.changed() => {
                        if changed.is_err() || *shutdown.borrow() {
                            break;
                        }
                    }
                }
            }
            if let Err(e) = this.resign().await {
                tracing::warn!(target: "bos::leader", "leader resign failed: {e}");
            }
        })
    }
}

static BACKGROUND_LEADER: std::sync::OnceLock<Arc<LeaderElection>> = std::sync::OnceLock::new();

/// Install the process-wide background leader. The first call wins.
pub fn install_background_leader(election: Arc<LeaderElection>) -> Arc<LeaderElection> {
    BACKGROUND_LEADER.get_or_init(|| election).clone()
}

/// Whether this process may run leader-only background work. With no election installed
/// (single-node deployments, CLI tools, tests) the process is its own leader.
pub fn is_background_leader() -> bool {
    BACKGROUND_LEADER.get().map(|l| l.is_leader()).unwrap_or(true)
}

/// Whether a leader election has been installed in this process.
pub fn background_election() -> Option<Arc<LeaderElection>> {
    BACKGROUND_LEADER.get().cloned()
}
