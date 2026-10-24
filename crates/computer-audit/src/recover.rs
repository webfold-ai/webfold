//! Crash recovery.
//!
//! A Computer does not survive a gateway restart, but its audit record must: after a crash the
//! durable log may end mid-record, may lack its `Close` event, may lack its final anchor. Recovery
//! brings each record to a sealed state **only if it is consistent with its external anchors**:
//!
//! * a torn final record is removed (reported in `<log>.repair-report`);
//! * the log is verified against the anchors with [`crate::verify_with_anchor`];
//! * if the log is shorter than an anchor, or contradicts one, recovery stops with
//!   [`AuditError::TamperSuspected`], writes `<log>.quarantined` and **appends nothing**: the chain
//!   is never silently continued over a record that has been cut or rewritten. The marker makes the
//!   refusal survive restarts until an operator removes it;
//! * otherwise the record is sealed: a `Close` event ("recovered after restart") and a final anchor.

use crate::anchor::{anchor_path, log_path, AnchorSink, FileAnchorSink};
use crate::appendfile::RepairReport;
use crate::error::{AuditError, TamperSuspected};
use crate::fsutil::{private_open, sync_dir};
use crate::keys::{KeyProvider, VerifierKey};
use crate::pipeline::{DurableAudit, DurableConfig};
use crate::sink::{AuditSink, FileAuditSink, ParsedLog};
use crate::util::WallClock;
use crate::verify::{verify_with_anchor, VerifyError, VerifyOptions, VerifyReport};
use computer_takeover::{AuditHook, Config as TakeoverConfig, Flush, State, Takeover};
use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The reason recorded when recovery closes a Computer that was alive at the crash.
pub const RECOVERY_CLOSE_REASON: &str = "recovered_after_restart";

/// What recovery did for one Computer.
#[derive(Debug)]
pub enum RecoveryOutcome {
    /// The record was already sealed and consistent.
    AlreadySealed(VerifyReport),
    /// The record was consistent and has now been sealed.
    Sealed {
        /// Verification of the record as found (before sealing).
        found: VerifyReport,
        /// Events appended by recovery (the `Close`, if the log lacked one).
        appended_events: usize,
        /// A torn final record that was removed, if any.
        repaired: Option<RepairReport>,
    },
}

/// Inputs shared by every recovery.
pub struct RecoverySetup {
    /// Keys trusted to have signed anchors, without a time limit.
    pub trusted: Vec<VerifierKey>,
    /// Keys with windows, rotations and revocations (used instead of `trusted` when present).
    pub trust: Option<crate::TrustSet>,
    /// The signer for the final anchor.
    pub key: Arc<dyn KeyProvider>,
    /// Anchor and failure policy for the sealing pass.
    pub cfg: DurableConfig,
    /// Wall clock.
    pub wall: Arc<dyn WallClock>,
    /// The arbiter's configuration (only used to rebuild a machine to close).
    pub takeover: TakeoverConfig,
}

fn quarantine_path(log: &Path) -> PathBuf {
    let mut n = log.as_os_str().to_os_string();
    n.push(".quarantined");
    PathBuf::from(n)
}

/// Whether a record was quarantined by an earlier recovery.
pub fn is_quarantined(log: &Path) -> bool {
    quarantine_path(log).exists()
}

fn quarantine(log: &Path, cause: &VerifyError) -> Result<(), AuditError> {
    let p = quarantine_path(log);
    let text = format!(
        "{{\"v\":1,\"cause\":\"{}\",\"detail\":{}}}\n",
        cause.code(),
        serde_json::to_string(&cause.to_string()).unwrap_or_else(|_| "\"\"".into())
    );
    let mut f = private_open(true)
        .open(&p)
        .map_err(|e| AuditError::io(&p, e))?;
    f.write_all(text.as_bytes())
        .and_then(|()| f.sync_all())
        .map_err(|e| AuditError::io(&p, e))?;
    if let Some(parent) = p.parent() {
        sync_dir(parent).map_err(|e| AuditError::io(parent, e))?;
    }
    Ok(())
}

