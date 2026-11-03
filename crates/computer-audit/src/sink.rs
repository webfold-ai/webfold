//! [`AuditSink`]: where drained audit events become durable. [`FileAuditSink`] is the local,
//! `fsync`ed, locked, torn-record-safe implementation; [`MemoryAuditSink`] is the reference
//! implementation for tests; `HttpAuditSink` (module `http`) ships batches to an external service.
//!
//! **File format.** One header line, then one JSON [`Event`] per line:
//!
//! ```text
//! {"v":1,"kind":"computer-audit-log","context":"<computer id>"}
//! {"seq":0,"at_ms":0,"op":"create",...,"prev":"<genesis>","hash":"..."}
//! ```
//!
//! Nothing in a line needs its own checksum: every field of an event is covered by the event's
//! chain hash, so a flipped bit anywhere in the body either breaks the JSON (reported with its byte
//! offset) or breaks the chain (reported by event index). The header's `context` is covered because
//! it is hashed into the chain's genesis digest.

use crate::appendfile::{split_lines, AppendFile, RepairReport};
use crate::error::AuditError;
use computer_takeover::{genesis, verify_chain, verify_segment, Digest, Event, State};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The log format version written in the header.
pub const LOG_VERSION: u32 = 1;
/// Longest event line accepted (events are bounded far below this).
pub(crate) const MAX_LINE: usize = 64 * 1024;
/// Most bytes written by one `append`.
pub const MAX_BATCH_BYTES: usize = 8 * 1024 * 1024;
const LOG_KIND: &str = "computer-audit-log";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    v: u32,
    kind: String,
    context: String,
}

/// Where a sink's durable record ends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tail {
    /// The sequence number the next event must carry.
    pub next_seq: u64,
    /// The digest the next event must link to (the genesis digest for an empty log).
    pub head: Digest,
}

/// Durable destination for audit events.
pub trait AuditSink: Send {
    /// Makes `events` durable. They must continue the sink's chain exactly (sequence number,
    /// previous digest, every digest, state continuity) or nothing is written. `Ok` means durable:
    /// on `Err` none of the events are part of the record.
    fn append(&mut self, events: &[Event]) -> Result<(), AuditError>;

    /// Where the durable record ends.
    fn tail(&self) -> Tail;

    /// The newest durable event.
    fn last_event(&self) -> Option<Event>;

    /// Every durable event, oldest first, read back from the medium.
    fn read_all(&self) -> Result<Vec<Event>, AuditError>;

    /// Positions a *remote* sink after `last`, an event it was already given in an earlier run
    /// (the shipper resumes from a persisted offset). Local sinks know where they are; the
    /// default does nothing.
    fn resume_after(&mut self, _last: &Event) -> Result<(), AuditError> {
        Ok(())
    }

    /// Forgets how far this remote sink got, so the next batch may start at the genesis event
    /// (the receiver said it is behind). Local sinks ignore it.
    fn rewind(&mut self) {}
}

/// Rejects a context (Computer id) that would not survive the log header or an anchor origin line.
pub fn validate_context(context: &str) -> Result<(), AuditError> {
    let ok = !context.is_empty()
        && context.len() <= 128
        && context
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if ok {
        Ok(())
    } else {
        Err(AuditError::BadHeader {
            path: PathBuf::new(),
            why: "context must be 1..=128 characters of [A-Za-z0-9._-]",
        })
    }
}

pub(crate) fn header_line(context: &str) -> Result<String, AuditError> {
    validate_context(context)?;
    let h = Header {
        v: LOG_VERSION,
        kind: LOG_KIND.to_string(),
        context: context.to_string(),
    };
    let mut line = serde_json::to_string(&h).map_err(|_| AuditError::TooLarge)?;
    line.push('\n');
    Ok(line)
}

/// A parsed log file: syntax only. Chain verification is separate ([`verify_chain`]).
#[derive(Debug)]
pub struct ParsedLog {
    /// The Computer id from the header (`None` when not even a complete header line exists).
    pub context: Option<String>,
    /// The events, in file order.
    pub events: Vec<Event>,
    /// Length of the well-formed prefix.
    pub good_len: u64,
    /// `(offset, length)` of an unterminated final fragment (a crash during an append).
    pub torn: Option<(u64, u64)>,
}

