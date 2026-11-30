#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::field_reassign_with_default
)]
//! Changing the settings of a Computer: scope, monotone hardening, order of effects, rollback, audit.

use computer_display::x11::DisplayAddr;
use computer_display::{Damage, FrameSource, InputSink, Rect, SinkError, SourceError};
use computer_session::*;
use computer_takeover::{
    verify_chain, AnchorSummary, AuditHook, Event, Flush, HookError, Op, Outcome, State, Takeover,
};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const HOUR: Duration = Duration::from_secs(3600);

// ---- a mock desktop that records what it is told -------------------------------------------------

#[derive(Default)]
struct World {
    geometry: Vec<Geometry>,
    cgroup: Vec<CgroupLimits>,
    dpi: Vec<u16>,
    fail_display: Option<BackendError>,
    fail_cgroup: bool,
    has_display: bool,
    has_cgroup: bool,
    block_display: Option<Arc<std::sync::Barrier>>,
}

struct Display(Arc<Mutex<World>>);

impl DisplayControl for Display {
    fn set_geometry(&self, g: Geometry) -> Result<(), BackendError> {
        let barrier = self.0.lock().unwrap().block_display.clone();
        if let Some(b) = barrier {
            b.wait();
        }
        let mut w = self.0.lock().unwrap();
        match w.fail_display.take() {
            Some(e) => Err(e),
            None => {
                w.geometry.push(g);
                Ok(())
            }
        }
    }
    fn geometry(&self) -> Result<Geometry, BackendError> {
        Ok(*self.0.lock().unwrap().geometry.last().unwrap())
    }
}

struct Blank;
impl FrameSource for Blank {
    fn size(&mut self) -> Result<(u16, u16), SourceError> {
        Ok((64, 48))
    }
    fn grab(&mut self, r: Rect) -> Result<Vec<u8>, SourceError> {
        Ok(vec![0; r.area() * 4])
    }
    fn damage(&mut self) -> Result<Damage, SourceError> {
        Ok(Damage::Unknown)
    }
}

struct Sink;
impl InputSink for Sink {
    fn key(&mut self, _: bool, _: u32) -> Result<(), SinkError> {
        Ok(())
    }
    fn pointer(&mut self, _: u8, _: u16, _: u16) -> Result<(), SinkError> {
        Ok(())
    }
    fn release_all(&mut self) {}
}

struct Inst(Arc<Mutex<World>>);

impl Instance for Inst {
    fn size(&self) -> (u16, u16) {
        (64, 48)
    }
    fn frame_source(&self) -> Result<Box<dyn FrameSource>, BackendError> {
        Ok(Box::new(Blank))
    }
    fn input_sink(&self) -> Result<Box<dyn InputSink>, BackendError> {
        Ok(Box::new(Sink))
    }
    fn x11_addr(&self) -> Option<DisplayAddr> {
        None
    }
    fn display_control(&self) -> Option<Arc<dyn DisplayControl>> {
        self.0
            .lock()
            .unwrap()
            .has_display
            .then(|| Arc::new(Display(self.0.clone())) as Arc<dyn DisplayControl>)
    }
    fn apply_cgroup_limits(&mut self, l: &CgroupLimits) -> Result<(), BackendError> {
        let mut w = self.0.lock().unwrap();
        if !w.has_cgroup || w.fail_cgroup {
            return Err(BackendError::Failed("no cgroup".into()));
        }
        w.cgroup.push(*l);
        Ok(())
    }
    fn set_workload_dpi(&mut self, dpi: u16) {
        self.0.lock().unwrap().dpi.push(dpi);
    }
    fn exec(&mut self, _: &WorkloadSpec) -> Result<WorkloadId, BackendError> {
        Ok(WorkloadId(1))
    }
    fn workloads(&mut self) -> Vec<WorkloadStatus> {
        Vec::new()
    }
    fn is_alive(&mut self) -> bool {
        true
    }
    fn hardening(&self) -> HardeningReport {
        HardeningReport {
            tier: "mock",
            shared_kernel: true,
            network_isolated: false,
            pid_isolated: false,
            no_new_privs: true,
            process_group: true,
            env_scrubbed: true,
            fds_closed: true,
            rlimits: vec![],
            landlock: LandlockStatus::Off,
        }
    }
    fn process_ids(&self) -> Vec<u32> {
        vec![]
    }
    fn terminator(&self) -> Terminator {
        Arc::new(|| {})
    }
    fn destroy(&mut self) {}
}

