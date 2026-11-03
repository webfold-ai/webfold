//! The wasmtime engine: hardened configuration, the epoch ticker, and a content-addressed module
//! cache.
//!
//! **Configuration decisions** (each is pinned by a test or named as documented-only):
//! * `consume_fuel` and `epoch_interruption`: the two budgets. Fuel is deterministic; the epoch
//!   deadline is wall-clock and bounds time spent in host calls too.
//! * No threads and therefore no shared memory: wasmtime's `threads` feature is not compiled in
//!   (a guest cannot even request a shared memory). `memory64` and the component model are off: the
//!   exec ABI is WASI preview 1 command modules.
//! * `cranelift_nan_canonicalization` and `relaxed_simd_deterministic`: a guest cannot observe NaN
//!   payloads or relaxed-SIMD host differences, so results are reproducible across hosts.
//! * Cranelift at `OptLevel::Speed`. The Winch baseline compiler is not compiled in.
//! * The pooling allocator with a fixed number of slots: instantiation reuses memory slots, which
//!   is what keeps per-call instantiation cheap.
//!
//! The ticker thread increments the epoch every [`TICK`] for the life of the engine.

use computer_exec::ExecError;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use wasmtime::{
    Config, Engine, InstanceAllocationStrategy, Module, OptLevel, PoolingAllocationConfig,
};

/// Wall-clock resolution of the deadline: the epoch advances once per tick.
pub const TICK: Duration = Duration::from_millis(10);

/// Engine-wide limits and calibration.
#[derive(Clone, Debug)]
pub struct EngineConfig {
    /// Largest linear memory any instance may hold, in bytes (a profile may ask for less).
    pub max_memory_bytes: usize,
    /// Wasm stack per call, in bytes.
    pub max_stack_bytes: usize,
    /// Instance slots in the pooling allocator (concurrent execs; more are `busy`).
    pub max_instances: u32,
    /// Fuel per CPU-second. A calibration constant: fuel is an instruction count, so this is only
    /// a conversion. The default is an estimate, not a measurement, see `docs/desktop/computers/wasm.md`.
    pub fuel_per_cpu_second: u64,
    /// Largest module accepted, in bytes (checked before compilation).
    pub max_module_bytes: usize,
    /// Compiled modules kept in memory.
    pub cache_capacity: usize,
    /// Directory holding `<sha256-hex>.wasm` artifacts (populated by the deployment, for example by
    /// `hosting-runtime`). `None`: only modules put in memory are available.
    pub artifact_dir: Option<PathBuf>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            max_memory_bytes: 256 << 20,
            max_stack_bytes: 512 << 10,
            max_instances: 256,
            fuel_per_cpu_second: 1_000_000_000,
            max_module_bytes: 16 << 20,
            cache_capacity: 64,
            artifact_dir: None,
        }
    }
}

#[derive(Default)]
struct Cache {
    map: HashMap<String, Module>,
    order: VecDeque<String>,
}

/// A configured engine plus its module cache.
pub struct WasmEngine {
    engine: Engine,
    cfg: EngineConfig,
    cache: Mutex<Cache>,
    compiles: AtomicU64,
    stop: Arc<AtomicBool>,
}

impl Drop for WasmEngine {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl WasmEngine {
    /// Builds the engine and starts its epoch ticker.
    pub fn new(cfg: EngineConfig) -> Result<Self, ExecError> {
        let mut pool = PoolingAllocationConfig::default();
        let n = cfg.max_instances.max(1);
        pool.total_core_instances(n)
            .total_memories(n)
            .total_tables(n)
            .max_memories_per_module(1)
            .max_tables_per_module(1)
            .max_memory_size(cfg.max_memory_bytes)
            .table_elements(10_000);
        let mut c = Config::new();
        c.consume_fuel(true)
            .epoch_interruption(true)
            .max_wasm_stack(cfg.max_stack_bytes)
            .wasm_memory64(false)
            .wasm_component_model(false)
            .cranelift_nan_canonicalization(true)
            .relaxed_simd_deterministic(true)
            .cranelift_opt_level(OptLevel::Speed)
            .debug_info(false)
            .allocation_strategy(InstanceAllocationStrategy::Pooling(pool));
        let engine = Engine::new(&c).map_err(|e| ExecError::Internal(format!("engine: {e}")))?;
        let stop = Arc::new(AtomicBool::new(false));
        let ticker = engine.clone();
        let flag = stop.clone();
        std::thread::Builder::new()
            .name("wasm-epoch".into())
            .spawn(move || {
                while !flag.load(Ordering::SeqCst) {
                    std::thread::sleep(TICK);
                    ticker.increment_epoch();
                }
            })
            .map_err(|e| ExecError::Internal(format!("epoch ticker: {e}")))?;
        Ok(Self {
            engine,
            cfg,
            cache: Mutex::new(Cache::default()),
            compiles: AtomicU64::new(0),
            stop,
        })
    }

