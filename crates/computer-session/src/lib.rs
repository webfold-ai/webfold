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

mod audit_factory;
mod backend;
mod capability;
mod clock;
mod computer;
mod harden;
mod ids;
mod local;
mod manager;
pub mod oci;

#[cfg(feature = "x11-action-gate")]
mod gate;

pub use audit_factory::AuditFactory;
pub use backend::{
    BackendError, ComputerBackend, ComputerSpec, Hardening, HardeningReport, Instance,
    LandlockMode, LandlockStatus, Limits, Terminator, WorkloadId, WorkloadSpec, WorkloadStatus,
    MAX_WORKLOADS,
};
pub use capability::{
    MintedToken, RevokeOutcome, Scope, TokenError, TokenInfo, TokenStore, Verified, MAX_TOKEN_LEN,
};
pub use clock::{Clock, ManualClock, SystemClock};
pub use computer::{
    AgentHandle, AuditExport, AuditStatus, Computer, ComputerError, GuardReport, InputError,
    Metrics, RevokedAll, Status,
};
pub use ids::{ComputerId, IdError, TenantId};
pub use local::{LocalConfig, LocalXvfbBackend};
pub use manager::{ComputerManager, ManagerError, ManagerLimits};
