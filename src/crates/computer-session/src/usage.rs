//! Resource accounting and fault reporting that a backend may offer beyond [`crate::Instance`]'s
//! mandatory surface. A backend that cannot measure something returns `None`; callers must treat
//! absence as "unknown", never as "zero".

use std::fmt;

/// A point-in-time reading of what one Computer consumes, measured by the isolation boundary
/// itself (for the container tier: its cgroup), not by the workload.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResourceUsage {
    /// Bytes of memory charged to the Computer now.
    pub memory_bytes: Option<u64>,
    /// Highest `memory_bytes` seen since the Computer started.
    pub memory_peak_bytes: Option<u64>,
    /// The memory ceiling in force, when there is one.
    pub memory_limit_bytes: Option<u64>,
    /// Processes and threads alive in the Computer.
    pub pids: Option<u64>,
    /// The process ceiling in force, when there is one.
    pub pids_limit: Option<u64>,
    /// CPU time consumed, in nanoseconds.
    pub cpu_usage_ns: Option<u64>,
    /// Scheduling periods in which the CPU quota throttled the Computer.
    pub cpu_throttled_periods: Option<u64>,
    /// Processes the kernel killed for exceeding the memory ceiling.
    pub oom_kills: Option<u64>,
}

/// Why a Computer stopped, as far as the backend can tell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstanceFault {
    /// The kernel's out-of-memory killer fired inside the Computer's memory ceiling.
    OomKilled {
        /// How many processes it killed.
        kills: u64,
    },
    /// The desktop process ended on its own.
    DesktopExited {
        /// Its exit status, or `128 + signal` when a signal ended it.
        code: Option<i32>,
    },
    /// The isolation boundary itself failed (the runtime, the container, a namespace).
    Boundary(String),
}

impl InstanceFault {
    /// A short, stable, log-safe reason for the audit trail.
    pub fn reason(&self) -> &'static str {
        match self {
            InstanceFault::OomKilled { .. } => "oom_killed",
            InstanceFault::DesktopExited { .. } => "desktop_died",
            InstanceFault::Boundary(_) => "boundary_failed",
        }
    }
}

impl fmt::Display for InstanceFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InstanceFault::OomKilled { kills } => {
                write!(f, "killed by the memory limit ({kills} process(es))")
            }
            InstanceFault::DesktopExited { code: Some(c) } => {
                write!(f, "the desktop exited with status {c}")
            }
            InstanceFault::DesktopExited { code: None } => f.write_str("the desktop exited"),
            InstanceFault::Boundary(m) => write!(f, "isolation boundary failure: {m}"),
        }
    }
}

impl std::error::Error for InstanceFault {}
