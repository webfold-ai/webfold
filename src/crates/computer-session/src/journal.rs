//! Crash-safe per-Computer records.
//!
//! Adapted from `drumsd-core/src/journal.rs` (Drums Labs, Apache-2.0; see `NOTICE`).
//!
//! * One JSON record per Computer (`<dir>/computers/<id>.json`), replaced atomically: write
//!   `<id>.json.tmp`, `sync_all` it, `rename` over the old record, fsync the directory. A reader
//!   sees the old record or the new one, never a torn one.
//! * One append-only event log (`<dir>/events.jsonl`): one line per transition, fsynced before the
//!   call returns, so the history survives a crash even after the record is replaced.
//!
//! A record carries its transient state *before* the operation does any work. On restart
//! [`reconcile`] reads every record and settles the ones that cannot still be true: nothing a
//! previous process started is alive in this one.

use crate::gates::AttemptLedger;
use crate::idrange::IdRange;
use crate::lease::Lease;
use crate::placement::PlacementRecord;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// The record kind (sub-directory) Computers are stored under.
pub const COMPUTERS: &str = "computers";

/// Where a Computer is in its life, as persisted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordState {
    /// Being created; the backend may hold half a desktop.
    Starting,
    /// Created and serving.
    Running,
    /// Being destroyed; the backend may hold half a teardown.
    Closing,
    /// Cleanly closed.
    Closed,
    /// Proven gone: something established that nothing of it is alive. Not suspect. Nothing in
    /// this crate sets it today (the reaper goes straight to `Closed`); it is kept for a backend
    /// that can prove a death at startup.
    Down,
    /// A previous process's session whose fate this process cannot establish (the backend cannot
    /// adopt it and cannot prove it dead). Not suspect, not proven gone: it is *unverified*. It
    /// holds its id range and counts as unsettled until the reaper proves it dead or an operator
    /// releases it.
    Unverified,
    /// Its state is not trusted (an interrupted create or teardown, a failed gate). It is never
    /// retried silently: an operator or an explicit new attempt decides.
    Quarantined,
}

impl RecordState {
    /// Is this a state an operation is in the middle of?
    pub fn is_transient(self) -> bool {
        matches!(self, RecordState::Starting | RecordState::Closing)
    }

    /// Stable string for logs and metrics.
    pub fn as_str(self) -> &'static str {
        match self {
            RecordState::Starting => "starting",
            RecordState::Running => "running",
            RecordState::Closing => "closing",
            RecordState::Closed => "closed",
            RecordState::Down => "down",
            RecordState::Unverified => "unverified",
            RecordState::Quarantined => "quarantined",
        }
    }
}

/// The persisted record of one Computer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ComputerRecord {
    /// The Computer's id (also the file name).
    pub id: String,
    /// Where it is.
    pub state: RecordState,
    /// Why it is Down or Quarantined, when it is.
    #[serde(default)]
    pub reason: Option<String>,
    /// Epoch seconds at creation.
    pub created: f64,
    /// Epoch seconds at last use.
    pub last_used: f64,
    /// Idle timeout and TTL, persisted so they hold across a restart.
    #[serde(default)]
    pub lease: Lease,
    /// Start attempts and the seconds they wasted.
    #[serde(default)]
    pub ledger: AttemptLedger,
    /// The tenant that owns it (needed to re-register it after a restart).
    #[serde(default)]
    pub tenant: Option<String>,
    /// The pool that created it (see `router`); it stays with that pool.
    #[serde(default)]
    pub pool: Option<String>,
    /// What it was admitted as; the validity gate re-checks this against the live policy.
    #[serde(default)]
    pub placement: PlacementRecord,
    /// The subuid/subgid range it holds until it is reaped.
    #[serde(default)]
    pub idrange: Option<IdRange>,
    /// The parts of its spec needed to re-register it after a restart.
    #[serde(default)]
    pub spec: Option<SpecRecord>,
    /// Host pids of the session when it was registered, each with its start time where readable:
    /// what an operator release checks before it lets a record be closed over a live process.
    #[serde(default)]
    pub pids: Vec<PidStamp>,
}

/// A host pid and, where `/proc` gave it, the start time that tells a reused pid from the original.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PidStamp {
    /// The pid.
    pub pid: u32,
    /// Field 22 of `/proc/<pid>/stat` (clock ticks since boot), when it could be read.
    #[serde(default)]
    pub start: Option<u64>,
}

