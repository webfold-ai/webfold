//! The exec contract for every sandbox tier.
//!
//! "Run this program with this input in a sandbox and stream me what happens." One request type
//! ([`ExecRequest`]), one event stream ([`ExecEvent`], resumable by sequence number through an
//! [`EventLog`]), one trait ([`ExecBackend`]) that the WASM, container and micro-VM tiers
//! implement, one hash-chained per-exec audit ([`audit`]), one manager ([`ExecManager`]) that does
//! admission, idempotency, the watchdog and retention identically for all of them, and a
//! conformance suite (feature `conformance`) that any backend must pass.
//!
//! The crate is deliberately small: `serde`, `sha2` and `getrandom`, no async runtime, no unsafe.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod audit;
mod backend;
mod event;
mod log;
mod manager;
mod request;
#[cfg(feature = "wasm")]
pub mod wasm;

#[cfg(feature = "conformance")]
pub mod conformance;
#[cfg(feature = "conformance")]
pub mod sim;

pub use audit::{AuditDetail, Auditor};
pub use backend::{check_against_caps, ExecBackend, ExecCaps, ExecContext, ExecHandle};
pub use event::{base64_decode, base64_encode, codes, CancelReason, ExecEvent, ExecEventBody};
pub use log::{EventLog, LogConfig, LogStats, OutputFlow, Read, Terminal, MAX_CHUNK};
pub use manager::{Admit, ExecManager, ExecView, ManagerConfig, ManagerStats, Submitted};
pub use request::{
    is_artifact_ref, ExecError, ExecId, ExecLimits, ExecRequest, ExecRequestWire, MAX_ARGS,
    MAX_ARG_LEN, MAX_CLIENT_REF, MAX_ENV, MAX_ENV_VALUE, MAX_STDIN,
};

/// Lower-case hex of `bytes`.
pub(crate) fn hex(bytes: &[u8]) -> String {
    const H: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(char::from(H[usize::from(b >> 4)]));
        s.push(char::from(H[usize::from(b & 15)]));
    }
    s
}
