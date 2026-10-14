//! The write-ahead journal behind the session audit trail.
//!
//! The in-memory [`AuditLog`](crate::audit::AuditLog) is bounded and dies with the process. The
//! journal is the durable copy: one JSON line per record, synced to disk before the caller
//! continues. A session that attaches one writes an `attempted` record before every side effect,
//! so an act whose outcome was never written is still visible after a crash.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

use serde::Serialize;

use crate::audit::AuditEntry;

/// The permission bits the journal is created with, and is narrowed to on open: owner read and
/// write only. The journal names every handle the agent acted on, so it is not world-readable.
const JOURNAL_MODE: u32 = 0o600;

/// Where journal lines go. A file is the production sink. Tests inject sinks that fail or keep
/// their bytes, so the write-ahead path can be exercised without a file or a bus.
pub trait JournalSink: Write + Send {
    /// Makes every byte written so far durable. Called once per line, after the line is written.
    fn make_durable(&mut self) -> io::Result<()>;
}

impl JournalSink for File {
    fn make_durable(&mut self) -> io::Result<()> {
        self.sync_data()
    }
}

/// One journal line: the session that wrote it, then the record's own fields. `seq` restarts at
/// zero in every process, so `session` is what tells two runs' lines apart.
#[derive(Serialize)]
struct JournalLine<'a> {
    session: &'a str,
    #[serde(flatten)]
    entry: &'a AuditEntry,
}

/// An append-only journal of audit records, one JSON object per line.
pub struct AuditJournal {
    sink: Box<dyn JournalSink>,
    /// Set when a write failed, so the sink may hold a partial line with no newline after it.
    /// The next append starts with a newline so its record is not joined onto that partial line.
    needs_separator: bool,
}

impl std::fmt::Debug for AuditJournal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuditJournal").finish_non_exhaustive()
    }
}

impl AuditJournal {
    /// Opens `path` for appending, creating it with mode 0600 if it does not exist. An existing
    /// file is narrowed to 0600 as well, so the journal is never left readable by other users.
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(JOURNAL_MODE)
            .open(path.as_ref())?;
        file.set_permissions(std::fs::Permissions::from_mode(JOURNAL_MODE))?;
        Ok(Self::with_sink(Box::new(file)))
    }

    /// A journal that writes to `sink`. The file-backed journal is [`Self::open`]; this is how a
    /// test substitutes a sink that fails.
    pub fn with_sink(sink: Box<dyn JournalSink>) -> Self {
        Self {
            sink,
            needs_separator: false,
        }
    }

    /// Writes `record`, tagged with `session_id`, as exactly one JSON line and makes it durable
    /// before returning. The line is assembled in full before the write, so a serialization
    /// error writes nothing.
    pub fn append(&mut self, session_id: &str, record: &AuditEntry) -> io::Result<()> {
        let line = JournalLine {
            session: session_id,
            entry: record,
        };
        let mut line = serde_json::to_string(&line)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        line.push('\n');
        if self.needs_separator {
            // Still set if this write fails, so the separator is retried on the next append.
            self.sink.write_all(b"\n")?;
            self.needs_separator = false;
        }
        let written = self
            .sink
            .write_all(line.as_bytes())
            .and_then(|()| self.sink.make_durable());
        if written.is_err() {
            self.needs_separator = true;
        }
        written
    }
}

/// Test doubles for journal sinks, shared with the session's write-ahead tests.
#[cfg(test)]
pub(crate) mod test_support {
    use std::io::{self, Write};
    use std::sync::{Arc, Mutex};

    use super::JournalSink;

    /// A sink whose every write fails, as a full disk would.
    pub(crate) struct FailingSink;