struct Backend(Arc<Mutex<World>>);
impl ComputerBackend for Backend {
    fn name(&self) -> &'static str {
        "mock"
    }
    fn create(&self, _: &ComputerId, _: &ComputerSpec) -> Result<Box<dyn Instance>, BackendError> {
        Ok(Box::new(Inst(self.0.clone())))
    }
}

#[derive(Default)]
struct Store {
    events: Vec<Event>,
}
struct Hook(Arc<Mutex<Store>>);
impl AuditHook for Hook {
    fn flush(&mut self, m: &mut Takeover, _: Flush) -> Result<(), HookError> {
        let n = m.events().len();
        self.0.lock().unwrap().events.extend(m.events().to_vec());
        m.acknowledge(n);
        Ok(())
    }
    fn persisted(&self) -> Result<Vec<Event>, HookError> {
        Ok(self.0.lock().unwrap().events.clone())
    }
    fn last_anchor(&self) -> Option<AnchorSummary> {
        None
    }
}
struct Factory(Arc<Mutex<Store>>);
impl AuditFactory for Factory {
    fn open(&self, _: &ComputerId, _: &TenantId) -> Result<Box<dyn AuditHook>, String> {
        Ok(Box::new(Hook(self.0.clone())))
    }
}

struct Rig {
    world: Arc<Mutex<World>>,
    store: Arc<Mutex<Store>>,
    clock: Arc<ManualClock>,
    c: Computer,
    _mgr: ComputerManager,
}

fn rig_with(spec: ComputerSpec, display: bool, cgroup: bool) -> Rig {
    let world = Arc::new(Mutex::new(World {
        has_display: display,
        has_cgroup: cgroup,
        ..World::default()
    }));
    let store = Arc::new(Mutex::new(Store::default()));
    let clock = Arc::new(ManualClock::new(1_000));
    let mgr = ComputerManager::with_clock(
        Arc::new(Backend(world.clone())),
        ManagerLimits::default(),
        clock.clone(),
    )
    .with_audit(Arc::new(Factory(store.clone())));
    let c = mgr
        .create(&TenantId::new("acme").unwrap(), &spec, None)
        .unwrap();
    Rig {
        world,
        store,
        clock,
        c,
        _mgr: mgr,
    }
}

fn rig() -> Rig {
    rig_with(ComputerSpec::default(), true, true)
}

fn token(c: &Computer, scope: Scope) -> Verified {
    let t = c.mint_token(scope, HOUR).unwrap();
    c.authenticate(&t.token, &[scope]).unwrap()
}

fn patch(v: Value) -> SettingsPatch {
    SettingsPatch::from_json(&v).unwrap()
}

fn events(r: &Rig, op: Op) -> Vec<Event> {
    r.store
        .lock()
        .unwrap()
        .events
        .iter()
        .filter(|e| e.op == op)
        .cloned()
        .collect()
}

fn denied(e: ApplyError) -> SettingsError {
    match e {
        ApplyError::Settings(s) => s,
        other => panic!("not a settings refusal: {other:?}"),
    }
}

// ---- tests -----------------------------------------------------------------------------------------

