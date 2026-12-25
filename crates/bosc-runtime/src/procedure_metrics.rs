//! Hit-rate counters for the business-logic procedure router.
//!
//! Exposed via `bosc-server` Prometheus scrape as `bos_procedure_path_total{path=...}`.

use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcedurePath {
    Pushdown,
    AotHit,
    Wasm,
    QuickJs,
}

impl ProcedurePath {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pushdown => "pushdown",
            Self::AotHit => "aot_hit",
            Self::Wasm => "wasm",
            Self::QuickJs => "quickjs",
        }
    }
}

static PUSHDOWN: AtomicU64 = AtomicU64::new(0);
static AOT_HIT: AtomicU64 = AtomicU64::new(0);
static WASM: AtomicU64 = AtomicU64::new(0);
static QUICKJS: AtomicU64 = AtomicU64::new(0);

pub fn record(path: ProcedurePath) {
    match path {
        ProcedurePath::Pushdown => PUSHDOWN.fetch_add(1, Ordering::Relaxed),
        ProcedurePath::AotHit => AOT_HIT.fetch_add(1, Ordering::Relaxed),
        ProcedurePath::Wasm => WASM.fetch_add(1, Ordering::Relaxed),
        ProcedurePath::QuickJs => QUICKJS.fetch_add(1, Ordering::Relaxed),
    };
}

pub fn snapshot() -> [(ProcedurePath, u64); 4] {
    [
        (ProcedurePath::Pushdown, PUSHDOWN.load(Ordering::Relaxed)),
        (ProcedurePath::AotHit, AOT_HIT.load(Ordering::Relaxed)),
        (ProcedurePath::Wasm, WASM.load(Ordering::Relaxed)),
        (ProcedurePath::QuickJs, QUICKJS.load(Ordering::Relaxed)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_increments_matching_counter() {
        let before = snapshot();
        record(ProcedurePath::Pushdown);
        let after = snapshot();
        assert_eq!(
            after[0].1,
            before[0].1 + 1,
            "pushdown counter should increase by 1"
        );
    }
}