    impl Write for FailingSink {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("injected"))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl JournalSink for FailingSink {
        fn make_durable(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A sink that keeps every byte written to it, in a buffer the test also holds.
    pub(crate) struct RecordingSink(pub(crate) Arc<Mutex<Vec<u8>>>);

    impl Write for RecordingSink {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl JournalSink for RecordingSink {
        fn make_durable(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::FailingSink;
    use super::*;
    use crate::agent::ActionKind;
    use crate::audit::{AuditLog, Outcome};
    use std::os::unix::fs::PermissionsExt;

    /// A path in the system temp directory that no other test or process uses.
    fn temp_path(test: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "atspi-journal-{}-{}.jsonl",
            std::process::id(),
            test
        ))
    }

    fn sample_entry(seq: u64) -> AuditEntry {
        let mut log = AuditLog::new();
        for _ in 0..seq {
            log.record_performed(1, "e0", ActionKind::Click, "m");
        }
        log.record_performed(1, "e1", ActionKind::Click, "m");
        log.last_entry().cloned().unwrap()
    }

    #[test]
    fn a_new_journal_is_created_owner_read_write_only() {
        let path = temp_path("mode");
        let _ = std::fs::remove_file(&path);
        AuditJournal::open(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        let _ = std::fs::remove_file(&path);
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn an_existing_wider_file_is_narrowed_to_owner_read_write_only() {
        let path = temp_path("narrow");
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, b"").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        AuditJournal::open(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        let _ = std::fs::remove_file(&path);
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn appended_records_read_back_as_one_json_line_each() {
        let path = temp_path("round_trip");
        let _ = std::fs::remove_file(&path);
        let mut journal = AuditJournal::open(&path).unwrap();
        for seq in 0..5 {
            journal.append("sess-a", &sample_entry(seq)).unwrap();
        }
        drop(journal);

        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 5);
        for (i, line) in lines.iter().enumerate() {
            assert!(line.contains("\"session\""), "no session key in {line}");
            let value: serde_json::Value = serde_json::from_str(line).unwrap();
            assert_eq!(value["session"], "sess-a");
            assert_eq!(value["seq"], serde_json::json!(i as u64));
            assert_eq!(value["outcome"], "performed");
        }
    }

    #[test]
    fn reopening_appends_rather_than_truncates() {
        let path = temp_path("reopen");
        let _ = std::fs::remove_file(&path);
        AuditJournal::open(&path)
            .unwrap()
            .append("sess-a", &sample_entry(0))
            .unwrap();
        AuditJournal::open(&path)
            .unwrap()
            .append("sess-b", &sample_entry(1))
            .unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(text.lines().count(), 2);
    }

    #[test]
    fn appending_to_a_path_in_a_missing_directory_is_an_error() {
        let path = std::env::temp_dir()
            .join(format!(
                "atspi-journal-{}-missing-dir-{}",
                std::process::id(),
                "no_such_dir"
            ))
            .join("journal.jsonl");
        assert!(AuditJournal::open(&path).is_err());
    }

    #[test]
    fn a_failing_sink_makes_append_an_error() {
        let mut journal = AuditJournal::with_sink(Box::new(FailingSink));
        let err = journal.append("sess-a", &sample_entry(0)).unwrap_err();
        assert_eq!(err.to_string(), "injected");
    }

    /// A sink whose first write stores a fixed partial prefix and then fails, as a short write
    /// followed by an I/O error would. Later writes succeed and keep their bytes.
    struct PartialThenOkSink(std::sync::Arc<std::sync::Mutex<Vec<u8>>>, bool);

    impl Write for PartialThenOkSink {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let mut bytes = self.0.lock().unwrap();
            if self.1 {
                self.1 = false;
                bytes.extend_from_slice(b"{\"session\":\"sess-a\",\"se");
                return Err(io::Error::other("injected partial"));
            }
            bytes.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl JournalSink for PartialThenOkSink {
        fn make_durable(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_record_after_a_failed_write_starts_on_its_own_line() {
        let bytes = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut journal = AuditJournal::with_sink(Box::new(PartialThenOkSink(bytes.clone(), true)));
        assert!(journal.append("sess-a", &sample_entry(0)).is_err());
        journal.append("sess-a", &sample_entry(1)).unwrap();

        let text = String::from_utf8(bytes.lock().unwrap().clone()).unwrap();
        let lines: Vec<&str> = text.split('\n').filter(|l| !l.is_empty()).collect();
        assert_eq!(lines.len(), 2);
        assert!(serde_json::from_str::<serde_json::Value>(lines[0]).is_err());
        let value: serde_json::Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(value["session"], "sess-a");
        assert_eq!(value["seq"], 1);
        assert_eq!(value["handle"], "e1");
    }

    #[test]
    fn an_attempted_record_is_written_as_an_attempted_line() {
        let path = temp_path("attempted");
        let _ = std::fs::remove_file(&path);
        let attempt = AuditEntry {
            seq: 7,
            revision: 3,
            handle: "e4".to_string(),
            kind: "click".to_string(),
            outcome: Outcome::Attempted,
            code: None,
            message: None,
            mechanism: None,
            resolved_by: None,
        };
        AuditJournal::open(&path)
            .unwrap()
            .append("sess-a", &attempt)
            .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(text.contains("\"session\""), "no session key in {text}");
        let value: serde_json::Value = serde_json::from_str(text.trim_end()).unwrap();
        assert_eq!(value["session"], "sess-a");
        assert_eq!(value["outcome"], "attempted");
        assert_eq!(value["seq"], 7);
    }
}
