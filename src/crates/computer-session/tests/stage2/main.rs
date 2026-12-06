#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Stage 2 wired into the live `ComputerManager` lifecycle: admission, the crash-safe journal with
//! startup adoption, the validity gate with quarantine, the lease reaper, bounded retention, exit
//! observation, subuid ranges and the pool router. One acceptance row and one refusal row per
//! piece; each row goes through `ComputerManager`, not through the library module alone, so a row
//! turns red when the wiring is removed.

#[path = "../support/mod.rs"]
mod support;

use computer_session::journal::{ComputerRecord, Journal, RecordState};
use computer_session::lease::Lease;
use computer_session::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use support::*;

// ------------------------------------------------------------------------------------------ fixtures

/// A backend that remembers what it was asked, can adopt what "survived", and answers liveness.
struct StageBackend {
    created: AtomicUsize,
    adopt_calls: AtomicUsize,
    adoptable: Mutex<HashMap<String, Vec<u32>>>,
    liveness: Mutex<HashMap<String, Liveness>>,
    reaped: Mutex<Vec<String>>,
    destroyed: Arc<Mutex<Vec<String>>>,
    alive: Arc<Mutex<bool>>,
    /// What the journal said about the id at the moment `create` ran.
    journal_state_at_create: Mutex<Vec<String>>,
    journal_dir: Mutex<Option<PathBuf>>,
    pid_base: u32,
    no_primary: std::sync::atomic::AtomicBool,
    liveness_calls: AtomicUsize,
    #[allow(clippy::type_complexity)]
    adopt_hook: Mutex<Option<Arc<dyn Fn(&ComputerId) + Send + Sync>>>,
}

impl StageBackend {
    fn new(pid_base: u32) -> Arc<Self> {
        Arc::new(Self {
            created: AtomicUsize::new(0),
            adopt_calls: AtomicUsize::new(0),
            adoptable: Mutex::new(HashMap::new()),
            liveness: Mutex::new(HashMap::new()),
            reaped: Mutex::new(vec![]),
            destroyed: Arc::new(Mutex::new(vec![])),
            alive: Arc::new(Mutex::new(true)),
            journal_state_at_create: Mutex::new(vec![]),
            journal_dir: Mutex::new(None),
            pid_base,
            no_primary: std::sync::atomic::AtomicBool::new(false),
            liveness_calls: AtomicUsize::new(0),
            adopt_hook: Mutex::new(None),
        })
    }

    fn instance(&self, id: &str, pids: Vec<u32>) -> Box<dyn Instance> {
        Box::new(StageInstance {
            inner: MockInstance {
                on_terminate: Arc::new(Mutex::new(None)),
                rec: Recorder::default(),
                destroyed: Arc::new(Mutex::new(false)),
                alive: self.alive.clone(),
            },
            id: id.to_string(),
            primary: if self.no_primary.load(Ordering::SeqCst) {
                None
            } else {
                pids.first().copied()
            },
            pids,
            log: self.destroyed.clone(),
        })
    }

    fn created(&self) -> usize {
        self.created.load(Ordering::SeqCst)
    }
}

impl ComputerBackend for StageBackend {
    fn name(&self) -> &'static str {
        "stage"
    }
    fn create(
        &self,
        id: &ComputerId,
        _spec: &ComputerSpec,
    ) -> Result<Box<dyn Instance>, BackendError> {
        let n = self.created.fetch_add(1, Ordering::SeqCst) as u32;
        if let Some(d) = self.journal_dir.lock().unwrap().clone() {
            let p = d.join("computers").join(format!("{}.json", id.as_str()));
            let s = std::fs::read(&p)
                .ok()
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                .and_then(|v| v["state"].as_str().map(str::to_string))
                .unwrap_or_else(|| "none".to_string());
            self.journal_state_at_create.lock().unwrap().push(s);
        }
        let base = self.pid_base + n * 10;
        Ok(self.instance(id.as_str(), vec![base, base + 1]))
    }
    fn adopt(
        &self,
        id: &ComputerId,
        _spec: &ComputerSpec,
    ) -> Result<Option<Box<dyn Instance>>, BackendError> {
        self.adopt_calls.fetch_add(1, Ordering::SeqCst);
        let hook = self.adopt_hook.lock().unwrap().clone();
        if let Some(h) = hook {
            h(id);
        }
        let pids = self.adoptable.lock().unwrap().get(id.as_str()).cloned();
        Ok(pids.map(|p| self.instance(id.as_str(), p)))
    }
    fn liveness(&self, id: &ComputerId) -> Liveness {
        self.liveness_calls.fetch_add(1, Ordering::SeqCst);
        self.liveness
            .lock()
            .unwrap()
            .get(id.as_str())
            .copied()
            .unwrap_or(Liveness::Unknown)
    }
    fn reap_leftovers(&self, id: &ComputerId) -> bool {
        self.reaped.lock().unwrap().push(id.as_str().to_string());
        true
    }
}

struct StageInstance {
    inner: MockInstance,
    id: String,
    pids: Vec<u32>,
    log: Arc<Mutex<Vec<String>>>,
    primary: Option<u32>,
}

impl Instance for StageInstance {
    fn size(&self) -> (u16, u16) {
        self.inner.size()
    }
    fn frame_source(&self) -> Result<Box<dyn computer_display::FrameSource>, BackendError> {
        self.inner.frame_source()
    }
    fn input_sink(&self) -> Result<Box<dyn computer_display::InputSink>, BackendError> {
        self.inner.input_sink()
    }
    fn x11_addr(&self) -> Option<computer_display::x11::DisplayAddr> {
        None
    }
    fn exec(&mut self, s: &WorkloadSpec) -> Result<WorkloadId, BackendError> {
        self.inner.exec(s)
    }
    fn workloads(&mut self) -> Vec<WorkloadStatus> {
        vec![]
    }
    fn is_alive(&mut self) -> bool {
        self.inner.is_alive()
    }
    fn hardening(&self) -> HardeningReport {
        self.inner.hardening()
    }
    fn primary_pid(&self) -> Option<u32> {
        self.primary
    }

    fn process_ids(&self) -> Vec<u32> {
        self.pids.clone()
    }
    fn terminator(&self) -> Terminator {
        self.inner.terminator()
    }
    fn destroy(&mut self) {
        self.log.lock().unwrap().push(self.id.clone());
        self.inner.destroy();
    }
}

fn cid(n: u8) -> String {
    format!("cmp_{:032x}", n)
}

fn jdir(root: &Path) -> PathBuf {
    root.join("journal")
}

fn cfg(root: &Path) -> Stage2Config {
    let mut c = Stage2Config::new(jdir(root));
    c.epoch_base_s = Some(1_000_000.0);
    c
}

fn mgr_with(
    b: &Arc<StageBackend>,
    clock: &Arc<ManualClock>,
    cfg: Stage2Config,
    limits: ManagerLimits,
) -> ComputerManager {
    *b.journal_dir.lock().unwrap() = Some(cfg.journal_dir.clone());
    ComputerManager::with_clock(b.clone(), limits, clock.clone())
        .with_stage2(cfg)
        .unwrap()
}

fn mgr(b: &Arc<StageBackend>, clock: &Arc<ManualClock>, cfg: Stage2Config) -> ComputerManager {
    mgr_with(b, clock, cfg, ManagerLimits::default())
}

fn clock() -> Arc<ManualClock> {
    Arc::new(ManualClock::new(1_000))
}

