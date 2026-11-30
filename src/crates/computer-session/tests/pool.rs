#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The warm pool, attacked: cross-tenant claims, claim races, an exhausted pool, poisoned members,
//! expiry, the limits, shutdown. A mock backend records every desktop it makes so a test can say
//! exactly which one a tenant got and what happened to the others.

use computer_display::x11::DisplayAddr;
use computer_display::{FrameSource, InputSink, SinkError, SourceError};
use computer_session::*;
use computer_takeover::{AuditHook, Event, Flush, HookError, Takeover};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::time::{Duration, Instant};

const MIN: Duration = Duration::from_secs(60);

// ---- the mock desktop -----------------------------------------------------------------------

struct St {
    serial: usize,
    /// The id the backend was called with: the member's internal name.
    name: ComputerId,
    destroyed: AtomicBool,
    poisoned: AtomicBool,
    dead: AtomicBool,
    ran: AtomicBool,
    claim_checks: AtomicUsize,
    hold: AtomicBool,
    size: (u16, u16),
}

struct Inst(Arc<St>, Arc<AtomicBool>);

struct NoFrames;
impl FrameSource for NoFrames {
    fn size(&mut self) -> Result<(u16, u16), SourceError> {
        Ok((8, 8))
    }
    fn grab(&mut self, r: computer_display::Rect) -> Result<Vec<u8>, SourceError> {
        Ok(vec![0; r.area() * 4])
    }
}
struct NoInput;
impl InputSink for NoInput {
    fn key(&mut self, _: bool, _: u32) -> Result<(), SinkError> {
        Ok(())
    }
    fn pointer(&mut self, _: u8, _: u16, _: u16) -> Result<(), SinkError> {
        Ok(())
    }
    fn release_all(&mut self) {}
}

impl Instance for Inst {
    fn size(&self) -> (u16, u16) {
        self.0.size
    }
    fn frame_source(&self) -> Result<Box<dyn FrameSource>, BackendError> {
        Ok(Box::new(NoFrames))
    }
    fn input_sink(&self) -> Result<Box<dyn InputSink>, BackendError> {
        Ok(Box::new(NoInput))
    }
    fn x11_addr(&self) -> Option<DisplayAddr> {
        None
    }
    fn exec(&mut self, _: &WorkloadSpec) -> Result<WorkloadId, BackendError> {
        if self.1.load(Ordering::SeqCst) {
            return Err(BackendError::Failed("no such program".into()));
        }
        self.0.ran.store(true, Ordering::SeqCst);
        Ok(WorkloadId(1))
    }
    fn workloads(&mut self) -> Vec<WorkloadStatus> {
        if self.0.ran.load(Ordering::SeqCst) {
            vec![WorkloadStatus {
                id: WorkloadId(1),
                running: true,
                exit_code: None,
            }]
        } else {
            vec![]
        }
    }
    fn is_alive(&mut self) -> bool {
        !self.0.dead.load(Ordering::SeqCst) && !self.0.destroyed.load(Ordering::SeqCst)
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
        vec![u32::try_from(self.0.serial).unwrap()]
    }
    fn terminator(&self) -> Terminator {
        Arc::new(|| {})
    }
    fn claim_check(&mut self) -> Result<(), BackendError> {
        self.0.claim_checks.fetch_add(1, Ordering::SeqCst);
        while self.0.hold.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(2));
        }
        if self.0.poisoned.load(Ordering::SeqCst) {
            Err(BackendError::Failed("touched".into()))
        } else {
            Ok(())
        }
    }
    fn destroy(&mut self) {
        self.0.destroyed.store(true, Ordering::SeqCst);
    }
}

struct World {
    next: AtomicUsize,
    all: Mutex<Vec<Arc<St>>>,
    fail: AtomicBool,
    exec_fails: Arc<AtomicBool>,
    pooled: AtomicUsize,
    delay: Mutex<Duration>,
    pool_ok: bool,
}

impl World {
    fn new() -> Arc<World> {
        Self::with(true)
    }
    fn with(pool_ok: bool) -> Arc<World> {
        Arc::new(World {
            next: AtomicUsize::new(1),
            all: Mutex::new(Vec::new()),
            fail: AtomicBool::new(false),
            exec_fails: Arc::new(AtomicBool::new(false)),
            pooled: AtomicUsize::new(0),
            delay: Mutex::new(Duration::ZERO),
            pool_ok,
        })
    }
    fn made(&self) -> Vec<Arc<St>> {
        self.all.lock().unwrap().clone()
    }
    fn by_serial(&self, n: usize) -> Arc<St> {
        self.made().into_iter().find(|s| s.serial == n).unwrap()
    }
    /// Desktops that exist: made and not destroyed.
    fn existing(&self) -> usize {
        self.made()
            .iter()
            .filter(|s| !s.destroyed.load(Ordering::SeqCst))
            .count()
    }
}

