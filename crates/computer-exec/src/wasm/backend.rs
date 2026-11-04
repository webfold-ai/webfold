//! [`WasmBackend`]: the `computer-exec` tier. Refusals happen in `start` and emit nothing; an
//! accepted exec emits `started` and then exactly one terminal event from its own thread.

use crate::wasm::egress::Egress;
use crate::wasm::engine::{parse_ref, WasmEngine};
use crate::wasm::host::check_imports;
use crate::wasm::run::{reason_code, run, Outcome, RunSpec, TrapKind};
use crate::{
    check_against_caps, CancelReason, EventLog, ExecBackend, ExecCaps, ExecContext, ExecError,
    ExecHandle, ExecLimits, ExecRequest,
};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// CPU seconds when a request names none.
pub const DEFAULT_CPU_SECONDS: u32 = 10;
/// Memory when a request names none, in MiB.
pub const DEFAULT_MEMORY_MIB: u32 = 64;
/// Largest CPU limit a request may ask for, in seconds.
const CPU_CEILING_SECONDS: u32 = 60;
/// Wall-clock limit when a request names none.
const DEFAULT_TIMEOUT_MS: u64 = 30_000;

/// What the guest may see of the host filesystem, beyond nothing.
#[derive(Clone, Debug)]
pub enum Preopen {
    /// A fresh directory per exec under `root`, mounted read-write at `/scratch`, removed after.
    /// Its size is **not** capped: a size quota is documented-only here.
    Scratch {
        /// Parent of the per-exec directories.
        root: PathBuf,
    },
    /// A host directory mounted read-only at `/data`.
    ReadOnly {
        /// The host directory.
        host: PathBuf,
    },
}

/// A named capability profile. The request picks it by name; it can never widen it.
#[derive(Clone)]
pub struct Profile {
    /// The name a request uses.
    pub name: String,
    /// At most one preopen.
    pub preopen: Option<Preopen>,
    /// HTTP egress, when granted.
    pub egress: Option<Arc<Egress>>,
    /// Memory when a request names none, in MiB.
    pub default_memory_mib: u32,
    /// Largest memory a request may ask for, in MiB.
    pub max_memory_mib: u32,
}

impl Profile {
    /// The profile with no capability at all.
    pub fn none(name: &str) -> Self {
        Self {
            name: name.to_string(),
            preopen: None,
            egress: None,
            default_memory_mib: DEFAULT_MEMORY_MIB,
            max_memory_mib: DEFAULT_MEMORY_MIB,
        }
    }
}

/// The WASM tier.
pub struct WasmBackend {
    engine: Arc<WasmEngine>,
    profiles: BTreeMap<String, Profile>,
}

impl WasmBackend {
    /// A backend over `engine` with `profiles`. A profile named `default` with no capability is
    /// added when none is given.
    pub fn new(engine: Arc<WasmEngine>, profiles: Vec<Profile>) -> Self {
        let mut map: BTreeMap<String, Profile> =
            profiles.into_iter().map(|p| (p.name.clone(), p)).collect();
        map.entry("default".into())
            .or_insert_with(|| Profile::none("default"));
        Self {
            engine,
            profiles: map,
        }
    }

    /// The engine (for putting modules in its cache).
    pub fn engine(&self) -> &Arc<WasmEngine> {
        &self.engine
    }

    fn profile(&self, name: Option<&str>) -> Result<&Profile, ExecError> {
        self.profiles
            .get(name.unwrap_or("default"))
            .ok_or_else(|| ExecError::invalid("profile", "no such profile"))
    }
}

/// The handle of a running WASM exec.
pub struct WasmHandle {
    cancel: Arc<AtomicU8>,
    done: Arc<(Mutex<bool>, Condvar)>,
}

impl ExecHandle for WasmHandle {
    fn cancel(&self, reason: CancelReason) {
        let _ = self.cancel.compare_exchange(
            0,
            reason_code(reason),
            Ordering::SeqCst,
            Ordering::SeqCst,
        );
    }

