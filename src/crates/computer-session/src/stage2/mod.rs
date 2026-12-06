//! Stage-2 lifecycle state: the journal behind the live `ComputerManager` paths.
//!
//! This module owns no policy of its own beyond what is written here; the pieces it drives are the
//! lifted ones ([`journal`](crate::journal), [`lease`](crate::lease), [`gates`](crate::gates),
//! [`retention`](crate::retention)) and this crate's [`placement`](crate::placement),
//! [`idrange`](crate::idrange), [`router`](crate::router) and [`crashwatch`](crate::crashwatch).
//! `ComputerManager::with_stage2` attaches it; without that call the manager behaves as before.
//!
//! # Write order
//!
//! Every transition is written (record replaced atomically, then one fsynced event line) **before**
//! the effect it records, with one stated exception: a Computer that closes *itself* (idle timeout,
//! maximum lifetime, a dead desktop found by its own tick) has already acted when the manager sees
//! it, so its `Closed` is written after. A crash in that window leaves the record `Running`, which
//! the next start re-adopts if the backend still has the desktop and otherwise settles it as `Unverified`.
//!
//! # Bounds and eviction order
//!
//! Nothing here grows without a bound ([`Bounds`]). In the order they are applied:
//!
//! 1. `events.jsonl` rotates at `max_event_bytes`; at most `event_segments_kept` rotated segments
//!    stay, oldest deleted first.
//! 2. `Closed` records beyond `max_closed_records` are deleted, oldest `last_used` first.
//! 3. `*.json.torn` files beyond `max_torn` are deleted, oldest first.
//! 4. Retained artifacts follow `retention::Caps` (summaries and full records oldest first, the
//!    record just written never pruned by its own call).
//!
//! `Running`, `Starting`, `Closing`, `Down`, `Unverified` and `Quarantined` records are never evicted: they are
//! evidence or live. Their number is bounded instead by lease expiry (an Unverified, Down or Quarantined record
//! becomes `Closed` when the reaper proves it dead) and by `max_unsettled`: at that many unsettled
//! records a create is refused as `capacity`.

pub mod crashwatch;
pub mod idrange;
pub mod placement;
pub mod router;

use crate::backend::{ComputerBackend, ComputerSpec, Liveness};
use crate::clock::Clock;
use crate::gates::{Gate, GateReport, GateResult, NextStep};
use crate::idrange::{IdRange, IdRanges};
use crate::journal::{ComputerRecord, Journal, RecordState, SpecRecord};
use crate::lease::{evaluate_record, Expiry, Lease};
use crate::placement::{AdmitPolicy, Mismatch, Placement};
use crate::retention;
use crate::router::PoolRouter;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

/// The bounds on everything stage 2 keeps. See the module docs for the eviction order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    /// `events.jsonl` rotates when it is larger than this.
    pub max_event_bytes: u64,
    /// Rotated event segments kept (at least 1).
    pub event_segments_kept: usize,
    /// `Closed` records kept.
    pub max_closed_records: usize,
    /// `*.json.torn` files kept.
    pub max_torn: usize,
    /// Unsettled (Starting, Running, Closing, Down, Quarantined) records at which creates are refused.
    pub max_unsettled: usize,
}

impl Default for Bounds {
    fn default() -> Self {
        Self {
            max_event_bytes: 8 * 1024 * 1024,
            event_segments_kept: 4,
            max_closed_records: 256,
            max_torn: 32,
            max_unsettled: 1024,
        }
    }
}

/// Where a closed session's artifacts are and how they are kept.
#[derive(Clone, Debug)]
pub struct Artifacts {
    /// Each session's artifact directory is `<root>/<computer id>`.
    pub root: PathBuf,
    /// Where retained records go.
    pub retained: PathBuf,
    /// Which sessions keep everything.
    pub mode: retention::Mode,
    /// Caps on the retained directory.
    pub caps: retention::Caps,
}