impl ComputerBackend for World {
    fn name(&self) -> &'static str {
        "mock-pool"
    }
    fn supports_pool(&self) -> bool {
        self.pool_ok
    }
    fn create_pooled(
        &self,
        id: &ComputerId,
        spec: &ComputerSpec,
    ) -> Result<Box<dyn Instance>, BackendError> {
        self.pooled.fetch_add(1, Ordering::SeqCst);
        self.create(id, spec)
    }
    fn create(
        &self,
        id: &ComputerId,
        spec: &ComputerSpec,
    ) -> Result<Box<dyn Instance>, BackendError> {
        let d = *self.delay.lock().unwrap();
        if !d.is_zero() {
            std::thread::sleep(d);
        }
        if self.fail.load(Ordering::SeqCst) {
            return Err(BackendError::Failed("boom".into()));
        }
        let st = Arc::new(St {
            serial: self.next.fetch_add(1, Ordering::SeqCst),
            name: id.clone(),
            destroyed: AtomicBool::new(false),
            poisoned: AtomicBool::new(false),
            dead: AtomicBool::new(false),
            ran: AtomicBool::new(false),
            claim_checks: AtomicUsize::new(0),
            hold: AtomicBool::new(false),
            size: (spec.width, spec.height),
        });
        self.all.lock().unwrap().push(st.clone());
        Ok(Box::new(Inst(st, self.exec_fails.clone())))
    }
}

// ---- a recording audit factory ---------------------------------------------------------------

struct Hook {
    events: Vec<Event>,
}
impl AuditHook for Hook {
    fn flush(&mut self, machine: &mut Takeover, _: Flush) -> Result<(), HookError> {
        let n = machine.events().len();
        self.events.extend(machine.events().to_vec());
        machine.acknowledge(n);
        Ok(())
    }
    fn persisted(&self) -> Result<Vec<Event>, HookError> {
        Ok(self.events.clone())
    }
    fn last_anchor(&self) -> Option<computer_takeover::AnchorSummary> {
        None
    }
}

#[derive(Default)]
struct Factory {
    opened: Mutex<Vec<(String, String)>>,
    fail_next: AtomicBool,
}
impl AuditFactory for Factory {
    fn open(&self, c: &ComputerId, t: &TenantId) -> Result<Box<dyn AuditHook>, String> {
        if self.fail_next.swap(false, Ordering::SeqCst) {
            return Err("audit store down".into());
        }
        self.opened
            .lock()
            .unwrap()
            .push((c.as_str().to_string(), t.as_str().to_string()));
        Ok(Box::new(Hook { events: Vec::new() }))
    }
}

// ---- helpers ---------------------------------------------------------------------------------

fn tenant(s: &str) -> TenantId {
    TenantId::new(s).unwrap()
}

fn class_spec() -> ComputerSpec {
    ComputerSpec {
        width: 800,
        height: 600,
        ..ComputerSpec::default()
    }
}

struct Rig {
    mgr: ComputerManager,
    world: Arc<World>,
    clock: Arc<ManualClock>,
    audit: Arc<Factory>,
}

fn rig_with(limits: ManagerLimits, size: usize, max_idle: Duration, manual: bool) -> Rig {
    let world = World::new();
    let clock = Arc::new(ManualClock::new(1_000));
    let audit = Arc::new(Factory::default());
    let mut cfg = PoolConfig::new(max_idle).class(class_spec(), size);
    if manual {
        cfg = cfg.manual();
    }
    let mgr = ComputerManager::with_clock(world.clone(), limits, clock.clone())
        .with_audit(audit.clone())
        .with_pool(cfg)
        .unwrap();
    if manual {
        mgr.pool_maintain();
    }
    Rig {
        mgr,
        world,
        clock,
        audit,
    }
}

fn big() -> ManagerLimits {
    ManagerLimits {
        max_total: 64,
        max_per_tenant: 8,
    }
}

fn rig(size: usize) -> Rig {
    rig_with(big(), size, 10 * MIN, true)
}

