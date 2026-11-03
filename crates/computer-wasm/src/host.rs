//! Host-side state of one guest: the WASI preview 1 context with nothing granted beyond what a
//! profile asks for, the captured stdout/stderr streams, the clocks, the store limiter, and the
//! import gate that runs before anything is instantiated.

use computer_exec::ExecError;
use computer_exec::{EventLog, OutputFlow};
use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::AsyncWrite;
use wasmtime::{ExternType, Module, ResourceLimiter, StoreLimits, StoreLimitsBuilder};
use wasmtime_wasi::cli::{IsTerminal, StdoutStream};
use wasmtime_wasi::clocks::HostWallClock;
use wasmtime_wasi::p1::WasiP1Ctx;

/// The cancellation code written by the output budget.
pub const CODE_OUTPUT: u8 = 4;

/// WASI preview 1 functions a guest may import. Socket functions (`sock_*`) and `proc_raise` are
/// deliberately absent: a module importing them is refused before it is instantiated.
pub const WASI_ALLOW: &[&str] = &[
    "args_get",
    "args_sizes_get",
    "environ_get",
    "environ_sizes_get",
    "clock_res_get",
    "clock_time_get",
    "fd_advise",
    "fd_allocate",
    "fd_close",
    "fd_datasync",
    "fd_fdstat_get",
    "fd_fdstat_set_flags",
    "fd_fdstat_set_rights",
    "fd_filestat_get",
    "fd_filestat_set_size",
    "fd_filestat_set_times",
    "fd_pread",
    "fd_prestat_get",
    "fd_prestat_dir_name",
    "fd_pwrite",
    "fd_read",
    "fd_readdir",
    "fd_renumber",
    "fd_seek",
    "fd_sync",
    "fd_tell",
    "fd_write",
    "path_create_directory",
    "path_filestat_get",
    "path_filestat_set_times",
    "path_link",
    "path_open",
    "path_readlink",
    "path_remove_directory",
    "path_rename",
    "path_symlink",
    "path_unlink_file",
    "poll_oneoff",
    "proc_exit",
    "random_get",
    "sched_yield",
];

/// The egress host module and function name.
pub const EGRESS_MODULE: &str = "tascloud_egress";
/// See [`EGRESS_MODULE`].
pub const EGRESS_FN: &str = "fetch";

/// Refuses a module that imports anything not granted, or that does not export `_start`.
pub fn check_imports(module: &Module, egress_granted: bool) -> Result<(), ExecError> {
    for imp in module.imports() {
        let ok = match imp.ty() {
            ExternType::Func(_) => {
                (imp.module() == "wasi_snapshot_preview1" && WASI_ALLOW.contains(&imp.name()))
                    || (egress_granted && imp.module() == EGRESS_MODULE && imp.name() == EGRESS_FN)
            }
            _ => false,
        };
        if !ok {
            return Err(ExecError::Artifact(format!(
                "import not granted by this profile: {}.{}",
                imp.module(),
                imp.name()
            )));
        }
    }
    let uses_wasi = module
        .imports()
        .any(|i| i.module() == "wasi_snapshot_preview1");
    let exports_memory = module
        .exports()
        .any(|e| e.name() == "memory" && matches!(e.ty(), ExternType::Memory(_)));
    if uses_wasi && !exports_memory {
        return Err(ExecError::Artifact(
            "a WASI module must export its linear memory as \"memory\"".into(),
        ));
    }
    let has_start = module
        .exports()
        .any(|e| e.name() == "_start" && matches!(e.ty(), ExternType::Func(_)));
    if !has_start {
        return Err(ExecError::Artifact("module has no _start export".into()));
    }
    Ok(())
}

/// Writes one guest stream into the exec's event log. Past the budget the guest is told to stop
/// (its writes fail) and the exec is marked for cancellation.
pub struct Capture {
    log: Arc<EventLog>,
    err: bool,
    cancel: Arc<AtomicU8>,
}

impl Capture {
    /// A stream onto `log`; `err` selects stderr.
    pub fn new(log: Arc<EventLog>, err: bool, cancel: Arc<AtomicU8>) -> Self {
        Self { log, err, cancel }
    }
}

impl IsTerminal for Capture {
    fn is_terminal(&self) -> bool {
        false
    }
}

impl StdoutStream for Capture {
    fn async_stream(&self) -> Box<dyn AsyncWrite + Send + Sync> {
        Box::new(CaptureWriter {
            log: self.log.clone(),
            err: self.err,
            cancel: self.cancel.clone(),
        })
    }
}

struct CaptureWriter {
    log: Arc<EventLog>,
    err: bool,
    cancel: Arc<AtomicU8>,
}

impl AsyncWrite for CaptureWriter {
    fn poll_write(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let flow = if self.err {
            self.log.stderr(buf)
        } else {
            self.log.stdout(buf)
        };
        if flow == OutputFlow::Stop {
            let _ =
                self.cancel
                    .compare_exchange(0, CODE_OUTPUT, Ordering::SeqCst, Ordering::SeqCst);
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "output limit reached",
            )));
        }
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// A wall clock that always reads the Unix epoch: guests get no real time, only the monotonic
/// clock (which WASI needs for timeouts). A guest cannot learn the date.
pub struct EpochWall;

impl HostWallClock for EpochWall {
    fn resolution(&self) -> Duration {
        Duration::from_secs(1)
    }
    fn now(&self) -> Duration {
        Duration::ZERO
    }
}

/// The store's limiter: the wasmtime limits, plus a flag set whenever a growth is refused, so a
/// refused allocation can be reported as out-of-memory rather than as a bare trap.
pub struct Limiter {
    inner: StoreLimits,
    denied: Arc<AtomicBool>,
}

impl Limiter {
    /// Limits: `memory_bytes` for each linear memory, one instance, one memory and one table.
    pub fn new(memory_bytes: usize, denied: Arc<AtomicBool>) -> Self {
        Self {
            inner: StoreLimitsBuilder::new()
                .memory_size(memory_bytes)
                .table_elements(10_000)
                .instances(1)
                .memories(1)
                .tables(1)
                .build(),
            denied,
        }
    }
}

impl ResourceLimiter for Limiter {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        let ok = self.inner.memory_growing(current, desired, maximum)?;
        if !ok {
            self.denied.store(true, Ordering::SeqCst);
        }
        Ok(ok)
    }

    fn table_growing(
        &mut self,
        current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        self.inner.table_growing(current, desired, maximum)
    }

    fn instances(&self) -> usize {
        self.inner.instances()
    }

    fn tables(&self) -> usize {
        self.inner.tables()
    }

    fn memories(&self) -> usize {
        self.inner.memories()
    }
}

/// Everything the store carries for one exec.
pub struct Host {
    /// WASI preview 1 state.
    pub wasi: WasiP1Ctx,
    /// The memory and instance limiter.
    pub limits: Limiter,
    /// The HTTP egress allow-list, when the profile grants one.
    pub egress: Option<Arc<crate::egress::Egress>>,
}
