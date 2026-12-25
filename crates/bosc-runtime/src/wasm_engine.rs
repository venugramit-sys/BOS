//! High-Performance WebAssembly Runtime Engine powered by Wasmtime (Cranelift AOT + Component Model).
//!
//! Replaces the legacy interpreted WASM runtime with native-speed Cranelift compilation,
//! AOT `.cwasm` precompilation/serialization, Component Model (`WIT` / WASI 0.2) support,
//! deterministic fuel metering, epoch interruption, and bounded `moka` module caching.

use moka::sync::Cache;
use wasmtime::component::{Component, Linker as ComponentLinker};
use wasmtime::{Config, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder};
pub use wasmtime::Val;

use crate::RuntimeError;

/// Default per-execution WASM linear memory ceiling (16 MiB) applied when a module does not override it.
pub const DEFAULT_WASM_MEMORY_LIMIT_BYTES: usize = 16 * 1024 * 1024;
/// Maximum input/output byte length permitted across `execute_string_io` linear-memory crossings (4 MiB).
pub const MAX_WASM_STRING_IO_BYTES: usize = 4 * 1024 * 1024;
/// Maximum cached compiled WebAssembly core modules kept resident in memory.
pub const MAX_RESIDENT_WASM_MODULES: u64 = 1_024;
/// Maximum cached compiled WebAssembly Component Model plugins kept resident in memory.
pub const MAX_RESIDENT_WASM_COMPONENTS: u64 = 512;
/// Default Wasmtime epoch deadline (at 100ms ticker interval = 30s preemption ceiling).
pub const DEFAULT_WASM_EPOCH_DEADLINE: u64 = 300;

#[derive(Clone)]
struct LoadedModule {
    module: Module,
    memory_limit_bytes: Option<usize>,
}

#[derive(Clone)]
struct LoadedComponent {
    #[allow(dead_code)]
    component: Component,
    memory_limit_bytes: Option<usize>,
}

pub struct WasmEngine {
    engine: Engine,
    linker: Linker<StoreLimits>,
    component_linker: ComponentLinker<StoreLimits>,
    modules: Cache<String, LoadedModule>,
    components: Cache<String, LoadedComponent>,
}

fn build_wasmtime_engine() -> Result<Engine, RuntimeError> {
    let mut config = Config::new();
    config.consume_fuel(true);
    config.epoch_interruption(true);
    config.wasm_component_model(true);
    Engine::new(&config).map_err(|e| {
        RuntimeError::Internal(format!("Failed to initialize Wasmtime Cranelift engine: {e}"))
    })
}

impl WasmEngine {
    pub fn new() -> Result<Self, RuntimeError> {
        let engine = build_wasmtime_engine()?;
        let linker = Linker::new(&engine);
        let component_linker = ComponentLinker::new(&engine);
        let modules = Cache::builder()
            .max_capacity(MAX_RESIDENT_WASM_MODULES)
            .build();
        let components = Cache::builder()
            .max_capacity(MAX_RESIDENT_WASM_COMPONENTS)
            .build();
        Ok(Self {
            engine,
            linker,
            component_linker,
            modules,
            components,
        })
    }

    /// Access the underlying Wasmtime Engine handle (e.g. for custom WIT linkers).
    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// Advance the global Wasmtime epoch counter by 1 tick to interrupt runaway executions.
    pub fn increment_epoch(&self) {
        self.engine.increment_epoch();
    }