/// Parses a log file's bytes. Damage anywhere but the final unterminated fragment is an error
/// naming the byte offset; a torn tail is reported in [`ParsedLog::torn`], not hidden.
pub fn parse_log(path: &Path, bytes: &[u8]) -> Result<ParsedLog, AuditError> {
    let lines = split_lines(bytes);
    let mut it = lines.complete.iter();
    let Some((_, head)) = it.next() else {
        return Ok(ParsedLog {
            context: None,
            events: Vec::new(),
            good_len: 0,
            torn: lines.torn,
        });
    };
    let bad = |why| AuditError::BadHeader {
        path: path.to_path_buf(),
        why,
    };
    let header: Header = serde_json::from_slice(head).map_err(|_| bad("header is not valid"))?;
    if header.kind != LOG_KIND {
        return Err(bad("not a computer audit log"));
    }
    if header.v != LOG_VERSION {
        return Err(bad("unsupported log version"));
    }
    validate_context(&header.context).map_err(|_| bad("invalid context"))?;
    let mut events = Vec::with_capacity(lines.complete.len().saturating_sub(1));
    for (offset, line) in it {
        let corrupt = |why: String| AuditError::Corrupt {
            path: path.to_path_buf(),
            offset: *offset,
            why,
        };
        if line.len() > MAX_LINE {
            return Err(corrupt("record too large".into()));
        }
        let e: Event = serde_json::from_slice(line).map_err(|e| corrupt(e.to_string()))?;
        events.push(e);
    }
    let good_len = lines.torn.map_or(bytes.len() as u64, |(offset, _)| offset);
    Ok(ParsedLog {
        context: Some(header.context),
        events,
        good_len,
        torn: lines.torn,
    })
}

/// Checks that `events` continue the chain whose newest durable event is `last` (or start it).
pub(crate) fn check_continuation(
    context: &str,
    last: Option<&Event>,
    tail: &Tail,
    events: &[Event],
) -> Result<(), AuditError> {
    if last.is_some_and(|l| l.to == State::Closed) {
        return Err(AuditError::Sealed);
    }
    let Some(first) = events.first() else {
        return Ok(());
    };
    if first.seq != tail.next_seq {
        return Err(AuditError::Discontinuity {
            expected_seq: tail.next_seq,
            got_seq: first.seq,
        });
    }
    if first.prev != tail.head {
        return Err(AuditError::Chain {
            index: 0,
            reason: "does not link to the durable head".into(),
        });
    }
    let r = match last {
        None => verify_segment(genesis(context), 0, events),
        Some(l) => {
            let mut chain = Vec::with_capacity(events.len() + 1);
            chain.push(l.clone());
            chain.extend_from_slice(events);
            verify_segment(l.prev, l.seq, &chain)
        }
    };
    r.map(|_| ()).map_err(|e| AuditError::Chain {
        index: e.index.saturating_sub(usize::from(last.is_some())),
        reason: e.reason.to_string(),
    })
}

fn encode_batch(events: &[Event]) -> Result<Vec<u8>, AuditError> {
    let mut buf = Vec::new();
    for e in events {
        let line = serde_json::to_vec(e).map_err(|_| AuditError::TooLarge)?;
        if line.len() > MAX_LINE {
            return Err(AuditError::TooLarge);
        }
        buf.extend_from_slice(&line);
        buf.push(b'\n');
        if buf.len() > MAX_BATCH_BYTES {
            return Err(AuditError::TooLarge);
        }
    }
    Ok(buf)
}

/// The local append-only log: single writer (`flock`), `fsync` before `Ok`, partial writes rolled
/// back, poisoned on an unknowable failure, a torn tail refused unless explicitly repaired.
pub struct FileAuditSink {
    file: AppendFile,
    context: String,
    tail: Tail,
    last: Option<Event>,
}

impl std::fmt::Debug for FileAuditSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileAuditSink")
            .field("path", &self.file.path())
            .field("next_seq", &self.tail.next_seq)
            .finish()
    }
}

impl FileAuditSink {
    /// Opens (creating it if absent) the log of Computer `context` at `path`, strictly: a damaged
    /// record, a broken chain, another Computer's log or a torn tail is an error.
    pub fn open(path: &Path, context: &str) -> Result<Self, AuditError> {
        Self::open_inner(path, context, false).map(|(s, _)| s)
    }

    /// Like [`FileAuditSink::open`], but if (and only if) the log ends in a torn final record,
    /// removes that record, after writing `<log>.repair-report`. Damage elsewhere is still refused.
    pub fn open_repairing(
        path: &Path,
        context: &str,
    ) -> Result<(Self, Option<RepairReport>), AuditError> {
        Self::open_inner(path, context, true)
    }

