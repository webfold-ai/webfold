//! Sandbox Computer lifecycle.
//!
//! A *Computer* is an isolated Linux desktop that an AI agent drives and a human can watch and take
//! over. This crate owns everything between "create" and "destroy":
//!
//! * [`ComputerBackend`] / [`Instance`]: the seam to whatever hosts a desktop. [`LocalXvfbBackend`]
//!   is real (private Xvfb with a fresh cookie, hardened child processes, Landlock). The
//!   [`oci`] module generates and audits a hardened container bundle configuration; running it is
//!   a follow-on.
//! * [`Computer`]: one desktop with its takeover arbiter, its input injector, its capability
//!   tokens and its hash-chained audit trail behind **one lock**, so that the decision to inject
//!   and the injection are atomic with respect to a takeover.
//! * [`TokenStore`]: random 256-bit capability tokens, only their hashes stored, constant-time
//!   compare, expiry, one scope each, bound to a tenant and a Computer.
//! * [`ComputerManager`]: the registry; tenant boundary enforced at the lookup, admission limits.
//!
//! `#![deny(unsafe_code)]` with one exception: [`harden`] installs the `pre_exec` hook that
//! confines a child, which the standard library makes `unsafe`; see that module for the argument.
#![deny(unsafe_code)]
#![warn(missing_docs)]

mod backend;
mod capability;
pub mod cgroup;
mod clock;
mod computer;
pub mod enforcement;
mod harden;
mod ids;
pub mod kernel_caps;
pub mod landlock_plan;
mod local;
mod manager;
pub mod oci;
pub mod seccomp;
#[allow(dead_code, missing_docs)]
mod seccomp_baseline;

#[cfg(feature = "x11-action-gate")]
mod gate;

pub use backend::{
    BackendError, ComputerBackend, ComputerSpec, Hardening, HardeningReport, Instance,
    LandlockMode, LandlockStatus, Limits, Terminator, WorkloadId, WorkloadSpec, WorkloadStatus,
    MAX_WORKLOADS,
};
pub use capability::{MintedToken, Scope, TokenError, TokenStore, Verified, MAX_TOKEN_LEN};
pub use cgroup::{CgroupHost, CgroupLimits, CgroupPolicy};
pub use clock::{Clock, ManualClock, SystemClock};
pub use computer::{
    AgentHandle, AuditExport, Computer, ComputerError, InputError, Metrics, Status,
};
pub use enforcement::{
    hardening_metrics, render_hardening_metrics, ControlReport, EnforceMode, EnforcementReport,
    EnforcementState, GapCode, HardeningMetrics, HardeningRefusal, KernelFacts, NotEnforced,
};
pub use ids::{ComputerId, IdError, TenantId};
pub use kernel_caps::{
    FixedProbe, KernelCaps, KernelProbe, LandlockSupport, LsmList, RestrictTrial, SeccompSupport,
    SystemProbe,
};
pub use local::{LocalConfig, LocalXvfbBackend};
pub use manager::{ComputerManager, ManagerError, ManagerLimits};
pub use seccomp::{SeccompPolicy, SeccompProfile};