fn events(root: &Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(jdir(root).join("events.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn refused(r: Result<Computer, ManagerError>) -> Refused {
    match r {
        Err(ManagerError::Refused(x)) => *x,
        Ok(_) => panic!("admitted"),
        Err(e) => panic!("wrong error: {e:?}"),
    }
}

fn record_files(root: &Path, ext: &str) -> usize {
    std::fs::read_dir(jdir(root).join("computers"))
        .map(|d| {
            d.filter_map(|e| e.ok())
                .filter(|e| e.path().to_string_lossy().ends_with(ext))
                .count()
        })
        .unwrap_or(0)
}

fn down_record(root: &Path, n: u8, state: RecordState, idle: f64) -> String {
    let id = cid(n);
    let j = Journal::open(jdir(root)).unwrap();
    let mut r = ComputerRecord::starting(
        id.clone(),
        1_000_000.0,
        Lease {
            idle_timeout_s: Some(idle),
            ttl_s: None,
        },
    );
    r.state = state;
    r.tenant = Some("acme".into());
    j.put_computer(&r).unwrap();
    id
}

fn eu_desktop() -> Placement {
    Placement::new("eu", "desktop")
}

// -------------------------------------------------------------------------------- a. admission

#[test]
fn a_admitted_create_goes_through_and_is_journaled() {
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(100);
    let m = mgr(
        &b,
        &clock(),
        Stage2Config {
            policy: AdmitPolicy::default()
                .segments(&["eu"])
                .image_classes(&["desktop"])
                .require_dialkey()
                .accept_dialkey("k1"),
            ..cfg(d.path())
        },
    );
    let c = m
        .create_placed(
            &tenant("acme"),
            &ComputerSpec::default(),
            None,
            &eu_desktop().with_dialkey("k1"),
        )
        .unwrap();
    assert_eq!(m.record_state(c.id()), Some(RecordState::Running));
    assert_eq!(b.created(), 1);
}

#[test]
fn a_each_refusal_is_named_and_nothing_is_half_created() {
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(100);
    let m = mgr(
        &b,
        &clock(),
        Stage2Config {
            policy: AdmitPolicy::default()
                .segments(&["eu"])
                .image_classes(&["desktop"])
                .require_dialkey()
                .accept_dialkey("k1"),
            idranges: Some(Arc::new(IdRanges::new(vec![100_000, 165_536]))),
            ..cfg(d.path())
        },
    );
    let t = tenant("acme");
    let s = ComputerSpec::default();
    let why = |p: Placement| refused(m.create_placed(&t, &s, None, &p)).reason;
    assert_eq!(
        why(Placement::new("us", "desktop").with_dialkey("k1")),
        RefusedReason::Segment
    );
    assert_eq!(
        why(Placement::new("eu", "mobile").with_dialkey("k1")),
        RefusedReason::ImageClass
    );
    assert_eq!(why(eu_desktop()), RefusedReason::MissingDialKey);
    assert_eq!(
        why(eu_desktop().with_dialkey("wrong")),
        RefusedReason::DialKeyRejected
    );
    // Nothing was started, journaled, or given an id range.
    assert_eq!(b.created(), 0, "the backend was never asked");
    assert_eq!(record_files(d.path(), ".json"), 0, "no record exists");
    assert!(events(d.path()).is_empty(), "no event was written");
}

#[test]
fn a_capacity_refusal_is_named_and_counts_the_live_sessions() {
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(100);
    let m = mgr_with(
        &b,
        &clock(),
        cfg(d.path()),
        ManagerLimits {
            max_total: 1,
            max_per_tenant: 4,
        },
    );
    let t = tenant("acme");
    m.create(&t, &ComputerSpec::default(), None).unwrap();
    let r = refused(m.create(&t, &ComputerSpec::default(), None));
    assert_eq!(r.reason, RefusedReason::Capacity);
    assert_eq!(b.created(), 1);
    assert_eq!(record_files(d.path(), ".json"), 1);
}

#[test]
fn a_unsettled_record_cap_refuses_as_capacity() {
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(100);
    let mut c = cfg(d.path());
    c.bounds.max_unsettled = 1;
    let m = mgr(&b, &clock(), c);
    let t = tenant("acme");
    m.create(&t, &ComputerSpec::default(), None).unwrap();
    let r = refused(m.create(&t, &ComputerSpec::default(), None));
    assert_eq!(r.reason, RefusedReason::Capacity);
    assert!(r.detail.contains("unsettled"), "{}", r.detail);
}

// ---------------------------------------------------------------------- b. journal and adoption

#[test]
fn b_starting_is_durable_before_the_backend_runs_and_every_transition_is_logged_in_order() {
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(100);
    let m = mgr(&b, &clock(), cfg(d.path()));
    let c = m
        .create(&tenant("acme"), &ComputerSpec::default(), None)
        .unwrap();
    assert_eq!(
        *b.journal_state_at_create.lock().unwrap(),
        vec!["starting".to_string()],
        "the record said starting when the backend began"
    );
    assert_eq!(m.record_state(c.id()), Some(RecordState::Running));
    m.destroy(&tenant("acme"), c.id(), "bye").unwrap();
    assert_eq!(m.record_state(c.id()), Some(RecordState::Closed));
    let states: Vec<String> = events(d.path())
        .iter()
        .filter(|e| e["computer"] == c.id().as_str())
        .map(|e| e["state"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(states, ["starting", "running", "closing", "closed"]);
}

#[test]
fn b_a_failed_create_closes_its_record_and_is_not_left_starting() {
    struct Failing;
    impl ComputerBackend for Failing {
        fn name(&self) -> &'static str {
            "failing"
        }
        fn create(
            &self,
            _: &ComputerId,
            _: &ComputerSpec,
        ) -> Result<Box<dyn Instance>, BackendError> {
            Err(BackendError::Invalid("boom".into()))
        }
    }
    let d = tempfile::tempdir().unwrap();
    let m = ComputerManager::with_clock(Arc::new(Failing), ManagerLimits::default(), clock())
        .with_stage2(cfg(d.path()))
        .unwrap();
    assert!(m
        .create(&tenant("acme"), &ComputerSpec::default(), None)
        .is_err());
    let recs = Journal::open(jdir(d.path())).unwrap().computers().unwrap();
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].state, RecordState::Closed);
    assert!(recs[0]
        .reason
        .as_ref()
        .unwrap()
        .starts_with("create_failed"));
    assert_eq!(recs[0].ledger.attempts(), 1);
}

#[test]
fn b_a_restart_adopts_a_running_session_instead_of_orphaning_it() {
    let d = tempfile::tempdir().unwrap();
    let b1 = StageBackend::new(100);
    let m1 = mgr(&b1, &clock(), cfg(d.path()));
    let c = m1
        .create(&tenant("acme"), &ComputerSpec::default(), None)
        .unwrap();
    let id = c.id().clone();
    // Crash: the manager never runs its shutdown path, so the record stays Running.
    m1.abandon();

    let b2 = StageBackend::new(900);
    b2.adoptable
        .lock()
        .unwrap()
        .insert(id.as_str().to_string(), vec![4242, 4243]);
    let m2 = mgr(&b2, &clock(), cfg(d.path()));
    let rep = m2.startup_report().unwrap();
    assert_eq!(rep.adopted, vec![id.as_str().to_string()]);
    assert_eq!(b2.created(), 0, "adopted, not recreated");
    let got = m2.get(&tenant("acme"), &id).unwrap();
    assert_eq!(got.status().pids, vec![4242, 4243]);
    assert_eq!(m2.record_state(&id), Some(RecordState::Running));
    assert!(
        m2.get(&tenant("other"), &id).is_err(),
        "tenant boundary holds"
    );
}

#[test]
fn b_a_session_nobody_can_adopt_is_unverified_and_is_not_recreated() {
    let d = tempfile::tempdir().unwrap();
    let b1 = StageBackend::new(100);
    let m1 = mgr(&b1, &clock(), cfg(d.path()));
    let id = m1
        .create(&tenant("acme"), &ComputerSpec::default(), None)
        .unwrap()
        .id()
        .clone();
    m1.abandon();

    let b2 = StageBackend::new(900); // nothing survived
    let m2 = mgr(&b2, &clock(), cfg(d.path()));
    assert_eq!(
        m2.startup_report().unwrap().unverified,
        vec![id.as_str().to_string()]
    );
    assert_eq!(m2.record_state(&id), Some(RecordState::Unverified));
    assert!(matches!(
        m2.get(&tenant("acme"), &id),
        Err(ManagerError::NotFound)
    ));
    assert_eq!(b2.created(), 0);
}

#[test]
fn b_a_create_or_teardown_cut_off_by_a_crash_is_quarantined_not_retried() {
    let d = tempfile::tempdir().unwrap();
    let starting = down_record(d.path(), 1, RecordState::Starting, 600.0);
    let closing = down_record(d.path(), 2, RecordState::Closing, 600.0);
    let b = StageBackend::new(100);
    let m = mgr(&b, &clock(), cfg(d.path()));
    let rep = m.startup_report().unwrap();
    assert_eq!(rep.quarantined.len(), 2);
    assert!(rep.quarantined[0].1.contains("interrupted while starting"));
    assert!(rep.quarantined[1].1.contains("interrupted while closing"));
    let s = ComputerId::parse(&starting).unwrap();
    assert_eq!(m.record_state(&s), Some(RecordState::Quarantined));
    match m.get(&tenant("acme"), &s) {
        Err(ManagerError::Quarantined(why)) => assert!(why.contains("interrupted"), "{why}"),
        other => panic!("{other:?}"),
    }
    let _ = closing;
    assert_eq!(b.created(), 0, "nothing is recreated");
    assert_eq!(
        b.adopt_calls.load(Ordering::SeqCst),
        0,
        "and nothing is adopted"
    );
}

#[test]
fn b_a_torn_record_is_moved_aside_named_and_never_adopted() {
    let d = tempfile::tempdir().unwrap();
    let good = down_record(d.path(), 1, RecordState::Down, 600.0);
    let torn = cid(2);
    std::fs::write(
        jdir(d.path())
            .join("computers")
            .join(format!("{torn}.json")),
        b"{\"id\": \"cmp_",
    )
    .unwrap();
    let b = StageBackend::new(100);
    let m = mgr(&b, &clock(), cfg(d.path()));
    let rep = m.startup_report().unwrap();
    assert_eq!(rep.torn, vec![torn.clone()]);
    assert!(jdir(d.path())
        .join("computers")
        .join(format!("{torn}.json.torn"))
        .exists());
    assert!(!jdir(d.path())
        .join("computers")
        .join(format!("{torn}.json"))
        .exists());
    assert_eq!(b.adopt_calls.load(Ordering::SeqCst), 0);
    assert!(events(d.path())
        .iter()
        .any(|e| e["event"] == "torn_record" && e["computer"] == torn.as_str()));
    // The intact neighbour is unaffected by the torn one.
    assert_eq!(
        m.record_state(&ComputerId::parse(&good).unwrap()),
        Some(RecordState::Down)
    );
}

// ------------------------------------------------------------------ c. validity gate, quarantine

#[test]
fn c_a_session_that_still_matches_is_served() {
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(100);
    let m = mgr(
        &b,
        &clock(),
        Stage2Config {
            policy: AdmitPolicy::default()
                .segments(&["eu"])
                .require_dialkey()
                .accept_dialkey("k1"),
            ..cfg(d.path())
        },
    );
    let t = tenant("acme");
    let c = m
        .create_placed(
            &t,
            &ComputerSpec::default(),
            None,
            &eu_desktop().with_dialkey("k1"),
        )
        .unwrap();
    m.tick();
    assert!(m.get(&t, c.id()).is_ok());
    assert_eq!(m.record_state(c.id()), Some(RecordState::Running));
}

#[test]
fn c_a_withdrawn_segment_quarantines_the_session_it_does_not_serve_and_is_not_recreated() {
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(100);
    let pol = AdmitPolicy::default().segments(&["eu", "us"]);
    let m = mgr(
        &b,
        &clock(),
        Stage2Config {
            policy: pol,
            ..cfg(d.path())
        },
    );
    let t = tenant("acme");
    let c = m
        .create_placed(&t, &ComputerSpec::default(), None, &eu_desktop())
        .unwrap();
    m.set_policy(AdmitPolicy::default().segments(&["us"]))
        .unwrap();
    match m.get(&t, c.id()) {
        Err(ManagerError::Quarantined(why)) => assert_eq!(why, "placement:segment_mismatch"),
        other => panic!("{other:?}"),
    }
    assert_eq!(m.record_state(c.id()), Some(RecordState::Quarantined));
    assert!(c.is_closed(), "it was stopped");
    assert!(b
        .destroyed
        .lock()
        .unwrap()
        .contains(&c.id().as_str().to_string()));
    // Still quarantined, still not served, and nothing was created in its place.
    m.tick();
    assert!(matches!(
        m.get(&t, c.id()),
        Err(ManagerError::Quarantined(_))
    ));
    assert_eq!(b.created(), 1, "never silently recreated");
    assert_eq!(
        m.record(c.id()).unwrap().reason.as_deref(),
        Some("placement:segment_mismatch")
    );
}

#[test]
fn c_a_revoked_dial_key_and_a_dropped_image_class_are_named_on_the_tick() {
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(100);
    let m = mgr(
        &b,
        &clock(),
        Stage2Config {
            policy: AdmitPolicy::default()
                .require_dialkey()
                .accept_dialkey("k1"),
            ..cfg(d.path())
        },
    );
    let t = tenant("acme");
    let s = ComputerSpec::default();
    let a = m
        .create_placed(&t, &s, None, &eu_desktop().with_dialkey("k1"))
        .unwrap();
    m.set_policy(
        AdmitPolicy::default()
            .require_dialkey()
            .accept_dialkey("k2"),
    )
    .unwrap();
    m.tick();
    assert_eq!(
        m.record(a.id()).unwrap().reason.as_deref(),
        Some("placement:dialkey_revoked")
    );
    assert_eq!(m.live(), 0);

    m.set_policy(AdmitPolicy::default().image_classes(&["desktop"]))
        .unwrap();
    let c = m.create_placed(&t, &s, None, &eu_desktop()).unwrap();
    m.set_policy(AdmitPolicy::default().image_classes(&["browser"]))
        .unwrap();
    m.tick();
    assert_eq!(
        m.record(c.id()).unwrap().reason.as_deref(),
        Some("placement:image_class_mismatch")
    );
}

#[test]
fn c_an_adopted_session_is_gated_before_it_serves() {
    let d = tempfile::tempdir().unwrap();
    let b1 = StageBackend::new(100);
    let m1 = mgr(
        &b1,
        &clock(),
        Stage2Config {
            policy: AdmitPolicy::default().segments(&["eu"]),
            ..cfg(d.path())
        },
    );
    let id = m1
        .create_placed(
            &tenant("acme"),
            &ComputerSpec::default(),
            None,
            &eu_desktop(),
        )
        .unwrap()
        .id()
        .clone();
    m1.abandon();

    let b2 = StageBackend::new(900);
    b2.adoptable
        .lock()
        .unwrap()
        .insert(id.as_str().to_string(), vec![7]);
    // The segment was withdrawn while the process was down.
    let m2 = mgr(
        &b2,
        &clock(),
        Stage2Config {
            policy: AdmitPolicy::default().segments(&["us"]),
            ..cfg(d.path())
        },
    );
    let rep = m2.startup_report().unwrap();
    assert!(rep.adopted.is_empty());
    assert_eq!(rep.quarantined[0].1, "placement:segment_mismatch");
    assert!(b2
        .destroyed
        .lock()
        .unwrap()
        .contains(&id.as_str().to_string()));
    assert!(matches!(
        m2.get(&tenant("acme"), &id),
        Err(ManagerError::Quarantined(_))
    ));
}

// ------------------------------------------------------------------------------- d. lease reaper

#[test]
fn d_an_expired_session_proven_dead_is_reaped_once_with_one_receipt_line() {
    let d = tempfile::tempdir().unwrap();
    let id = down_record(d.path(), 1, RecordState::Unverified, 10.0);
    let b = StageBackend::new(100);
    b.liveness
        .lock()
        .unwrap()
        .insert(id.clone(), Liveness::Dead);
    let ck = clock();
    let m = mgr(&b, &ck, cfg(d.path()));
    assert!(m.reap().is_empty(), "the lease has not run out yet");
    ck.advance(20_000);
    let r = m.reap();
    assert_eq!(r.len(), 1);
    assert_eq!(
        (r[0].action, r[0].reason.as_str(), r[0].proof),
        ("reaped", "idle", "dead")
    );
    assert_eq!(*b.reaped.lock().unwrap(), vec![id.clone()]);
    assert_eq!(
        m.record_state(&ComputerId::parse(&id).unwrap()),
        Some(RecordState::Closed)
    );
    assert!(
        m.reap().is_empty(),
        "idempotent: a second pass finds nothing"
    );
    assert_eq!(
        events(d.path())
            .iter()
            .filter(|e| e["event"] == "reap")
            .count(),
        1,
        "one receipt line per reap"
    );
}

#[test]
fn d_a_reaper_that_cannot_prove_death_does_not_kill_or_remove() {
    let d = tempfile::tempdir().unwrap();
    let unknown = down_record(d.path(), 1, RecordState::Down, 10.0);
    let alive = down_record(d.path(), 2, RecordState::Quarantined, 10.0);
    let b = StageBackend::new(100);
    b.liveness
        .lock()
        .unwrap()
        .insert(alive.clone(), Liveness::Alive);
    let ck = clock();
    let m = mgr(&b, &ck, cfg(d.path()));
    ck.advance(20_000);
    let r = m.reap();
    assert_eq!(r.len(), 2);
    assert!(r.iter().all(|x| x.action == "skipped_unproven"));
    assert_eq!(
        r.iter().map(|x| x.proof).collect::<Vec<_>>(),
        vec!["unknown", "alive"]
    );
    assert!(b.reaped.lock().unwrap().is_empty(), "nothing was removed");
    assert_eq!(
        m.record_state(&ComputerId::parse(&unknown).unwrap()),
        Some(RecordState::Down)
    );
    assert_eq!(
        m.record_state(&ComputerId::parse(&alive).unwrap()),
        Some(RecordState::Quarantined)
    );
    // The skip is logged once, not on every tick.
    assert!(m.reap().is_empty());
}

#[test]
fn d_a_pass_is_bounded() {
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(100);
    for n in 1..=5u8 {
        let id = down_record(d.path(), n, RecordState::Down, 10.0);
        b.liveness.lock().unwrap().insert(id, Liveness::Dead);
    }
    let ck = clock();
    let mut c = cfg(d.path());
    c.reap_per_pass = 2;
    let m = mgr(&b, &ck, c);
    ck.advance(20_000);
    let sizes: Vec<usize> = (0..4).map(|_| m.reap().len()).collect();
    assert_eq!(sizes, vec![2, 2, 1, 0]);
}

#[test]
fn d_a_live_session_whose_lease_ran_out_is_closed_by_its_lease_with_a_receipt() {
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(100);
    let ck = clock();
    let m = mgr(&b, &ck, cfg(d.path()));
    let s = ComputerSpec {
        idle_timeout: Duration::from_secs(60),
        ..ComputerSpec::default()
    };
    let c = m.create(&tenant("acme"), &s, None).unwrap();
    ck.advance(61_000);
    m.tick();
    assert!(c.is_closed());
    assert_eq!(m.record_state(c.id()), Some(RecordState::Closed));
    assert_eq!(m.record(c.id()).unwrap().reason.as_deref(), Some("idle"));
    assert!(events(d.path()).iter().any(|e| e["event"] == "reap"
        && e["action"] == "closed_by_lease"
        && e["reason"] == "idle"));
}

// ---------------------------------------------------------------------------- e. bounded retention

#[test]
fn e_the_event_log_rotates_and_keeps_a_bounded_number_of_segments() {
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(100);
    let mut c = cfg(d.path());
    c.bounds.max_event_bytes = 400;
    c.bounds.event_segments_kept = 2;
    let m = mgr(&b, &clock(), c);
    let t = tenant("acme");
    for _ in 0..12 {
        let x = m.create(&t, &ComputerSpec::default(), None).unwrap();
        m.destroy(&t, x.id(), "bye").unwrap();
        m.enforce_bounds();
    }
    let j = jdir(d.path());
    assert!(j.join("events.jsonl.1").exists(), "it rotated");
    assert!(j.join("events.jsonl.2").exists());
    assert!(
        !j.join("events.jsonl.3").exists(),
        "no more than the stated number of segments"
    );
    let live = std::fs::metadata(j.join("events.jsonl")).unwrap().len();
    assert!(
        live < 400 + 600,
        "the live segment is bounded by max + one write burst: {live}"
    );
}

#[test]
fn e_closed_records_are_evicted_oldest_first_and_live_ones_never() {
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(100);
    let ck = clock();
    let mut c = cfg(d.path());
    c.bounds.max_closed_records = 3;
    let m = mgr(&b, &ck, c);
    let t = tenant("acme");
    let keep = m.create(&t, &ComputerSpec::default(), None).unwrap();
    let mut ids = vec![];
    for _ in 0..6 {
        let x = m.create(&t, &ComputerSpec::default(), None).unwrap();
        ids.push(x.id().clone());
        ck.advance(10_000);
        m.destroy(&t, x.id(), "bye").unwrap();
    }
    let rep = m.enforce_bounds();
    assert_eq!(rep.evicted_records.len(), 3);
    let want: Vec<String> = ids[..3].iter().map(|i| i.as_str().to_string()).collect();
    let mut got = rep.evicted_records.clone();
    got.sort();
    let mut want_sorted = want;
    want_sorted.sort();
    assert_eq!(got, want_sorted, "the oldest three went");
    assert_eq!(m.record_state(keep.id()), Some(RecordState::Running));
    assert_eq!(m.record_state(&ids[5]), Some(RecordState::Closed));
    assert_eq!(m.record_state(&ids[0]), None);
}

#[test]
fn e_torn_files_are_bounded_too() {
    let d = tempfile::tempdir().unwrap();
    for n in 1..=5u8 {
        drop(Journal::open(jdir(d.path())).unwrap()); // creates it private
        std::fs::write(
            jdir(d.path())
                .join("computers")
                .join(format!("{}.json", cid(n))),
            b"{",
        )
        .unwrap();
    }
    let b = StageBackend::new(100);
    let mut c = cfg(d.path());
    c.bounds.max_torn = 2;
    let m = mgr(&b, &clock(), c);
    assert_eq!(m.startup_report().unwrap().torn.len(), 5);
    let rep = m.enforce_bounds();
    assert_eq!(rep.evicted_torn, 3);
    assert_eq!(record_files(d.path(), ".torn"), 2);
}

#[test]
fn e_artifacts_follow_the_two_classes_and_the_cap() {
    let d = tempfile::tempdir().unwrap();
    let art = d.path().join("art");
    let ret = d.path().join("ret");
    let b = StageBackend::new(100);
    let m = mgr(
        &b,
        &clock(),
        Stage2Config {
            artifacts: Some(Artifacts {
                root: art.clone(),
                retained: ret.clone(),
                mode: computer_session::retention::Mode::FailuresFull,
                caps: computer_session::retention::Caps::default(),
            }),
            policy: AdmitPolicy::default().segments(&["eu", "us"]),
            ..cfg(d.path())
        },
    );
    let t = tenant("acme");
    let mk = |c: &Computer| {
        let p = art.join(c.id().as_str());
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join("log.txt"), b"hello").unwrap();
    };
    let ok = m
        .create_placed(&t, &ComputerSpec::default(), None, &eu_desktop())
        .unwrap();
    mk(&ok);
    m.destroy(&t, ok.id(), "bye").unwrap();
    assert!(ret
        .join("summary")
        .join(format!("{}.summary.json", ok.id()))
        .exists());
    assert!(
        !art.join(ok.id().as_str()).exists(),
        "the source directory is gone"
    );

    let bad = m
        .create_placed(&t, &ComputerSpec::default(), None, &eu_desktop())
        .unwrap();
    mk(&bad);
    m.set_policy(AdmitPolicy::default().segments(&["us"]))
        .unwrap();
    let _ = m.get(&t, bad.id());
    assert!(
        ret.join("full")
            .join(bad.id().as_str())
            .join("log.txt")
            .exists(),
        "a quarantined session keeps everything"
    );
}