fn serial_of(c: &Computer) -> usize {
    usize::try_from(c.status().pids[0]).unwrap()
}

// ---- tests -----------------------------------------------------------------------------------

#[test]
fn members_exist_before_any_claim_with_no_tenant_no_audit_and_no_check_yet() {
    let r = rig(2);
    let s = r.mgr.pool_stats().unwrap();
    assert_eq!(s.ready, 2);
    assert_eq!(r.world.made().len(), 2);
    assert_eq!(r.mgr.live(), 0, "a member is not a Computer");
    assert!(
        r.audit.opened.lock().unwrap().is_empty(),
        "no audit trail exists for an unclaimed desktop"
    );
    assert!(r
        .world
        .made()
        .iter()
        .all(|m| m.claim_checks.load(Ordering::SeqCst) == 0));
}

#[test]
fn a_claim_binds_a_new_id_the_claimants_tenant_and_a_fresh_audit_chain() {
    let r = rig(2);
    let made_before = r.world.made().len();
    let c = r.mgr.create(&tenant("acme"), &class_spec(), None).unwrap();
    assert_eq!(
        r.world.made().len(),
        made_before,
        "served from the pool: the backend was not asked for a desktop"
    );
    let internal = r.mgr.pool_origin(c.id()).expect("it came from the pool");
    assert_ne!(
        c.id(),
        &internal,
        "the member's own name is never the public id"
    );
    let member = r
        .world
        .made()
        .into_iter()
        .find(|m| m.name == internal)
        .unwrap();
    assert_eq!(member.serial, serial_of(&c));
    assert_eq!(member.claim_checks.load(Ordering::SeqCst), 1);
    assert_eq!(c.tenant(), &tenant("acme"));
    assert_eq!(
        r.audit.opened.lock().unwrap().as_slice(),
        &[(c.id().as_str().to_string(), "acme".to_string())],
        "the audit trail is opened for the new id and the claimant, once"
    );
    let export = c.audit();
    assert_eq!(
        export.context,
        c.id().as_str(),
        "the chain is bound to the public id"
    );
    assert!(computer_takeover::verify_chain(&export.context, &export.events).is_ok());
    assert!(
        !export.context.contains(internal.as_str()),
        "the internal name is not in the chain"
    );
    // The next request sees a refilled pool.
    r.mgr.pool_maintain();
    assert_eq!(r.mgr.pool_stats().unwrap().ready, 2);
    assert_eq!(r.world.made().len(), made_before + 1);
}

#[test]
fn the_requests_timers_apply_to_the_claimed_computer_and_start_at_claim_time() {
    let r = rig_with(big(), 1, 2 * 3600 * Duration::from_secs(1), true);
    // The member idles for an hour before anyone asks.
    r.clock.advance(3_600_000);
    let mut spec = class_spec();
    spec.max_lifetime = Duration::from_secs(10);
    let c = r.mgr.create(&tenant("acme"), &spec, None).unwrap();
    let rem = c.status().remaining_ms;
    assert!(
        (9_000..=10_000).contains(&rem),
        "lifetime counts from the claim, not from creation: {rem} ms left"
    );
    r.clock.advance(11_000);
    r.mgr.tick();
    assert!(c.is_closed(), "the request's own 10 s lifetime applied");
}

#[test]
fn a_request_of_another_class_never_takes_a_member() {
    let r = rig(2);
    let mut other = class_spec();
    other.width = 801;
    let c = r.mgr.create(&tenant("acme"), &other, None).unwrap();
    assert!(r.mgr.pool_origin(c.id()).is_none());
    let mut hard = class_spec();
    hard.hardening.landlock = LandlockMode::Required;
    let c2 = r.mgr.create(&tenant("acme"), &hard, None).unwrap();
    assert!(r.mgr.pool_origin(c2.id()).is_none());
    let mut a11y = class_spec();
    a11y.a11y = true;
    let c3 = r.mgr.create(&tenant("acme"), &a11y, None).unwrap();
    assert!(r.mgr.pool_origin(c3.id()).is_none());
    assert_eq!(
        r.mgr.pool_stats().unwrap().ready,
        2,
        "the pool was never touched"
    );
    assert_eq!(r.mgr.pool_stats().unwrap().claimed, 0);
}

