//! Slim-build stub when the `wasm` Cargo feature is disabled (Wasmtime not linked).
//! Rebuild with `--features wasm` (the package default) to enable real Wasm execution.

use crate::RuntimeError;

pub const DEFAULT_WASM_MEMORY_LIMIT_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_WASM_STRING_IO_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_RESIDENT_WASM_MODULES: u64 = 1_024;
pub const MAX_RESIDENT_WASM_COMPONENTS: u64 = 512;
pub const DEFAULT_WASM_EPOCH_DEADLINE: u64 = 300;

/// Minimal value mirror so call sites compile without linking Wasmtime.
#[derive(Debug, Clone, Copy)]
pub enum Val {
    I32(i32),
    I64(i64),
    F32(u32),
    F64(u64),
    V128(u128),
    Funcref,
    ExternRef,
    AnyRef,
}

fn disabled(op: &str) -> RuntimeError {
    RuntimeError::Execution(format!(
        "Wasm engine is disabled in this build ({op}); rebuild with the `wasm` Cargo feature enabled"
    ))
}

pub struct WasmEngine;

impl WasmEngine {
    pub fn new() -> Result<Self, RuntimeError> {
        Ok(Self)
    }

    pub fn increment_epoch(&self) {}

    pub fn start_epoch_ticker(self: &std::sync::Arc<Self>, _interval: std::time::Duration) {}

    pub fn precompile_module(&self, _bytes_or_wat: &[u8]) -> Result<Vec<u8>, RuntimeError> {
        Err(disabled("precompile_module"))
    }

    pub fn precompile_component(&self, _bytes_or_wat: &[u8]) -> Result<Vec<u8>, RuntimeError> {
        Err(disabled("precompile_component"))
    }

    pub fn load_precompiled_module(
        &self,
        _name: &str,
        _bytes: &[u8],
        _memory_limit_mb: Option<u32>,
    ) -> Result<(), RuntimeError> {
        Err(disabled("load_precompiled_module"))
    }

    pub fn load_module(&self, _name: &str, _bytes_or_wat: &[u8]) -> Result<(), RuntimeError> {
        Err(disabled("load_module"))
    }

    pub fn load_module_with_limit(
        &self,
        _name: &str,
        _bytes_or_wat: &[u8],
        _memory_limit_mb: Option<u32>,
    ) -> Result<(), RuntimeError> {
        Err(disabled("load_module_with_limit"))
    }

    pub fn load_component(
        &self,
        _name: &str,
        _bytes_or_wat: &[u8],
        _memory_limit_mb: Option<u32>,
    ) -> Result<(), RuntimeError> {
        Err(disabled("load_component"))
    }

    pub fn has_module(&self, _name: &str) -> bool {
        false
    }

    pub fn has_component(&self, _name: &str) -> bool {
        false
    }

    pub fn list_modules(&self) -> Vec<String> {
        Vec::new()
    }

    pub fn list_components(&self) -> Vec<String> {
        Vec::new()
    }

    pub fn invalidate_module(&self, _name: &str) {}

    pub fn invalidate_component(&self, _name: &str) {}

    pub fn clear(&self) {}

    pub fn execute(
        &self,
        _name: &str,
        _func: &str,
        _params: &[Val],
    ) -> Result<Vec<Val>, RuntimeError> {
        Err(disabled("execute"))
    }

    pub fn execute_with_fuel(
        &self,
        _name: &str,
        _func: &str,
        _params: &[Val],
        _fuel: Option<u64>,
    ) -> Result<(Vec<Val>, u64), RuntimeError> {
        Err(disabled("execute_with_fuel"))
    }

    pub fn execute_json(
        &self,
        _name: &str,
        _func: &str,
        _params: &[serde_json::Value],
        _fuel: Option<u64>,
    ) -> Result<(Vec<serde_json::Value>, u64), RuntimeError> {
        Err(disabled("execute_json"))
    }

    pub fn execute_i32_op(
        &self,
        _name: &str,
        _func: &str,
        _a: i32,
        _b: i32,
    ) -> Result<i32, RuntimeError> {
        Err(disabled("execute_i32_op"))
    }

    pub fn execute_f64_op(
        &self,
        _name: &str,
        _func: &str,
        _a: f64,
        _b: f64,
    ) -> Result<f64, RuntimeError> {
        Err(disabled("execute_f64_op"))
    }

    pub fn execute_string_io(
        &self,
        _name: &str,
        _func: &str,
        _input: &str,
        _fuel: Option<u64>,
    ) -> Result<String, RuntimeError> {
        Err(disabled("execute_string_io"))
    }
}
