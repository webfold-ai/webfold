//! Errors of the host side.

use crate::proto::ProtoError;
use computer_session::BackendError;
use std::fmt;

/// Everything that can go wrong creating, running or destroying a micro-VM.
#[derive(Debug)]
pub enum MicroVmError {
    /// The configuration or request is invalid (nothing was started).
    Config(String),
    /// A required hardening control cannot be applied; the VM is not started (fail closed).
    Hardening(String),
    /// Preparing files for the VMM failed.
    Stage(String),
    /// The VMM process could not be started.
    Spawn(String),
    /// The VMM's API refused a request.
    Api {
        /// HTTP status.
        status: u16,
        /// The VMM's own message, truncated.
        fault: String,
    },
    /// The VMM's API could not be reached or answered nonsense.
    ApiTransport(String),
    /// A step took too long.
    Timeout(&'static str),
    /// The VMM process ended on its own.
    VmmExited(String),
    /// The guest agent link failed.
    Guest(LinkError),
}

impl fmt::Display for MicroVmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MicroVmError::Config(m) => write!(f, "invalid micro-VM configuration: {m}"),
            MicroVmError::Hardening(m) => write!(f, "micro-VM hardening unavailable: {m}"),
            MicroVmError::Stage(m) => write!(f, "cannot prepare the micro-VM: {m}"),
            MicroVmError::Spawn(m) => write!(f, "cannot start the VMM: {m}"),
            MicroVmError::Api { status, fault } => write!(f, "VMM API refused ({status}): {fault}"),
            MicroVmError::ApiTransport(m) => write!(f, "VMM API unreachable: {m}"),
            MicroVmError::Timeout(w) => write!(f, "timed out: {w}"),
            MicroVmError::VmmExited(m) => write!(f, "the VMM exited: {m}"),
            MicroVmError::Guest(e) => write!(f, "guest: {e}"),
        }
    }
}

impl std::error::Error for MicroVmError {}

impl From<LinkError> for MicroVmError {
    fn from(e: LinkError) -> Self {
        MicroVmError::Guest(e)
    }
}

impl From<MicroVmError> for BackendError {
    fn from(e: MicroVmError) -> Self {
        match e {
            MicroVmError::Config(m) => BackendError::Invalid(m),
            MicroVmError::Hardening(m) => BackendError::HardeningUnavailable(m),
            other => BackendError::Failed(other.to_string()),
        }
    }
}

/// A failure talking to the guest agent.
#[derive(Debug)]
pub enum LinkError {
    /// The connection could not be made.
    Connect(std::io::Error),
    /// The transport or the framing failed.
    Proto(ProtoError),
    /// The guest failed authentication, or sent something the protocol forbids at this point.
    Untrusted(&'static str),
    /// The guest lacks capabilities the host requires (bit mask of the missing ones).
    MissingCaps(u32),
    /// The guest answered with an error.
    Guest {
        /// Error code.
        code: crate::proto::ErrorCode,
        /// Its message (untrusted text).
        message: String,
    },
    /// The guest did not come up before the deadline.
    NotReady,
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LinkError::Connect(e) => write!(f, "cannot connect: {e}"),
            LinkError::Proto(e) => write!(f, "{e}"),
            LinkError::Untrusted(m) => write!(f, "untrusted guest: {m}"),
            LinkError::MissingCaps(m) => write!(f, "guest lacks required capabilities {m:#x}"),
            LinkError::Guest { code, message } => {
                // The message is guest-controlled: show it escaped and short.
                write!(f, "guest error {code:?}: {}", message.escape_debug())
            }
            LinkError::NotReady => f.write_str("the guest agent did not come up in time"),
        }
    }
}

impl std::error::Error for LinkError {}

impl From<ProtoError> for LinkError {
    fn from(e: ProtoError) -> Self {
        LinkError::Proto(e)
    }
}