    /// Start a lightweight background epoch ticker that automatically stops when the `Arc<WasmEngine>` is dropped.
    pub fn start_epoch_ticker(
        self: &std::sync::Arc<Self>,
        interval: std::time::Duration,
    ) -> tokio::task::JoinHandle<()> {
        let weak = std::sync::Arc::downgrade(self);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                ticker.tick().await;
                let Some(engine) = weak.upgrade() else {
                    break;
                };
                engine.increment_epoch();
            }
        })
    }

    /// AOT-compile a WASM binary or WAT text module into portable `.cwasm` machine code bytes.
    pub fn precompile_module(&self, bytes_or_wat: &[u8]) -> Result<Vec<u8>, RuntimeError> {
        self.engine.precompile_module(bytes_or_wat).map_err(|e| {
            RuntimeError::Internal(format!("Failed to precompile Wasm module: {e}"))
        })
    }

    /// AOT-compile a WASM Component Model binary or WAT into serialized `.cwasm` bytes.
    pub fn precompile_component(&self, bytes_or_wat: &[u8]) -> Result<Vec<u8>, RuntimeError> {
        self.engine.precompile_component(bytes_or_wat).map_err(|e| {
            RuntimeError::Internal(format!("Failed to precompile Wasm component: {e}"))
        })
    }

    /// Load an already-precompiled `.cwasm` core module directly via Wasmtime deserialization.
    ///
    /// # Safety contract
    /// Callers must pass `.cwasm` artifacts produced by a matching Wasmtime engine configuration
    /// (e.g. via [`WasmEngine::precompile_module`] or signed `.bospkg` build output).
    #[allow(unsafe_code)]
    pub fn load_precompiled_module(
        &self,
        name: &str,
        cwasm_bytes: &[u8],
        memory_limit_mb: Option<u32>,
    ) -> Result<(), RuntimeError> {
        // SAFETY: Caller supplies validated `.cwasm` bytes serialized for this engine configuration.
        let module = unsafe { Module::deserialize(&self.engine, cwasm_bytes) }.map_err(|e| {
            RuntimeError::Internal(format!(
                "Failed to load precompiled Wasm module '{}': {e}",
                name
            ))
        })?;
        let memory_limit_bytes = memory_limit_mb
            .filter(|mb| *mb > 0)
            .map(|mb| mb as usize * 1024 * 1024);
        self.modules.insert(
            name.trim().to_lowercase(),
            LoadedModule {
                module,
                memory_limit_bytes,
            },
        );
        Ok(())
    }

    /// Load and compile a WebAssembly binary (WASM) or WebAssembly Text format (WAT) module.
    pub fn load_module(&self, name: &str, bytes_or_wat: &[u8]) -> Result<(), RuntimeError> {
        self.load_module_with_limit(name, bytes_or_wat, None)
    }

    /// Load a module and cap its linear memory when the plugin declares `memory_limit_mb`.
    pub fn load_module_with_limit(
        &self,
        name: &str,
        bytes_or_wat: &[u8],
        memory_limit_mb: Option<u32>,
    ) -> Result<(), RuntimeError> {
        let module = Module::new(&self.engine, bytes_or_wat).map_err(|e| {
            RuntimeError::Internal(format!("Failed to compile Wasm module '{}': {e}", name))
        })?;
        let memory_limit_bytes = memory_limit_mb
            .filter(|mb| *mb > 0)
            .map(|mb| mb as usize * 1024 * 1024);
        self.modules.insert(
            name.trim().to_lowercase(),
            LoadedModule {
                module,
                memory_limit_bytes,
            },
        );
        Ok(())
    }

    /// Load and compile a WASI 0.2 / Component Model plugin component.
    pub fn load_component(
        &self,
        name: &str,
        bytes_or_wat: &[u8],
        memory_limit_mb: Option<u32>,
    ) -> Result<(), RuntimeError> {
        let component = Component::new(&self.engine, bytes_or_wat).map_err(|e| {
            RuntimeError::Internal(format!("Failed to compile Wasm component '{}': {e}", name))
        })?;
        let memory_limit_bytes = memory_limit_mb
            .filter(|mb| *mb > 0)
            .map(|mb| mb as usize * 1024 * 1024);
        self.components.insert(
            name.trim().to_lowercase(),
            LoadedComponent {
                component,
                memory_limit_bytes,
            },
        );
        Ok(())
    }

    /// Check if a core Wasm module is loaded.
    pub fn has_module(&self, name: &str) -> bool {
        self.modules.contains_key(&name.trim().to_lowercase())
    }

    /// Check if a Component Model plugin is loaded.
    pub fn has_component(&self, name: &str) -> bool {
        self.components.contains_key(&name.trim().to_lowercase())
    }

    /// Instantiate a registered Component Model plugin into a configured Store and Linker.
    pub fn instantiate_component(
        &self,
        name: &str,
        fuel_limit: Option<u64>,
    ) -> Result<(Store<StoreLimits>, wasmtime::component::Instance), RuntimeError> {
        let loaded = self
            .components
            .get(&name.trim().to_lowercase())
            .ok_or_else(|| RuntimeError::NotFound("WasmComponent".to_string(), name.to_string()))?;

        let mut store =
            self.configured_store(loaded.memory_limit_bytes, fuel_limit.unwrap_or(500_000))?;
        let instance = self
            .component_linker
            .instantiate(&mut store, &loaded.component)
            .map_err(|e| {
                RuntimeError::Internal(format!("Failed to instantiate Wasm component '{name}': {e}"))
            })?;
        Ok((store, instance))
    }

    /// List all loaded core Wasm modules.
    pub fn list_modules(&self) -> Vec<String> {
        self.modules
            .iter()
            .map(|(k, _)| (*k).clone())
            .collect()
    }

    /// List all loaded Wasm components.
    pub fn list_components(&self) -> Vec<String> {
        self.components
            .iter()
            .map(|(k, _)| (*k).clone())
            .collect()
    }

    /// Evict a compiled core Wasm module from the cache (e.g. on plugin update or uninstall).
    pub fn invalidate_module(&self, name: &str) {
        self.modules.invalidate(&name.trim().to_lowercase());
    }

    /// Evict a compiled Component Model plugin from the cache.
    pub fn invalidate_component(&self, name: &str) {
        self.components.invalidate(&name.trim().to_lowercase());
    }

    /// Clear all cached compiled Wasm modules and components.
    pub fn clear(&self) {
        self.modules.invalidate_all();
        self.components.invalidate_all();
    }

    /// Configure an isolated Store with memory caps, deterministic fuel, and epoch safety.
    fn configured_store(
        &self,
        memory_limit_bytes: Option<usize>,
        fuel_limit: u64,
    ) -> Result<Store<StoreLimits>, RuntimeError> {
        let cap = memory_limit_bytes.unwrap_or(DEFAULT_WASM_MEMORY_LIMIT_BYTES);
        let limits = StoreLimitsBuilder::new().memory_size(cap).build();
        let mut store = Store::new(&self.engine, limits);
        store.limiter(|limits: &mut StoreLimits| limits);
        store.set_fuel(fuel_limit).map_err(|e| {
            RuntimeError::Internal(format!("Failed to configure Wasm fuel: {e}"))
        })?;
        // Bound wall-clock execution via epoch ticker while keeping generous synchronous headroom.
        store.set_epoch_deadline(DEFAULT_WASM_EPOCH_DEADLINE);
        store.epoch_deadline_trap();
        Ok(store)
    }

    /// Execute an exported function by name with typed arguments and deterministic fuel metering.
    pub fn execute(
        &self,
        module_name: &str,
        func_name: &str,
        params: &[Val],
        fuel_limit: Option<u64>,
    ) -> Result<Vec<Val>, RuntimeError> {
        let (results, _fuel_used) =
            self.execute_with_fuel(module_name, func_name, params, fuel_limit)?;
        Ok(results)
    }

    /// Execute an exported function and return both its result values and actual Wasmtime fuel consumed.
    pub fn execute_with_fuel(
        &self,
        module_name: &str,
        func_name: &str,
        params: &[Val],
        fuel_limit: Option<u64>,
    ) -> Result<(Vec<Val>, u64), RuntimeError> {
        let loaded = self
            .modules
            .get(&module_name.trim().to_lowercase())
            .ok_or_else(|| {
                RuntimeError::NotFound("WasmModule".to_string(), module_name.to_string())
            })?;

        let limit = fuel_limit.unwrap_or(100_000);
        let mut store = self.configured_store(loaded.memory_limit_bytes, limit)?;

        let instance = self
            .linker
            .instantiate(&mut store, &loaded.module)
            .map_err(|e| {
                RuntimeError::Internal(format!("Failed to instantiate Wasm module: {e}"))
            })?;

        let func = instance.get_func(&mut store, func_name).ok_or_else(|| {
            RuntimeError::NotFound(
                format!("Exported function '{}'", func_name),
                module_name.to_string(),
            )
        })?;

        let result_len = func.ty(&store).results().len();
        let mut results = vec![Val::I32(0); result_len];
        func.call(&mut store, params, &mut results).map_err(|e| {
            RuntimeError::Internal(format!(
                "Wasm execution error in '{}.{}': {e}",
                module_name, func_name
            ))
        })?;

        let remaining = store.get_fuel().unwrap_or(0);
        let fuel_used = limit.saturating_sub(remaining);
        Ok((results, fuel_used))
    }

    /// Execute an exported function using JSON arguments, coercing each argument to the export's
    /// declared Wasmtime parameter type (`i32`, `i64`, `f32`, `f64`), and returning JSON values + fuel used.
    pub fn execute_json(
        &self,
        module_name: &str,
        func_name: &str,
        params: &[serde_json::Value],
        fuel_limit: Option<u64>,
    ) -> Result<(Vec<serde_json::Value>, u64), RuntimeError> {
        let loaded = self
            .modules
            .get(&module_name.trim().to_lowercase())
            .ok_or_else(|| {
                RuntimeError::NotFound("WasmModule".to_string(), module_name.to_string())
            })?;

        let limit = fuel_limit.unwrap_or(100_000);
        let mut store = self.configured_store(loaded.memory_limit_bytes, limit)?;

        let instance = self
            .linker
            .instantiate(&mut store, &loaded.module)
            .map_err(|e| {
                RuntimeError::Internal(format!("Failed to instantiate Wasm module: {e}"))
            })?;

        let func = instance.get_func(&mut store, func_name).ok_or_else(|| {
            RuntimeError::NotFound(
                format!("Exported function '{}'", func_name),
                module_name.to_string(),
            )
        })?;

        let func_ty = func.ty(&store);
        let coerced_params: Vec<Val> = func_ty
            .params()
            .enumerate()
            .map(|(idx, param_ty)| {
                let v = params.get(idx);
                match param_ty {
                    wasmtime::ValType::I32 => {
                        let n = v
                            .and_then(|val| {
                                val.as_i64()
                                    .or_else(|| val.as_bool().map(i64::from))
                                    .or_else(|| val.as_f64().map(|f| f as i64))
                            })
                            .unwrap_or(0);
                        Val::I32(n as i32)
                    }
                    wasmtime::ValType::I64 => {
                        let n = v
                            .and_then(|val| {
                                val.as_i64()
                                    .or_else(|| val.as_bool().map(i64::from))
                                    .or_else(|| val.as_f64().map(|f| f as i64))
                            })
                            .unwrap_or(0);
                        Val::I64(n)
                    }
                    wasmtime::ValType::F32 => {
                        let f = v
                            .and_then(|val| val.as_f64().or_else(|| val.as_i64().map(|i| i as f64)))
                            .unwrap_or(0.0);
                        Val::F32((f as f32).to_bits())
                    }
                    wasmtime::ValType::F64 => {
                        let f = v
                            .and_then(|val| val.as_f64().or_else(|| val.as_i64().map(|i| i as f64)))
                            .unwrap_or(0.0);
                        Val::F64(f.to_bits())
                    }
                    _ => Val::I32(0),
                }
            })
            .collect();

        let result_len = func_ty.results().len();
        let mut results = vec![Val::I32(0); result_len];
        func.call(&mut store, &coerced_params, &mut results)
            .map_err(|e| {
                RuntimeError::Internal(format!(
                    "Wasm execution error in '{}.{}': {e}",
                    module_name, func_name
                ))
            })?;

        let remaining = store.get_fuel().unwrap_or(0);
        let fuel_used = limit.saturating_sub(remaining);
        let json_results = results
            .into_iter()
            .map(|val| match val {
                Val::I32(n) => serde_json::json!(n),
                Val::I64(n) => serde_json::json!(n),
                Val::F32(bits) => serde_json::json!(f32::from_bits(bits)),
                Val::F64(bits) => serde_json::json!(f64::from_bits(bits)),
                _ => serde_json::Value::Null,
            })
            .collect();
        Ok((json_results, fuel_used))
    }

    /// Execute a Wasm function accepting two integer arguments (e.g. tax, discount, arithmetic).
    pub fn execute_i32_op(
        &self,
        module_name: &str,
        func_name: &str,
        a: i32,
        b: i32,
    ) -> Result<i32, RuntimeError> {
        let results = self.execute(
            module_name,
            func_name,
            &[Val::I32(a), Val::I32(b)],
            Some(50_000),
        )?;
        if let Some(Val::I32(res)) = results.first() {
            Ok(*res)
        } else {
            Err(RuntimeError::Internal(format!(
                "Expected i32 return from '{}.{}'",
                module_name, func_name
            )))
        }
    }

    /// Execute a Wasm function accepting two 64-bit float arguments (e.g. compound interest, pricing matrix).
    pub fn execute_f64_op(
        &self,
        module_name: &str,
        func_name: &str,
        a: f64,
        b: f64,
    ) -> Result<f64, RuntimeError> {
        let results = self.execute(
            module_name,
            func_name,
            &[Val::F64(a.to_bits()), Val::F64(b.to_bits())],
            Some(50_000),
        )?;
        if let Some(Val::F64(res_bits)) = results.first() {
            Ok(f64::from_bits(*res_bits))
        } else {
            Err(RuntimeError::Internal(format!(
                "Expected f64 return from '{}.{}'",
                module_name, func_name
            )))
        }
    }

    /// Execute a Wasm function passing an input string buffer and reading the returned string from linear memory.
    pub fn execute_string_io(
        &self,
        module_name: &str,
        func_name: &str,
        input: &str,
        fuel_limit: Option<u64>,
    ) -> Result<String, RuntimeError> {
        let loaded = self
            .modules
            .get(&module_name.trim().to_lowercase())
            .ok_or_else(|| {
                RuntimeError::NotFound("WasmModule".to_string(), module_name.to_string())
            })?;

        let input_bytes = input.as_bytes();
        if input_bytes.len() > MAX_WASM_STRING_IO_BYTES {
            return Err(RuntimeError::Internal(format!(
                "Wasm string input ({} bytes) exceeds {} byte limit",
                input_bytes.len(),
                MAX_WASM_STRING_IO_BYTES
            )));
        }

        let mut store = self.configured_store(
            loaded.memory_limit_bytes,
            fuel_limit.unwrap_or(200_000),
        )?;

        let instance = self
            .linker
            .instantiate(&mut store, &loaded.module)
            .map_err(|e| {
                RuntimeError::Internal(format!("Failed to instantiate Wasm module: {e}"))
            })?;

        let memory = instance
            .get_memory(&mut store, "memory")
            .ok_or_else(|| RuntimeError::Internal("Wasm module must export 'memory'".to_string()))?;

        // Prefer guest `allocate(len) -> ptr` when exported so static data at offset 0 is preserved.
        let in_ptr: usize = if let Some(alloc_func) = instance.get_func(&mut store, "allocate") {
            let alloc_len = alloc_func.ty(&store).results().len();
            let mut alloc_res = vec![Val::I32(0); alloc_len];
            alloc_func
                .call(
                    &mut store,
                    &[Val::I32(input_bytes.len() as i32)],
                    &mut alloc_res,
                )
                .map_err(|e| RuntimeError::Internal(format!("Wasm 'allocate' failed: {e}")))?;
            match alloc_res.first() {
                Some(Val::I32(ptr)) if *ptr >= 0 => *ptr as usize,
                _ => {
                    return Err(RuntimeError::Internal(
                        "Wasm 'allocate' returned invalid pointer".to_string(),
                    ))
                }
            }
        } else {
            0
        };

        let mem_size = memory.data_size(&store);
        if in_ptr
            .checked_add(input_bytes.len())
            .is_none_or(|end| end > mem_size)
        {
            return Err(RuntimeError::Internal(format!(
                "Wasm input buffer out of linear memory bounds ({} + {} > {})",
                in_ptr,
                input_bytes.len(),
                mem_size
            )));
        }

        memory.write(&mut store, in_ptr, input_bytes).map_err(|e| {
            RuntimeError::Internal(format!("Failed to write Wasm memory: {e}"))
        })?;

        let func = instance.get_func(&mut store, func_name).ok_or_else(|| {
            RuntimeError::NotFound(
                format!("Exported function '{}'", func_name),
                module_name.to_string(),
            )
        })?;

        let res_len = func.ty(&store).results().len();
        let mut results = vec![Val::I32(0); res_len];
        func.call(
            &mut store,
            &[Val::I32(in_ptr as i32), Val::I32(input_bytes.len() as i32)],
            &mut results,
        )
        .map_err(|e| {
            RuntimeError::Internal(format!(
                "Wasm execution error in '{}.{}': {e}",
                module_name, func_name
            ))
        })?;

        // Output length is returned by the export; validate before allocating host Vec<u8>
        let out_len_i32 = match results.first() {
            Some(Val::I32(len)) => *len,
            _ => 0,
        };
        if out_len_i32 < 0 {
            return Err(RuntimeError::Internal(format!(
                "Wasm module '{}.{}' returned negative output length {}",
                module_name, func_name, out_len_i32
            )));
        }
        let out_len = out_len_i32 as usize;
        if out_len == 0 {
            return Ok(String::new());
        }
        if out_len > MAX_WASM_STRING_IO_BYTES {
            return Err(RuntimeError::Internal(format!(
                "Wasm output length {} exceeds maximum allowed {} bytes",
                out_len, MAX_WASM_STRING_IO_BYTES
            )));
        }
        let current_mem_size = memory.data_size(&store);
        if in_ptr
            .checked_add(out_len)
            .is_none_or(|end| end > current_mem_size)
        {
            return Err(RuntimeError::Internal(format!(
                "Wasm output length {} at offset {} exceeds linear memory size {}",
                out_len, in_ptr, current_mem_size
            )));
        }

        let mut out_buf = vec![0u8; out_len];
        memory.read(&store, in_ptr, &mut out_buf).map_err(|e| {
            RuntimeError::Internal(format!("Failed to read Wasm memory: {e}"))
        })?;

        String::from_utf8(out_buf)
            .map_err(|e| RuntimeError::Internal(format!("Invalid UTF-8 from Wasm: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wasm_wat_compilation_and_execution() {
        let engine = WasmEngine::new().expect("Failed to create WasmEngine");

        // WebAssembly Text representation of enterprise tax calculation module
        let wat_source = r#"
            (module
                (func (export "calculate_tax") (param f64 f64) (result f64)
                    local.get 0
                    local.get 1
                    f64.mul
                )
                (func (export "add_ints") (param i32 i32) (result i32)
                    local.get 0
                    local.get 1
                    i32.add
                )
            )
        "#;

        engine
            .load_module("tax_engine", wat_source.as_bytes())
            .expect("Compile WAT");

        assert!(engine.has_module("tax_engine"));

        // Test integer op: 150 + 250 = 400
        let sum = engine
            .execute_i32_op("tax_engine", "add_ints", 150, 250)
            .expect("Add");
        assert_eq!(sum, 400);

        // Test float op: 1500.0 * 0.18 (18% tax) = 270.0
        let tax = engine
            .execute_f64_op("tax_engine", "calculate_tax", 1500.0, 0.18)
            .expect("Tax");
        assert!((tax - 270.0).abs() < 1e-6);
    }

    #[test]
    fn test_wasmtime_aot_precompile_and_component_model() {
        let engine = WasmEngine::new().expect("WasmEngine");

        // 1. AOT precompile core WAT -> `.cwasm` -> zero-JIT deserialize & execute
        let wat_source = br#"
            (module
                (func (export "discount") (param f64 f64) (result f64)
                    local.get 0
                    local.get 1
                    f64.mul
                )
            )
        "#;
        let cwasm = engine.precompile_module(wat_source).expect("precompile_module");
        assert!(!cwasm.is_empty());

        engine
            .load_precompiled_module("aot_discount", &cwasm, Some(4))
            .expect("load_precompiled_module");
        let discounted = engine
            .execute_f64_op("aot_discount", "discount", 2000.0, 0.15)
            .expect("execute precompiled AOT");
        assert!((discounted - 300.0).abs() < 1e-6);

        // 2. Component Model WAT validation & instantiation
        let component_wat = br#"
            (component
                (core module $m
                    (func (export "ping") (result i32) i32.const 42)
                )
                (core instance $i (instantiate $m))
            )
        "#;
        engine
            .load_component("erp_plugin_v2", component_wat, Some(8))
            .expect("load Wasm Component Model binary");
        assert!(engine.has_component("erp_plugin_v2"));
        let (_store, _inst) = engine
            .instantiate_component("erp_plugin_v2", Some(50_000))
            .expect("instantiate Wasm Component");
    }

    #[test]
    fn test_wasm_fuel_metering_prevents_infinite_loop() {
        let engine = WasmEngine::new().expect("Failed to create WasmEngine");

        // Module with an infinite loop
        let wat_source = r#"
            (module
                (func (export "infinite_loop") (result i32)
                    (loop $l
                        br $l
                    )
                    i32.const 0
                )
            )
        "#;

        engine
            .load_module("loop_module", wat_source.as_bytes())
            .expect("Compile loop");

        // Execution must fail cleanly with fuel exhaustion, avoiding freezing the thread!
        let res = engine.execute("loop_module", "infinite_loop", &[], Some(10_000));
        assert!(res.is_err(), "Expected fuel exhaustion failure");
    }

    #[test]
    fn test_wasm_string_io_roundtrip() {
        let engine = WasmEngine::new().expect("Failed to create WasmEngine");

        let wat_source = r#"
            (module
                (memory (export "memory") 1)
                (func (export "echo") (param i32 i32) (result i32)
                    local.get 1
                )
            )
        "#;

        engine
            .load_module("echo_module", wat_source.as_bytes())
            .expect("Compile echo");

        let echo_res = engine
            .execute_string_io("echo_module", "echo", "BOS_ENTERPRISE_PAYLOAD", Some(50_000))
            .expect("Echo string execution");
        assert_eq!(echo_res, "BOS_ENTERPRISE_PAYLOAD");
    }

    #[test]
    fn test_wasm_string_io_rejects_excessive_output_length() {
        let engine = WasmEngine::new().expect("Failed to create WasmEngine");

        // Returns i32::MAX as output length while only exporting 1 page (64 KiB)
        let wat_huge_len = r#"
            (module
                (memory (export "memory") 1)
                (func (export "bad") (param i32 i32) (result i32)
                    i32.const 2147483647
                )
            )
        "#;
        engine
            .load_module("huge_len", wat_huge_len.as_bytes())
            .expect("Compile huge_len");

        let err = engine
            .execute_string_io("huge_len", "bad", "ping", Some(50_000))
            .expect_err("Excessive output length must be rejected before allocation");
        let msg = format!("{:?}", err);
        assert!(msg.contains("exceeds"), "unexpected error: {}", msg);

        // Uses guest allocate() export at non-zero offset (1024)
        let wat_alloc = r#"
            (module
                (memory (export "memory") 1)
                (func (export "allocate") (param i32) (result i32)
                    i32.const 1024
                )
                (func (export "echo_alloc") (param i32 i32) (result i32)
                    local.get 1
                )
            )
        "#;
        engine
            .load_module("alloc_mod", wat_alloc.as_bytes())
            .expect("Compile alloc_mod");
        let alloc_res = engine
            .execute_string_io("alloc_mod", "echo_alloc", "ALLOC_OK", Some(50_000))
            .expect("Allocate offset roundtrip");
        assert_eq!(alloc_res, "ALLOC_OK");
    }

    #[test]
    fn test_wasm_default_memory_limit_enforced() {
        let engine = WasmEngine::new().expect("Failed to create WasmEngine");
        // Attempt to grow by 1024 pages (64 MiB), well past 16 MiB default cap
        let wat_grow = r#"
            (module
                (memory (export "memory") 1)
                (func (export "grow_too_much") (result i32)
                    i32.const 1024
                    memory.grow
                )
            )
        "#;
        engine
            .load_module("grow_mod", wat_grow.as_bytes())
            .expect("Compile grow_mod");
        let res = engine
            .execute("grow_mod", "grow_too_much", &[], Some(50_000))
            .expect("memory.grow returns -1 on limiter denial");
        assert_eq!(res[0].i32(), Some(-1));
    }

    #[test]
    fn test_wasm_epoch_preemption_traps_infinite_loop() {
        let engine = std::sync::Arc::new(WasmEngine::new().expect("Failed to create WasmEngine"));
        let wat_loop = r#"
            (module
                (func (export "spin") (result i32)
                    (loop $l
                        br $l
                    )
                    i32.const 0
                )
            )
        "#;
        engine
            .load_module("epoch_loop", wat_loop.as_bytes())
            .expect("Compile loop");

        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done_clone = std::sync::Arc::clone(&done);
        let ticker_engine = std::sync::Arc::clone(&engine);
        let handle = std::thread::spawn(move || {
            while !done_clone.load(std::sync::atomic::Ordering::Relaxed) {
                ticker_engine.increment_epoch();
                std::thread::yield_now();
            }
        });

        let res = engine.execute("epoch_loop", "spin", &[], Some(10_000_000_000));
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = handle.join();
        assert!(res.is_err(), "Epoch preemption must interrupt runaway WASM loop");
    }

    #[test]
    fn test_wasm_fuel_accounting_and_json_i64_and_invalidation() {
        let engine = WasmEngine::new().expect("Failed to create WasmEngine");
        let wat = r#"
            (module
                (func (export "add64") (param i64 i64) (result i64)
                    local.get 0
                    local.get 1
                    i64.add
                )
            )
        "#;
        engine
            .load_module("i64_math", wat.as_bytes())
            .expect("Compile i64_math");
        assert!(engine.has_module("i64_math"));

        let big_a: i64 = 5_000_000_000;
        let big_b: i64 = 7_000_000_000;
        let (results, fuel_used) = engine
            .execute_json(
                "i64_math",
                "add64",
                &[serde_json::json!(big_a), serde_json::json!(big_b)],
                Some(50_000),
            )
            .expect("execute_json add64");
        assert_eq!(results, vec![serde_json::json!(12_000_000_000_i64)]);
        assert!(fuel_used > 0, "Expected non-zero fuel_used, got {fuel_used}");

        engine.invalidate_module("i64_math");
        assert!(!engine.has_module("i64_math"));
    }
}
