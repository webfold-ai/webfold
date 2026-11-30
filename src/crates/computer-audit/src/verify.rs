//! Verification of a durable audit log against its signed external anchors.
//!
//! [`verify_with_anchor`] answers one question: *is this log exactly the history the anchors
//! attest to, with nothing cut off, replaced, reordered or invented?* It checks, in this order:
//!
//! 1. **The chain** (`computer_takeover::verify_chain`): hashes, links, contiguous sequence
//!    numbers, state continuity, monotone time, epoch discipline. Catches edits, bit flips,
//!    removals in the middle, reordering and splicing of events.
//! 2. **The anchor series**: every anchor is signed by a trusted key, names this Computer, has the
//!    next sequence number, links to the previous anchor's digest, and never moves size, epoch or
//!    time backwards. Catches forged, foreign, reordered, duplicated and deleted-in-the-middle
//!    anchors.
//! 3. **Log against anchors**: the log must be at least as long as every anchor says, and the event
//!    at each anchored size must carry exactly the anchored head, epoch and state. Catches
//!    truncation of the tail (including "before the last anchor"), and a history rewritten or
//!    forked behind an anchor.
//! 4. **The seal**: after a final anchor the log must end, at that size, in the `Close` event.
//! 5. **Staleness**: no more events behind the newest anchor than the writer promised
//!    (`max-unanchored`). Catches deletion of the newest anchors while the log keeps growing.
//! 6. **The witness** (optional): an earlier verification's `(anchor seq, digest)` must still be in
//!    the series. Catches a *consistent* rollback (newest anchors and the log tail removed
//!    together), which no single snapshot can show.
//!
//! What it cannot see, by construction: changes to events after the newest anchor (bounded by the
//! policy), and anything done by someone who holds both the log, the anchors and the signing key.

use crate::anchor::{parse_anchor_file, AnchorTrigger, SignedAnchor};
use crate::appendfile::read_if_exists;
use crate::error::AuditError;
use crate::keys::VerifierKey;
use crate::sink::{parse_log, ParsedLog};
use crate::trust::{KeyRejection, TrustSet};
use crate::util::hex;
use computer_takeover::{genesis, verify_chain, Digest, Op, State};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::Path;

/// Coarse classes of failure, one CLI exit code each (see the `computer-audit` binary).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureClass {
    /// The log's own chain is broken (edit, bit flip, reorder, splice, gap).
    Chain,
    /// The log is shorter than an anchor or a seal says.
    Truncation,
    /// An anchor is forged, foreign, reordered or inconsistent with its neighbours.
    AnchorInvalid,
    /// Anchors are missing, stale or rolled back.
    AnchorMissing,
    /// A valid anchor contradicts the log's content.
    Mismatch,
    /// Nothing is wrong, but the Computer's record was never sealed (a crash, or still running).
    NotSealed,
}

