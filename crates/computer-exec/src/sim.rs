//! A simulated in-process backend: the reference implementation of the [`ExecBackend`] contract,
//! used to test the manager and the conformance suite itself (including by breaking it on
//! purpose, see [`Flaws`]). It runs no real programs: `argv[0]` names a behaviour.
//!
//! | `argv[0]` | behaviour |
//! |---|---|
//! | `/sim/echo` | copy stdin to stdout, exit 0 |
//! | `/sim/exit` | exit with the code in `argv[1]` |
//! | `/sim/mixed` | stdout `one`, stderr `two`, stdout `three`, exit 0 |
//! | `/sim/spin` | run until cancelled or timed out |
//! | `/sim/flood` | write stdout until told to stop |
//! | `/sim/hog` | "allocate" past `memory_mib`: ends with `error limit_memory` |
//! | `/sim/probe` | print the tag the previous probe left (or `none`), store stdin as the new tag |
//! | `/sim/pause` | emit `paused`, `resumed` (to test the audit path), exit 0 |

use crate::backend::{check_against_caps, ExecBackend, ExecCaps, ExecContext, ExecHandle};
use crate::event::{codes, CancelReason};
use crate::log::{EventLog, OutputFlow};
use crate::request::{ExecError, ExecLimits, ExecRequest};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Deliberate bugs, so the conformance suite can be shown to catch them.
#[derive(Clone, Copy, Debug, Default)]
pub struct Flaws {
    /// `cancel` does nothing.
    pub ignore_cancel: bool,
    /// State survives between execs.
    pub leak_state: bool,
    /// `start` accepts anything.
    pub skip_validation: bool,
    /// Keeps writing after the log says stop (and never ends).
    pub ignore_output_stop: bool,
    /// Never enforces `timeout_ms`.
    pub ignore_timeout: bool,
    /// Echo returns the bytes reversed.
    pub corrupt_echo: bool,
    /// `/sim/hog` exits 0 instead of tripping the memory limit.
    pub ignore_memory_limit: bool,
}

/// The simulated backend.
pub struct SimBackend {
    flaws: Flaws,
    shared_tag: Arc<Mutex<Option<Vec<u8>>>>,
}

impl SimBackend {
    /// A correct backend.
    pub fn new() -> Self {
        Self::with_flaws(Flaws::default())
    }
    /// A backend with deliberate bugs.
    pub fn with_flaws(flaws: Flaws) -> Self {
        Self {
            flaws,
            shared_tag: Arc::new(Mutex::new(None)),
        }
    }
}

impl Default for SimBackend {
    fn default() -> Self {
        Self::new()
    }
}

struct SimHandle {
    cancel: Arc<AtomicU8>,
    done: Arc<(Mutex<bool>, std::sync::Condvar)>,
    ignore: bool,
}

fn reason_code(r: CancelReason) -> u8 {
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

impl ExecHandle for SimHandle {
    fn cancel(&self, reason: CancelReason) {
        if !self.ignore {
            let _ = self.cancel.compare_exchange(
                0,
                reason_code(reason),
                Ordering::SeqCst,
                Ordering::SeqCst,
            );
        }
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

impl ExecBackend for SimBackend {
    fn caps(&self) -> ExecCaps {
        ExecCaps {
            tier: "sim",
            limit_ceilings: ExecLimits {
                cpu_seconds: Some(60),
                memory_mib: Some(256),
                pids: None,
                file_size_mib: None,
            },
            display: false,
            pause: false,
            cwd: false,
            fresh_state_per_exec: true, // a flawed backend still claims it
        }
    }

    fn start(
        &self,
        _ctx: &ExecContext,
        req: ExecRequest,
        log: Arc<EventLog>,
    ) -> Result<Box<dyn ExecHandle>, ExecError> {
        if !self.flaws.skip_validation {
            check_against_caps(&req, &self.caps())?;
        }
        let prog = req.argv.first().cloned().unwrap_or_default();
        if !prog.starts_with("/sim/") {
            return Err(ExecError::Artifact("unknown program".into()));
        }
        let cancel = Arc::new(AtomicU8::new(0));
        let done = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let handle = SimHandle {
            cancel: cancel.clone(),
            done: done.clone(),
            ignore: self.flaws.ignore_cancel,
        };
        log.started();
        let flaws = self.flaws;
        let tag = if flaws.leak_state {
            self.shared_tag.clone()
        } else {
            Arc::new(Mutex::new(None))
        };
        std::thread::Builder::new()
            .name("sim-exec".into())
            .spawn(move || {
                run(&prog, &req, &log, &cancel, &tag, flaws);
                let (m, cv) = &*done;
                if let Ok(mut g) = m.lock() {
                    *g = true;
                }
                cv.notify_all();
            })
            .map_err(|e| ExecError::Backend(e.to_string()))?;
        Ok(Box::new(handle))
    }
}

fn run(
    prog: &str,
    req: &ExecRequest,
    log: &EventLog,
    cancel: &AtomicU8,
    tag: &Mutex<Option<Vec<u8>>>,
    flaws: Flaws,
) {
    let deadline = req
        .timeout_ms
        .map(|ms| Instant::now() + Duration::from_millis(ms));
    // True when the exec must stop: it ends the stream and returns true.
    let stop = |log: &EventLog| -> bool {
        let c = cancel.load(Ordering::SeqCst);
        if c != 0 {
            log.cancelled(code_reason(c));
            return true;
        }
        if !flaws.ignore_timeout && deadline.is_some_and(|d| Instant::now() >= d) {
            log.cancelled(CancelReason::Timeout);
            return true;
        }
        false
    };
    match prog {
        "/sim/echo" => {
            let mut data = req.stdin.clone();
            if flaws.corrupt_echo {
                data.reverse();
            }
            if log.stdout(&data) == OutputFlow::Stop {
                log.cancelled(CancelReason::OutputLimit);
            } else {
                log.exit(Some(0), None);
            }
        }
        "/sim/exit" => {
            let code = req.argv.get(1).and_then(|s| s.parse().ok()).unwrap_or(0);
            log.exit(Some(code), None);
        }
        "/sim/mixed" => {
            log.stdout(b"one");
            log.stderr(b"two");
            log.stdout(b"three");
            log.exit(Some(0), None);
        }
        "/sim/spin" => loop {
            if stop(log) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        },
        "/sim/flood" => {
            let chunk = vec![b'x'; 8192];
            loop {
                if stop(log) {
                    return;
                }
                if log.stdout(&chunk) == OutputFlow::Stop && !flaws.ignore_output_stop {
                    log.cancelled(CancelReason::OutputLimit);
                    return;
                }
                if flaws.ignore_output_stop {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }
        "/sim/hog" => {
            if flaws.ignore_memory_limit || req.limits.memory_mib.is_none() {
                log.exit(Some(0), None);
            } else {
                log.error(codes::LIMIT_MEMORY);
            }
        }
        "/sim/probe" => {
            let prev = tag
                .lock()
                .map(|mut g| g.replace(req.stdin.clone()))
                .unwrap_or(None);
            log.stdout(prev.as_deref().unwrap_or(b"none"));
            log.exit(Some(0), None);
        }
        "/sim/pause" => {
            log.paused(7);
            log.resumed(7);
            log.exit(Some(0), None);
        }
        _ => {
            log.error(codes::HOST);
        }
    }
}