// ------------------------------------------------------------------------ f. netlink crashwatch

#[test]
fn f_an_observed_exit_of_the_primary_process_closes_the_session_without_a_poll() {
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(5_000);
    let (tx, src) = channel_source();
    let m = mgr(&b, &clock(), cfg(d.path())).with_crashwatch_source(src);
    assert_eq!(m.crashwatch_mode(), CrashWatchMode::Injected);
    let t = tenant("acme");
    let c = m.create(&t, &ComputerSpec::default(), None).unwrap();
    let pids = c.status().pids;
    // A non-primary pid dying is an event, not a close.
    tx.send(ExitEvent {
        tgid: pids[1],
        status: 0,
    })
    .unwrap();
    // The primary dies of SIGSEGV.
    tx.send(ExitEvent {
        tgid: pids[0],
        status: 11,
    })
    .unwrap();
    for _ in 0..100 {
        if c.is_closed() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        c.is_closed(),
        "closed by the exit event; tick was never called"
    );
    // Closed is journaled right after the close, by the watch thread; wait for it.
    for _ in 0..100 {
        if m.record_state(c.id()) == Some(RecordState::Closed) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(m.record_state(c.id()), Some(RecordState::Closed));
    assert_eq!(
        m.record(c.id()).unwrap().reason.as_deref(),
        Some("process_exit: signal 11")
    );
    let ev = events(d.path());
    assert!(ev
        .iter()
        .any(|e| e["event"] == "process_exit" && e["tgid"] == pids[1] && e["primary"] == false));
}

#[test]
fn f_an_exit_that_is_not_a_sessions_is_ignored() {
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(5_000);
    let m = mgr(&b, &clock(), cfg(d.path()));
    let c = m
        .create(&tenant("acme"), &ComputerSpec::default(), None)
        .unwrap();
    assert!(!m.on_process_exit(ExitEvent { tgid: 1, status: 0 }));
    assert!(!c.is_closed());
    // The same call, with a pid that is the session's, is the close path.
    assert!(m.on_process_exit(ExitEvent {
        tgid: c.status().pids[0],
        status: 9
    }));
    assert!(c.is_closed());
}

#[test]
fn f_when_netlink_is_unavailable_the_fallback_is_stated_and_the_tick_poll_closes_a_dead_desktop() {
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(5_000);
    let m = mgr(&b, &clock(), cfg(d.path())).with_crashwatch_netlink();
    // On a host without CAP_NET_ADMIN this is TickPoll with a reason; on one with it, Netlink.
    // Either way the mode is stated, never silent.
    let mode = m.crashwatch_mode();
    match &mode {
        CrashWatchMode::Netlink => {}
        CrashWatchMode::TickPoll { why } => {
            assert!(!why.is_empty());
            assert!(events(d.path()).iter().any(|e| e["event"] == "crashwatch"
                && e["mode"] == "tick_poll"
                && e["why"] == why.as_str()));
        }
        CrashWatchMode::Injected => panic!("not injected"),
    }
    eprintln!("crashwatch mode on this host: {}", mode.as_str());
    // The fallback itself: a dead desktop is found by the tick.
    let c = m
        .create(&tenant("acme"), &ComputerSpec::default(), None)
        .unwrap();
    *b.alive.lock().unwrap() = false;
    m.tick();
    assert!(c.is_closed());
    assert_eq!(m.record_state(c.id()), Some(RecordState::Closed));
    assert_eq!(
        m.record(c.id()).unwrap().reason.as_deref(),
        Some("desktop_died")
    );
}

#[test]
fn f_without_stage2_the_crashwatch_says_why_it_is_off() {
    let b = StageBackend::new(1);
    let m =
        ComputerManager::with_clock(b, ManagerLimits::default(), clock()).with_crashwatch_netlink();
    match m.crashwatch_mode() {
        CrashWatchMode::TickPoll { why } => assert!(why.len() > 3),
        CrashWatchMode::Netlink => {} // a connector opened but nothing registers pids: still stated
        CrashWatchMode::Injected => panic!(),
    }
}

// ---------------------------------------------------------------------------- g. subuid id range

#[test]
fn g_each_session_holds_a_distinct_range_recorded_on_its_record_and_reclaimed_on_close() {
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(100);
    let ranges = Arc::new(IdRanges::new(vec![100_000, 165_536, 231_072]));
    let m = mgr(
        &b,
        &clock(),
        Stage2Config {
            idranges: Some(ranges.clone()),
            ..cfg(d.path())
        },
    );
    let t = tenant("acme");
    let a = m.create(&t, &ComputerSpec::default(), None).unwrap();
    let c = m.create(&t, &ComputerSpec::default(), None).unwrap();
    let ra = m.record(a.id()).unwrap().idrange.unwrap();
    let rc = m.record(c.id()).unwrap().idrange.unwrap();
    assert_ne!(ra.base, rc.base);
    assert_eq!(ra.count, 65_536);
    assert_eq!(ranges.held(), 2);
    m.destroy(&t, a.id(), "bye").unwrap();
    assert_eq!(ranges.held(), 1, "reclaimed");
    assert_eq!(ranges.of(a.id().as_str()), None);
}

#[test]
fn g_when_required_exhaustion_is_a_named_refusal_and_a_quarantined_session_keeps_its_range_until_reaped(
) {
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(100);
    let ranges = Arc::new(IdRanges::new(vec![100_000]));
    let ck = clock();
    let m = mgr(
        &b,
        &ck,
        Stage2Config {
            idranges: Some(ranges.clone()),
            idranges_required: true,
            policy: AdmitPolicy::default().segments(&["eu"]),
            ..cfg(d.path())
        },
    );
    let t = tenant("acme");
    let s = ComputerSpec::default();
    let a = m.create_placed(&t, &s, None, &eu_desktop()).unwrap();
    let r = refused(m.create_placed(&t, &s, None, &eu_desktop()));
    assert_eq!(r.reason, RefusedReason::IdRangeExhausted);
    assert_eq!(b.created(), 1, "refused before the backend");
    // Quarantine does not give the range back: files owned by its ids may still exist.
    m.set_policy(AdmitPolicy::default().segments(&["us"]))
        .unwrap();
    let _ = m.get(&t, a.id());
    assert_eq!(ranges.held(), 1);
    m.set_policy(AdmitPolicy::default().segments(&["eu"]))
        .unwrap();
    assert_eq!(
        refused(m.create_placed(&t, &s, None, &eu_desktop())).reason,
        RefusedReason::IdRangeExhausted
    );
    // Reaped (proven dead, lease out): the range returns and a create succeeds.
    b.liveness
        .lock()
        .unwrap()
        .insert(a.id().as_str().to_string(), Liveness::Dead);
    ck.advance(31 * 60 * 1000);
    assert_eq!(m.reap().len(), 1);
    assert_eq!(ranges.held(), 0);
    assert!(m.create_placed(&t, &s, None, &eu_desktop()).is_ok());
}

#[test]
fn g_adoption_holds_the_recorded_range_again() {
    let d = tempfile::tempdir().unwrap();
    let b1 = StageBackend::new(100);
    let r1 = Arc::new(IdRanges::new(vec![100_000, 165_536]));
    let m1 = mgr(
        &b1,
        &clock(),
        Stage2Config {
            idranges: Some(r1),
            ..cfg(d.path())
        },
    );
    let a = m1
        .create(&tenant("acme"), &ComputerSpec::default(), None)
        .unwrap();
    let id = a.id().clone();
    let base = m1.record(&id).unwrap().idrange.unwrap().base;
    m1.abandon();

    let b2 = StageBackend::new(900);
    b2.adoptable
        .lock()
        .unwrap()
        .insert(id.as_str().to_string(), vec![9]);
    let r2 = Arc::new(IdRanges::new(vec![100_000, 165_536]));
    let m2 = mgr(
        &b2,
        &clock(),
        Stage2Config {
            idranges: Some(r2.clone()),
            ..cfg(d.path())
        },
    );
    assert_eq!(m2.startup_report().unwrap().adopted.len(), 1);
    assert_eq!(r2.of(id.as_str()).unwrap().base, base);
    let fresh = m2
        .create(&tenant("acme"), &ComputerSpec::default(), None)
        .unwrap();
    assert_ne!(
        m2.record(fresh.id()).unwrap().idrange.unwrap().base,
        base,
        "never the held one"
    );
}

// -------------------------------------------------------------------------------- h. pool router

fn router(a: &Arc<StageBackend>, b: &Arc<StageBackend>) -> PoolRouter {
    PoolRouter::new(vec![
        (
            PoolRule::new("eu-desk", &["eu"], &["desktop"]),
            a.clone() as Arc<dyn ComputerBackend>,
        ),
        (
            PoolRule::new("us-web", &["us"], &["browser"]),
            b.clone() as Arc<dyn ComputerBackend>,
        ),
    ])
    .unwrap()
}

#[test]
fn h_a_request_goes_to_the_pool_that_owns_it_and_the_session_keeps_that_pool() {
    let d = tempfile::tempdir().unwrap();
    let (a, b) = (StageBackend::new(100), StageBackend::new(900));
    let default = StageBackend::new(5_000);
    let m = mgr(
        &default,
        &clock(),
        Stage2Config {
            router: Some(router(&a, &b)),
            ..cfg(d.path())
        },
    );
    let t = tenant("acme");
    let s = ComputerSpec::default();
    let x = m
        .create_placed(&t, &s, None, &Placement::new("eu", "desktop"))
        .unwrap();
    let y = m
        .create_placed(&t, &s, None, &Placement::new("us", "browser"))
        .unwrap();
    assert_eq!((a.created(), b.created(), default.created()), (1, 1, 0));
    assert_eq!(m.record(x.id()).unwrap().pool.as_deref(), Some("eu-desk"));
    assert_eq!(m.record(y.id()).unwrap().pool.as_deref(), Some("us-web"));
}

#[test]
fn h_a_request_no_pool_owns_is_refused_and_nothing_is_created() {
    let d = tempfile::tempdir().unwrap();
    let (a, b) = (StageBackend::new(100), StageBackend::new(900));
    let m = mgr(
        &StageBackend::new(5_000),
        &clock(),
        Stage2Config {
            router: Some(router(&a, &b)),
            ..cfg(d.path())
        },
    );
    let r = refused(m.create_placed(
        &tenant("acme"),
        &ComputerSpec::default(),
        None,
        &Placement::new("ap", "desktop"),
    ));
    assert_eq!(r.reason, RefusedReason::NoPoolOwns);
    assert!(
        r.detail.contains("eu-desk"),
        "it names the pools: {}",
        r.detail
    );
    assert_eq!((a.created(), b.created()), (0, 0));
    assert_eq!(record_files(d.path(), ".json"), 0);
}

#[test]
fn h_adoption_asks_only_the_pool_that_owned_the_session() {
    let d = tempfile::tempdir().unwrap();
    let (a1, b1) = (StageBackend::new(100), StageBackend::new(900));
    let m1 = mgr(
        &StageBackend::new(5_000),
        &clock(),
        Stage2Config {
            router: Some(router(&a1, &b1)),
            ..cfg(d.path())
        },
    );
    let id = m1
        .create_placed(
            &tenant("acme"),
            &ComputerSpec::default(),
            None,
            &Placement::new("us", "browser"),
        )
        .unwrap()
        .id()
        .clone();
    m1.abandon();

    let (a2, b2) = (StageBackend::new(100), StageBackend::new(900));
    b2.adoptable
        .lock()
        .unwrap()
        .insert(id.as_str().to_string(), vec![77]);
    let m2 = mgr(
        &StageBackend::new(5_000),
        &clock(),
        Stage2Config {
            router: Some(router(&a2, &b2)),
            ..cfg(d.path())
        },
    );
    assert_eq!(m2.startup_report().unwrap().adopted.len(), 1);
    assert_eq!(
        a2.adopt_calls.load(Ordering::SeqCst),
        0,
        "the other pool is not asked"
    );
    assert_eq!(b2.adopt_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn h_a_session_whose_pool_is_no_longer_configured_is_quarantined_on_restart() {
    let d = tempfile::tempdir().unwrap();
    let (a1, b1) = (StageBackend::new(100), StageBackend::new(900));
    let m1 = mgr(
        &StageBackend::new(5_000),
        &clock(),
        Stage2Config {
            router: Some(router(&a1, &b1)),
            ..cfg(d.path())
        },
    );
    let id = m1
        .create_placed(
            &tenant("acme"),
            &ComputerSpec::default(),
            None,
            &Placement::new("eu", "desktop"),
        )
        .unwrap()
        .id()
        .clone();
    m1.abandon();
    let only_us = PoolRouter::new(vec![(
        PoolRule::new("us-web", &["us"], &["browser"]),
        StageBackend::new(1) as Arc<dyn ComputerBackend>,
    )])
    .unwrap();
    let m2 = mgr(
        &StageBackend::new(5_000),
        &clock(),
        Stage2Config {
            router: Some(only_us),
            ..cfg(d.path())
        },
    );
    let rep = m2.startup_report().unwrap();
    assert!(
        rep.quarantined[0].1.contains("not configured"),
        "{:?}",
        rep.quarantined
    );
    assert!(matches!(
        m2.get(&tenant("acme"), &id),
        Err(ManagerError::Quarantined(_))
    ));
}

#[test]
fn without_stage2_nothing_changes() {
    let b = StageBackend::new(100);
    let m = ComputerManager::with_clock(b.clone(), ManagerLimits::default(), clock());
    let c = m
        .create_placed(
            &tenant("acme"),
            &ComputerSpec::default(),
            None,
            &Placement::new("whatever", "whatever"),
        )
        .unwrap();
    assert!(m.record(c.id()).is_none());
    assert!(m.reap().is_empty());
    assert!(m.startup_report().is_none());
}

// ---------------------------------------------------------------- review follow-ups

#[test]
fn a_host_admission_refusal_writes_nothing_to_the_journal() {
    struct Low;
    impl HostMemProbe for Low {
        fn sample(&self) -> HostMem {
            HostMem {
                mem_total_mib: 16 * 1024,
                mem_available_mib: 100,
                memory_psi_some_avg10: 0.0,
                state_free_mib: Some(100),
            }
        }
    }
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(100);
    *b.journal_dir.lock().unwrap() = Some(jdir(d.path()));
    let ranges = Arc::new(IdRanges::new(vec![100_000]));
    let m = ComputerManager::with_clock(b.clone(), ManagerLimits::default(), clock())
        .with_stage2(Stage2Config {
            idranges: Some(ranges.clone()),
            ..cfg(d.path())
        })
        .unwrap()
        .with_admission(AdmissionConfig::default(), Arc::new(Low));
    let r = m.create(&tenant("acme"), &ComputerSpec::default(), None);
    assert!(matches!(r, Err(ManagerError::Overloaded(_))), "{r:?}");
    // The disk that was short is not written to by the refusal.
    assert_eq!(record_files(d.path(), ".json"), 0);
    assert!(events(d.path()).is_empty());
    assert_eq!(b.created(), 0);
    assert_eq!(ranges.held(), 0);
}

#[test]
fn f_a_backend_that_names_no_primary_process_is_never_closed_by_an_exit_event() {
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(7_000);
    b.no_primary.store(true, Ordering::SeqCst);
    let m = mgr(&b, &clock(), cfg(d.path()));
    let c = m
        .create(&tenant("acme"), &ComputerSpec::default(), None)
        .unwrap();
    let pids = c.status().pids;
    // The first pid is not assumed to be the desktop: with no primary named, an exit is an event.
    assert!(m.on_process_exit(ExitEvent {
        tgid: pids[0],
        status: 9
    }));
    assert!(!c.is_closed());
    assert!(events(d.path())
        .iter()
        .any(|e| e["event"] == "process_exit" && e["primary"] == false));
}

// ------------------------------------------------- operator-facing conditions for enabling stage 2

#[test]
fn a_policy_that_admits_a_keyless_create_and_then_quarantines_it_is_refused_at_startup() {
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(100);
    let trap = AdmitPolicy::default().accept_dialkey("k1"); // keys listed, require_dialkey false
    let r = ComputerManager::with_clock(b.clone(), ManagerLimits::default(), clock()).with_stage2(
        Stage2Config {
            policy: trap.clone(),
            ..cfg(d.path())
        },
    );
    match r {
        Err(ManagerError::Journal(m)) => assert!(m.contains("require_dialkey"), "{m}"),
        other => panic!("accepted at startup: {:?}", other.map(|_| ())),
    }
    // The same combination handed to a running manager is refused and the old policy stays.
    let m = mgr(&b, &clock(), cfg(d.path()));
    assert!(m.set_policy(trap).is_err());
    let c = m
        .create(&tenant("acme"), &ComputerSpec::default(), None)
        .unwrap();
    m.tick();
    assert!(
        m.get(&tenant("acme"), c.id()).is_ok(),
        "nothing was quarantined"
    );
    // Keys listed *and* required is fine.
    assert!(m
        .set_policy(
            AdmitPolicy::default()
                .require_dialkey()
                .accept_dialkey("k1")
        )
        .is_ok());
}

#[test]
fn a_journal_directory_that_others_can_read_is_refused_and_a_new_one_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(100);
    // Absent: created 0700.
    let m = mgr(&b, &clock(), cfg(d.path()));
    let mode = std::fs::metadata(jdir(d.path()))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o700);
    drop(m);
    // Present but readable by others: refused, and not silently chmodded.
    for loose in [0o755, 0o750, 0o705] {
        std::fs::set_permissions(jdir(d.path()), std::fs::Permissions::from_mode(loose)).unwrap();
        let r = ComputerManager::with_clock(b.clone(), ManagerLimits::default(), clock())
            .with_stage2(cfg(d.path()));
        match r {
            Err(ManagerError::Journal(m)) => assert!(m.contains("must not be accessible"), "{m}"),
            other => panic!("mode {loose:o} accepted: {:?}", other.map(|_| ())),
        }
        let still = std::fs::metadata(jdir(d.path()))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(still, loose, "the check does not change the mode");
    }
    std::fs::set_permissions(jdir(d.path()), std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(
        ComputerManager::with_clock(b, ManagerLimits::default(), clock())
            .with_stage2(cfg(d.path()))
            .is_ok()
    );
}

#[test]
fn the_release_valve_unblocks_a_journal_that_walked_into_max_unsettled() {
    let d = tempfile::tempdir().unwrap();
    let stuck = down_record(d.path(), 1, RecordState::Unverified, 600.0);
    let running = down_record(d.path(), 2, RecordState::Running, 600.0);
    let b = StageBackend::new(100);
    let ranges = Arc::new(IdRanges::new(vec![100_000]));
    let mut c = cfg(d.path());
    c.bounds.max_unsettled = 1;
    c.idranges = Some(ranges.clone());
    // The Running record is quarantined at startup (no tenant/spec); both stay unsettled.
    let m = mgr(&b, &clock(), c.clone());
    let t = tenant("acme");
    let r = refused(m.create(&t, &ComputerSpec::default(), None));
    assert_eq!(
        r.reason,
        RefusedReason::Capacity,
        "the cap refuses every create"
    );
    drop(m);
    // The operator lists, then releases (gateway stopped: offline, no backend).
    let listed = computer_session::list_unsettled(&jdir(d.path())).unwrap();
    assert_eq!(listed.len(), 2);
    let rel =
        computer_session::release_record(&jdir(d.path()), &stuck, "checked: gone", false).unwrap();
    assert_eq!(rel.from, RecordState::Unverified);
    // A record that is not a leftover cannot be released this way.
    let fresh = down_record(d.path(), 3, RecordState::Starting, 600.0);
    let e = computer_session::release_record(&jdir(d.path()), &fresh, "no", false).unwrap_err();
    assert!(
        e.to_string()
            .contains("only unverified, down or quarantined"),
        "{e}"
    );
    assert!(computer_session::release_record(&jdir(d.path()), &cid(99), "x", false).is_err());
    // Nor a Running one: a live session is settled by the next start, not by an operator.
    let live = down_record(d.path(), 4, RecordState::Running, 600.0);
    let e = computer_session::release_record(&jdir(d.path()), &live, "no", false).unwrap_err();
    assert!(
        e.to_string()
            .contains("only unverified, down or quarantined"),
        "{e}"
    );
    let _ = running;
    // Release the quarantined one too; the cap clears and creates work again.
    computer_session::release_record(&jdir(d.path()), &cid(2), "checked: gone", false).unwrap();
    computer_session::release_record(&jdir(d.path()), &fresh, "x", false).unwrap_err();
    let mut c2 = c;
    c2.bounds.max_unsettled = 3; // the Starting and Running ones cannot be released; both are quarantined at start
    let m2 = mgr(&b, &clock(), c2);
    assert!(m2.create(&t, &ComputerSpec::default(), None).is_ok());
    let ev = events(d.path());
    assert!(ev.iter().any(|e| e["event"] == "released"
        && e["computer"] == stuck.as_str()
        && e["reason"].as_str().unwrap().ends_with(": checked: gone")));
}

#[test]
fn a_range_that_nothing_applies_does_not_refuse_a_create_unless_asked_to() {
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(100);
    let ranges = Arc::new(IdRanges::new(vec![100_000]));
    let m = mgr(
        &b,
        &clock(),
        Stage2Config {
            idranges: Some(ranges.clone()),
            ..cfg(d.path())
        },
    );
    let t = tenant("acme");
    let s = ComputerSpec::default();
    let a = m.create(&t, &s, None).unwrap();
    let x = m.create(&t, &s, None).unwrap(); // the pool of one is spent; this still starts
    assert!(m.record(a.id()).unwrap().idrange.is_some());
    assert!(
        m.record(x.id()).unwrap().idrange.is_none(),
        "no range on its record"
    );
    assert_eq!(ranges.held(), 1);
    assert!(events(d.path())
        .iter()
        .any(|e| e["event"] == "idrange_unapplied" && e["computer"] == x.id().as_str()));
}

// ---------------------------------------------------- the release valve is gated (enabling condition)

fn with_pids(root: &Path, id: &str, pids: Vec<computer_session::journal::PidStamp>) {
    let j = Journal::open(jdir(root)).unwrap();
    let mut r = j.get_computer(id).unwrap().unwrap();
    r.pids = pids;
    j.put_computer(&r).unwrap();
}

#[test]
fn a_release_is_refused_while_a_gateway_holds_the_journal_and_works_once_it_stops() {
    let d = tempfile::tempdir().unwrap();
    let stuck = down_record(d.path(), 1, RecordState::Unverified, 600.0);
    let b = StageBackend::new(100);
    let m = mgr(&b, &clock(), cfg(d.path()));
    // Gateway (manager) holding: refused, by name, and the disk is untouched.
    let e = computer_session::release_record(&jdir(d.path()), &stuck, "checked: gone", false)
        .unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::WouldBlock, "{e}");
    assert!(e.to_string().contains("held by a running gateway"), "{e}");
    let on_disk =
        Journal::open(jdir(d.path())).map(|j| j.get_computer(&stuck).unwrap().unwrap().state);
    // (opening the journal read-only for the check does not take the lock)
    assert_eq!(on_disk.unwrap(), RecordState::Unverified);
    assert_eq!(
        m.record_state(&ComputerId::parse(&stuck).unwrap()),
        Some(RecordState::Unverified),
        "disk and process agree"
    );
    // A second gateway on the same directory is refused for the same reason.
    let second = ComputerManager::with_clock(b.clone(), ManagerLimits::default(), clock())
        .with_stage2(cfg(d.path()));
    match second {
        Err(ManagerError::Journal(m)) => assert!(m.contains("held by a running gateway"), "{m}"),
        other => panic!("two gateways on one journal: {:?}", other.map(|_| ())),
    }
    // Stopped: the release succeeds.
    drop(m);
    let r =
        computer_session::release_record(&jdir(d.path()), &stuck, "checked: gone", false).unwrap();
    assert_eq!(r.from, RecordState::Unverified);
}

#[test]
fn a_release_needs_a_reason_and_records_who_did_it() {
    let d = tempfile::tempdir().unwrap();
    let id = down_record(d.path(), 1, RecordState::Quarantined, 600.0);
    for blank in ["", "   ", "\t\n"] {
        let e = computer_session::release_record(&jdir(d.path()), &id, blank, false).unwrap_err();
        assert!(e.to_string().contains("non-empty reason"), "{e}");
    }
    assert_eq!(
        Journal::open(jdir(d.path()))
            .unwrap()
            .get_computer(&id)
            .unwrap()
            .unwrap()
            .state,
        RecordState::Quarantined,
        "a refused release changes nothing"
    );
    computer_session::release_record(&jdir(d.path()), &id, "  checked: gone  ", false).unwrap();
    let ev = events(d.path());
    let e = ev.iter().find(|e| e["event"] == "released").unwrap();
    assert_eq!(e["operator_uid"], rustix::process::getuid().as_raw());
    let login = e["operator_login"].as_str().unwrap();
    assert!(!login.is_empty());
    let reason = e["reason"].as_str().unwrap();
    assert!(
        reason.contains(login) && reason.ends_with(": checked: gone"),
        "{reason}"
    );
    assert_eq!(e["forced"], false);
}

#[test]
fn a_release_refuses_a_record_whose_recorded_pid_is_still_running_unless_forced() {
    use computer_session::journal::PidStamp;
    let d = tempfile::tempdir().unwrap();
    // A pid that is certainly running: this test process.
    let live = down_record(d.path(), 1, RecordState::Unverified, 600.0);
    with_pids(d.path(), &live, vec![PidStamp::of(std::process::id())]);
    let e = computer_session::release_record(&jdir(d.path()), &live, "x", false).unwrap_err();
    assert!(e.to_string().contains("still run"), "{e}");
    assert!(e.to_string().contains("--force"), "{e}");
    // A pid that has been reused (same number, different start time) is not the session.
    let reused = down_record(d.path(), 2, RecordState::Unverified, 600.0);
    let me = PidStamp::of(std::process::id());
    with_pids(
        d.path(),
        &reused,
        vec![PidStamp {
            pid: me.pid,
            start: me.start.map(|s| s + 1),
        }],
    );
    assert!(computer_session::release_record(&jdir(d.path()), &reused, "x", false).is_ok());
    // A pid that is gone is not an obstacle.
    let mut child = std::process::Command::new("true").spawn().unwrap();
    let gone_pid = child.id();
    let gone_stamp = PidStamp::of(gone_pid);
    child.wait().unwrap();
    let gone = down_record(d.path(), 3, RecordState::Unverified, 600.0);
    with_pids(d.path(), &gone, vec![gone_stamp]);
    assert!(computer_session::release_record(&jdir(d.path()), &gone, "x", false).is_ok());
    // Forcing releases the live one and the event says it was forced, and which pids were live.
    let r = computer_session::release_record(&jdir(d.path()), &live, "operator sure", true);
    assert!(r.is_ok(), "{r:?}");
    let ev = events(d.path());
    let e = ev
        .iter()
        .find(|e| e["event"] == "released" && e["computer"] == live.as_str())
        .unwrap();
    assert_eq!(e["forced"], true);
    assert_eq!(
        e["live_pids_at_release"],
        serde_json::json!([std::process::id()])
    );
}

#[test]
fn a_registered_session_records_its_pids_so_the_release_can_check_them() {
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(5_000);
    let m = mgr(&b, &clock(), cfg(d.path()));
    let c = m
        .create(&tenant("acme"), &ComputerSpec::default(), None)
        .unwrap();
    let want = c.status().pids;
    let got: Vec<u32> = m
        .record(c.id())
        .unwrap()
        .pids
        .iter()
        .map(|p| p.pid)
        .collect();
    assert_eq!(got, want);
}

// ------------------------------------------- adoption vs release, lock mode, and the leaked state

#[test]
fn a_backend_whose_adopt_calls_release_record_is_refused_and_startup_completes_without_deadlock() {
    // Measured, not read from the code: the release valve is called from inside adoption, while
    // the manager is still opening the journal it already holds. It must refuse (non-blocking
    // lock attempt), not wait. A watchdog turns a deadlock into a named failure.
    let d = tempfile::tempdir().unwrap();
    let b1 = StageBackend::new(100);
    let m1 = mgr(&b1, &clock(), cfg(d.path()));
    let id = m1
        .create(&tenant("acme"), &ComputerSpec::default(), None)
        .unwrap()
        .id()
        .clone();
    m1.abandon();
    let stuck = down_record(d.path(), 7, RecordState::Unverified, 600.0);

    let b2 = StageBackend::new(900);
    b2.adoptable
        .lock()
        .unwrap()
        .insert(id.as_str().to_string(), vec![4242]);
    let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(vec![]));
    {
        let (jd, st, seen) = (jdir(d.path()), stuck.clone(), seen.clone());
        *b2.adopt_hook.lock().unwrap() = Some(Arc::new(move |_| {
            let r = computer_session::release_record(&jd, &st, "from inside adopt", true);
            seen.lock().unwrap().push(match r {
                Ok(_) => "released".to_string(),
                Err(e) => format!("{:?}: {e}", e.kind()),
            });
        }));
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let (b, root) = (b2.clone(), d.path().to_path_buf());
    std::thread::spawn(move || {
        let m = mgr(&b, &clock(), cfg(&root));
        tx.send(m.startup_report().unwrap()).unwrap();
    });
    let rep = rx
        .recv_timeout(Duration::from_secs(20))
        .expect("DEADLOCK: startup did not finish while adopt() called release_record");
    assert_eq!(
        rep.adopted,
        vec![id.as_str().to_string()],
        "adoption still happened"
    );
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(
        seen[0].starts_with("WouldBlock") && seen[0].contains("held by a running gateway"),
        "it refuses, by name: {}",
        seen[0]
    );
    assert_eq!(
        Journal::open(jdir(d.path()))
            .unwrap()
            .get_computer(&stuck)
            .unwrap()
            .unwrap()
            .state,
        RecordState::Unverified,
        "nothing was released under the starting gateway"
    );
}

#[test]
fn the_journal_lock_file_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let b = StageBackend::new(100);
    let _m = mgr(&b, &clock(), cfg(d.path()));
    let mode = std::fs::metadata(jdir(d.path()).join(".lock"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "the lock file is {mode:o}");
}

#[test]
fn a_forced_release_leaves_a_closed_record_that_nothing_adopts_reaps_or_reopens_and_the_process_runs(
) {
    use computer_session::journal::PidStamp;
    let d = tempfile::tempdir().unwrap();
    let mut child = std::process::Command::new("sleep")
        .arg("60")
        .spawn()
        .unwrap();
    let stamp = PidStamp::of(child.id());
    let id = down_record(d.path(), 1, RecordState::Unverified, 600.0);
    with_pids(d.path(), &id, vec![stamp]);
    // Refused without --force, released with it (the process is live).
    assert!(computer_session::release_record(&jdir(d.path()), &id, "x", false).is_err());
    computer_session::release_record(&jdir(d.path()), &id, "operator sure", true).unwrap();
    let cid_ = ComputerId::parse(&id).unwrap();

    // A new gateway: even a backend that could adopt it and prove it dead must never be asked.
    let cpid = child.id();
    let start = |ck: &Arc<ManualClock>| {
        let b = StageBackend::new(100);
        b.adoptable.lock().unwrap().insert(id.clone(), vec![cpid]);
        b.liveness
            .lock()
            .unwrap()
            .insert(id.clone(), Liveness::Dead);
        let m = mgr(&b, ck, cfg(d.path()));
        (b, m)
    };
    let ck = clock();
    let (b, m) = start(&ck);
    assert_eq!(m.record_state(&cid_), Some(RecordState::Closed));
    assert!(m.startup_report().unwrap().adopted.is_empty());
    assert_eq!(
        b.adopt_calls.load(Ordering::SeqCst),
        0,
        "adopt is never called for it"
    );
    ck.advance(2 * 3600 * 1000); // far past its lease
    assert!(
        m.reap().is_empty(),
        "the reaper does not look at a Closed record"
    );
    m.tick();
    assert_eq!(b.liveness_calls.load(Ordering::SeqCst), 0);
    assert!(
        b.reaped.lock().unwrap().is_empty(),
        "reap_leftovers never touches it"
    );
    // Restarts leave it Closed.
    m.abandon();
    let (b2, m2) = start(&ck);
    assert_eq!(m2.record_state(&cid_), Some(RecordState::Closed));
    assert_eq!(b2.adopt_calls.load(Ordering::SeqCst), 0);
    assert!(m2.reap().is_empty());
    assert_eq!(b2.liveness_calls.load(Ordering::SeqCst), 0);
    // ...and the process it was recorded for is still running: this is the leak, stated.
    assert!(
        stamp.alive(),
        "the released session's process still runs, unwatched"
    );
    child.kill().unwrap();
    child.wait().unwrap();
}
