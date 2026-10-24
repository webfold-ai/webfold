//! The crate's typed errors.

use crate::verify::VerifyError;
use std::fmt;
use std::io;
use std::path::PathBuf;

/// The durable record contradicts an external anchor, or is internally inconsistent in a way a
/// crash cannot explain. Whoever receives this must not continue the chain.
#[derive(Debug)]
pub struct TamperSuspected {
    /// The Computer whose record this is.
    pub computer: String,
    /// What was found.
    pub cause: VerifyError,
}

impl fmt::Display for TamperSuspected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "tamper suspected in the audit record of Computer {}: {}",
            self.computer, self.cause
        )
    }
}

impl std::error::Error for TamperSuspected {}

/// Everything that can go wrong persisting, anchoring, recovering or reading the audit record.
#[derive(Debug)]
pub enum AuditError {
    /// An I/O operation failed.
    Io {
        /// The file or directory.
        path: PathBuf,
        /// The cause.
        source: io::Error,
    },
    /// Another process (or another handle in this one) holds the single-writer lock.
    Locked {
        /// The lock file.
        path: PathBuf,
        /// What the holder wrote (its pid), if readable.
        holder: Option<String>,
    },
    /// A directory or key file is accessible to other users.
    InsecurePermissions {
        /// The path.
        path: PathBuf,
        /// Its mode.
        mode: u32,
    },
    /// The file does not start with a valid header.
    BadHeader {
        /// The file.
        path: PathBuf,
        /// What is wrong.
        why: &'static str,
    },
    /// The log belongs to another Computer.
    ContextMismatch {
        /// The file.
        path: PathBuf,
        /// The Computer the caller expected.
        expected: String,
        /// The one recorded in the file.
        found: String,
    },
    /// A record in the middle of the file is damaged (never a torn tail).
    Corrupt {
        /// The file.
        path: PathBuf,
        /// Byte offset of the record.
        offset: u64,
        /// What is wrong.
        why: String,
    },
    /// The file ends in a partially written record (a crash during an append).
    TornTail {
        /// The file.
        path: PathBuf,
        /// Byte offset where the partial record starts.
        offset: u64,
        /// How many bytes it has.
        len: u64,
    },
    /// The events do not form a valid chain (on open, or an append that does not continue the log).
    Chain {
        /// Index of the offending event within what was checked.
        index: usize,
        /// Why.
        reason: String,
    },
    /// An append would not continue the durable log (wrong sequence number or previous digest).
    Discontinuity {
        /// The sequence number the log expects next.
        expected_seq: u64,
        /// What the caller supplied.
        got_seq: u64,
    },
    /// A previous write or sync failed; the file's state is unknowable, so nothing more is written.
    Poisoned,
    /// The record is sealed (its Computer is closed); nothing may be appended.
    Sealed,
    /// A log or anchor series for this Computer already exists.
    AlreadyExists(PathBuf),
    /// A record is larger than the format allows.
    TooLarge,
    /// An earlier recovery found tamper and quarantined this record; an operator must clear it.
    Quarantined(PathBuf),
    /// See [`TamperSuspected`].
    TamperSuspected(Box<TamperSuspected>),
    /// A different anchor with the same sequence number already exists (split brain or forgery).
    AnchorConflict {
        /// The contested sequence number.
        seq: u64,
    },
    /// An anchor does not continue the series (gap, regression, broken previous-anchor link).
    AnchorOrder(String),
    /// An anchor could not be parsed.
    AnchorFormat(String),
    /// A key could not be loaded, parsed or used.
    Key(String),
    /// The receiver is missing events or anchors this sender believes it delivered (it lost data,
    /// or was restored from an older copy): it holds `expected_seq` of them. The sender starts
    /// over from the beginning; the receiver skips what it already has.
    ReceiverBehind {
        /// How many events (or anchors) the receiver holds.
        expected_seq: u64,
    },
    /// An HTTP exchange failed. `retryable` tells whether trying again can help.
    Http {
        /// What happened.
        why: String,
        /// Whether a retry is sensible (network error, timeout, 5xx) as opposed to a refusal (4xx).
        retryable: bool,
    },
}

impl AuditError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: io::Error) -> Self {
        AuditError::Io {
            path: path.into(),
            source,
        }
    }
}

impl fmt::Display for AuditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AuditError::Io { path, source } => write!(f, "{}: {source}", path.display()),
            AuditError::Locked { path, holder } => write!(
                f,
                "{} is locked by another writer{}",
                path.display(),
                holder.as_deref().map(|h| format!(" ({h})")).unwrap_or_default()
            ),
            AuditError::InsecurePermissions { path, mode } => write!(
                f,
                "{} is accessible to other users (mode {:o})",
                path.display(),
                mode & 0o7777
            ),
            AuditError::BadHeader { path, why } => {
                write!(f, "{}: bad header: {why}", path.display())
            }
            AuditError::ContextMismatch {
                path,
                expected,
                found,
            } => write!(
                f,
                "{} records Computer {found:?}, expected {expected:?}",
                path.display()
            ),
            AuditError::Corrupt { path, offset, why } => {
                write!(f, "{}: corrupt record at byte {offset}: {why}", path.display())
            }
            AuditError::TornTail { path, offset, len } => write!(
                f,
                "{}: torn final record ({len} bytes at byte {offset})",
                path.display()
            ),
            AuditError::Chain { index, reason } => {
                write!(f, "audit chain broken at event {index}: {reason}")
            }
            AuditError::Discontinuity {
                expected_seq,
                got_seq,
            } => write!(
                f,
                "append does not continue the log (expected seq {expected_seq}, got {got_seq})"
            ),
            AuditError::Poisoned => f.write_str("a previous write failed; the sink refuses more writes"),
            AuditError::Sealed => f.write_str("the audit record is sealed"),
            AuditError::AlreadyExists(p) => write!(f, "{} already exists", p.display()),
            AuditError::TooLarge => f.write_str("record too large"),
            AuditError::Quarantined(p) => write!(
                f,
                "{} was quarantined after suspected tampering; an operator must investigate and remove the marker",
                p.display()
            ),
            AuditError::TamperSuspected(t) => t.fmt(f),
            AuditError::AnchorConflict { seq } => {
                write!(f, "a different anchor with sequence number {seq} already exists")
            }
            AuditError::AnchorOrder(m) => write!(f, "anchor out of order: {m}"),
            AuditError::AnchorFormat(m) => write!(f, "malformed anchor: {m}"),
            AuditError::Key(m) => write!(f, "key: {m}"),
            AuditError::ReceiverBehind { expected_seq } => write!(
                f,
                "the receiver holds only {expected_seq} item(s): re-sending from the start"
            ),
            AuditError::Http { why, .. } => write!(f, "http: {why}"),
        }
    }
}

impl std::error::Error for AuditError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            AuditError::Io { source, .. } => Some(source),
            AuditError::TamperSuspected(t) => Some(t.as_ref()),
            _ => None,
        }
    }
}
