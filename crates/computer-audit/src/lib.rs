//! Durable, tamper-evident audit for sandbox Computers.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod anchor;
mod appendfile;
mod error;
mod fsutil;
mod http;
mod keys;
mod lock;
mod pipeline;
mod recover;
mod replicator;
mod sink;
mod tls;
mod trust;
mod util;
mod verify;

pub use anchor::*;
pub use appendfile::RepairReport;
pub use error::{AuditError, TamperSuspected};
pub use http::*;
pub use keys::{
    FileKeyProvider, KeyProvider, SignedMessage, SoftKey, SwitchableKeyProvider, VerifierKey,
    DEFAULT_KEY_NAME,
};
pub use lock::FileLock;
pub use pipeline::{DurableAudit, DurableConfig};
pub use recover::*;
pub use replicator::{Replicator, ReplicatorConfig, ReplicatorStats};
pub use sink::*;
pub use tls::{parse_spki_pin, spki_sha256, AutoHttp, TlsHttp, TlsOptions};
pub use trust::{
    KeyDerivation, KeyRejection, KeyWindow, RejectedNote, RotationNote, TrustSet, TrustedKey,
};
pub use util::{ManualWallClock, SystemWallClock, WallClock};
pub use verify::*;
