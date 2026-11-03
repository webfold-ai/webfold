//! The seam between the pure arbiter and whatever makes its audit log durable.
//!
//! This crate never performs I/O. A [`Takeover`] only *holds* its events until the owner
//! acknowledges them ([`Takeover::acknowledge`]). The owner (the `Computer` in `computer-session`)
//! calls an [`AuditHook`] under the same lock that guards the machine, at the moments that matter:
//! after a control transition, periodically, and when the Computer closes. The implementation lives
//! in `computer-audit`, which depends on this crate and not the other way round.

use crate::{Digest, Event, Takeover};

/// Why the owner is asking the hook to persist now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flush {
    /// A control transition (or token revocation) just happened: persist before anything else.
    Transition,
    /// A periodic pass; may do nothing if there is nothing new and no anchor is due.
    Periodic,
    /// The Computer has been closed: persist everything, write the final sealed anchor.
    Seal,
}

/// Why a flush failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HookError {
    /// The sink is failing; events are retained in memory and the next flush retries. The owner
    /// keeps running (the machine's capacity limit still fails it closed eventually).
    Degraded(String),
    /// The sink has been failing for longer than it tolerates, or the durable record is
    /// inconsistent: the owner should close the Computer rather than run unaudited.
    Fatal(String),
}

impl std::fmt::Display for HookError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HookError::Degraded(m) => write!(f, "audit degraded: {m}"),
            HookError::Fatal(m) => write!(f, "audit failed: {m}"),
        }
    }
}

impl std::error::Error for HookError {}

/// The newest anchor a hook has published.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnchorSummary {
    /// Position of the anchor in its own series, from 0.
    pub seq: u64,
    /// Number of events the anchor covers.
    pub size: u64,
    /// The chain head it commits to.
    pub head: Digest,
    /// Wall-clock time of signing, milliseconds since the Unix epoch.
    pub wall_ms: u64,
    /// Whether this is the final, sealing anchor.
    pub sealed: bool,
}

/// Makes a machine's audit log durable and anchored.
pub trait AuditHook: Send {
    /// Persists the machine's undrained events (without losing them on failure), publishes an anchor
    /// if the policy says one is due, and acknowledges what is durable.
    fn flush(&mut self, machine: &mut Takeover, why: Flush) -> Result<(), HookError>;

    /// Every event already acknowledged out of the machine's memory, oldest first, read back from
    /// the durable record (for the audit endpoint).
    fn persisted(&self) -> Result<Vec<Event>, HookError>;

    /// The newest anchor published, if any.
    fn last_anchor(&self) -> Option<AnchorSummary>;
}