#[test]
fn another_tenant_cannot_reach_a_claimed_computer_or_a_members_internal_name() {
    let r = rig(3);
    let a = r.mgr.create(&tenant("acme"), &class_spec(), None).unwrap();
    let b = r.mgr.create(&tenant("bravo"), &class_spec(), None).unwrap();
    assert_ne!(serial_of(&a), serial_of(&b), "two claims, two desktops");
    assert_ne!(a.id(), b.id());
    assert!(matches!(
        r.mgr.get(&tenant("bravo"), a.id()),
        Err(ManagerError::NotFound)
    ));
    assert!(matches!(
        r.mgr.destroy(&tenant("bravo"), a.id(), "x"),
        Err(ManagerError::NotFound)
    ));
    assert!(r
        .mgr
        .list(&tenant("bravo"))
        .iter()
        .all(|c| c.id() == b.id()));
    assert!(!a.is_closed());
    // The internal names of members, claimed or waiting, resolve to nothing at all.
    for m in r.world.made() {
        assert!(matches!(
            r.mgr.get(&tenant("acme"), &m.name),
            Err(ManagerError::NotFound)
        ));
        assert!(matches!(
            r.mgr.get_by_capability(&m.name),
            Err(ManagerError::NotFound)
        ));
        assert_ne!(&m.name, a.id());
        assert_ne!(&m.name, b.id());
    }
    // Tokens are minted per claimed Computer and bind to it: a's token is no good on b.
    let t = a.mint_token(Scope::View, Duration::from_secs(60)).unwrap();
    assert!(a.authenticate(&t.token, &[Scope::View]).is_ok());
    assert!(b.authenticate(&t.token, &[Scope::View]).is_err());
}