/// Why verification failed. Each variant names the evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerifyError {
    /// The log has no complete header.
    LogHeaderMissing,
    /// The log belongs to a different Computer than expected.
    ContextMismatch {
        /// What the log's header says.
        found: String,
        /// What the caller expected.
        expected: String,
    },
    /// A record in the log is damaged beyond reading (not a torn tail).
    LogUnreadable {
        /// Byte offset of the record.
        offset: u64,
        /// What is wrong with it.
        why: String,
    },
    /// An anchor record is damaged beyond reading.
    AnchorUnreadable {
        /// Byte offset of the record.
        offset: u64,
        /// What is wrong with it.
        why: String,
    },
    /// The hash chain is broken at `index`.
    LogChainBroken {
        /// Event index.
        index: usize,
        /// What failed.
        reason: String,
    },
    /// There are events but no anchors at all.
    NoAnchors {
        /// How many events the log has.
        events: u64,
    },
    /// No trusted key signed the anchor at `index`.
    AnchorSignature {
        /// Position in the anchor file.
        index: usize,
    },
    /// A trusted key signed the anchor at `index`, but not within the window in which that key is
    /// believed (see [`crate::TrustSet`]): the key was revoked, retired or not yet in service.
    AnchorKeyRejected {
        /// Position in the anchor file.
        index: usize,
        /// Why the key was not believed at the anchor's time.
        reason: KeyRejection,
    },
    /// The anchor at `index` is for another Computer.
    AnchorWrongComputer {
        /// Position in the anchor file.
        index: usize,
        /// The Computer it names.
        found: String,
    },
    /// Anchor sequence numbers skip: `found` where `expected` belonged.
    AnchorGap {
        /// Position in the anchor file.
        index: usize,
        /// The number that belonged there.
        expected: u64,
        /// The number found.
        found: u64,
    },
    /// An anchor sequence number repeats or goes backwards.
    AnchorOutOfOrder {
        /// Position in the anchor file.
        index: usize,
        /// The number that belonged there.
        expected: u64,
        /// The number found.
        found: u64,
    },
    /// The anchor at `index` does not link to its predecessor.
    AnchorChainBroken {
        /// Position in the anchor file.
        index: usize,
    },
    /// An anchor's size, epoch or time is below its predecessor's.
    AnchorRegressed {
        /// Position in the anchor file.
        index: usize,
    },
    /// An anchor follows the final (sealing) anchor.
    AnchorAfterSeal {
        /// Position in the anchor file.
        index: usize,
    },
    /// The log is shorter than an anchor attests: its tail was cut off.
    LogShorterThanAnchor {
        /// The newest anchor that is beyond the log.
        anchor_seq: u64,
        /// How many events it covers.
        anchored_size: u64,
        /// How many events the log has.
        log_events: u64,
        /// How many anchors are beyond the log.
        anchors_beyond: usize,
    },
    /// The log's event at the anchored size does not carry the anchored head: history before the
    /// anchor was rewritten, replaced or forked.
    AnchorHeadMismatch {
        /// The anchor.
        anchor_seq: u64,
        /// Its size.
        size: u64,
    },
    /// The anchored epoch or state disagrees with the log.
    AnchorStateMismatch {
        /// The anchor.
        anchor_seq: u64,
    },
    /// The sealed record is violated.
    SealViolation {
        /// What is wrong.
        what: &'static str,
    },
    /// More events sit behind the newest anchor than its writer promised.
    StaleAnchors {
        /// Events behind the newest anchor.
        unanchored: u64,
        /// What was allowed.
        allowed: u64,
    },
    /// A previously witnessed anchor is no longer in the series.
    AnchorRollback {
        /// The sequence number the witness saw.
        witness_seq: u64,
        /// The newest sequence number now (`None` if there are no anchors).
        newest_seq: Option<u64>,
        /// Whether the series still reaches that number but with different content.
        replaced: bool,
    },
    /// Consistent, but the Computer's record is not sealed (and sealing was required).
    NotSealed,
}

impl VerifyError {
    /// The failure class.
    pub fn class(&self) -> FailureClass {
        use VerifyError::*;
        match self {
            LogHeaderMissing
            | ContextMismatch { .. }
            | LogChainBroken { .. }
            | LogUnreadable { .. } => FailureClass::Chain,
            LogShorterThanAnchor { .. } | SealViolation { .. } => FailureClass::Truncation,
            AnchorSignature { .. }
            | AnchorKeyRejected { .. }
            | AnchorWrongComputer { .. }
            | AnchorOutOfOrder { .. }
            | AnchorChainBroken { .. }
            | AnchorRegressed { .. }
            | AnchorAfterSeal { .. }
            | AnchorUnreadable { .. } => FailureClass::AnchorInvalid,
            NoAnchors { .. } | AnchorGap { .. } | StaleAnchors { .. } | AnchorRollback { .. } => {
                FailureClass::AnchorMissing
            }
            AnchorHeadMismatch { .. } | AnchorStateMismatch { .. } => FailureClass::Mismatch,
            NotSealed => FailureClass::NotSealed,
        }
    }