    fn wait(&self, timeout: Duration) -> bool {
        let (m, cv) = &*self.done;
        let g = m.lock().unwrap_or_else(|p| p.into_inner());
        let (g, _) = cv
            .wait_timeout_while(g, timeout, |d| !*d)
            .unwrap_or_else(|p| p.into_inner());
        *g
    }
}

impl ExecBackend for WasmBackend {
    fn caps(&self) -> ExecCaps {
        ExecCaps {
            tier: "wasm",
            limit_ceilings: ExecLimits {
                cpu_seconds: Some(CPU_CEILING_SECONDS),
                memory_mib: Some(
                    u32::try_from(self.engine.config().max_memory_bytes >> 20).unwrap_or(u32::MAX),
                ),
                pids: None,
                file_size_mib: None,
            },
            display: false,
            pause: false,
            cwd: false,
            fresh_state_per_exec: true,
        }
    }

    fn start(
        &self,
        ctx: &ExecContext,
        req: ExecRequest,
        log: Arc<EventLog>,
    ) -> Result<Box<dyn ExecHandle>, ExecError> {
        check_against_caps(&req, &self.caps())?;
        let profile = self.profile(req.profile.as_deref())?.clone();
        let digest = parse_ref(&req.argv[0])?;
        let module = self.engine.get(&format!("sha256:{digest}"))?;
        check_imports(&module, profile.egress.is_some())?;

        let memory_mib = req.limits.memory_mib.unwrap_or(profile.default_memory_mib);
        if memory_mib > profile.max_memory_mib {
            return Err(ExecError::Unsupported("memory above the profile's ceiling"));
        }
        let cpu = req.limits.cpu_seconds.unwrap_or(DEFAULT_CPU_SECONDS);
        let fuel = u64::from(cpu) * self.engine.config().fuel_per_cpu_second;
        let timeout = Duration::from_millis(req.timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS));

        // Anything that can refuse happens before `started`, so a refusal emits nothing.
        let mut scratch = None;
        let preopen = match &profile.preopen {
            None => None,
            Some(Preopen::ReadOnly { host }) => Some((host.clone(), "/data", false)),
            Some(Preopen::Scratch { root }) => {
                let dir = root.join(ctx.exec_id.as_str());
                std::fs::create_dir_all(&dir)
                    .map_err(|e| ExecError::Backend(format!("scratch: {e}")))?;
                scratch = Some(dir.clone());
                Some((dir, "/scratch", true))
            }
        };

        let mut args = vec!["program".to_string()];
        args.extend(req.argv.iter().skip(1).cloned());
        let spec = RunSpec {
            args,
            env: req
                .env
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            stdin: req.stdin,
            fuel,
            memory_bytes: usize::try_from(u64::from(memory_mib) << 20).unwrap_or(usize::MAX),
            deadline: Instant::now() + timeout,
            preopen,
            egress: profile.egress.clone(),
        };

        let cancel = Arc::new(AtomicU8::new(0));
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        log.started();
        let engine = self.engine.clone();
        let (c2, d2, l2) = (cancel.clone(), done.clone(), log.clone());
        let spawned = std::thread::Builder::new()
            .name("wasm-exec".into())
            .spawn(move || {
                let outcome = run(engine.engine(), &module, spec, l2.clone(), c2);
                if let Some(dir) = scratch {
                    let _ = std::fs::remove_dir_all(dir);
                }
                finish(&l2, outcome);
                let (m, cv) = &*d2;
                if let Ok(mut g) = m.lock() {
                    *g = true;
                }
                cv.notify_all();
            });
        if spawned.is_err() {
            log.error(crate::codes::HOST);
            return Err(ExecError::Backend("thread".into()));
        }
        Ok(Box::new(WasmHandle { cancel, done }))
    }
}

fn finish(log: &EventLog, outcome: Outcome) {
    match outcome {
        Outcome::Exit(code) => {
            if log.stats().truncated {
                log.cancelled(CancelReason::OutputLimit);
            } else {
                log.exit(Some(code), None);
            }
        }
        Outcome::Cancelled(reason) => {
            log.cancelled(reason);
        }
        Outcome::Trap(TrapKind::Deadline) => {
            log.cancelled(CancelReason::Timeout);
        }
        Outcome::Trap(kind) => {
            log.error(kind.code());
        }
    }
}