/// Recovers one Computer's record. See the module documentation.
///
/// `anchors` is the already-opened anchor series for the Computer (its torn tail, if any, handled
/// by the caller with [`FileAnchorSink::open_repairing`]).
pub fn recover_and_seal(
    computer: &str,
    log: &Path,
    anchors: Box<dyn AnchorSink>,
    setup: &RecoverySetup,
) -> Result<RecoveryOutcome, AuditError> {
    if is_quarantined(log) {
        return Err(AuditError::Quarantined(quarantine_path(log)));
    }
    let suspect = |cause: VerifyError| -> AuditError {
        let _ = quarantine(log, &cause);
        AuditError::TamperSuspected(Box::new(TamperSuspected {
            computer: computer.to_string(),
            cause,
        }))
    };
    // A log that cannot even be opened strictly (apart from a torn tail) is damaged, not crashed.
    let (sink, repaired) = if log.exists() {
        match FileAuditSink::open_repairing(log, computer) {
            Ok(x) => x,
            Err(AuditError::Chain { index, reason }) => {
                return Err(suspect(VerifyError::LogChainBroken { index, reason }))
            }
            Err(AuditError::Corrupt { offset, why, .. }) => {
                return Err(suspect(VerifyError::LogUnreadable { offset, why }))
            }
            Err(AuditError::BadHeader { why, .. }) => {
                return Err(suspect(VerifyError::LogUnreadable {
                    offset: 0,
                    why: why.to_string(),
                }))
            }
            Err(AuditError::ContextMismatch {
                found, expected, ..
            }) => return Err(suspect(VerifyError::ContextMismatch { found, expected })),
            Err(e) => return Err(e),
        }
    } else {
        // No log at all: acceptable only if nothing was ever anchored for it.
        let existing = anchors.read_all()?;
        if let Some(newest) = existing.last() {
            return Err(suspect(VerifyError::LogShorterThanAnchor {
                anchor_seq: newest.anchor.seq,
                anchored_size: newest.anchor.size,
                log_events: 0,
                anchors_beyond: existing.len(),
            }));
        }
        (FileAuditSink::open(log, computer)?, None)
    };
    let events = sink.read_all()?;
    let parsed = ParsedLog {
        context: Some(computer.to_string()),
        good_len: 0,
        torn: None,
        events,
    };
    let all_anchors = anchors.read_all()?;
    let mut opts = match &setup.trust {
        Some(t) => VerifyOptions::with_trust(t.clone()),
        None => VerifyOptions::new(setup.trusted.clone()),
    };
    opts.require_anchors = true;
    opts.expect_computer = Some(computer.to_string());
    let found = verify_with_anchor(&parsed, &all_anchors, &opts).map_err(suspect)?;
    if found.sealed {
        return Ok(RecoveryOutcome::AlreadySealed(found));
    }
    let last = parsed.events.last().cloned();
    let mut audit = DurableAudit::resume(
        computer,
        Box::new(sink),
        anchors,
        setup.key.clone(),
        setup.cfg.clone(),
        setup.wall.clone(),
    )?;
    let appended = match last {
        Some(l) if l.to != State::Closed => {
            let mut machine =
                Takeover::recover_for_sealing(computer, setup.takeover.clone(), 0, &l).map_err(
                    |e| AuditError::Chain {
                        index: 0,
                        reason: e.to_string(),
                    },
                )?;
            machine
                .close(0, RECOVERY_CLOSE_REASON)
                .map_err(|e| AuditError::Chain {
                    index: 0,
                    reason: e.to_string(),
                })?;
            let n = machine.events().len();
            audit
                .flush(&mut machine, Flush::Seal)
                .map_err(|e| AuditError::Key(e.to_string()))?;
            n
        }
        // Already ends in Close (or is empty): only the final anchor is missing.
        _ => {
            audit.seal_existing()?;
            0
        }
    };
    Ok(RecoveryOutcome::Sealed {
        found,
        appended_events: appended,
        repaired,
    })
}

/// What [`recover_directory`] found.
#[derive(Debug, Default)]
pub struct DirectoryRecovery {
    /// Computers whose record was already sealed and consistent.
    pub already_sealed: Vec<String>,
    /// Computers whose record recovery sealed.
    pub sealed: Vec<String>,
    /// Computers whose record is suspected tampered with (quarantined; the chain was not continued).
    pub suspect: Vec<(String, AuditError)>,
    /// Computers that could not be examined (locked by a live writer, unreadable directory, ...).
    pub errors: Vec<(String, AuditError)>,
}

impl DirectoryRecovery {
    /// Whether any record is suspected tampered with.
    pub fn has_suspects(&self) -> bool {
        !self.suspect.is_empty()
    }
}

fn computer_ids(dir: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                if let Some(name) = e.file_name().to_str() {
                    if crate::sink::validate_context(name).is_ok() {
                        out.insert(name.to_string());
                    }
                }
            }
        }
    }
    out
}

/// Recovers every Computer found under `audit_dir` (logs) or `anchor_dir` (anchors). A Computer
/// whose anchors exist but whose log is gone is suspect; so is one with anchors but a shorter log.
pub fn recover_directory(
    audit_dir: &Path,
    anchor_dir: &Path,
    setup: &RecoverySetup,
) -> DirectoryRecovery {
    let mut out = DirectoryRecovery::default();
    let mut ids = computer_ids(audit_dir);
    ids.extend(computer_ids(anchor_dir));
    for id in ids {
        let log = log_path(audit_dir, &id);
        let anchors = match FileAnchorSink::open_repairing(&anchor_path(anchor_dir, &id)) {
            Ok((a, _)) => a,
            Err(e) => {
                out.errors.push((id, e));
                continue;
            }
        };
        match recover_and_seal(&id, &log, Box::new(anchors), setup) {
            Ok(RecoveryOutcome::AlreadySealed(_)) => out.already_sealed.push(id),
            Ok(RecoveryOutcome::Sealed { .. }) => out.sealed.push(id),
            Err(e @ (AuditError::TamperSuspected(_) | AuditError::Quarantined(_))) => {
                out.suspect.push((id, e));
            }
            Err(e) => out.errors.push((id, e)),
        }
    }
    out
}