impl PidStamp {
    /// Stamps `pid` with its current start time.
    pub fn of(pid: u32) -> Self {
        Self {
            pid,
            start: proc_start_time(pid),
        }
    }

    /// Is something with this pid running now, and (when a start time was recorded) the same
    /// thing? A weak test: it answers `false` for a pid that is gone or reused, and `true` for one
    /// that cannot be told apart.
    pub fn alive(&self) -> bool {
        match (proc_start_time(self.pid), self.start) {
            (None, _) => false,
            (Some(now), Some(then)) => now == then,
            (Some(_), None) => true,
        }
    }
}

/// Start time of `pid` from `/proc/<pid>/stat`, or `None` if it is not running or unreadable.
pub fn proc_start_time(pid: u32) -> Option<u64> {
    let s = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The command name may contain spaces and parentheses: the fields start after the last `)`.
    let rest = s.rsplit_once(')')?.1;
    rest.split_whitespace().nth(19)?.parse().ok()
}

/// The part of a `ComputerSpec` a restart needs to rebuild a Computer around a surviving desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecRecord {
    /// Screen width.
    pub width: u16,
    /// Screen height.
    pub height: u16,
    /// Maximum lifetime, seconds.
    pub max_lifetime_s: u64,
    /// Idle timeout, seconds.
    pub idle_timeout_s: u64,
}

impl ComputerRecord {
    /// A record for a Computer about to start.
    pub fn starting(id: impl Into<String>, now: f64, lease: Lease) -> Self {
        Self {
            id: id.into(),
            state: RecordState::Starting,
            reason: None,
            created: now,
            last_used: now,
            lease,
            ledger: AttemptLedger::default(),
            tenant: None,
            pool: None,
            placement: PlacementRecord::default(),
            idrange: None,
            spec: None,
            pids: Vec::new(),
        }
    }
}

/// A record file that could not be read as a record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Torn {
    /// The id (file stem).
    pub id: String,
    /// What the parser said.
    pub error: String,
}

/// Every record that parsed, and every file that did not.
#[derive(Clone, Debug, Default)]
pub struct Scan {
    /// Records, sorted by id.
    pub records: Vec<ComputerRecord>,
    /// Unreadable record files, sorted by id.
    pub torn: Vec<Torn>,
}

/// The journal: records plus an event log under one directory.
pub struct Journal {
    dir: PathBuf,
    events: Mutex<File>,
}

fn fsync_dir(d: &Path) -> io::Result<()> {
    File::open(d)?.sync_all()
}