#[test]
fn concurrent_claims_never_hand_one_desktop_to_two_tenants() {
    let limits = ManagerLimits {
        max_total: 64,
        max_per_tenant: 4,
    };
    let r = rig_with(limits, 6, 10 * MIN, true);
    *r.world.delay.lock().unwrap() = Duration::from_millis(5);
    let n = 24;
    let barrier = Arc::new(Barrier::new(n));
    let mgr = &r.mgr;
    let got: Vec<Computer> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..n)
            .map(|i| {
                let b = barrier.clone();
                s.spawn(move || {
                    b.wait();
                    mgr.create(&tenant(&format!("t{i}")), &class_spec(), None)
                        .unwrap()
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut serials: Vec<usize> = got.iter().map(serial_of).collect();
    serials.sort_unstable();
    serials.dedup();
    assert_eq!(serials.len(), n, "every Computer has its own desktop");
    let from_pool = got
        .iter()
        .filter(|c| r.mgr.pool_origin(c.id()).is_some())
        .count();
    assert_eq!(
        from_pool, 6,
        "exactly the six warm desktops were handed out, once each"
    );
    let s = r.mgr.pool_stats().unwrap();
    assert_eq!(s.claimed, 6);
    let mut tenants: Vec<_> = got
        .iter()
        .map(|c| c.tenant().as_str().to_string())
        .collect();
    tenants.sort();
    tenants.dedup();
    assert_eq!(
        tenants.len(),
        n,
        "each Computer belongs to its own claimant"
    );
}

#[test]
fn an_exhausted_pool_falls_back_to_a_cold_create() {
    let r = rig(1);
    let a = r.mgr.create(&tenant("acme"), &class_spec(), None).unwrap();
    assert!(r.mgr.pool_origin(a.id()).is_some());
    // Not refilled yet (manual pool): the next request builds one the old way.
    let b = r.mgr.create(&tenant("acme"), &class_spec(), None).unwrap();
    assert!(r.mgr.pool_origin(b.id()).is_none());
    assert_ne!(serial_of(&a), serial_of(&b));
    let s = r.mgr.pool_stats().unwrap();
    assert_eq!((s.claimed, s.cold_fallbacks), (1, 1));
}

#[test]
fn a_poisoned_member_is_destroyed_and_never_handed_to_a_tenant() {
    for (label, poison) in [("touched", 0), ("dead", 1), ("ran a workload", 2)] {
        let r = rig(1);
        let m = r.world.made()[0].clone();
        match poison {
            0 => m.poisoned.store(true, Ordering::SeqCst),
            1 => m.dead.store(true, Ordering::SeqCst),
            _ => m.ran.store(true, Ordering::SeqCst),
        }
        let c = r.mgr.create(&tenant("acme"), &class_spec(), None).unwrap();
        assert_ne!(
            serial_of(&c),
            m.serial,
            "{label}: the bad desktop was not used"
        );
        assert!(r.mgr.pool_origin(c.id()).is_none(), "{label}: created cold");
        r.mgr.pool_maintain();
        assert!(m.destroyed.load(Ordering::SeqCst), "{label}: destroyed");
        let s = r.mgr.pool_stats().unwrap();
        assert_eq!(s.poisoned, 1, "{label}");
        assert_eq!(s.claimed, 0, "{label}");
    }
}

#[test]
fn a_poisoned_member_is_skipped_in_favour_of_the_next_good_one() {
    let r = rig(3);
    let first = r.world.made()[0].clone();
    first.poisoned.store(true, Ordering::SeqCst);
    let c = r.mgr.create(&tenant("acme"), &class_spec(), None).unwrap();
    assert!(
        r.mgr.pool_origin(c.id()).is_some(),
        "a later member served it"
    );
    assert_ne!(serial_of(&c), first.serial);
    assert_eq!(r.mgr.pool_stats().unwrap().poisoned, 1);
    r.mgr.pool_maintain();
    assert!(first.destroyed.load(Ordering::SeqCst));
}

#[test]
fn a_member_idle_past_max_age_is_destroyed_not_reused() {
    let r = rig_with(big(), 1, MIN, true);
    let old = r.world.made()[0].clone();
    r.clock.advance(59_999);
    // Just under the limit: still good.
    let ok = r.mgr.create(&tenant("acme"), &class_spec(), None).unwrap();
    assert_eq!(serial_of(&ok), old.serial);

    let r = rig_with(big(), 1, MIN, true);
    let old = r.world.made()[0].clone();
    r.clock.advance(60_000);
    let c = r.mgr.create(&tenant("acme"), &class_spec(), None).unwrap();
    assert_ne!(
        serial_of(&c),
        old.serial,
        "the stale desktop was not handed out"
    );
    assert!(r.mgr.pool_origin(c.id()).is_none());
    r.mgr.pool_maintain();
    assert!(old.destroyed.load(Ordering::SeqCst));
    let s = r.mgr.pool_stats().unwrap();
    assert_eq!(s.expired, 1);
    assert_eq!(s.ready, 1, "and a fresh one replaced it");
    assert!(
        r.world
            .made()
            .iter()
            .filter(|m| !m.destroyed.load(Ordering::SeqCst))
            .count()
            >= 2
    );
}

#[test]
fn members_expire_in_the_background_without_anyone_asking() {
    let world = World::new();
    let clock = Arc::new(ManualClock::new(0));
    let mgr = ComputerManager::with_clock(world.clone(), big(), clock.clone())
        .with_pool(PoolConfig::new(MIN).class(class_spec(), 1))
        .unwrap();
    let first = wait_ready(&mgr, &world, 1);
    clock.advance(61_000);
    let end = Instant::now() + Duration::from_secs(5);
    while !first.destroyed.load(Ordering::SeqCst) {
        assert!(Instant::now() < end, "the worker never expired the member");
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = wait_ready(&mgr, &world, 2);
}

fn wait_ready(mgr: &ComputerManager, world: &World, made: usize) -> Arc<St> {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        if mgr.pool_stats().unwrap().ready >= 1 && world.made().len() >= made {
            return world.made()[made - 1].clone();
        }
        assert!(Instant::now() < end, "the pool never filled");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_pool_counts_against_max_total_and_gives_way_to_a_real_request() {
    let limits = ManagerLimits {
        max_total: 4,
        max_per_tenant: 8,
    };
    let r = rig_with(limits, 3, 10 * MIN, true);
    let world = &r.world;
    assert!(world.existing() <= 4);
    // A request of another class cannot use the members; at the limit it evicts them one by one.
    let mut other = class_spec();
    other.width = 900;
    let mut live = Vec::new();
    for i in 0..4 {
        live.push(r.mgr.create(&tenant("acme"), &other, None).unwrap());
        r.mgr.pool_maintain();
        let s = r.mgr.pool_stats().unwrap();
        assert!(
            r.mgr.live() + s.ready + s.creating + s.claiming + s.dying <= 4,
            "step {i}: the books exceed max_total: live {} {s:?}",
            r.mgr.live()
        );
        assert!(
            world.existing() <= 4,
            "step {i}: {} desktops exist",
            world.existing()
        );
    }
    assert_eq!(r.mgr.live(), 4);
    assert_eq!(r.mgr.pool_stats().unwrap().ready, 0, "all members gave way");
    assert!(r.mgr.pool_stats().unwrap().evicted >= 3);
    assert!(matches!(
        r.mgr.create(&tenant("acme"), &other, None),
        Err(ManagerError::Limit(_))
    ));
    // Pool larger than the limit is refused at configuration time.
    let bad = ComputerManager::new(
        World::new(),
        ManagerLimits {
            max_total: 2,
            max_per_tenant: 2,
        },
    )
    .with_pool(PoolConfig::new(MIN).class(class_spec(), 3));
    assert!(bad.is_err());
}

#[test]
fn refill_stops_at_max_total() {
    let limits = ManagerLimits {
        max_total: 3,
        max_per_tenant: 8,
    };
    let r = rig_with(limits, 3, 10 * MIN, true);
    let a = r.mgr.create(&tenant("acme"), &class_spec(), None).unwrap();
    let b = r.mgr.create(&tenant("acme"), &class_spec(), None).unwrap();
    r.mgr.pool_maintain();
    let s = r.mgr.pool_stats().unwrap();
    assert_eq!(r.mgr.live(), 2);
    assert_eq!(s.ready, 1, "2 live + 1 member = max_total 3, no more");
    assert!(r.world.existing() <= 3);
    drop((a, b));
}

#[test]
fn dropping_the_manager_destroys_every_member_and_every_computer() {
    let world = World::new();
    {
        let mgr = ComputerManager::new(world.clone(), big())
            .with_pool(PoolConfig::new(10 * MIN).class(class_spec(), 3))
            .unwrap();
        let _ = wait_ready_n(&mgr, 3);
        let _c = mgr.create(&tenant("acme"), &class_spec(), None).unwrap();
    }
    assert!(
        world
            .made()
            .iter()
            .all(|m| m.destroyed.load(Ordering::SeqCst)),
        "nothing outlives the manager: {:?}",
        world
            .made()
            .iter()
            .map(|m| (m.serial, m.destroyed.load(Ordering::SeqCst)))
            .collect::<Vec<_>>()
    );
}

fn wait_ready_n(mgr: &ComputerManager, n: usize) -> PoolStats {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let s = mgr.pool_stats().unwrap();
        if s.ready >= n {
            return s;
        }
        assert!(Instant::now() < end, "pool never reached {n}: {s:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn close_all_stops_the_pool_for_good() {
    let world = World::new();
    let mgr = ComputerManager::new(world.clone(), big())
        .with_pool(PoolConfig::new(10 * MIN).class(class_spec(), 2))
        .unwrap();
    let _ = wait_ready_n(&mgr, 2);
    mgr.close_all("shutdown");
    assert!(world
        .made()
        .iter()
        .all(|m| m.destroyed.load(Ordering::SeqCst)));
    let n = world.made().len();
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(world.made().len(), n, "no refill after shutdown");
    assert_eq!(mgr.pool_stats().unwrap().ready, 0);
}

#[test]
fn the_background_worker_refills_after_a_claim() {
    let world = World::new();
    let mgr = ComputerManager::new(world.clone(), big())
        .with_pool(PoolConfig::new(10 * MIN).class(class_spec(), 2))
        .unwrap();
    let _ = wait_ready_n(&mgr, 2);
    let c = mgr.create(&tenant("acme"), &class_spec(), None).unwrap();
    assert!(mgr.pool_origin(c.id()).is_some());
    let end = Instant::now() + Duration::from_secs(5);
    while world.made().len() < 3 || mgr.pool_stats().unwrap().ready < 2 {
        assert!(
            Instant::now() < end,
            "never refilled: {:?}",
            mgr.pool_stats()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_backend_that_does_not_opt_in_cannot_be_pooled() {
    let e = ComputerManager::new(World::with(false), big())
        .with_pool(PoolConfig::new(MIN).class(class_spec(), 1));
    match e {
        Err(ManagerError::Backend(m)) => assert!(m.contains("does not support pooling"), "{m}"),
        _ => panic!("pooling a backend that did not opt in must be refused"),
    }
}

#[test]
fn bad_configurations_are_refused() {
    let m = || ComputerManager::new(World::new(), big());
    assert!(m().with_pool(PoolConfig::new(MIN)).is_err(), "no classes");
    assert!(m()
        .with_pool(PoolConfig::new(MIN).class(class_spec(), 0))
        .is_err());
    assert!(m()
        .with_pool(PoolConfig::new(Duration::ZERO).class(class_spec(), 1))
        .is_err());
    assert!(m()
        .with_pool(
            PoolConfig::new(MIN)
                .class(class_spec(), 1)
                .class(class_spec(), 1)
        )
        .is_err());
    let mut bad = class_spec();
    bad.width = 5;
    assert!(m().with_pool(PoolConfig::new(MIN).class(bad, 1)).is_err());
}

#[test]
fn an_audit_outage_at_claim_time_does_not_cost_the_member_or_leak_it() {
    let r = rig(1);
    r.audit.fail_next.store(true, Ordering::SeqCst);
    let e = r.mgr.create(&tenant("acme"), &class_spec(), None);
    assert!(matches!(
        e,
        Err(ManagerError::Computer(ComputerError::Audit(_)))
    ));
    let s = r.mgr.pool_stats().unwrap();
    assert_eq!((s.ready, s.claiming, s.poisoned), (1, 0, 0), "{s:?}");
    let c = r.mgr.create(&tenant("acme"), &class_spec(), None).unwrap();
    assert_eq!(
        serial_of(&c),
        1,
        "the same untouched desktop served the retry"
    );
}

#[test]
fn a_failing_backend_backs_off_instead_of_spinning() {
    let world = World::new();
    world.fail.store(true, Ordering::SeqCst);
    let mgr = ComputerManager::with_clock(world.clone(), big(), Arc::new(ManualClock::new(0)))
        .with_pool(PoolConfig::new(MIN).class(class_spec(), 2).manual())
        .unwrap();
    mgr.pool_maintain();
    mgr.pool_maintain();
    assert_eq!(
        mgr.pool_stats().unwrap().refill_failures,
        1,
        "one failure, then a pause before the next attempt"
    );
    // Requests still work: they go the cold way (which also fails here, cleanly).
    assert!(mgr.create(&tenant("acme"), &class_spec(), None).is_err());
    assert_eq!(mgr.live(), 0);
}

#[test]
fn a_workload_runs_after_the_claim_and_a_failing_one_frees_the_slot() {
    let r = rig(2);
    let member = r.world.made()[0].clone();
    assert!(!member.ran.load(Ordering::SeqCst));
    let w = WorkloadSpec::new("/bin/true", &[]);
    let c = r
        .mgr
        .create(&tenant("acme"), &class_spec(), Some(&w))
        .unwrap();
    assert!(r.world.by_serial(serial_of(&c)).ran.load(Ordering::SeqCst));
    // The slot accounting returned to rest.
    let s = r.mgr.pool_stats().unwrap();
    assert_eq!(s.claiming, 0);

    // A workload that cannot start closes the Computer, destroys its desktop and frees the slot.
    r.world.exec_fails.store(true, Ordering::SeqCst);
    let before = r.mgr.live();
    let e = r.mgr.create(&tenant("acme"), &class_spec(), Some(&w));
    assert!(matches!(e, Err(ManagerError::Computer(_))));
    assert_eq!(r.mgr.live(), before);
    assert_eq!(r.mgr.pool_stats().unwrap().claiming, 0);
    r.world.exec_fails.store(false, Ordering::SeqCst);
    let again = r.mgr.create(&tenant("acme"), &class_spec(), None);
    assert!(again.is_ok(), "the slot is usable again");
}

#[test]
fn the_origin_record_goes_away_with_the_computer() {
    let r = rig(1);
    let c = r.mgr.create(&tenant("acme"), &class_spec(), None).unwrap();
    assert!(r.mgr.pool_origin(c.id()).is_some());
    r.mgr.destroy(&tenant("acme"), c.id(), "done").unwrap();
    assert!(r.mgr.pool_origin(c.id()).is_none());
}

#[test]
fn a_manager_without_a_pool_behaves_exactly_as_before() {
    let world = World::new();
    let mgr = ComputerManager::new(world.clone(), big());
    assert!(mgr.pool_stats().is_none());
    let c = mgr.create(&tenant("acme"), &class_spec(), None).unwrap();
    assert!(mgr.pool_origin(c.id()).is_none());
    assert_eq!(world.made().len(), 1);
    mgr.destroy(&tenant("acme"), c.id(), "x").unwrap();
    assert_eq!(mgr.live(), 0);
}

#[test]
fn a_member_being_claimed_still_occupies_its_slot() {
    let limits = ManagerLimits {
        max_total: 2,
        max_per_tenant: 8,
    };
    let r = rig_with(limits, 2, 10 * MIN, true);
    let m = r.world.made()[0].clone();
    m.hold.store(true, Ordering::SeqCst);
    let mgr = &r.mgr;
    std::thread::scope(|s| {
        let h = s.spawn(|| mgr.create(&tenant("acme"), &class_spec(), None).unwrap());
        let end = Instant::now() + Duration::from_secs(5);
        while mgr.pool_stats().unwrap().claiming == 0 {
            assert!(Instant::now() < end, "the claim never started");
            std::thread::sleep(Duration::from_millis(2));
        }
        let st = mgr.pool_stats().unwrap();
        assert_eq!((st.claiming, st.ready), (1, 1), "{st:?}");
        // While the claim is in flight, the pool must not refill into its slot, and the books
        // (live + ready + claiming) never exceed max_total.
        mgr.pool_maintain();
        let st = mgr.pool_stats().unwrap();
        assert_eq!(st.creating, 0, "{st:?}");
        assert!(mgr.live() + st.ready + st.claiming <= 2, "{st:?}");
        assert!(r.world.existing() <= 2);
        m.hold.store(false, Ordering::SeqCst);
        h.join().unwrap();
    });
    assert_eq!(r.mgr.pool_stats().unwrap().claiming, 0);
}

#[test]
fn the_origin_record_is_dropped_when_a_computer_times_out() {
    let r = rig(1);
    let mut spec = class_spec();
    spec.max_lifetime = Duration::from_secs(5);
    let c = r.mgr.create(&tenant("acme"), &spec, None).unwrap();
    assert!(r.mgr.pool_origin(c.id()).is_some());
    r.clock.advance(6_000);
    r.mgr.tick();
    assert!(c.is_closed());
    assert!(
        r.mgr.pool_origin(c.id()).is_none(),
        "swept with the Computer"
    );
}

// ---- the cold path: audit open and desktop start overlap ---------------------------------------

struct SlowAudit(Duration);
impl AuditFactory for SlowAudit {
    fn open(&self, _: &ComputerId, _: &TenantId) -> Result<Box<dyn AuditHook>, String> {
        std::thread::sleep(self.0);
        Ok(Box::new(Hook { events: Vec::new() }))
    }
}

#[test]
fn a_cold_create_costs_the_longer_of_audit_and_desktop_not_their_sum() {
    let world = World::new();
    *world.delay.lock().unwrap() = Duration::from_millis(150);
    let mgr = ComputerManager::new(world.clone(), big())
        .with_audit(Arc::new(SlowAudit(Duration::from_millis(150))));
    let t = Instant::now();
    let c = mgr.create(&tenant("acme"), &class_spec(), None).unwrap();
    let took = t.elapsed();
    assert!(
        took >= Duration::from_millis(150) && took < Duration::from_millis(280),
        "overlapped, not sequential: {took:?}"
    );
    assert!(!c.is_closed());
}

#[test]
fn a_cold_create_whose_audit_cannot_open_destroys_the_desktop_it_started() {
    let world = World::new();
    let audit = Arc::new(Factory::default());
    audit.fail_next.store(true, Ordering::SeqCst);
    let mgr = ComputerManager::new(world.clone(), big()).with_audit(audit.clone());
    let e = mgr.create(&tenant("acme"), &class_spec(), None);
    assert!(matches!(
        e,
        Err(ManagerError::Computer(ComputerError::Audit(_)))
    ));
    assert_eq!(world.made().len(), 1, "the desktop was started meanwhile");
    assert_eq!(
        world.existing(),
        0,
        "and destroyed again: no Computer, no desktop"
    );
    assert_eq!(mgr.live(), 0);
    // And the slot came back.
    assert!(mgr.create(&tenant("acme"), &class_spec(), None).is_ok());
}

#[test]
fn pool_members_are_made_through_the_pooled_entry_and_requests_are_not() {
    let r = rig(2);
    assert_eq!(r.world.pooled.load(Ordering::SeqCst), 2);
    let mut other = class_spec();
    other.width = 801;
    let _ = r.mgr.create(&tenant("acme"), &other, None).unwrap();
    assert_eq!(
        r.world.pooled.load(Ordering::SeqCst),
        2,
        "a cold create is not a pool member"
    );
    let _ = r.mgr.create(&tenant("acme"), &class_spec(), None).unwrap();
    r.mgr.pool_maintain();
    assert_eq!(r.world.pooled.load(Ordering::SeqCst), 3, "the refill is");
}