    fn open_inner(
        path: &Path,
        context: &str,
        repair: bool,
    ) -> Result<(Self, Option<RepairReport>), AuditError> {
        validate_context(context)?;
        let (mut file, bytes, _) = AppendFile::open(path)?;
        let parsed = parse_log(path, &bytes)?;
        let mut report = None;
        if let Some((offset, len)) = parsed.torn {
            if !repair {
                return Err(AuditError::TornTail {
                    path: path.to_path_buf(),
                    offset,
                    len,
                });
            }
            report = Some(file.repair_tail(offset, &bytes[offset as usize..])?);
        }
        match &parsed.context {
            None => {
                // A new file, or a crash before the header became durable: write it now.
                file.append(header_line(context)?.as_bytes())?;
            }
            Some(found) if found != context => {
                return Err(AuditError::ContextMismatch {
                    path: path.to_path_buf(),
                    expected: context.to_string(),
                    found: found.clone(),
                });
            }
            Some(_) => {}
        }
        let head = verify_chain(context, &parsed.events).map_err(|e| AuditError::Chain {
            index: e.index,
            reason: e.reason.to_string(),
        })?;
        let next_seq = parsed.events.len() as u64;
        let last = parsed.events.last().cloned();
        Ok((
            Self {
                file,
                context: context.to_string(),
                tail: Tail { next_seq, head },
                last,
            },
            report,
        ))
    }

    /// The log's path.
    pub fn path(&self) -> &Path {
        self.file.path()
    }

    /// The Computer this log belongs to.
    pub fn context(&self) -> &str {
        &self.context
    }

    /// Whether a failed write or sync has stopped the sink for good.
    pub fn is_poisoned(&self) -> bool {
        self.file.is_poisoned()
    }

    #[cfg(test)]
    pub(crate) fn file_mut(&mut self) -> &mut AppendFile {
        &mut self.file
    }
}

impl AuditSink for FileAuditSink {
    fn append(&mut self, events: &[Event]) -> Result<(), AuditError> {
        if events.is_empty() {
            return Ok(());
        }
        if self.file.is_poisoned() {
            return Err(AuditError::Poisoned);
        }
        check_continuation(&self.context, self.last.as_ref(), &self.tail, events)?;
        let buf = encode_batch(events)?;
        self.file.append(&buf)?;
        if let Some(l) = events.last() {
            self.tail = Tail {
                next_seq: l.seq.saturating_add(1),
                head: l.hash,
            };
            self.last = Some(l.clone());
        }
        Ok(())
    }

    fn tail(&self) -> Tail {
        self.tail.clone()
    }

    fn last_event(&self) -> Option<Event> {
        self.last.clone()
    }

    fn read_all(&self) -> Result<Vec<Event>, AuditError> {
        let bytes =
            std::fs::read(self.file.path()).map_err(|e| AuditError::io(self.file.path(), e))?;
        Ok(parse_log(self.file.path(), &bytes)?.events)
    }
}

/// An in-memory sink with the same continuity rules, and switches to make it fail (tests, and the
/// reference for what any sink must enforce).
#[derive(Clone, Debug)]
pub struct MemoryAuditSink {
    inner: std::sync::Arc<std::sync::Mutex<MemInner>>,
}

#[derive(Debug)]
struct MemInner {
    context: String,
    events: Vec<Event>,
    tail: Tail,
    fail: bool,
}

impl MemoryAuditSink {
    /// An empty sink for Computer `context`.
    pub fn new(context: &str) -> Self {
        Self {
            inner: std::sync::Arc::new(std::sync::Mutex::new(MemInner {
                context: context.to_string(),
                events: Vec::new(),
                tail: Tail {
                    next_seq: 0,
                    head: genesis(context),
                },
                fail: false,
            })),
        }
    }

    /// Makes every later append fail (or succeed again).
    pub fn set_failing(&self, fail: bool) {
        if let Ok(mut g) = self.inner.lock() {
            g.fail = fail;
        }
    }

    /// A copy of what is stored.
    pub fn snapshot(&self) -> Vec<Event> {
        self.inner
            .lock()
            .map(|g| g.events.clone())
            .unwrap_or_default()
    }
}

impl AuditSink for MemoryAuditSink {
    fn append(&mut self, events: &[Event]) -> Result<(), AuditError> {
        let mut g = self.inner.lock().map_err(|_| AuditError::Poisoned)?;
        if g.fail {
            return Err(AuditError::Http {
                why: "injected failure".into(),
                retryable: true,
            });
        }
        check_continuation(&g.context, g.events.last(), &g.tail, events)?;
        if let Some(l) = events.last() {
            g.tail = Tail {
                next_seq: l.seq.saturating_add(1),
                head: l.hash,
            };
        }
        g.events.extend_from_slice(events);
        Ok(())
    }

