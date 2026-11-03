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
//! `#![deny(unsafe_code)]` with two exceptions, each a single audited spot: `harden` installs the
//! `pre_exec` hook that confines a child (cgroup placement, rlimits, Landlock, seccomp), which the
//! standard library makes `unsafe`; and `kernel_caps` makes one pointer-free
//! `landlock_create_ruleset(NULL, 0, VERSION)` call so the errno that tells "not built" from
//! "disabled at boot" from "blocked" is not lost (the `landlock` crate folds them together).
//!
//! Hardening is decided before anything is started: [`kernel_caps`] asks the kernel,
//! [`landlock_plan`], [`seccomp`] and [`cgroup`] turn the answer and the policy
//! ([`EnforceMode`]: `Off`, `BestEffort`, `Required`) into what to apply, and
//! [`enforcement`] says what is and is not in force (status field, log line, metrics).
#![deny(unsafe_code)]
#![warn(missing_docs)]

mod audit_factory;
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
mod lane;
mod local;
mod manager;
pub mod oci;
pub mod pool;
mod qt;
pub mod seccomp;
#[allow(dead_code, missing_docs)]
mod seccomp_policy;
pub mod settings;
mod timings;
mod usage;
pub mod wm;

#[cfg(feature = "x11-action-gate")]
mod gate;

#[cfg(feature = "a11y")]
pub mod a11y;

pub use audit_factory::AuditFactory;
pub use backend::{
    BackendError, ComputerBackend, ComputerSpec, DisplayControl, Geometry, Hardening,
    HardeningReport, Instance, LandlockMode, LandlockStatus, Limits, PrivateUid, Terminator,
    WindowManager, WorkloadId, WorkloadSpec, WorkloadStatus, MAX_WORKLOADS,
};
pub use capability::{
    MintedToken, RevokeOutcome, Scope, TokenError, TokenInfo, TokenStore, Verified, MAX_TOKEN_LEN,
};
pub use cgroup::{CgroupHost, CgroupLimits, CgroupPolicy};
pub use clock::{Clock, ManualClock, SystemClock};
pub use computer::{
    AgentHandle, AgentTouch, ApplyError, AuditExport, AuditStatus, Computer, ComputerError,
    DeviceOpError, GuardReport, InputError, Metrics, RevokedAll, SettingsOutcome, Status,
    TouchError,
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
pub use pool::{class_key, PoolClass, PoolConfig, PoolStats};
pub use seccomp::{SeccompPolicy, SeccompProfile};
pub use settings::{
    AdjKey, Change, Code as SettingsCode, ComputerSettings, DefaultView, Effect, Field, FieldInfo,
    Plan as SettingsPlan, Preset, ResizePolicy, SettingsError, SettingsPatch, Val, Who, PRESETS,
};
pub use timings::{CreateTimings, Stopwatch};
pub use usage::{InstanceFault, ResourceUsage};