/// Configuration of the stage-2 lifecycle.
#[derive(Clone)]
pub struct Stage2Config {
    /// The journal directory (records and event log). Created `0700` if absent; startup refuses an
    /// existing one that group or others can reach, or that another user owns.
    pub journal_dir: PathBuf,
    /// Admission and validity policy.
    pub policy: AdmitPolicy,
    /// Subuid/subgid allocator; `None`: sessions get no range. **Bookkeeping only today**: the range
    /// is recorded on the session and reclaimed, but no backend applies it (the OCI backend maps its
    /// own slot range), so by default running out of ranges does not refuse a create; see
    /// `idranges_required`.
    pub idranges: Option<Arc<IdRanges>>,
    /// Refuse a create with `idrange_exhausted` when no range is free. Leave `false` unless the
    /// backend actually applies the recorded range: refusing for want of a range that would never
    /// have taken effect is a refusal with nothing behind it. When `false`, exhaustion lets the
    /// create proceed with no range on its record and writes an `idrange_unapplied` event.
    pub idranges_required: bool,
    /// The pool router; `None`: one pool, the manager's backend.
    pub router: Option<PoolRouter>,
    /// Bounds.
    pub bounds: Bounds,
    /// Artifact retention; `None`: the caller keeps its own.
    pub artifacts: Option<Artifacts>,
    /// Most records one reaper pass acts on.
    pub reap_per_pass: usize,
    /// Seconds between flushes of a session's `last_used` to its record.
    pub last_used_flush_s: f64,
    /// Epoch seconds at clock zero. `None`: the system time at open. Tests pin it.
    pub epoch_base_s: Option<f64>,
}

impl Stage2Config {
    /// A configuration with defaults and the journal at `journal_dir`.
    pub fn new(journal_dir: impl Into<PathBuf>) -> Self {
        Self {
            journal_dir: journal_dir.into(),
            policy: AdmitPolicy::default(),
            idranges: None,
            idranges_required: false,
            router: None,
            bounds: Bounds::default(),
            artifacts: None,
            reap_per_pass: 16,
            last_used_flush_s: 30.0,
            epoch_base_s: None,
        }
    }
}

/// What startup did with the journal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartupReport {
    /// Sessions re-registered around a surviving desktop.
    pub adopted: Vec<String>,
    /// Sessions settled as Unverified: the backend cannot adopt them and cannot prove them dead.
    /// (Not "down": nothing here proved a death.)
    pub unverified: Vec<String>,
    /// Sessions quarantined, with the reason.
    pub quarantined: Vec<(String, String)>,
    /// Record files that could not be read: moved aside, not adopted.
    pub torn: Vec<String>,
}

/// One reaper decision, also written to the event log as one line.
#[derive(Clone, Debug, PartialEq)]
pub struct Receipt {
    /// The session.
    pub id: String,
    /// `reaped`, `closed_by_lease` or `skipped_unproven`.
    pub action: &'static str,
    /// Why the lease ran out (`ttl`, `idle`, `max_lifetime`).
    pub reason: String,
    /// What the backend proved: `dead`, `alive` or `unknown`.
    pub proof: &'static str,
}

/// What a bounds pass did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BoundsReport {
    /// Whether the event log rotated.
    pub rotated: bool,
    /// `Closed` records deleted.
    pub evicted_records: Vec<String>,
    /// Torn files deleted.
    pub evicted_torn: usize,
    /// Retained artifacts deleted.
    pub pruned_artifacts: usize,
}

/// Finds the backend of a pool by the name a record carries (`None`: the record names no pool of
/// this process, so nothing can be proven about it).
pub(crate) type BackendOf<'a> = dyn Fn(Option<&str>) -> Option<Arc<dyn ComputerBackend>> + 'a;

/// A session's primary pid (see `Instance::primary_pid`) and all its pids.
pub(crate) type PidBook = (Option<u32>, Vec<u32>);

pub(crate) fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

pub(crate) struct Stage2 {
    pub(crate) cfg: Stage2Config,
    journal: Journal,
    clock: Arc<dyn Clock>,
    base_s: f64,
    recs: Mutex<BTreeMap<String, ComputerRecord>>,
    pids: Mutex<HashMap<String, PidBook>>,
    unproven_logged: Mutex<BTreeSet<String>>,
    policy: Mutex<AdmitPolicy>,
    pub(crate) startup: Mutex<StartupReport>,
    journal_errors: AtomicU64,
    /// The exclusive journal lock (see `lock_journal`), held while this value lives.
    lock: Mutex<Option<std::fs::File>>,
}