#[test]
fn the_starting_settings_come_from_the_spec_and_are_readable_by_every_scope() {
    let mut spec = ComputerSpec::default();
    spec.width = 800;
    spec.height = 600;
    spec.hardening.cgroup.limits.pids_max = Some(300);
    spec.settings = patch(json!({"display": {"dpi": 144, "max_width": 2000, "max_height": 2000}}));
    let r = rig_with(spec, true, true);
    let s = r.c.settings();
    assert_eq!(
        (s.display.width, s.display.height, s.display.dpi),
        (800, 600, 144)
    );
    assert_eq!((s.display.max_width, s.limits.pids_max), (2000, Some(300)));
    assert_eq!(r.c.status().size, (800, 600));
    for scope in [Scope::View, Scope::Control, Scope::Operator, Scope::Agent] {
        let v = token(&r.c, scope);
        assert_eq!(r.c.read_settings(&v).unwrap(), s, "{scope:?}");
    }
    // A revoked token reads nothing.
    let v = token(&r.c, Scope::View);
    r.c.revoke_token(&v.id);
    assert!(r.c.read_settings(&v).is_err());
}

#[test]
fn a_display_change_reaches_the_display_the_status_and_the_audit_in_that_order() {
    let r = rig();
    let op = token(&r.c, Scope::Operator);
    let out =
        r.c.apply_settings(
            &op,
            &patch(json!({"display": {"preset": "phone-portrait", "dpi": 144, "refresh_hz": 30}})),
        )
        .unwrap();
    assert!(out.plan.touches_display());
    assert_eq!(out.generation, 1);
    assert_eq!(
        r.world.lock().unwrap().geometry,
        [Geometry {
            width: 390,
            height: 844,
            refresh_hz: 30,
            dpi: 144
        }]
    );
    assert_eq!(
        r.world.lock().unwrap().dpi,
        [144],
        "new workloads get the scale"
    );
    assert_eq!(r.c.status().size, (390, 844));
    assert_eq!(r.c.size(), (390, 844));
    assert_eq!(r.c.settings_generation(), 1);
    let e = events(&r, Op::SettingsChanged);
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].outcome, Outcome::Applied);
    assert!(e[0].actor.starts_with("operator:"), "{}", e[0].actor);
    for want in [
        "display.width 1280->390",
        "display.height 800->844",
        "display.dpi 96->144",
        "display.refresh_hz 60->30",
    ] {
        assert!(
            e[0].detail.contains(want),
            "{want} not in {:?}",
            e[0].detail
        );
    }
    // Never a secret: the actor is the token id, and no token string is anywhere in the log.
    let all = serde_json::to_string(&r.store.lock().unwrap().events).unwrap();
    let t = r.c.mint_token(Scope::Operator, HOUR).unwrap();
    assert!(!all.contains(&t.token));
    verify_chain(r.c.id().as_str(), &r.store.lock().unwrap().events).unwrap();
}

#[test]
fn a_patch_that_changes_nothing_is_not_audited_and_does_not_touch_the_display() {
    let r = rig();
    let op = token(&r.c, Scope::Operator);
    let before = r.store.lock().unwrap().events.len();
    let out =
        r.c.apply_settings(
            &op,
            &patch(json!({"display": {"width": 1280}, "stream": {"max_fps": 30}})),
        )
        .unwrap();
    assert!(out.plan.is_noop());
    assert_eq!(r.store.lock().unwrap().events.len(), before);
    assert!(r.world.lock().unwrap().geometry.is_empty());
    assert_eq!(r.c.settings_generation(), 0);
    // An empty patch likewise.
    assert!(r
        .c
        .apply_settings(&op, &patch(json!({})))
        .unwrap()
        .plan
        .is_noop());
}

