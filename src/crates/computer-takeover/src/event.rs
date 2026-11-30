//! The append-only, hash-chained audit log.
//!
//! Each [`Event`] commits to the previous event's digest, so editing, removing, reordering or
//! splicing in an event breaks every digest after it. The first event's `prev` is a genesis digest
//! derived from a caller-chosen *context* string (the Computer id), so a log cannot be moved onto
//! another Computer. Truncating the *tail* of a log is not detectable from the log alone: whoever
//! consumes a log must keep the head digest somewhere the log's writer cannot rewrite.

use crate::types::{Digest, Epoch, Op, State};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

const EVENT_DOMAIN: &[u8] = b"ptyktos.computer-takeover.event.v1";
const GENESIS_DOMAIN: &[u8] = b"ptyktos.computer-takeover.genesis.v1";

/// How an operation ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The operation applied. `from -> to` is the state change.
    Applied,
    /// The operation was refused; the state did not change. The code is [`crate::Refusal::code`].
    Denied(String),
}

/// One audit record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    /// Position in the log, starting at 0. Continues across drains.
    pub seq: u64,
    /// Milliseconds on the machine's own monotonic clock (not wall time).
    pub at_ms: u64,
    /// What was attempted.
    pub op: Op,
    /// Applied or denied.
    pub outcome: Outcome,
    /// State before.
    pub from: State,
    /// State after (equal to `from` when denied).
    pub to: State,
    /// The epoch after this event.
    pub epoch: Epoch,
    /// Who did it (`agent`, `human:<id>`, `operator:<id>`, `system`).
    pub actor: String,
    /// Bounded free text.
    pub detail: String,
    /// Digest of the previous event (the genesis digest for seq 0).
    pub prev: Digest,
    /// SHA-256 over every field above, domain-separated and length-prefixed.
    pub hash: Digest,
}

fn put_str(h: &mut Sha256, s: &str) {
    // Lengths are bounded far below u32::MAX by the callers; saturate rather than wrap if not.
    let len = u32::try_from(s.len()).unwrap_or(u32::MAX);
    h.update(len.to_be_bytes());
    h.update(s.as_bytes());
}

impl Event {
    /// Recomputes the digest this event should carry.
    pub fn compute_hash(&self) -> Digest {
        let mut h = Sha256::new();
        h.update(EVENT_DOMAIN);
        h.update(self.prev.0);
        h.update(self.seq.to_be_bytes());
        h.update(self.at_ms.to_be_bytes());
        h.update([self.op.tag(), self.from.tag(), self.to.tag()]);
        match &self.outcome {
            Outcome::Applied => h.update([0u8]),
            Outcome::Denied(code) => {
                h.update([1u8]);
                put_str(&mut h, code);
            }
        }
        h.update(self.epoch.to_be_bytes());
        put_str(&mut h, &self.actor);
        put_str(&mut h, &self.detail);
        Digest(h.finalize().into())
    }
}

/// The digest an empty log starts from, bound to `context`.
pub fn genesis(context: &str) -> Digest {
    let mut h = Sha256::new();
    h.update(GENESIS_DOMAIN);
    put_str(&mut h, context);
    Digest(h.finalize().into())
}

/// Why a chain failed verification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChainError {
    /// Index into the slice that was verified.
    pub index: usize,
    /// What was wrong.
    pub reason: &'static str,
}

impl std::fmt::Display for ChainError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "audit chain broken at index {}: {}",
            self.index, self.reason
        )
    }
}

impl std::error::Error for ChainError {}

/// Verifies a complete log from its first event. Returns the head digest.
pub fn verify_chain(context: &str, events: &[Event]) -> Result<Digest, ChainError> {
    verify_segment(genesis(context), 0, events)
}

/// Verifies a contiguous segment that starts after `prev` at sequence number `first_seq` (for a log
/// that was drained in pieces). Checks hashes, links, sequence continuity, state continuity,
/// monotone time, and that the epoch rises exactly when the state changes. Returns the head digest
/// (`prev` for an empty segment).
pub fn verify_segment(
    prev: Digest,
    first_seq: u64,
    events: &[Event],
) -> Result<Digest, ChainError> {
    let mut expect_prev = prev;
    let mut expect_seq = first_seq;
    let mut last: Option<&Event> = None;
    for (index, e) in events.iter().enumerate() {
        let bad = |reason| Err(ChainError { index, reason });
        if e.prev != expect_prev {
            return bad("previous-digest link does not match");
        }
        if e.seq != expect_seq {
            return bad("sequence number is not contiguous");
        }
        if e.compute_hash() != e.hash {
            return bad("event digest does not match its content");
        }
        if let Some(p) = last {
            if e.from != p.to {
                return bad("state does not continue from the previous event");
            }
            if e.at_ms < p.at_ms {
                return bad("time went backwards");
            }
            let changed = e.from != e.to;
            if changed && e.epoch <= p.epoch {
                return bad("state changed but the epoch did not increase");
            }
            if !changed && e.epoch != p.epoch {
                return bad("epoch changed without a state change");
            }
        }
        if matches!(e.outcome, Outcome::Denied(_)) && e.from != e.to {
            return bad("a denied event changed the state");
        }
        expect_prev = e.hash;
        expect_seq = match expect_seq.checked_add(1) {
            Some(n) => n,
            None => return bad("sequence overflow"),
        };
        last = Some(e);
    }
    Ok(expect_prev)
}