    /// A stable machine-readable code.
    pub fn code(&self) -> &'static str {
        use VerifyError::*;
        match self {
            LogHeaderMissing => "log_header_missing",
            ContextMismatch { .. } => "context_mismatch",
            LogChainBroken { .. } => "log_chain_broken",
            LogUnreadable { .. } => "log_unreadable",
            AnchorUnreadable { .. } => "anchor_unreadable",
            NoAnchors { .. } => "no_anchors",
            AnchorSignature { .. } => "anchor_signature",
            AnchorKeyRejected { reason, .. } => match reason {
                KeyRejection::Revoked { .. } => "anchor_key_revoked",
                KeyRejection::Expired { .. } => "anchor_key_expired",
                KeyRejection::NotYetValid { .. } => "anchor_key_not_yet_valid",
            },
            AnchorWrongComputer { .. } => "anchor_wrong_computer",
            AnchorGap { .. } => "anchor_gap",
            AnchorOutOfOrder { .. } => "anchor_out_of_order",
            AnchorChainBroken { .. } => "anchor_chain_broken",
            AnchorRegressed { .. } => "anchor_regressed",
            AnchorAfterSeal { .. } => "anchor_after_seal",
            LogShorterThanAnchor { .. } => "log_shorter_than_anchor",
            AnchorHeadMismatch { .. } => "anchor_head_mismatch",
            AnchorStateMismatch { .. } => "anchor_state_mismatch",
            SealViolation { .. } => "seal_violation",
            StaleAnchors { .. } => "stale_anchors",
            AnchorRollback { .. } => "anchor_rollback",
            NotSealed => "not_sealed",
        }
    }
}

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use VerifyError::*;
        match self {
            LogHeaderMissing => f.write_str("the log has no header"),
            ContextMismatch { found, expected } => {
                write!(f, "the log is for Computer {found:?}, expected {expected:?}")
            }
            LogChainBroken { index, reason } => {
                write!(f, "the log's hash chain is broken at event {index}: {reason}")
            }
            LogUnreadable { offset, why } => {
                write!(f, "the log has an unreadable record at byte {offset}: {why}")
            }
            AnchorUnreadable { offset, why } => {
                write!(f, "the anchor file has an unreadable record at byte {offset}: {why}")
            }
            NoAnchors { events } => write!(f, "the log has {events} events and there are no anchors"),
            AnchorSignature { index } => {
                write!(f, "anchor {index} is not signed by a trusted key (forged or wrong key)")
            }
            AnchorKeyRejected { index, reason } => match reason {
                KeyRejection::Revoked { revoked_at_ms } => write!(
                    f,
                    "anchor {index} was signed by a key that is revoked from {revoked_at_ms} ms on"
                ),
                KeyRejection::Expired { valid_until_ms } => write!(
                    f,
                    "anchor {index} was signed by a key whose window closed at {valid_until_ms} ms (rotated out)"
                ),
                KeyRejection::NotYetValid { valid_from_ms } => write!(
                    f,
                    "anchor {index} was signed by a key that is only valid from {valid_from_ms} ms"
                ),
            },
            AnchorWrongComputer { index, found } => {
                write!(f, "anchor {index} is for another Computer ({found:?})")
            }
            AnchorGap { index, expected, found } => write!(
                f,
                "anchors skip: position {index} should be anchor {expected} but is {found}"
            ),
            AnchorOutOfOrder { index, expected, found } => write!(
                f,
                "anchors are out of order: position {index} should be anchor {expected} but is {found}"
            ),
            AnchorChainBroken { index } => {
                write!(f, "anchor {index} does not link to the anchor before it")
            }
            AnchorRegressed { index } => {
                write!(f, "anchor {index} moves size, epoch or time backwards")
            }
            AnchorAfterSeal { index } => write!(f, "anchor {index} follows the final anchor"),
            LogShorterThanAnchor {
                anchor_seq,
                anchored_size,
                log_events,
                anchors_beyond,
            } => write!(
                f,
                "the log has {log_events} events but anchor {anchor_seq} attests {anchored_size} \
                 ({anchors_beyond} anchor(s) are beyond the log): the tail was cut off"
            ),
            AnchorHeadMismatch { anchor_seq, size } => write!(
                f,
                "the log does not carry anchor {anchor_seq}'s head at event {size}: history before it was rewritten"
            ),
            AnchorStateMismatch { anchor_seq } => {
                write!(f, "anchor {anchor_seq}'s epoch or state disagrees with the log")
            }
            SealViolation { what } => write!(f, "the sealed record is violated: {what}"),
            StaleAnchors { unanchored, allowed } => write!(
                f,
                "{unanchored} events lie behind the newest anchor but at most {allowed} were promised: \
                 newer anchors are missing"
            ),
            AnchorRollback {
                witness_seq,
                newest_seq,
                replaced,
            } => {
                if *replaced {
                    write!(f, "the anchor at position {witness_seq} is not the one previously witnessed")
                } else {
                    write!(
                        f,
                        "anchor {witness_seq} was witnessed before but the series now ends at {}",
                        newest_seq.map_or_else(|| "nothing".to_string(), |n| n.to_string())
                    )
                }
            }
            NotSealed => f.write_str("the record is consistent but not sealed"),
        }
    }
}