#[test]
fn every_scope_is_enforced_and_every_refusal_is_audited_with_its_code() {
    let r = rig();
    let cases: &[(Scope, Value, &str, SettingsCode)] = &[
        (
            Scope::View,
            json!({"viewport": {"default_view": {"scale_percent": 50}}}),
            "viewport.default_view.scale_percent",
            SettingsCode::Forbidden,
        ),
        (
            Scope::Agent,
            json!({"display": {"dpi": 120}}),
            "display.dpi",
            SettingsCode::Forbidden,
        ),
        (
            Scope::Control,
            json!({"stream": {"max_fps": 5}}),
            "stream.max_fps",
            SettingsCode::Forbidden,
        ),
        (
            Scope::Control,
            json!({"limits": {"pids_max": 100}}),
            "limits.pids_max",
            SettingsCode::Forbidden,
        ),
        (
            Scope::Control,
            json!({"viewport": {"resize_policy": "locked"}}),
            "viewport.resize_policy",
            SettingsCode::Forbidden,
        ),
        (
            Scope::Operator,
            json!({"display": {"max_width": 3000}}),
            "display.max_width",
            SettingsCode::Immutable,
        ),
        (
            Scope::Operator,
            json!({"limits": {"pids_max": 99999}}),
            "limits.pids_max",
            SettingsCode::Loosens,
        ),
    ];
    for (scope, body, field, code) in cases {
        let t = token(&r.c, *scope);
        let e = denied(r.c.apply_settings(&t, &patch(body.clone())).unwrap_err());
        assert_eq!(
            (e.field.as_str(), e.code),
            (*field, *code),
            "{scope:?} {body}"
        );
    }
    // Nothing changed anywhere.
    assert_eq!(r.c.settings(), ComputerSettings::default());
    assert!(
        r.world.lock().unwrap().geometry.is_empty() && r.world.lock().unwrap().cgroup.is_empty()
    );
    assert_eq!(r.c.settings_generation(), 0);
    // Each refusal is in the audit as a denied SettingsChanged naming the code, and the chain holds.
    let denials = events(&r, Op::SettingsChanged);
    assert_eq!(denials.len(), cases.len());
    for (d, (_, _, field, code)) in denials.iter().zip(cases) {
        assert_eq!(d.outcome, Outcome::Denied(code.as_str().to_string()));
        assert!(d.detail.starts_with(field), "{:?}", d.detail);
    }
    verify_chain(r.c.id().as_str(), &r.store.lock().unwrap().events).unwrap();
    assert_eq!(
        r.c.metrics()
            .settings_refused
            .load(std::sync::atomic::Ordering::Relaxed),
        cases.len() as u64
    );
}

#[test]
fn a_control_token_may_do_the_view_side_and_the_display_unless_the_policy_says_no() {
    let r = rig();
    let ctl = token(&r.c, Scope::Control);
    r.c.apply_settings(
        &ctl,
        &patch(json!({"viewport": {"default_view": {"scale_percent": 50, "rotation": 90}}})),
    )
    .unwrap();
    r.c.apply_settings(
        &ctl,
        &patch(json!({"display": {"width": 1000, "height": 700}})),
    )
    .unwrap();
    assert_eq!(r.c.size(), (1000, 700));
    // The operator closes the door to viewers.
    let op = token(&r.c, Scope::Operator);
    r.c.apply_settings(
        &op,
        &patch(json!({"viewport": {"resize_policy": "operator"}})),
    )
    .unwrap();
    let e = denied(
        r.c.apply_settings(&ctl, &patch(json!({"display": {"width": 900}})))
            .unwrap_err(),
    );
    assert_eq!(
        (e.field.as_str(), e.code),
        ("display.width", SettingsCode::Forbidden)
    );
    assert_eq!(r.c.size(), (1000, 700));
    // The operator itself still may; and the lock stops everybody.
    r.c.apply_settings(&op, &patch(json!({"display": {"width": 900}})))
        .unwrap();
    r.c.apply_settings(
        &op,
        &patch(json!({"viewport": {"resize_policy": "locked"}})),
    )
    .unwrap();
    let e = denied(
        r.c.apply_settings(&op, &patch(json!({"display": {"height": 500}})))
            .unwrap_err(),
    );
    assert_eq!(e.code, SettingsCode::SizeLocked);
    // ... and cannot be lifted, because the Computer was not created with resize_policy adjustable.
    let e = denied(
        r.c.apply_settings(
            &op,
            &patch(json!({"viewport": {"resize_policy": "control"}})),
        )
        .unwrap_err(),
    );
    assert_eq!(e.code, SettingsCode::Loosens);
}

