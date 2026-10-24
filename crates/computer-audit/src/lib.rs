//! Durable, tamper-evident audit for sandbox Computers.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod anchor;
mod appendfile;
mod error;
mod fsutil;
mod http;
mod httpd;
mod keys;
mod kleis;
mod lock;
mod pipeline;
mod receiver;
mod recover;
mod replicator;
mod signer;
mod sink;
mod tls;
mod trust;
mod util;
mod verify;

pub use anchor::*;
pub use appendfile::RepairReport;
pub use error::{AuditError, TamperSuspected};
pub use http::*;
pub use httpd::{
    tls_server_config, HttpServer, RequestHandler, ServerLimits, ServerRequest, ServerResponse,
};
pub use keys::{
    FileKeyProvider, KeyProvider, SignedMessage, SoftKey, SwitchableKeyProvider, VerifierKey,
    DEFAULT_KEY_NAME,
};
pub use kleis::{
    KleisHttp, KleisKeyProvider, KleisLocation, RecordedExchange, RecordedTransport, SecretStore,
    KLEIS_KEY_FIELD,
};
pub use lock::FileLock;
pub use pipeline::{DurableAudit, DurableConfig};
pub use receiver::{anchor_line, parse_anchor_text, Receiver, ReceiverConfig, MAX_BATCH_EVENTS};
pub use recover::*;
pub use replicator::{Replicator, ReplicatorConfig, ReplicatorStats, ShipState, StreamPosition};
pub use signer::{
    read_signer_secret, reset_state, serve_unix, signer_http_handler, Breaker, HttpSigner,
    RemoteKeyProvider, RemoteSigner, SignedState, SignerCore, SignerPolicy, SignerReply,
    SignerRequest, SignerState, SignerStats, UnixSigner, UnixSignerServer,
    PROTOCOL as SIGNER_PROTOCOL,
};
pub use sink::*;
pub use tls::{parse_spki_pin, spki_sha256, AutoHttp, TlsHttp, TlsOptions};
pub use trust::{
    KeyDerivation, KeyRejection, KeyWindow, RejectedNote, RotationNote, TrustSet, TrustedKey,
};
pub use util::{ManualWallClock, SystemWallClock, WallClock};
pub use verify::*;