impl Stage2 {
    /// Opens the journal and loads it. Torn record files are moved aside and named; nothing is
    /// adopted yet (the manager does that with the backend in hand).
    pub(crate) fn open(cfg: Stage2Config, clock: Arc<dyn Clock>) -> io::Result<Arc<Stage2>> {
        cfg.policy.validate().map_err(|e| {
            io::Error::new(io::ErrorKind::InvalidInput, format!("stage2 policy: {e}"))
        })?;
        ensure_private_dir(&cfg.journal_dir)?;
        let lock = lock_journal(&cfg.journal_dir)?;
        let journal = Journal::open(&cfg.journal_dir)?;
        let base_s = cfg.epoch_base_s.unwrap_or_else(|| {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0.0, |d| d.as_secs_f64());
            now - clock.now_ms() as f64 / 1000.0
        });
        let scan = journal.scan()?;
        let mut startup = StartupReport::default();
        for t in &scan.torn {
            // A torn record cannot be trusted to say what the session was, so it is never adopted
            // or guessed at: it is moved aside as evidence and logged.
            journal.set_aside(&t.id)?;
            journal.event(
                &json!({"event": "torn_record", "computer": t.id, "error": t.error,
                "action": "set_aside_not_adopted"}),
            )?;
            startup.torn.push(t.id.clone());
        }
        let recs = scan
            .records
            .into_iter()
            .map(|r| (r.id.clone(), r))
            .collect::<BTreeMap<_, _>>();
        let policy = cfg.policy.clone();
        Ok(Arc::new(Stage2 {
            cfg,
            journal,
            clock,
            base_s,
            recs: Mutex::new(recs),
            pids: Mutex::new(HashMap::new()),
            unproven_logged: Mutex::new(BTreeSet::new()),
            policy: Mutex::new(policy),
            startup: Mutex::new(startup),
            journal_errors: AtomicU64::new(0),
            lock: Mutex::new(Some(lock)),
        }))
    }

    pub(crate) fn now_s(&self) -> f64 {
        self.base_s + self.clock.now_ms() as f64 / 1000.0
    }

    pub(crate) fn policy(&self) -> AdmitPolicy {
        locked(&self.policy).clone()
    }

    pub(crate) fn set_policy(&self, p: AdmitPolicy) {
        *locked(&self.policy) = p;
    }

    /// Gives the journal lock back (crash simulation only: see `ComputerManager::abandon`).
    pub(crate) fn release_lock(&self) {
        locked(&self.lock).take();
    }

    pub(crate) fn journal_errors(&self) -> u64 {
        self.journal_errors.load(Ordering::Relaxed)
    }

    pub(crate) fn record(&self, id: &str) -> Option<ComputerRecord> {
        locked(&self.recs).get(id).cloned()
    }

    pub(crate) fn records(&self) -> Vec<ComputerRecord> {
        locked(&self.recs).values().cloned().collect()
    }

    pub(crate) fn unsettled(&self) -> usize {
        locked(&self.recs)
            .values()
            .filter(|r| r.state != RecordState::Closed)
            .count()
    }

    /// Writes a new version of a record, then one event line; the mirror follows only if both
    /// reached disk.
    fn write(&self, rec: ComputerRecord, event: &str) -> io::Result<()> {
        let r = (|| {
            self.journal.put_computer(&rec)?;
            self.journal.event(&json!({
                "event": event, "computer": rec.id, "state": rec.state.as_str(),
                "reason": rec.reason, "at": self.now_s(),
            }))
        })();
        match r {
            Ok(()) => {
                locked(&self.recs).insert(rec.id.clone(), rec);
                Ok(())
            }
            Err(e) => {
                self.journal_errors.fetch_add(1, Ordering::Relaxed);
                Err(e)
            }
        }
    }

    fn change(&self, id: &str, event: &str, f: impl FnOnce(&mut ComputerRecord)) -> io::Result<()> {
        let Some(mut rec) = self.record(id) else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no journal record for {id}"),
            ));
        };
        f(&mut rec);
        self.write(rec, event)
    }

    /// `Starting`, durable, before anything is started.
    pub(crate) fn begin(
        &self,
        id: &str,
        tenant: &str,
        spec: &ComputerSpec,
        placement: &Placement,
        pool: Option<&str>,
        range: Option<IdRange>,
    ) -> io::Result<()> {
        let lease = Lease {
            idle_timeout_s: Some(spec.idle_timeout.as_secs_f64()),
            ttl_s: Some(spec.max_lifetime.as_secs_f64()),
        };
        let mut rec = ComputerRecord::starting(id, self.now_s(), lease);
        rec.tenant = Some(tenant.to_string());
        rec.pool = pool.map(str::to_string);
        rec.placement = placement.record();
        rec.idrange = range;
        rec.spec = Some(SpecRecord {
            width: spec.width,
            height: spec.height,
            max_lifetime_s: spec.max_lifetime.as_secs(),
            idle_timeout_s: spec.idle_timeout.as_secs(),
        });
        self.write(rec, "starting")
    }

    /// `Running`, once the Computer is registered. Remembers its primary pid (see
    /// [`Instance::primary_pid`](crate::Instance::primary_pid)) and the other pids to match exits against.
    pub(crate) fn running(&self, id: &str, primary: Option<u32>, pids: Vec<u32>) -> io::Result<()> {
        let stamps: Vec<crate::journal::PidStamp> = pids
            .iter()
            .map(|p| crate::journal::PidStamp::of(*p))
            .collect();
        locked(&self.pids).insert(id.to_string(), (primary, pids));
        self.change(id, "running", |r| {
            r.state = RecordState::Running;
            r.pids = stamps;
        })
    }

    /// A create that did not finish: the record closes with the reason and the range is returned.
    pub(crate) fn failed(&self, id: &str, why: &str) {
        let secs = 0.0;
        let r = self.change(id, "create_failed", |r| {
            r.state = RecordState::Closed;
            r.reason = Some(format!("create_failed: {why}"));
            r.ledger.record_failure(why, secs);
        });
        if r.is_err() {
            tracing::warn!(target: "computer_session::stage2", computer = id, "could not journal a failed create");
        }
        self.release_range(id);
    }

    /// Settles a record at startup (`Down`, `Quarantined`), with the reason.
    pub(crate) fn settle(&self, id: &str, to: RecordState, reason: String) -> io::Result<()> {
        self.change(id, "restart", |r| {
            r.state = to;
            r.reason = Some(reason);
        })
    }

    /// A session re-registered around a surviving desktop.
    pub(crate) fn adopted(&self, id: &str, primary: Option<u32>, pids: Vec<u32>) -> io::Result<()> {
        let stamps: Vec<crate::journal::PidStamp> = pids
            .iter()
            .map(|p| crate::journal::PidStamp::of(*p))
            .collect();
        locked(&self.pids).insert(id.to_string(), (primary, pids));
        self.change(id, "adopted", |r| {
            r.reason = Some("restart: adopted".to_string());
            r.pids = stamps;
        })
    }

    /// `Closing`, durable, before the close happens. An error is returned for the caller to log;
    /// the close itself must not be skipped because the journal is unwritable.
    pub(crate) fn closing(&self, id: &str, reason: &str) -> io::Result<()> {
        match self.record(id).map(|r| r.state) {
            Some(RecordState::Running | RecordState::Starting) => self.change(id, "closing", |r| {
                r.state = RecordState::Closing;
                r.reason = Some(reason.to_string());
            }),
            _ => Ok(()),
        }
    }

    /// `Closed`, after the close. Retains artifacts and returns the id range. A session already
    /// `Quarantined` or `Closed` keeps that state.
    pub(crate) fn closed(&self, id: &str, reason: &str) {
        let st = self.record(id).map(|r| r.state);
        if matches!(
            st,
            None | Some(RecordState::Closed | RecordState::Quarantined)
        ) {
            return;
        }
        let ended_valid = !reason.starts_with("create_failed")
            && !reason.starts_with("process_exit")
            && !reason.starts_with("wedged")
            && !reason.starts_with("desktop_died");
        if self
            .change(id, "closed", |r| {
                r.state = RecordState::Closed;
                r.reason = Some(reason.to_string());
            })
            .is_err()
        {
            tracing::warn!(target: "computer_session::stage2", computer = id, "could not journal a close");
        }
        self.release_range(id);
        self.retain_artifacts(id, ended_valid);
        locked(&self.pids).remove(id);
    }

    /// `Quarantined`, durable, before the session is stopped. The id range stays held.
    pub(crate) fn quarantine(&self, id: &str, reason: &str) -> io::Result<()> {
        locked(&self.pids).remove(id);
        self.change(id, "quarantined", |r| {
            r.state = RecordState::Quarantined;
            r.reason = Some(reason.to_string());
        })
    }

    /// Keeps a quarantined session's artifacts in full, after it has been stopped (never while it
    /// still runs: its files are not moved out from under it).
    pub(crate) fn retain_quarantined(&self, id: &str) {
        self.retain_artifacts(id, false);
    }

    pub(crate) fn quarantine_reason(&self, id: &str) -> Option<String> {
        self.record(id)
            .filter(|r| r.state == RecordState::Quarantined)
            .map(|r| r.reason.unwrap_or_else(|| "quarantined".to_string()))
    }

    fn release_range(&self, id: &str) {
        if let Some(r) = &self.cfg.idranges {
            r.release(id);
        }
    }

    fn retain_artifacts(&self, id: &str, ended_valid: bool) {
        let Some(a) = &self.cfg.artifacts else {
            return;
        };
        let dir = a.root.join(id);
        if !dir.is_dir() {
            return;
        }
        let rec = serde_json::to_value(self.record(id)).unwrap_or(serde_json::Value::Null);
        let disp = retention::disposition_for(a.mode, ended_valid, rec);
        match retention::retain(&dir, &a.retained, id, disp) {
            Ok(kept) => {
                let _ = self
                    .journal
                    .event(&json!({"event": "retained", "computer": id,
                    "class": kept.class.name(), "kept_bytes": kept.kept_bytes}));
                retention::prune(&a.retained, a.caps, Some(&kept.at));
            }
            Err(e) => {
                tracing::warn!(target: "computer_session::stage2", computer = id, error = %e, "artifacts kept in place: retention failed");
            }
        }
    }

    /// The validity gate for a recorded placement against the live policy: a failed gate is a
    /// quarantine reason, never a retry.
    pub(crate) fn placement_gate(&self, id: &str) -> NextStep {
        let mut rep = GateReport::default();
        match self.record(id) {
            Some(rec) => match locked(&self.policy).recheck(&rec.placement) {
                Ok(()) => rep.push(GateResult::pass(Gate::Placement, 0.0, json!({}))),
                Err(m) => rep.push(GateResult::fail(
                    Gate::Placement,
                    0.0,
                    json!({"mismatch": m.as_str()}),
                )),
            },
            None => rep.push(GateResult::pending(Gate::Placement)),
        }
        rep.next_step(&[Gate::Placement])
    }

    /// The named mismatch behind a failed placement gate.
    pub(crate) fn mismatch(&self, id: &str) -> Option<Mismatch> {
        let rec = self.record(id)?;
        locked(&self.policy).recheck(&rec.placement).err()
    }

    /// The session `tgid` belongs to, and whether it is that session's primary process (the one
    /// the backend named with `Instance::primary_pid`; a session whose backend names none has no
    /// primary, so an exit of one of its pids is journaled and never closes it).
    pub(crate) fn session_of_pid(&self, tgid: u32) -> Option<(String, bool)> {
        let p = locked(&self.pids);
        for (id, (primary, pids)) in p.iter() {
            if *primary == Some(tgid) {
                return Some((id.clone(), true));
            }
            if pids.contains(&tgid) {
                return Some((id.clone(), false));
            }
        }
        None
    }

    pub(crate) fn event(&self, v: serde_json::Value) {
        if self.journal.event(&v).is_err() {
            self.journal_errors.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Flushes `last_used` for a session when it moved on by at least `last_used_flush_s`.
    pub(crate) fn touch(&self, id: &str, last_used_s: f64) {
        let Some(rec) = self.record(id) else { return };
        if rec.state == RecordState::Running
            && last_used_s - rec.last_used >= self.cfg.last_used_flush_s
        {
            let _ = self.change(id, "touched", |r| r.last_used = last_used_s);
        }
    }

    /// A lease that ran out for a session the manager itself closed: its receipt line.
    pub(crate) fn receipt_closed_by_lease(&self, id: &str, reason: &str) -> Receipt {
        let r = Receipt {
            id: id.to_string(),
            action: "closed_by_lease",
            reason: reason.to_string(),
            proof: "owned",
        };
        self.log_receipt(&r);
        r
    }

    fn log_receipt(&self, r: &Receipt) {
        tracing::info!(target: "computer_session::reaper", computer = %r.id, action = r.action, reason = %r.reason, proof = r.proof, "reap");
        self.event(
            json!({"event": "reap", "computer": r.id, "action": r.action,
            "reason": r.reason, "proof": r.proof, "at": self.now_s()}),
        );
    }

    /// One bounded reaper pass over sessions the registry does not hold.
    ///
    /// A `Down` or `Quarantined` record (or a `Running` one nobody holds) whose lease ran out is
    /// reaped only when the backend **proves** nothing of it is alive: leftovers removed, record
    /// `Closed`, id range returned, one receipt line. `Alive` or `Unknown` is never killed or
    /// removed; a `skipped_unproven` line is written once per session per process. At most
    /// `reap_per_pass` records are acted on; a second pass over the same journal finds nothing
    /// left to do (idempotent).
    pub(crate) fn reap(
        &self,
        in_registry: &dyn Fn(&str) -> bool,
        backend_of: &BackendOf,
    ) -> Vec<Receipt> {
        let now = self.now_s();
        let mut out = vec![];
        let mut acted = 0usize;
        for rec in self.records() {
            if acted >= self.cfg.reap_per_pass {
                break;
            }
            if in_registry(&rec.id) {
                continue; // the Computer enforces its own lease; the manager closes it
            }
            let leaf = matches!(
                rec.state,
                RecordState::Down
                    | RecordState::Unverified
                    | RecordState::Quarantined
                    | RecordState::Running
            );
            if !leaf {
                continue;
            }
            // A record nobody holds is judged by the same lease rule, whatever its state said.
            let probe = ComputerRecord {
                state: if rec.state == RecordState::Running {
                    RecordState::Down
                } else {
                    rec.state
                },
                ..rec.clone()
            };
            let Some(why) = evaluate_record(&probe, now) else {
                continue;
            };
            let reason = match why {
                Expiry::Ttl => "ttl",
                Expiry::Idle => "idle",
            };
            let Ok(cid) = crate::ids::ComputerId::parse(&rec.id) else {
                continue;
            };
            // A pool the router no longer knows cannot prove anything: Unknown.
            let backend = backend_of(rec.pool.as_deref());
            let proof = backend
                .as_ref()
                .map_or(Liveness::Unknown, |b| b.liveness(&cid));
            match proof {
                Liveness::Dead => {
                    acted += 1;
                    let removed = backend.as_ref().is_some_and(|b| b.reap_leftovers(&cid));
                    let closed = self.change(&rec.id, "reaped", |r| {
                        r.state = RecordState::Closed;
                        r.reason = Some(format!("reaped: lease {reason}"));
                    });
                    if closed.is_ok() {
                        self.release_range(&rec.id);
                        self.retain_artifacts(&rec.id, false);
                        locked(&self.unproven_logged).remove(&rec.id);
                        let r = Receipt {
                            id: rec.id.clone(),
                            action: "reaped",
                            reason: reason.to_string(),
                            proof: if removed {
                                "dead"
                            } else {
                                "dead_nothing_to_remove"
                            },
                        };
                        self.log_receipt(&r);
                        out.push(r);
                    }
                }
                other => {
                    let first = locked(&self.unproven_logged).insert(rec.id.clone());
                    if first {
                        acted += 1;
                        let r = Receipt {
                            id: rec.id.clone(),
                            action: "skipped_unproven",
                            reason: reason.to_string(),
                            proof: if other == Liveness::Alive {
                                "alive"
                            } else {
                                "unknown"
                            },
                        };
                        self.log_receipt(&r);
                        out.push(r);
                    }
                }
            }
        }
        out
    }

    /// Applies [`Bounds`] and the artifact caps. See the module docs for the order.
    pub(crate) fn enforce_bounds(&self) -> BoundsReport {
        let b = self.cfg.bounds;
        let mut rep = BoundsReport::default();
        match self
            .journal
            .rotate_events(b.max_event_bytes, b.event_segments_kept)
        {
            Ok(r) => rep.rotated = r,
            Err(e) => {
                self.journal_errors.fetch_add(1, Ordering::Relaxed);
                tracing::warn!(target: "computer_session::stage2", error = %e, "event log rotation failed");
            }
        }
        let mut closed: Vec<ComputerRecord> = self
            .records()
            .into_iter()
            .filter(|r| r.state == RecordState::Closed)
            .collect();
        if closed.len() > b.max_closed_records {
            closed.sort_by(|a, b| {
                a.last_used
                    .partial_cmp(&b.last_used)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.id.cmp(&b.id))
            });
            let over = closed.len() - b.max_closed_records;
            for r in closed.into_iter().take(over) {
                if self
                    .journal
                    .remove(crate::journal::COMPUTERS, &r.id)
                    .is_ok()
                {
                    locked(&self.recs).remove(&r.id);
                    self.event(
                        json!({"event": "evicted", "computer": r.id, "class": "closed_record"}),
                    );
                    rep.evicted_records.push(r.id);
                }
            }
        }
        rep.evicted_torn = self.prune_torn(b.max_torn);
        if let Some(a) = &self.cfg.artifacts {
            rep.pruned_artifacts = retention::prune(&a.retained, a.caps, None).len();
        }
        rep
    }

    fn prune_torn(&self, keep: usize) -> usize {
        let dir = self.journal.dir().join(crate::journal::COMPUTERS);
        let Ok(rd) = std::fs::read_dir(&dir) else {
            return 0;
        };
        let mut torn: Vec<(std::time::SystemTime, PathBuf)> = rd
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "torn"))
            .map(|p| {
                let m = std::fs::metadata(&p)
                    .and_then(|m| m.modified())
                    .unwrap_or(UNIX_EPOCH);
                (m, p)
            })
            .collect();
        if torn.len() <= keep {
            return 0;
        }
        torn.sort();
        let over = torn.len() - keep;
        torn.into_iter()
            .take(over)
            .filter(|(_, p)| std::fs::remove_file(p).is_ok())
            .count()
    }
}