#[test]
fn hardening_tightens_live_and_loosening_needs_adjustable_at_creation() {
    // Not adjustable: tighten, then try to go back.
    let r = rig();
    let op = token(&r.c, Scope::Operator);
    r.c.apply_settings(&op, &patch(json!({"limits": {"memory_max_bytes": 1u64 << 30, "pids_max": 100, "cpu_percent": 150}})))
        .unwrap();
    assert_eq!(
        r.world.lock().unwrap().cgroup.last().copied(),
        Some(CgroupLimits {
            memory_max_bytes: Some(1 << 30),
            pids_max: Some(100),
            cpu_percent: Some(150)
        })
    );
    for body in [
        json!({"limits": {"memory_max_bytes": 2u64 << 30}}),
        json!({"limits": {"pids_max": 101}}),
        json!({"limits": {"cpu_percent": null}}),
    ] {
        let e = denied(r.c.apply_settings(&op, &patch(body.clone())).unwrap_err());
        assert_eq!(e.code, SettingsCode::Loosens, "{body}");
    }
    assert_eq!(
        r.world.lock().unwrap().cgroup.len(),
        1,
        "a refusal never reaches the cgroup"
    );
    // Adjustable memory: free to go up again, still not pids.
    let mut spec = ComputerSpec::default();
    spec.settings = patch(json!({"adjustable": ["memory"]}));
    let r = rig_with(spec, true, true);
    let op = token(&r.c, Scope::Operator);
    r.c.apply_settings(
        &op,
        &patch(json!({"limits": {"memory_max_bytes": 1u64 << 30}})),
    )
    .unwrap();
    r.c.apply_settings(
        &op,
        &patch(json!({"limits": {"memory_max_bytes": 3u64 << 30}})),
    )
    .unwrap();
    assert_eq!(r.c.settings().limits.memory_max_bytes, Some(3 << 30));
    r.c.apply_settings(&op, &patch(json!({"limits": {"pids_max": 100}})))
        .unwrap();
    let e = denied(
        r.c.apply_settings(&op, &patch(json!({"limits": {"pids_max": 200}})))
            .unwrap_err(),
    );
    assert_eq!(e.code, SettingsCode::Loosens);
    assert_eq!(r.c.settings().adjustable.len(), 1);
}

#[test]
fn a_failing_display_leaves_everything_as_it_was_including_the_cgroup() {
    let r = rig();
    let op = token(&r.c, Scope::Operator);
    r.world.lock().unwrap().fail_display = Some(BackendError::Failed("X went away".into()));
    let e = denied(
        r.c.apply_settings(
            &op,
            &patch(json!({"display": {"width": 900}, "limits": {"pids_max": 77}})),
        )
        .unwrap_err(),
    );
    assert_eq!(
        (e.field.as_str(), e.code),
        ("display.width", SettingsCode::ApplyFailed)
    );
    // The cgroup was written and then restored.
    let w = r.world.lock().unwrap();
    assert_eq!(w.cgroup.len(), 2);
    assert_eq!(w.cgroup[0].pids_max, Some(77));
    assert_eq!(w.cgroup[1].pids_max, Some(2048));
    drop(w);
    assert_eq!(r.c.settings(), ComputerSettings::default());
    assert_eq!(r.c.settings_generation(), 0);
    let ev = events(&r, Op::SettingsChanged);
    assert_eq!(ev.len(), 1);
    assert_eq!(ev[0].outcome, Outcome::Denied("apply_failed".into()));
    // And an out-of-range answer from the display is reported as such.
    r.world.lock().unwrap().fail_display = Some(BackendError::Invalid("too big".into()));
    let e = denied(
        r.c.apply_settings(&op, &patch(json!({"display": {"width": 901}})))
            .unwrap_err(),
    );
    assert_eq!(e.code, SettingsCode::OutOfRange);
}

