//! One exec, start to finish: a fresh store and instance, the budgets armed, `_start` called, and
//! whatever happened classified into a typed [`Outcome`].

use crate::egress::Egress;
use crate::host::{Capture, EpochWall, Host, Limiter, EGRESS_FN, EGRESS_MODULE};
use computer_exec::{CancelReason, EventLog};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Instant;
use wasmtime::{Caller, Engine, Linker, Module, Store, Trap, UpdateDeadline};

use wasmtime_wasi::p1::{self, WasiP1Ctx};
use wasmtime_wasi::p2::pipe::MemoryInputPipe;
use wasmtime_wasi::{FsPerms, I32Exit, WasiCtxBuilder};

/// Why a guest stopped abnormally. Each maps to one stable error code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrapKind {
    /// The fuel budget was spent.
    OutOfFuel,
    /// The wall-clock deadline passed.
    Deadline,
    /// A memory growth or allocation was refused.
    OutOfMemory,
    /// The wasm stack limit was hit.
    StackOverflow,
    /// The guest executed `unreachable` (a panic or abort in most languages).
    Unreachable,
    /// Any other wasm trap (bad memory access, division by zero, ...).
    Trap(String),
    /// The sandbox itself failed (instantiation, a host error).
    Host(String),
}

impl TrapKind {
    /// The stable error code for this kind.
    pub fn code(&self) -> &'static str {
        match self {
            TrapKind::OutOfFuel => computer_exec::codes::LIMIT_CPU,
            TrapKind::Deadline => "deadline",
            TrapKind::OutOfMemory => computer_exec::codes::LIMIT_MEMORY,
            TrapKind::StackOverflow => computer_exec::codes::LIMIT_STACK,
            TrapKind::Unreachable | TrapKind::Trap(_) => computer_exec::codes::TRAP,
            TrapKind::Host(_) => computer_exec::codes::HOST,
        }
    }
}

/// How the run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// `_start` returned, or `proc_exit` was called.
    Exit(i32),
    /// Stopped from outside (client, output budget, shutdown) or by the deadline.
    Cancelled(CancelReason),
    /// Ended abnormally.
    Trap(TrapKind),
}

/// What one run needs, decided by the backend from the request and the profile.
pub struct RunSpec {
    /// `argv` as the guest sees it.
    pub args: Vec<String>,
    /// Environment granted by the request.
    pub env: Vec<(String, String)>,
    /// Standard input.
    pub stdin: Vec<u8>,
    /// Fuel budget.
    pub fuel: u64,
    /// Linear memory limit in bytes.
    pub memory_bytes: usize,
    /// Wall-clock deadline.
    pub deadline: Instant,
    /// At most one preopen: host directory, guest path, writable.
    pub preopen: Option<(PathBuf, &'static str, bool)>,
    /// HTTP egress, when the profile grants it.
    pub egress: Option<Arc<Egress>>,
}

/// The cancellation code for a reason (0 means "not cancelled").
pub fn reason_code(r: CancelReason) -> u8 {
    match r {
        CancelReason::Client => 1,
        CancelReason::Timeout => 2,
        CancelReason::Disconnect => 3,
        CancelReason::OutputLimit => 4,
        _ => 5,
    }
}

fn code_reason(c: u8) -> CancelReason {
    match c {
        1 => CancelReason::Client,
        2 => CancelReason::Timeout,
        3 => CancelReason::Disconnect,
        4 => CancelReason::OutputLimit,
        _ => CancelReason::Shutdown,
    }
}

fn host_error(e: &wasmtime::Error, denied: &AtomicBool) -> TrapKind {
    if denied.load(Ordering::SeqCst) {
        TrapKind::OutOfMemory
    } else {
        TrapKind::Host(e.to_string())
    }
}

fn classify(e: &wasmtime::Error, cancel: &AtomicU8, denied: &AtomicBool) -> Outcome {
    if let Some(exit) = e.downcast_ref::<I32Exit>() {
        return Outcome::Exit(exit.0);
    }
    let c = cancel.load(Ordering::SeqCst);
    if c != 0 {
        return Outcome::Cancelled(code_reason(c));
    }
    let Some(trap) = e.downcast_ref::<Trap>() else {
        return Outcome::Trap(host_error(e, denied));
    };
    Outcome::Trap(match trap {
        Trap::OutOfFuel => TrapKind::OutOfFuel,
        Trap::Interrupt => TrapKind::Deadline,
        Trap::StackOverflow => TrapKind::StackOverflow,
        Trap::AllocationTooLarge => TrapKind::OutOfMemory,
        Trap::UnreachableCodeReached if denied.load(Ordering::SeqCst) => TrapKind::OutOfMemory,
        Trap::UnreachableCodeReached => TrapKind::Unreachable,
        other => TrapKind::Trap(other.to_string()),
    })
}

fn egress_linker(linker: &mut Linker<Host>) -> wasmtime::Result<()> {
    linker.func_wrap(
        EGRESS_MODULE,
        EGRESS_FN,
        |mut caller: Caller<'_, Host>,
         url_ptr: i32,
         url_len: i32,
         out_ptr: i32,
         out_cap: i32|
         -> wasmtime::Result<i32> {
            let Some(eg) = caller.data().egress.clone() else {
                return Ok(-1);
            };
            let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                return Ok(-1);
            };
            let (Ok(up), Ok(ul), Ok(op), Ok(oc)) = (
                usize::try_from(url_ptr),
                usize::try_from(url_len),
                usize::try_from(out_ptr),
                usize::try_from(out_cap),
            ) else {
                return Ok(-1);
            };
            if ul > crate::egress::MAX_URL {
                return Ok(-1);
            }
            let mut url = vec![0u8; ul];
            if mem.read(&caller, up, &mut url).is_err() {
                return Ok(-1);
            }
            let Ok(url) = std::str::from_utf8(&url) else {
                return Ok(-1);
            };
            match eg.fetch(url) {
                Ok(f) => {
                    let mut out = Vec::with_capacity(2 + f.body.len());
                    out.extend_from_slice(&f.status.to_le_bytes());
                    out.extend_from_slice(&f.body);
                    if out.len() > oc {
                        return Ok(-4);
                    }
                    Ok(mem
                        .write(&mut caller, op, &out)
                        .map_or(-1, |()| out.len() as i32))
                }
                Err(e) => Ok(e.code()),
            }
        },
    )?;
    Ok(())
}