impl std::error::Error for VerifyError {}

/// What an earlier successful verification saw: the ratchet that makes a consistent rollback of the
/// anchors visible. Keep it somewhere neither the Computer nor the log's operator can rewrite.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Witness {
    /// The Computer.
    pub computer: String,
    /// The newest anchor's sequence number.
    pub anchor_seq: u64,
    /// Hex of that anchor's digest.
    pub anchor_digest: String,
    /// Events it covered.
    pub size: u64,
}

/// Options for [`verify_with_anchor`].
#[derive(Clone, Debug)]
pub struct VerifyOptions {
    /// Keys trusted to have signed anchors, with no time limit (a bare public key).
    pub trusted: Vec<VerifierKey>,
    /// Keys with validity windows, revocations and a rotation chain. Used together with
    /// `trusted`: a key in both counts with the window given here.
    pub trust: Option<TrustSet>,
    /// Treat a log with events but no anchors as a failure (default true).
    pub require_anchors: bool,
    /// Fail with [`VerifyError::NotSealed`] unless the record is sealed.
    pub require_sealed: bool,
    /// Override the allowed number of events behind the newest anchor (default: the anchor's own
    /// `max-unanchored` promise).
    pub max_unanchored: Option<u64>,
    /// An earlier verification's witness.
    pub witness: Option<Witness>,
    /// The Computer the caller expects the log to be for.
    pub expect_computer: Option<String>,
}

impl VerifyOptions {
    /// Defaults with the given trusted keys.
    pub fn new(trusted: Vec<VerifierKey>) -> Self {
        Self {
            trusted,
            trust: None,
            require_anchors: true,
            require_sealed: false,
            max_unanchored: None,
            witness: None,
            expect_computer: None,
        }
    }
}

impl VerifyOptions {
    /// Defaults with a [`TrustSet`] (pinned keys with windows, rotation notes, revocations).
    pub fn with_trust(trust: TrustSet) -> Self {
        let mut o = Self::new(Vec::new());
        o.trust = Some(trust);
        o
    }

    fn effective_trust(&self) -> TrustSet {
        let mut t = self.trust.clone().unwrap_or_default();
        for k in &self.trusted {
            t.pin_if_absent(k);
        }
        t
    }
}

/// The result of a successful verification.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct VerifyReport {
    /// The Computer.
    pub computer: String,
    /// Events in the log.
    pub events: u64,
    /// The log's chain head.
    pub head: Digest,
    /// Anchors verified.
    pub anchors: u64,
    /// The newest anchor's sequence number.
    pub newest_anchor_seq: Option<u64>,
    /// Events the newest anchor covers.
    pub anchored_size: u64,
    /// Events behind the newest anchor: the window no anchor protects yet.
    pub unanchored_tail: u64,
    /// Whether the record is sealed (final anchor, ending in the `Close` event).
    pub sealed: bool,
    /// Bytes of an unterminated final fragment in the log (a crash during an append), ignored.
    pub log_torn_tail_bytes: u64,
    /// The same for the anchor file.
    pub anchors_torn_tail_bytes: u64,
    /// The witness to store for next time.
    pub witness: Option<Witness>,
}

fn bad_chain(e: computer_takeover::ChainError) -> VerifyError {
    VerifyError::LogChainBroken {
        index: e.index,
        reason: e.reason.to_string(),
    }
}