/// Creates `dir` `0700` if it is absent, and refuses one that is not private to the running user:
/// the journal holds tenant ids, placements (with dial-key fingerprints) and the whole event
/// history, so a group- or world-readable directory is a leak, not a convenience.
pub(crate) fn ensure_private_dir(dir: &std::path::Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    if !dir.exists() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
    }
    let md = std::fs::metadata(dir)?;
    if !md.is_dir() {
        return Err(io::Error::other(format!(
            "journal_dir {} is not a directory",
            dir.display()
        )));
    }
    let mode = md.permissions().mode() & 0o777;
    if mode & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "journal_dir {} has mode {mode:o}: it must not be accessible to group or others (chmod 700)",
                dir.display()
            ),
        ));
    }
    if md.uid() != rustix::process::geteuid().as_raw() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "journal_dir {} is not owned by the running user",
                dir.display()
            ),
        ));
    }
    Ok(())
}

/// What an operator release did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Released {
    /// The session.
    pub id: String,
    /// The state it was in.
    pub from: RecordState,
}

/// Every unsettled record in a journal directory, for an operator to read (offline: no backend).
pub fn list_unsettled(journal_dir: &std::path::Path) -> io::Result<Vec<ComputerRecord>> {
    ensure_private_dir(journal_dir)?;
    let j = Journal::open(journal_dir)?;
    Ok(j.scan()?
        .records
        .into_iter()
        .filter(|r| r.state != RecordState::Closed)
        .collect())
}