/// Runs `module` once. Events go to `log`; `cancel` is read and written (output budget, deadline).
pub fn run(
    engine: &Engine,
    module: &Module,
    spec: RunSpec,
    log: Arc<EventLog>,
    cancel: Arc<AtomicU8>,
) -> Outcome {
    let denied = Arc::new(AtomicBool::new(false));
    let mut b = WasiCtxBuilder::new();
    b.args(&spec.args)
        .envs(&spec.env)
        .stdin(MemoryInputPipe::new(spec.stdin))
        .stdout(Capture::new(log.clone(), false, cancel.clone()))
        .stderr(Capture::new(log, true, cancel.clone()))
        .wall_clock(EpochWall);
    if let Some((host, guest, writable)) = &spec.preopen {
        let perms = if *writable {
            FsPerms::ReadWrite
        } else {
            FsPerms::ReadOnly
        };
        if b.preopened_dir(host, *guest, perms).is_err() {
            return Outcome::Trap(TrapKind::Host("preopen could not be opened".into()));
        }
    }
    let wasi: WasiP1Ctx = b.build_p1();
    let egress_on = spec.egress.is_some();
    let host = Host {
        wasi,
        limits: Limiter::new(spec.memory_bytes, denied.clone()),
        egress: spec.egress,
    };
    let mut store = Store::new(engine, host);
    store.limiter(|h: &mut Host| &mut h.limits);
    if let Err(e) = store.set_fuel(spec.fuel) {
        return Outcome::Trap(TrapKind::Host(e.to_string()));
    }
    store.set_epoch_deadline(1);
    let deadline = spec.deadline;
    let flag = cancel.clone();
    store.epoch_deadline_callback(move |_| {
        if flag.load(Ordering::SeqCst) != 0 || Instant::now() >= deadline {
            Ok(UpdateDeadline::Interrupt)
        } else {
            Ok(UpdateDeadline::Continue(1))
        }
    });

    let mut linker: Linker<Host> = Linker::new(engine);
    if let Err(e) = p1::add_to_linker_sync(&mut linker, |h: &mut Host| &mut h.wasi) {
        return Outcome::Trap(TrapKind::Host(e.to_string()));
    }
    if egress_on {
        if let Err(e) = egress_linker(&mut linker) {
            return Outcome::Trap(TrapKind::Host(e.to_string()));
        }
    }

    let instance = match linker.instantiate(&mut store, module) {
        Ok(i) => i,
        Err(e) => return Outcome::Trap(host_error(&e, &denied)),
    };
    let start = match instance.get_typed_func::<(), ()>(&mut store, "_start") {
        Ok(f) => f,
        Err(e) => return Outcome::Trap(TrapKind::Host(e.to_string())),
    };
    match start.call(&mut store, ()) {
        Ok(()) => Outcome::Exit(0),
        Err(e) => classify(&e, &cancel, &denied),
    }
}
