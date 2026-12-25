//! Read-replica freshness gate.
//!
//! `read_pool_fast` may only hand out the replica when its replay lag is known to be within
//! `replica_max_lag_ms`. The lag is probed in the background and cached for
//! [`PROBE_INTERVAL`]; until the first probe succeeds, or when the probe fails, reads go to
//! the primary.

use dashmap::DashMap;
use sqlx::PgPool;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// How long a lag measurement is trusted before a new probe is started.
pub const PROBE_INTERVAL: Duration = Duration::from_secs(1);
/// Default maximum replay lag when neither node config nor `BOS_REPLICA_MAX_LAG_MS` is set.
pub const DEFAULT_MAX_LAG_MS: u64 = 1_000;
const PROBE_TIMEOUT: Duration = Duration::from_millis(500);
const UNSET: u64 = u64::MAX;

static MAX_LAG_MS: AtomicU64 = AtomicU64::new(UNSET);
static STATE: LazyLock<DashMap<String, Probe>> = LazyLock::new(DashMap::new);

#[derive(Clone, Copy)]
struct Probe {
    /// Last measured lag in milliseconds; `None` when the probe failed or replay is unknown.
    lag_ms: Option<u64>,
    measured_at: Option<Instant>,
    in_flight: bool,
}

/// Configure the maximum tolerated replay lag (from `[database] replica_max_lag_ms`).
pub fn set_max_lag_ms(ms: u64) {
    MAX_LAG_MS.store(ms, Ordering::Relaxed);
}

pub fn max_lag_ms() -> u64 {
    let configured = MAX_LAG_MS.load(Ordering::Relaxed);
    if configured != UNSET {
        return configured;
    }
    std::env::var("BOS_REPLICA_MAX_LAG_MS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_MAX_LAG_MS)
}

/// Last measured replay lag for `replica`, if a probe has succeeded.
pub fn last_lag_ms(replica: &PgPool) -> Option<u64> {
    STATE.get(&crate::kernel_migrations::database_key(replica)).and_then(|p| p.lag_ms)
}

/// True when the replica is known to be within the lag budget. Never blocks: stale
/// measurements trigger a background probe and the caller falls back to the primary until
/// a fresh measurement says otherwise.
pub fn replica_is_fresh(replica: &PgPool) -> bool {
    let key = crate::kernel_migrations::database_key(replica);
    let now = Instant::now();
    let (fresh, start_probe) = {
        let mut entry = STATE.entry(key.clone()).or_insert(Probe {
            lag_ms: None,
            measured_at: None,
            in_flight: false,
        });
        let expired = entry
            .measured_at
            .is_none_or(|at| now.duration_since(at) > PROBE_INTERVAL);
        let start = expired && !entry.in_flight;
        if start {
            entry.in_flight = true;
        }
        let fresh = !expired && entry.lag_ms.is_some_and(|lag| lag <= max_lag_ms());
        (fresh, start)
    };
    if start_probe {
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                let pool = replica.clone();
                handle.spawn(async move {
                    let lag = measure_lag_ms(&pool).await;
                    store(&key, lag);
                });
            }
            Err(_) => store(&key, None),
        }
    }
    fresh
}

/// Measure the replica's replay lag now and update the cache.
pub async fn refresh(replica: &PgPool) -> Option<u64> {
    let lag = measure_lag_ms(replica).await;
    store(&crate::kernel_migrations::database_key(replica), lag);
    lag
}

fn store(key: &str, lag_ms: Option<u64>) {
    STATE.insert(
        key.to_string(),
        Probe {
            lag_ms,
            measured_at: Some(Instant::now()),
            in_flight: false,
        },
    );
}

async fn measure_lag_ms(replica: &PgPool) -> Option<u64> {
    // A replica whose received WAL is fully replayed is current even when the primary has
    // been idle (pg_last_xact_replay_timestamp then grows without real lag). A missing
    // replay timestamp means nothing has been replayed yet and is treated as unknown.
    let query = sqlx::query_scalar::<_, Option<f64>>(
        "SELECT CASE \
             WHEN NOT pg_is_in_recovery() THEN 0::float8 \
             WHEN pg_last_wal_receive_lsn() IS NOT NULL \
                  AND pg_last_wal_receive_lsn() = pg_last_wal_replay_lsn() THEN 0::float8 \
             ELSE EXTRACT(EPOCH FROM (clock_timestamp() - pg_last_xact_replay_timestamp()))::float8 * 1000 \
         END",
    )
    .fetch_one(replica);
    match tokio::time::timeout(PROBE_TIMEOUT, query).await {
        Ok(Ok(Some(ms))) if ms.is_finite() => Some(ms.max(0.0).round() as u64),
        Ok(Ok(_)) => None,
        Ok(Err(err)) => {
            tracing::warn!(target: "bos::replica", "Replica lag probe failed: {err}");
            None
        }
        Err(_) => {
            tracing::warn!(target: "bos::replica", "Replica lag probe timed out");
            None
        }
    }
}