#[test]
fn a_failing_cgroup_is_refused_naming_the_field_before_the_display_moves() {
    let r = rig();
    let op = token(&r.c, Scope::Operator);
    r.world.lock().unwrap().fail_cgroup = true;
    let e = denied(
        r.c.apply_settings(
            &op,
            &patch(json!({"display": {"width": 900}, "limits": {"pids_max": 77}})),
        )
        .unwrap_err(),
    );
    assert_eq!(
        (e.field.as_str(), e.code),
        ("limits.pids_max", SettingsCode::Unsupported)
    );
    assert!(
        r.world.lock().unwrap().geometry.is_empty(),
        "the display was not touched"
    );
    assert_eq!(r.c.size(), (1280, 800));
}

#[test]
fn a_backend_that_cannot_do_a_thing_says_so_and_the_rest_still_works() {
    let r = rig_with(ComputerSpec::default(), false, false);
    let op = token(&r.c, Scope::Operator);
    let e = denied(
        r.c.apply_settings(&op, &patch(json!({"display": {"width": 900}})))
            .unwrap_err(),
    );
    assert_eq!(
        (e.field.as_str(), e.code),
        ("display.width", SettingsCode::Unsupported)
    );
    let e = denied(
        r.c.apply_settings(&op, &patch(json!({"limits": {"pids_max": 100}})))
            .unwrap_err(),
    );
    assert_eq!(
        (e.field.as_str(), e.code),
        ("limits.pids_max", SettingsCode::Unsupported)
    );
    // Settings that need no backend work.
    let out =
        r.c.apply_settings(
            &op,
            &patch(json!({"stream": {"max_fps": 10}, "input": {"touch": false}})),
        )
        .unwrap();
    assert_eq!(out.plan.changes.len(), 2);
    assert_eq!(r.c.settings().stream.max_fps, 10);
}

#[test]
fn screen_changes_are_rate_limited_and_refill() {
    let r = rig();
    let op = token(&r.c, Scope::Operator);
    r.c.apply_settings(
        &op,
        &patch(json!({"viewport": {"resize_per_min": 6, "resize_burst": 2}})),
    )
    .unwrap();
    // The bucket was reconfigured live: a burst of 2, then one every 10 seconds.
    let mut ok = 0;
    let mut limited = 0;
    for i in 0..6u64 {
        let w = 900 + i;
        match r
            .c
            .apply_settings(&op, &patch(json!({"display": {"width": w}})))
        {
            Ok(_) => ok += 1,
            Err(e) => {
                assert_eq!(denied(e).code, SettingsCode::RateLimited);
                limited += 1;
            }
        }
    }
    assert_eq!((ok, limited), (2, 4));
    assert_eq!(
        r.c.metrics()
            .resizes_rate_limited
            .load(std::sync::atomic::Ordering::Relaxed),
        4
    );
    assert_eq!(r.world.lock().unwrap().geometry.len(), 2);
    // A rate-limited attempt is not a recorded refusal (it would flood the log) and not an applied change.
    assert_eq!(events(&r, Op::SettingsChanged).len(), 1 + 2);
    r.clock.advance(10_500);
    assert!(r
        .c
        .apply_settings(&op, &patch(json!({"display": {"width": 1100}})))
        .is_ok());
    assert!(r
        .c
        .apply_settings(&op, &patch(json!({"display": {"width": 1101}})))
        .is_err());
    // Settings that are not the screen are not limited.
    for i in 0..20u64 {
        r.c.apply_settings(&op, &patch(json!({"stream": {"max_fps": 20 + i}})))
            .unwrap();
    }
}

#[test]
fn a_hostile_flood_of_refused_patches_cannot_grow_the_audit_without_bound() {
    let r = rig();
    let ctl = token(&r.c, Scope::Control);
    for _ in 0..500 {
        let _ =
            r.c.apply_settings(&ctl, &patch(json!({"limits": {"pids_max": 10}})));
    }
    let n = events(&r, Op::SettingsChanged).len();
    assert!(n <= 20, "{n} refusal records for 500 refusals");
    verify_chain(r.c.id().as_str(), &r.store.lock().unwrap().events).unwrap();
}