/// Verifies `log` against `anchors`. See the module documentation for the checks and their order.
pub fn verify_with_anchor(
    log: &ParsedLog,
    anchors: &[SignedAnchor],
    opts: &VerifyOptions,
) -> Result<VerifyReport, VerifyError> {
    let context = log
        .context
        .as_deref()
        .ok_or(VerifyError::LogHeaderMissing)?;
    if let Some(expected) = &opts.expect_computer {
        if expected != context {
            return Err(VerifyError::ContextMismatch {
                found: context.to_string(),
                expected: expected.clone(),
            });
        }
    }
    // 1. The chain.
    let head = verify_chain(context, &log.events).map_err(bad_chain)?;
    let n = log.events.len() as u64;
    let torn = log.torn.map_or(0, |(_, len)| len);

    // 2. The anchor series.
    if anchors.is_empty() && opts.require_anchors && n > 0 {
        return Err(VerifyError::NoAnchors { events: n });
    }
    let trust = opts.effective_trust();
    for (i, a) in anchors.iter().enumerate() {
        let x = &a.anchor;
        match a.verify_in(&trust) {
            Ok(()) => {}
            Err(None) => return Err(VerifyError::AnchorSignature { index: i }),
            Err(Some(reason)) => return Err(VerifyError::AnchorKeyRejected { index: i, reason }),
        }
        if x.computer != context {
            return Err(VerifyError::AnchorWrongComputer {
                index: i,
                found: x.computer.clone(),
            });
        }
        let expected = i as u64;
        if x.seq > expected {
            return Err(VerifyError::AnchorGap {
                index: i,
                expected,
                found: x.seq,
            });
        }
        if x.seq < expected {
            return Err(VerifyError::AnchorOutOfOrder {
                index: i,
                expected,
                found: x.seq,
            });
        }
        match i.checked_sub(1).and_then(|p| anchors.get(p)) {
            None => {
                if x.prev.is_some() {
                    return Err(VerifyError::AnchorChainBroken { index: i });
                }
            }
            Some(p) => {
                if x.prev != Some(p.anchor.digest()) {
                    return Err(VerifyError::AnchorChainBroken { index: i });
                }
                if x.size < p.anchor.size
                    || x.epoch < p.anchor.epoch
                    || x.time_ms < p.anchor.time_ms
                {
                    return Err(VerifyError::AnchorRegressed { index: i });
                }
                if p.anchor.trigger == AnchorTrigger::Final {
                    return Err(VerifyError::AnchorAfterSeal { index: i });
                }
            }
        }
    }

    // 3. The log against the anchors.
    let beyond: Vec<&SignedAnchor> = anchors.iter().filter(|a| a.anchor.size > n).collect();
    if let Some(newest) = beyond.last() {
        return Err(VerifyError::LogShorterThanAnchor {
            anchor_seq: newest.anchor.seq,
            anchored_size: newest.anchor.size,
            log_events: n,
            anchors_beyond: beyond.len(),
        });
    }
    for a in anchors {
        let x = &a.anchor;
        let at = usize::try_from(x.size)
            .ok()
            .and_then(|s| s.checked_sub(1))
            .and_then(|i| log.events.get(i));
        match at {
            None => {
                // A size of zero attests an empty log: the head must be the genesis digest.
                if x.size != 0 || x.head != genesis(context) {
                    return Err(VerifyError::AnchorHeadMismatch {
                        anchor_seq: x.seq,
                        size: x.size,
                    });
                }
            }
            Some(e) => {
                if e.hash != x.head {
                    return Err(VerifyError::AnchorHeadMismatch {
                        anchor_seq: x.seq,
                        size: x.size,
                    });
                }
                if e.epoch != x.epoch || e.to != x.state {
                    return Err(VerifyError::AnchorStateMismatch { anchor_seq: x.seq });
                }
            }
        }
    }

    // 4. The seal.
    let newest = anchors.last().map(|a| &a.anchor);
    let sealed = newest.is_some_and(|x| x.trigger == AnchorTrigger::Final);
    if let (true, Some(x)) = (sealed, newest) {
        if n > x.size {
            return Err(VerifyError::SealViolation {
                what: "events follow the sealing anchor",
            });
        }
        if torn > 0 {
            return Err(VerifyError::SealViolation {
                what: "bytes follow the sealing anchor's last event",
            });
        }
        let ends_closed = log
            .events
            .last()
            .is_some_and(|e| e.op == Op::Close && e.to == State::Closed);
        if !ends_closed || x.state != State::Closed {
            return Err(VerifyError::SealViolation {
                what: "the sealing anchor does not cover a Close event",
            });
        }
    }

    // 5. Staleness.
    let anchored_size = newest.map_or(0, |x| x.size);
    let unanchored = n - anchored_size;
    if let Some(x) = newest {
        let allowed = opts.max_unanchored.unwrap_or(x.max_unanchored);
        if unanchored > allowed {
            return Err(VerifyError::StaleAnchors {
                unanchored,
                allowed,
            });
        }
    }

    // 6. The witness.
    if let Some(w) = opts.witness.as_ref().filter(|w| w.computer == context) {
        match usize::try_from(w.anchor_seq)
            .ok()
            .and_then(|i| anchors.get(i))
        {
            None => {
                return Err(VerifyError::AnchorRollback {
                    witness_seq: w.anchor_seq,
                    newest_seq: newest.map(|x| x.seq),
                    replaced: false,
                })
            }
            Some(a) if hex(&a.anchor.digest()) != w.anchor_digest => {
                return Err(VerifyError::AnchorRollback {
                    witness_seq: w.anchor_seq,
                    newest_seq: newest.map(|x| x.seq),
                    replaced: true,
                })
            }
            Some(_) => {}
        }
    }

    if opts.require_sealed && !sealed {
        return Err(VerifyError::NotSealed);
    }
    Ok(VerifyReport {
        computer: context.to_string(),
        events: n,
        head,
        anchors: anchors.len() as u64,
        newest_anchor_seq: newest.map(|x| x.seq),
        anchored_size,
        unanchored_tail: unanchored,
        sealed,
        log_torn_tail_bytes: torn,
        anchors_torn_tail_bytes: 0,
        witness: anchors.last().map(|a| Witness {
            computer: context.to_string(),
            anchor_seq: a.anchor.seq,
            anchor_digest: hex(&a.anchor.digest()),
            size: a.anchor.size,
        }),
    })
}