/// Takes the exclusive, non-blocking lock on `<journal_dir>/.lock` and returns the open file; the lock
/// is held as long as the file is. The gateway holds it for its whole life, and the release valve
/// takes it too, so an operator cannot release a record while a gateway (whose in-memory cap count
/// and next writes would disagree with the disk) holds the journal. A second gateway on the same
/// directory is refused for the same reason.
pub(crate) fn lock_journal(dir: &std::path::Path) -> io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(dir.join(".lock"))?;
    rustix::fs::flock(&f, rustix::fs::FlockOperation::NonBlockingLockExclusive).map_err(|e| {
        io::Error::new(
            io::ErrorKind::WouldBlock,
            format!(
                "journal {} is held by a running gateway (or another operator command): {e}; stop it first",
                dir.display()
            ),
        )
    })?;
    Ok(f)
}

/// Who is running this process: uid and login name (from `/etc/passwd` by uid, else `$USER`).
fn operator() -> (u32, String) {
    let uid = rustix::process::getuid().as_raw();
    let from_passwd = std::fs::read_to_string("/etc/passwd").ok().and_then(|t| {
        t.lines().find_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            (f.len() > 2 && f[2].parse::<u32>().ok() == Some(uid)).then(|| f[0].to_string())
        })
    });
    let login = from_passwd
        .or_else(|| std::env::var("USER").ok())
        .or_else(|| std::env::var("LOGNAME").ok())
        .unwrap_or_else(|| "unknown".to_string());
    (uid, login)
}