#[test]
fn timeouts_change_live_for_the_takeover_and_the_computer() {
    let r = rig();
    let op = token(&r.c, Scope::Operator);
    let ctl = token(&r.c, Scope::Control);
    // Tighten the takeover to 60 s at most, 20 s idle.
    r.c.apply_settings(
        &op,
        &patch(json!({"limits": {"max_takeover_secs": 60, "takeover_idle_timeout_secs": 20}})),
    )
    .unwrap();
    r.c.takeover(&ctl, "look").unwrap();
    assert_eq!(r.c.status().state, State::HumanControl);
    r.clock.advance(30_000);
    r.c.tick();
    assert_eq!(
        r.c.status().state,
        State::Handback,
        "the 20 s idle limit applies to the running takeover"
    );
    // The lifetime: shorten it and the next tick closes the Computer.
    r.c.apply_settings(&op, &patch(json!({"limits": {"max_lifetime_secs": 120}})))
        .unwrap();
    assert!(r.c.status().remaining_ms <= 120_000);
    r.clock.advance(100_000);
    assert!(r.c.tick());
    assert!(r.c.is_closed());
}

#[test]
fn closing_while_settings_are_being_applied_is_safe() {
    let r = rig();
    let op = token(&r.c, Scope::Operator);
    r.c.close("deleted");
    match r
        .c
        .apply_settings(&op, &patch(json!({"stream": {"max_fps": 10}})))
    {
        Err(ApplyError::Computer(ComputerError::Closed)) => {}
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_display_is_changed_without_holding_the_computer_s_lock() {
    // While one thread is inside the display call, input and status still work.
    let r = rig();
    let op = token(&r.c, Scope::Operator);
    let barrier = Arc::new(std::sync::Barrier::new(2));
    r.world.lock().unwrap().block_display = Some(barrier.clone());
    let c2 = r.c.clone();
    let op2 = op.clone();
    let t = std::thread::spawn(move || {
        c2.apply_settings(&op2, &patch(json!({"display": {"width": 900}})))
            .unwrap();
    });
    // Give the thread time to enter the display call and wait on the barrier.
    std::thread::sleep(Duration::from_millis(100));
    let started = std::time::Instant::now();
    let _ = r.c.status();
    let _ = r.c.settings();
    let _ = token(&r.c, Scope::View);
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "the lock was held across the display call"
    );
    barrier.wait();
    t.join().unwrap();
    assert_eq!(r.c.size(), (900, 800));
}

#[test]
fn concurrent_changes_are_serialised_and_all_recorded() {
    let r = rig();
    let op = token(&r.c, Scope::Operator);
    let mut hs = Vec::new();
    for i in 0..8u64 {
        let c = r.c.clone();
        let op = op.clone();
        hs.push(std::thread::spawn(move || {
            c.apply_settings(&op, &patch(json!({"stream": {"max_fps": 40 + i}})))
                .unwrap();
        }));
    }
    for h in hs {
        h.join().unwrap();
    }
    assert_eq!(r.c.settings_generation(), 8);
    assert_eq!(events(&r, Op::SettingsChanged).len(), 8);
    let last = events(&r, Op::SettingsChanged)
        .last()
        .unwrap()
        .detail
        .clone();
    // The value in force is the one the last recorded change set.
    let now = r.c.settings().stream.max_fps;
    assert!(last.ends_with(&format!("->{now}")), "{last} vs {now}");
    verify_chain(r.c.id().as_str(), &r.store.lock().unwrap().events).unwrap();
}

#[test]
fn a_token_that_has_been_revoked_changes_nothing() {
    let r = rig();
    let op = token(&r.c, Scope::Operator);
    r.c.revoke_token(&op.id);
    match r
        .c
        .apply_settings(&op, &patch(json!({"stream": {"max_fps": 10}})))
    {
        Err(ApplyError::Computer(ComputerError::Token(_))) => {}
        other => panic!("{other:?}"),
    }
    assert_eq!(r.c.settings().stream.max_fps, 30);
}