/// Why [`verify_files`] could not reach a verdict, or what it concluded.
#[derive(Debug)]
pub enum FileVerifyError {
    /// An input could not be read or parsed (not evidence of tampering by itself: a damaged file is
    /// reported as such, with its byte offset).
    Input(AuditError),
    /// The inputs were read and the verdict is a failure.
    Failed(VerifyError),
}

impl fmt::Display for FileVerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FileVerifyError::Input(e) => e.fmt(f),
            FileVerifyError::Failed(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for FileVerifyError {}

/// Reads the log and anchor files and verifies them. A missing anchor file counts as no anchors; a
/// torn final fragment in either is tolerated and reported. A damaged record anywhere else is an
/// input error naming the byte offset.
pub fn verify_files(
    log_path: &Path,
    anchors_path: &Path,
    opts: &VerifyOptions,
) -> Result<VerifyReport, FileVerifyError> {
    let bytes = read_if_exists(log_path)
        .map_err(FileVerifyError::Input)?
        .ok_or_else(|| {
            FileVerifyError::Input(AuditError::io(
                log_path,
                std::io::Error::from(std::io::ErrorKind::NotFound),
            ))
        })?;
    let log = parse_log(log_path, &bytes).map_err(|e| match e {
        AuditError::Corrupt { offset, why, .. } => {
            FileVerifyError::Failed(VerifyError::LogUnreadable { offset, why })
        }
        AuditError::BadHeader { why, .. } => FileVerifyError::Failed(VerifyError::LogUnreadable {
            offset: 0,
            why: why.to_string(),
        }),
        other => FileVerifyError::Input(other),
    })?;
    let (anchors, anchors_torn) =
        match read_if_exists(anchors_path).map_err(FileVerifyError::Input)? {
            None => (Vec::new(), 0),
            Some(b) => {
                let p = parse_anchor_file(anchors_path, &b).map_err(|e| match e {
                    AuditError::Corrupt { offset, why, .. } => {
                        FileVerifyError::Failed(VerifyError::AnchorUnreadable { offset, why })
                    }
                    other => FileVerifyError::Input(other),
                })?;
                (p.anchors, p.torn.map_or(0, |(_, l)| l))
            }
        };
    let mut report = verify_with_anchor(&log, &anchors, opts).map_err(FileVerifyError::Failed)?;
    report.anchors_torn_tail_bytes = anchors_torn;
    Ok(report)
}
