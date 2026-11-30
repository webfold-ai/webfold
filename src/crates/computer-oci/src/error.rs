//! Errors of the container tier.

use computer_session::BackendError;
use std::fmt;

/// Everything that can go wrong building, running or tearing down a container.
#[derive(Debug)]
pub enum OciError {
    /// The request is malformed.
    Invalid(String),
    /// The host cannot provide a required control (fail closed: nothing was started).
    Host(String),
    /// The OCI runtime refused or failed an operation.
    Runtime {
        /// The runtime subcommand.
        op: &'static str,
        /// What it said (truncated, scrubbed of control characters).
        detail: String,
    },
    /// The root filesystem is unusable.
    Rootfs(String),
    /// The generated bundle failed the audit, or could not be built.
    Spec(String),
    /// Network plumbing failed.
    Net(String),
    /// A filesystem operation failed.
    Io(String),
}

impl fmt::Display for OciError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OciError::Invalid(m) => write!(f, "invalid: {m}"),
            OciError::Host(m) => write!(f, "host cannot enforce: {m}"),
            OciError::Runtime { op, detail } => write!(f, "runtime {op} failed: {detail}"),
            OciError::Rootfs(m) => write!(f, "rootfs: {m}"),
            OciError::Spec(m) => write!(f, "bundle: {m}"),
            OciError::Net(m) => write!(f, "network: {m}"),
            OciError::Io(m) => write!(f, "io: {m}"),
        }
    }
}

impl std::error::Error for OciError {}

impl From<OciError> for BackendError {
    fn from(e: OciError) -> Self {
        match e {
            OciError::Invalid(m) => BackendError::Invalid(m),
            OciError::Host(m) => BackendError::HardeningUnavailable(m),
            other => BackendError::Failed(other.to_string()),
        }
    }
}

impl From<std::io::Error> for OciError {
    fn from(e: std::io::Error) -> Self {
        OciError::Io(e.to_string())
    }
}

/// Keeps runtime output short and free of control characters before it enters an error or a log.
pub(crate) fn scrub(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| if c.is_control() && c != ' ' { ' ' } else { c })
        .take(512)
        .collect();
    out = out.trim().to_string();
    out
}