fn is_ext(p: &Path, ext: &str) -> bool {
    p.extension().is_some_and(|x| x == ext)
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Journal {
    /// Opens (creating if needed) the journal at `dir`. A leftover `.tmp` file is a write that
    /// never completed; the previous record is authoritative, so it is removed.
    pub fn open(dir: impl AsRef<Path>) -> io::Result<Journal> {
        let dir = dir.as_ref().to_path_buf();
        // The journal directory is created private (0700) so that anything that creates it, the
        // manager or an operator tool, gets the mode `stage2` then insists on.
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir.join(COMPUTERS))?;
        }
        for e in fs::read_dir(dir.join(COMPUTERS))? {
            let p = e?.path();
            if is_ext(&p, "tmp") {
                fs::remove_file(&p)?;
            }
        }
        let events = OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("events.jsonl"))?;
        Ok(Journal {
            dir,
            events: Mutex::new(events),
        })
    }

    /// The journal's directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self, kind: &str, id: &str) -> io::Result<PathBuf> {
        let ok = |s: &str| {
            !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        };
        if !ok(kind) || !ok(id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("bad record name {kind:?}/{id:?}"),
            ));
        }
        Ok(self.dir.join(kind).join(format!("{id}.json")))
    }

    /// Atomically replaces the record `kind`/`id`: write tmp, `sync_all`, rename, fsync the directory.
    pub fn put<T: Serialize>(&self, kind: &str, id: &str, rec: &T) -> io::Result<()> {
        let p = self.path(kind, id)?;
        let parent = p
            .parent()
            .ok_or_else(|| io::Error::other("record path has no parent"))?;
        fs::create_dir_all(parent)?;
        let tmp = p.with_extension("json.tmp");
        let written = (|| {
            let mut f = File::create(&tmp)?;
            serde_json::to_writer_pretty(&mut f, rec)?;
            f.write_all(b"\n")?;
            f.sync_all()
        })();
        if let Err(e) = written {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        fs::rename(&tmp, &p)?;
        fsync_dir(parent)
    }

    /// Reads one record.
    pub fn get<T: DeserializeOwned>(&self, kind: &str, id: &str) -> io::Result<Option<T>> {
        let p = self.path(kind, id)?;
        match fs::read(&p) {
            Ok(b) => Ok(Some(serde_json::from_slice(&b)?)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Every record of `kind`, sorted by id.
    pub fn all<T: DeserializeOwned>(&self, kind: &str) -> io::Result<Vec<(String, T)>> {
        // Validate the kind with the same rules as put/get.
        self.path(kind, "x")?;
        let mut out = vec![];
        for e in fs::read_dir(self.dir.join(kind))? {
            let p = e?.path();
            if !is_ext(&p, "json") {
                continue;
            }
            let Some(id) = p.file_stem().map(|s| s.to_string_lossy().into_owned()) else {
                continue;
            };
            out.push((id, serde_json::from_slice(&fs::read(&p)?)?));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }

    /// Removes a record (the event log keeps its history).
    pub fn remove(&self, kind: &str, id: &str) -> io::Result<()> {
        let p = self.path(kind, id)?;
        match fs::remove_file(&p) {
            Ok(()) => match p.parent() {
                Some(parent) => fsync_dir(parent),
                None => Ok(()),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Appends one line to `events.jsonl` and fsyncs it before returning.
    pub fn event(&self, ev: &serde_json::Value) -> io::Result<()> {
        let mut line = serde_json::to_vec(ev)?;
        line.push(b'\n');
        let mut f = locked(&self.events);
        f.write_all(&line)?;
        f.sync_data()
    }

    /// Reads every Computer record, tolerating bad ones: a file that is not a valid record is
    /// reported in [`Scan::torn`] instead of failing the whole scan. (Records are replaced
    /// atomically, so a torn one means outside damage: a disk fault, a hand edit, a copy.)
    pub fn scan(&self) -> io::Result<Scan> {
        let mut out = Scan::default();
        for e in fs::read_dir(self.dir.join(COMPUTERS))? {
            let p = e?.path();
            if !is_ext(&p, "json") {
                continue;
            }
            let Some(id) = p.file_stem().map(|s| s.to_string_lossy().into_owned()) else {
                continue;
            };
            match fs::read(&p).map(|b| serde_json::from_slice::<ComputerRecord>(&b)) {
                Ok(Ok(r)) => out.records.push(r),
                Ok(Err(e)) => out.torn.push(Torn {
                    id,
                    error: e.to_string(),
                }),
                Err(e) => out.torn.push(Torn {
                    id,
                    error: e.to_string(),
                }),
            }
        }
        out.records.sort_by(|a, b| a.id.cmp(&b.id));
        out.torn.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(out)
    }

    /// Moves a torn record aside to `<id>.json.torn` (kept as evidence, ignored by every scan).
    pub fn set_aside(&self, id: &str) -> io::Result<()> {
        let p = self.path(COMPUTERS, id)?;
        let parent = p
            .parent()
            .ok_or_else(|| io::Error::other("record path has no parent"))?;
        fs::rename(&p, p.with_extension("json.torn"))?;
        fsync_dir(parent)
    }

    /// Bytes in the live `events.jsonl`.
    pub fn events_len(&self) -> io::Result<u64> {
        Ok(locked(&self.events).metadata()?.len())
    }

    /// Rotates the event log if it is over `max_bytes`: `events.jsonl` becomes `events.jsonl.1`,
    /// `.1` becomes `.2`, and so on; segments beyond `keep` are deleted, oldest first. Returns
    /// whether it rotated. The log is therefore bounded by about `(keep + 1) * max_bytes`.
    pub fn rotate_events(&self, max_bytes: u64, keep: usize) -> io::Result<bool> {
        let mut f = locked(&self.events);
        if f.metadata()?.len() <= max_bytes {
            return Ok(false);
        }
        f.sync_all()?;
        let seg = |n: usize| self.dir.join(format!("events.jsonl.{n}"));
        let _ = fs::remove_file(seg(keep.max(1)));
        for n in (1..keep.max(1)).rev() {
            if seg(n).exists() {
                fs::rename(seg(n), seg(n + 1))?;
            }
        }
        fs::rename(self.dir.join("events.jsonl"), seg(1))?;
        *f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("events.jsonl"))?;
        fsync_dir(&self.dir)?;
        Ok(true)
    }

    /// Stores a Computer's record.
    pub fn put_computer(&self, rec: &ComputerRecord) -> io::Result<()> {
        self.put(COMPUTERS, &rec.id, rec)
    }

    /// Reads a Computer's record.
    pub fn get_computer(&self, id: &str) -> io::Result<Option<ComputerRecord>> {
        self.get(COMPUTERS, id)
    }

    /// Every Computer's record.
    pub fn computers(&self) -> io::Result<Vec<ComputerRecord>> {
        Ok(self
            .all::<ComputerRecord>(COMPUTERS)?
            .into_iter()
            .map(|(_, r)| r)
            .collect())
    }
}

/// What reconciliation did to one record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reconciled {
    /// The Computer.
    pub id: String,
    /// State found on disk.
    pub from: RecordState,
    /// State written.
    pub to: RecordState,
}

/// Startup reconciliation. Nothing a previous process started is alive in this one, so:
///
/// * `Running` becomes `Unverified` (nothing here can prove it is gone);
/// * an interrupted transient (`Starting`, `Closing`) becomes `Quarantined`: the backend may hold
///   half a desktop and its state is not trusted;
/// * `Closed`, `Down`, `Unverified` and `Quarantined` are left alone.
///
/// Each change is rewritten atomically and logged to `events.jsonl`. (Leftover `.tmp` files were
/// already dropped by [`Journal::open`].)
pub fn reconcile(j: &Journal) -> io::Result<Vec<Reconciled>> {
    let mut out = vec![];
    for mut rec in j.computers()? {
        let to = match rec.state {
            RecordState::Running => RecordState::Unverified,
            s if s.is_transient() => RecordState::Quarantined,
            _ => continue,
        };
        let from = rec.state;
        rec.reason = Some(match from {
            RecordState::Running => "restart: previous process is gone".to_string(),
            _ => format!("restart: interrupted while {}", from.as_str()),
        });
        rec.state = to;
        j.put_computer(&rec)?;
        j.event(&serde_json::json!({
            "computer": rec.id,
            "from": from.as_str(),
            "to": to.as_str(),
            "reason": rec.reason,
        }))?;
        out.push(Reconciled {
            id: rec.id,
            from,
            to,
        });
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn put_get_all_and_events() {
        let d = tempfile::tempdir().unwrap();
        let j = Journal::open(d.path()).unwrap();
        j.put("computers", "c1", &json!({"state": "running"}))
            .unwrap();
        j.put("computers", "c1", &json!({"state": "closing"}))
            .unwrap();
        j.put("computers", "c2", &json!({"state": "down"})).unwrap();
        let got: serde_json::Value = j.get("computers", "c1").unwrap().unwrap();
        assert_eq!(got["state"], "closing");
        let all: Vec<(String, serde_json::Value)> = j.all("computers").unwrap();
        assert_eq!(
            all.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(),
            vec!["c1", "c2"]
        );
        j.event(&json!({"computer": "c1", "to": "running"}))
            .unwrap();
        j.event(&json!({"computer": "c1", "to": "closing"}))
            .unwrap();
        let ev = fs::read_to_string(d.path().join("events.jsonl")).unwrap();
        assert_eq!(ev.lines().count(), 2);
        for l in ev.lines() {
            serde_json::from_str::<serde_json::Value>(l).unwrap();
        }
        j.remove("computers", "c2").unwrap();
        j.remove("computers", "c2").unwrap();
        assert_eq!(j.all::<serde_json::Value>("computers").unwrap().len(), 1);
        assert!(j
            .get::<serde_json::Value>("computers", "c2")
            .unwrap()
            .is_none());
    }

    #[test]
    fn a_torn_write_leaves_the_old_record_and_open_drops_the_tmp() {
        let d = tempfile::tempdir().unwrap();
        {
            let j = Journal::open(d.path()).unwrap();
            j.put("computers", "c1", &json!({"state": "running"}))
                .unwrap();
        }
        // a crash after the tmp file was written but before the rename
        fs::write(
            d.path().join("computers/c1.json.tmp"),
            b"{\"state\": \"clos",
        )
        .unwrap();
        let j = Journal::open(d.path()).unwrap();
        let got: serde_json::Value = j.get("computers", "c1").unwrap().unwrap();
        assert_eq!(got["state"], "running");
        assert!(!d.path().join("computers/c1.json.tmp").exists());
    }

    #[test]
    fn a_put_leaves_no_tmp_behind() {
        let d = tempfile::tempdir().unwrap();
        let j = Journal::open(d.path()).unwrap();
        j.put("computers", "c1", &json!({"a": 1})).unwrap();
        let names: Vec<_> = fs::read_dir(d.path().join("computers"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["c1.json".to_string()]);
    }

    #[test]
    fn ids_cannot_escape_the_directory() {
        let d = tempfile::tempdir().unwrap();
        let j = Journal::open(d.path()).unwrap();
        assert!(j.put("computers", "../x", &json!({})).is_err());
        assert!(j.put("computers", "", &json!({})).is_err());
        assert!(j.put("../etc", "x", &json!({})).is_err());
        assert!(j.get::<serde_json::Value>("computers", "a/b").is_err());
        assert!(j.all::<serde_json::Value>("..").is_err());
    }

    fn rec(id: &str, state: RecordState) -> ComputerRecord {
        let mut r = ComputerRecord::starting(id, 100.0, Lease::default());
        r.state = state;
        r
    }

    #[test]
    fn reconcile_settles_what_a_restart_cannot_have_kept() {
        let d = tempfile::tempdir().unwrap();
        {
            let j = Journal::open(d.path()).unwrap();
            for (id, s) in [
                ("run", RecordState::Running),
                ("start", RecordState::Starting),
                ("close", RecordState::Closing),
                ("done", RecordState::Closed),
                ("down", RecordState::Down),
                ("quar", RecordState::Quarantined),
            ] {
                j.put_computer(&rec(id, s)).unwrap();
            }
        }
        fs::write(d.path().join("computers/start.json.tmp"), b"{").unwrap();
        let j = Journal::open(d.path()).unwrap();
        let mut got = reconcile(&j).unwrap();
        got.sort_by(|a, b| a.id.cmp(&b.id));
        assert_eq!(
            got,
            vec![
                Reconciled {
                    id: "close".into(),
                    from: RecordState::Closing,
                    to: RecordState::Quarantined
                },
                Reconciled {
                    id: "run".into(),
                    from: RecordState::Running,
                    to: RecordState::Unverified
                },
                Reconciled {
                    id: "start".into(),
                    from: RecordState::Starting,
                    to: RecordState::Quarantined
                },
            ]
        );
        let state = |id: &str| j.get_computer(id).unwrap().unwrap().state;
        assert_eq!(state("run"), RecordState::Unverified);
        assert_eq!(state("start"), RecordState::Quarantined);
        assert_eq!(state("close"), RecordState::Quarantined);
        assert_eq!(state("done"), RecordState::Closed);
        assert_eq!(state("down"), RecordState::Down);
        assert_eq!(state("quar"), RecordState::Quarantined);
        assert!(j.get_computer("start").unwrap().unwrap().reason.is_some());
        // three transitions, three durable event lines
        let ev = fs::read_to_string(d.path().join("events.jsonl")).unwrap();
        assert_eq!(ev.lines().count(), 3);
        // idempotent: a second pass has nothing to do
        assert!(reconcile(&j).unwrap().is_empty());
    }

    #[test]
    fn a_record_round_trips_with_its_lease_and_ledger() {
        let d = tempfile::tempdir().unwrap();
        let j = Journal::open(d.path()).unwrap();
        let mut r = ComputerRecord::starting(
            "c9",
            1000.0,
            Lease {
                idle_timeout_s: Some(60.0),
                ttl_s: Some(3600.0),
            },
        );
        r.ledger.record_failure("display never answered", 2.5);
        j.put_computer(&r).unwrap();
        let back = Journal::open(d.path())
            .unwrap()
            .get_computer("c9")
            .unwrap()
            .unwrap();
        assert_eq!(back, r);
        assert_eq!(back.lease.idle_timeout_s, Some(60.0));
        assert_eq!(back.ledger.attempts(), 1);
    }
}