    fn tail(&self) -> Tail {
        self.inner.lock().map(|g| g.tail.clone()).unwrap_or(Tail {
            next_seq: 0,
            head: Digest::ZERO,
        })
    }

    fn last_event(&self) -> Option<Event> {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.events.last().cloned())
    }

    fn read_all(&self) -> Result<Vec<Event>, AuditError> {
        Ok(self.snapshot())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::appendfile::Fault;
    use computer_takeover::{Config, Principal, Takeover};
    use std::os::unix::fs::PermissionsExt;

    const CTX: &str = "c-sink";

    /// Events of a real arbiter lifetime: create, 3 cycles, close = 11 events.
    fn events() -> Vec<Event> {
        let mut m = Takeover::new(CTX, Config::default(), 0).unwrap();
        let alice = Principal::new("alice").unwrap();
        for i in 0..3u64 {
            m.request_takeover(10 * i + 1, &alice, "r").unwrap();
            m.release(10 * i + 2, &alice).unwrap();
            m.agent_request_resume(10 * i + 3).unwrap();
        }
        m.close(100, "done").unwrap();
        m.drain_events()
    }

    fn open(dir: &Path) -> FileAuditSink {
        FileAuditSink::open(&dir.join("a/audit.log"), CTX).unwrap()
    }

    #[test]
    fn appended_events_survive_reopen_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let evs = events();
        let mut s = open(dir.path());
        s.append(&evs[..4]).unwrap();
        s.append(&evs[4..]).unwrap();
        assert_eq!(s.tail().next_seq, evs.len() as u64);
        drop(s);
        let s = open(dir.path());
        assert_eq!(s.read_all().unwrap(), evs);
        assert_eq!(s.last_event(), evs.last().cloned());
        assert_eq!(s.tail().head, evs.last().unwrap().hash);
    }

    #[test]
    fn files_are_private() {
        let dir = tempfile::tempdir().unwrap();
        let s = open(dir.path());
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(s.path()), 0o600);
        assert_eq!(mode(s.path().parent().unwrap()), 0o700);
        drop(s);
        // A directory others can write to is refused: they could swap the log under us.
        let d = dir.path().join("a");
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(matches!(
            FileAuditSink::open(&d.join("audit.log"), CTX),
            Err(AuditError::InsecurePermissions { .. })
        ));
    }

    #[test]
    fn an_append_must_continue_the_chain_exactly() {
        let dir = tempfile::tempdir().unwrap();
        let evs = events();
        let mut s = open(dir.path());
        s.append(&evs[..3]).unwrap();
        // A gap, a replay, a hole, a forged digest, a wrong link: nothing is written for any of them.
        assert!(matches!(
            s.append(&evs[4..6]),
            Err(AuditError::Discontinuity { .. })
        ));
        assert!(matches!(
            s.append(&evs[..3]),
            Err(AuditError::Discontinuity { .. })
        ));
        let mut forged = evs[3..5].to_vec();
        forged[0].detail = "tampered".into();
        assert!(matches!(s.append(&forged), Err(AuditError::Chain { .. })));
        let mut relinked = evs[3..5].to_vec();
        relinked[0].prev = Digest::ZERO;
        assert!(matches!(s.append(&relinked), Err(AuditError::Chain { .. })));
        let mut skipped = vec![evs[3].clone(), evs[5].clone()];
        skipped[1].seq = 4;
        assert!(matches!(s.append(&skipped), Err(AuditError::Chain { .. })));
        assert_eq!(s.tail().next_seq, 3);
        s.append(&evs[3..]).unwrap();
        // Nothing may follow the Close event.
        let mut after = evs.last().unwrap().clone();
        after.seq += 1;
        after.prev = evs.last().unwrap().hash;
        after.hash = after.compute_hash();
        assert!(matches!(s.append(&[after]), Err(AuditError::Sealed)));
        drop(s);
        assert_eq!(open(dir.path()).read_all().unwrap(), evs);
    }

    #[test]
    fn one_log_cannot_be_opened_as_another_computers() {
        let dir = tempfile::tempdir().unwrap();
        drop(open(dir.path()));
        let r = FileAuditSink::open(&dir.path().join("a/audit.log"), "someone-else");
        assert!(
            matches!(r, Err(AuditError::ContextMismatch { .. })),
            "{r:?}"
        );
        assert!(FileAuditSink::open(&dir.path().join("b/audit.log"), "../etc").is_err());
    }

    #[test]
    fn a_second_writer_is_refused_until_the_first_lets_go() {
        let dir = tempfile::tempdir().unwrap();
        let first = open(dir.path());
        let second = FileAuditSink::open(&dir.path().join("a/audit.log"), CTX);
        match second {
            Err(AuditError::Locked { holder, .. }) => {
                assert!(holder.unwrap().starts_with("pid "));
            }
            other => panic!("{other:?}"),
        }
        drop(first);
        open(dir.path());
    }

    fn written(dir: &Path, n: usize) -> (Vec<Event>, Vec<u8>) {
        let evs = events();
        let mut s = open(dir);
        s.append(&evs[..n]).unwrap();
        let path = s.path().to_path_buf();
        drop(s);
        (evs, std::fs::read(path).unwrap())
    }

    #[test]
    fn a_log_cut_at_any_byte_inside_the_last_records_is_a_torn_tail_never_silent_loss() {
        let dir = tempfile::tempdir().unwrap();
        let (evs, full) = written(dir.path(), 8);
        let path = dir.path().join("a/audit.log");
        // Where each record starts, from the end.
        let starts: Vec<usize> = std::iter::once(0)
            .chain(
                full.iter()
                    .enumerate()
                    .filter(|(_, b)| **b == b'\n')
                    .map(|(i, _)| i + 1),
            )
            .collect();
        let first_cut = starts[starts.len() - 4];
        for cut in first_cut..full.len() {
            std::fs::write(&path, &full[..cut]).unwrap();
            let on_boundary = starts.contains(&cut);
            let strict = FileAuditSink::open(&path, CTX);
            if on_boundary {
                // A clean cut at a record boundary is a valid, shorter log (only an anchor can tell).
                let kept = starts.iter().position(|s| *s == cut).unwrap() - 1;
                assert_eq!(
                    strict.unwrap().read_all().unwrap(),
                    evs[..kept],
                    "cut={cut}"
                );
            } else {
                assert!(
                    matches!(strict, Err(AuditError::TornTail { .. })),
                    "cut={cut}"
                );
                let (s, rep) = FileAuditSink::open_repairing(&path, CTX).unwrap();
                let rep = rep.unwrap();
                assert!(rep.dropped_bytes > 0 && rep.report_path.exists());
                let kept = starts.iter().rposition(|s| *s < cut).unwrap() - 1;
                assert_eq!(s.read_all().unwrap(), evs[..kept], "cut={cut}");
                // The repaired log is appendable again, continuing exactly where it ended.
                drop(s);
                let mut s = FileAuditSink::open(&path, CTX).unwrap();
                s.append(&evs[kept..8]).unwrap();
                assert_eq!(s.read_all().unwrap(), evs[..8]);
            }
        }
    }

    #[test]
    fn repair_removes_only_a_torn_final_record_and_reports_it_without_copying_it() {
        let dir = tempfile::tempdir().unwrap();
        let (_, full) = written(dir.path(), 5);
        let path = dir.path().join("a/audit.log");
        let mut torn = full.clone();
        torn.extend_from_slice(b"{\"seq\":5,\"secret\":\"hunter2");
        std::fs::write(&path, &torn).unwrap();
        let (_, rep) = FileAuditSink::open_repairing(&path, CTX).unwrap();
        let rep = rep.unwrap();
        assert_eq!(rep.offset, full.len() as u64);
        let report = std::fs::read_to_string(&rep.report_path).unwrap();
        assert!(report.contains("dropped_sha256") && !report.contains("hunter2"));
        assert_eq!(std::fs::read(&path).unwrap(), full);
        // An intact log reports nothing.
        assert!(FileAuditSink::open_repairing(&path, CTX)
            .unwrap()
            .1
            .is_none());
    }

    #[test]
    fn damage_in_the_middle_is_never_repaired() {
        let dir = tempfile::tempdir().unwrap();
        let (_, full) = written(dir.path(), 6);
        let path = dir.path().join("a/audit.log");
        let mut bad = full.clone();
        let nl = bad
            .iter()
            .enumerate()
            .filter(|(_, b)| **b == b'\n')
            .nth(2)
            .unwrap()
            .0;
        bad[nl - 10] = b'#';
        std::fs::write(&path, &bad).unwrap();
        assert!(matches!(
            FileAuditSink::open(&path, CTX),
            Err(AuditError::Corrupt { .. } | AuditError::Chain { .. })
        ));
        assert!(matches!(
            FileAuditSink::open_repairing(&path, CTX),
            Err(AuditError::Corrupt { .. } | AuditError::Chain { .. })
        ));
        assert_eq!(
            std::fs::read(&path).unwrap(),
            bad,
            "repair must not touch a damaged log"
        );
    }

    #[test]
    fn a_crash_before_the_header_became_durable_is_recoverable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a/audit.log");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::set_permissions(
            path.parent().unwrap(),
            std::fs::Permissions::from_mode(0o700),
        )
        .unwrap();
        std::fs::write(&path, b"{\"v\":1,\"kind\":\"computer-aud").unwrap();
        assert!(matches!(
            FileAuditSink::open(&path, CTX),
            Err(AuditError::TornTail { offset: 0, .. })
        ));
        let (mut s, rep) = FileAuditSink::open_repairing(&path, CTX).unwrap();
        assert!(rep.is_some());
        s.append(&events()[..2]).unwrap();
        drop(s);
        assert_eq!(
            FileAuditSink::open(&path, CTX)
                .unwrap()
                .read_all()
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn a_full_disk_mid_append_leaves_no_partial_record_and_the_retry_succeeds() {
        let dir = tempfile::tempdir().unwrap();
        let evs = events();
        let mut s = open(dir.path());
        s.append(&evs[..2]).unwrap();
        let before = std::fs::metadata(s.path()).unwrap().len();
        // ENOSPC after 150 bytes of the next batch.
        s.file_mut().fault = Fault {
            short_write: Some(150),
            ..Fault::default()
        };
        let err = s.append(&evs[2..6]).unwrap_err();
        assert!(matches!(err, AuditError::Io { .. }));
        assert_eq!(
            std::fs::metadata(s.path()).unwrap().len(),
            before,
            "the partial write was rolled back"
        );
        assert!(!s.is_poisoned());
        assert_eq!(s.tail().next_seq, 2);
        // Space comes back: the same batch goes through and the log is exactly right.
        s.append(&evs[2..6]).unwrap();
        drop(s);
        assert_eq!(open(dir.path()).read_all().unwrap(), evs[..6]);
    }

    #[test]
    fn if_even_the_rollback_fails_the_sink_stops_for_good_and_the_tail_is_repairable() {
        let dir = tempfile::tempdir().unwrap();
        let evs = events();
        let mut s = open(dir.path());
        s.append(&evs[..2]).unwrap();
        s.file_mut().fault = Fault {
            short_write: Some(100),
            rollback: true,
            ..Fault::default()
        };
        assert!(s.append(&evs[2..5]).is_err());
        assert!(s.is_poisoned());
        assert!(matches!(s.append(&evs[2..5]), Err(AuditError::Poisoned)));
        let path = s.path().to_path_buf();
        drop(s);
        assert!(matches!(
            FileAuditSink::open(&path, CTX),
            Err(AuditError::TornTail { .. })
        ));
        let (s, rep) = FileAuditSink::open_repairing(&path, CTX).unwrap();
        assert!(rep.is_some());
        assert_eq!(s.read_all().unwrap(), evs[..2]);
    }

    #[test]
    fn a_failed_fsync_poisons_the_sink() {
        let dir = tempfile::tempdir().unwrap();
        let evs = events();
        let mut s = open(dir.path());
        s.append(&evs[..2]).unwrap();
        s.file_mut().fault = Fault {
            fsync: true,
            ..Fault::default()
        };
        assert!(s.append(&evs[2..4]).is_err());
        assert!(
            s.is_poisoned(),
            "after a failed fsync the page cache's state is unknowable"
        );
        assert!(matches!(s.append(&evs[2..4]), Err(AuditError::Poisoned)));
    }

    #[test]
    fn the_memory_sink_enforces_the_same_continuity() {
        let evs = events();
        let mut m = MemoryAuditSink::new(CTX);
        m.append(&evs[..3]).unwrap();
        assert!(matches!(
            m.append(&evs[4..]),
            Err(AuditError::Discontinuity { .. })
        ));
        m.set_failing(true);
        assert!(m.append(&evs[3..]).is_err());
        m.set_failing(false);
        m.append(&evs[3..]).unwrap();
        assert_eq!(m.read_all().unwrap(), evs);
        assert_eq!(m.last_event(), evs.last().cloned());
    }
}