    /// The wasmtime engine.
    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// The configuration.
    pub fn config(&self) -> &EngineConfig {
        &self.cfg
    }

    /// Number of cold compilations performed (cache misses).
    pub fn compiles(&self) -> u64 {
        self.compiles.load(Ordering::Relaxed)
    }

    /// Compiles `bytes` (size-checked first), stores the module under its digest and returns the
    /// digest as `sha256:<hex>`. Compiling the same bytes twice is a cache hit.
    pub fn put(&self, bytes: &[u8]) -> Result<String, ExecError> {
        if bytes.len() > self.cfg.max_module_bytes {
            return Err(ExecError::Artifact(format!(
                "module is larger than {} bytes",
                self.cfg.max_module_bytes
            )));
        }
        let digest = digest_of(bytes);
        if self.cached(&digest).is_some() {
            return Ok(format!("sha256:{digest}"));
        }
        let module = self.compile(bytes)?;
        self.insert(digest.clone(), module);
        Ok(format!("sha256:{digest}"))
    }

    /// The module for a `sha256:<hex>` reference: from memory, else from the artifact directory.
    /// A file whose bytes do not hash to its name is refused before compilation.
    pub fn get(&self, reference: &str) -> Result<Module, ExecError> {
        let digest = parse_ref(reference)?;
        if let Some(m) = self.cached(&digest) {
            return Ok(m);
        }
        let dir = self
            .cfg
            .artifact_dir
            .as_ref()
            .ok_or_else(|| ExecError::Artifact("unknown module".into()))?;
        let path = dir.join(format!("{digest}.wasm"));
        let meta =
            std::fs::metadata(&path).map_err(|_| ExecError::Artifact("unknown module".into()))?;
        if meta.len() > self.cfg.max_module_bytes as u64 {
            return Err(ExecError::Artifact("module is too large".into()));
        }
        let bytes =
            std::fs::read(&path).map_err(|_| ExecError::Artifact("unreadable module".into()))?;
        if digest_of(&bytes) != digest {
            return Err(ExecError::Artifact(
                "module bytes do not match their digest".into(),
            ));
        }
        let module = self.compile(&bytes)?;
        self.insert(digest, module.clone());
        Ok(module)
    }

    fn compile(&self, bytes: &[u8]) -> Result<Module, ExecError> {
        self.compiles.fetch_add(1, Ordering::Relaxed);
        Module::new(&self.engine, bytes)
            .map_err(|e| ExecError::Artifact(format!("does not compile: {e}")))
    }

    fn cached(&self, digest: &str) -> Option<Module> {
        self.cache
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .map
            .get(digest)
            .cloned()
    }

    fn insert(&self, digest: String, module: Module) {
        let mut c = self.cache.lock().unwrap_or_else(|p| p.into_inner());
        if c.map.insert(digest.clone(), module).is_none() {
            c.order.push_back(digest);
        }
        while c.order.len() > self.cfg.cache_capacity.max(1) {
            if let Some(old) = c.order.pop_front() {
                c.map.remove(&old);
            }
        }
    }
}

/// Lower-case SHA-256 hex of `bytes`.
pub fn digest_of(bytes: &[u8]) -> String {
    let d: [u8; 32] = Sha256::digest(bytes).into();
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// Parses `sha256:<64 lower-case hex>` into the bare hex.
pub fn parse_ref(reference: &str) -> Result<String, ExecError> {
    let hex = reference
        .strip_prefix("sha256:")
        .filter(|h| h.len() == 64 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        .ok_or_else(|| ExecError::Artifact("program must be sha256:<64 lower-case hex>".into()))?;
    Ok(hex.to_string())
}