/// The operator release valve. Marks an `Unverified`, `Down` or `Quarantined` record `Closed` so it
/// stops counting against `max_unsettled` and its id range is not held again at the next start.
///
/// * **Offline and exclusive.** It takes the journal lock, so it refuses (`WouldBlock`, "held by a
///   running gateway") while a gateway has the journal. It needs no backend and **proves nothing**.
/// * **A reason is required** (`reason` must not be blank), and the event records who did it: the
///   operator's uid and login, and whether `force` was used.
/// * **Live pids are refused.** Each pid recorded with the session is checked (`/proc`, with its
///   start time, so a reused pid is not mistaken for it); if any still runs the release is refused
///   unless `force`. A weak check, not a proof: it catches the plain mistake.
/// * Only `unverified`, `down` and `quarantined` records can be released; `running`, `starting` and
///   `closing` are settled by the next start.
///
/// **A released record is leaked, not reaped:** `Closed` records are never looked at again, so
/// releasing a session that is actually alive leaks it forever.
pub fn release_record(
    journal_dir: &std::path::Path,
    id: &str,
    reason: &str,
    force: bool,
) -> io::Result<Released> {
    if reason.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a release needs a non-empty reason: it is the audit line",
        ));
    }
    ensure_private_dir(journal_dir)?;
    let _lock = lock_journal(journal_dir)?;
    let j = Journal::open(journal_dir)?;
    let Some(mut rec) = j.get_computer(id)? else {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("no journal record for {id}"),
        ));
    };
    let from = rec.state;
    if !matches!(
        from,
        RecordState::Unverified | RecordState::Down | RecordState::Quarantined
    ) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "{id} is {}: only unverified, down or quarantined records can be released",
                from.as_str()
            ),
        ));
    }
    let alive: Vec<u32> = rec
        .pids
        .iter()
        .filter(|p| p.alive())
        .map(|p| p.pid)
        .collect();
    if !alive.is_empty() && !force {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "{id}: recorded pid(s) {alive:?} still run; releasing would leak a live session (use --force if you are sure)"
            ),
        ));
    }
    let (uid, login) = operator();
    rec.state = RecordState::Closed;
    rec.reason = Some(format!(
        "released by operator {login} (uid {uid}): {}",
        reason.trim()
    ));
    j.put_computer(&rec)?;
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64());
    j.event(
        &json!({"event": "released", "computer": id, "from": from.as_str(),
        "state": "closed", "reason": rec.reason, "operator_uid": uid, "operator_login": login,
        "forced": force, "live_pids_at_release": alive, "at": at}),
    )?;
    Ok(Released {
        id: id.to_string(),
        from,
    })
}
