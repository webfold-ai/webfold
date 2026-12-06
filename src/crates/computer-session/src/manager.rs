//! The registry of Computers. Every lookup takes the tenant, and a Computer owned by another tenant
//! is indistinguishable from one that does not exist: the tenant boundary is enforced here, at the
//! resolver, not by the URL.

use crate::admission::{Admission, AdmissionConfig, HostMemProbe, Reservation};
use crate::audit_factory::AuditFactory;
use crate::backend::{ComputerBackend, ComputerSpec, Instance, WorkloadSpec};
use crate::clock::{Clock, SystemClock};
use crate::computer::{Computer, ComputerError};
use crate::crashwatch::{CrashWatch, CrashWatchMode, ExitEvent, ExitSource};
use crate::ids::{ComputerId, TenantId};
use crate::journal::RecordState;
use crate::placement::{AdmitPolicy, Mismatch, Placement, Refused, RefusedReason};
use crate::pool::{class_key, ClassBook, Member, PoolBook, PoolConfig, PoolStats};
use crate::stage2::{locked, BoundsReport, Receipt, Stage2, Stage2Config, StartupReport};
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

/// Admission limits.
#[derive(Clone, Copy, Debug)]
pub struct ManagerLimits {
    /// Computers alive at once, all tenants.
    pub max_total: usize,
    /// Computers alive at once for one tenant.
    pub max_per_tenant: usize,
}

impl Default for ManagerLimits {
    fn default() -> Self {
        Self {
            max_total: 32,
            max_per_tenant: 4,
        }
    }
}

/// Why a manager operation failed.
#[derive(Debug)]
pub enum ManagerError {
    /// Over a limit.
    Limit(&'static str),
    /// No such Computer for this tenant.
    NotFound,
    /// The spec or workload was invalid, or the backend failed.
    Backend(String),
    /// A hardening control set to `Required` cannot be enforced on this host. Typed, with a
    /// stable code per gap; nothing was started.
    HardeningRefused(crate::enforcement::HardeningRefusal),
    /// Host admission refused the create (memory floor, memory pressure or state-dir space).
    /// Typed, with its numbers; nothing was started.
    Overloaded(Box<crate::admission::Refusal>),
    /// Stage-2 admission refused the create with a named reason (capacity, segment, image class,
    /// missing dial key, no pool owns it, no id range). Nothing was journaled or started.
    Refused(Box<Refused>),
    /// The Computer failed its validity gate and is quarantined: it does not serve and is not
    /// recreated. The string is the named reason.
    Quarantined(String),
    /// The journal could not record the transition the operation needed, so it was not done.
    Journal(String),
    /// The Computer refused.
    Computer(ComputerError),
}

impl fmt::Display for ManagerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ManagerError::Limit(m) => write!(f, "limit reached: {m}"),
            ManagerError::NotFound => f.write_str("not found"),
            ManagerError::Backend(m) => write!(f, "{m}"),
            ManagerError::HardeningRefused(r) => write!(f, "{r}"),
            ManagerError::Overloaded(r) => write!(f, "{r}"),
            ManagerError::Refused(r) => write!(f, "{r}"),
            ManagerError::Quarantined(r) => write!(f, "quarantined: {r}"),
            ManagerError::Journal(m) => write!(f, "journal: {m}"),
            ManagerError::Computer(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ManagerError {}

/// Everything the registry lock protects: live Computers and the warm pool's books, so that
/// "may one more Computer exist?" is answered from one consistent view.
pub(crate) struct Registry {
    pub computers: HashMap<ComputerId, Computer>,
    /// Public id of a Computer that was claimed from the pool -> the member's internal name.
    pub origins: HashMap<ComputerId, ComputerId>,
    pub pool: PoolBook,
}

/// State shared with the warm pool's worker thread.
pub(crate) struct Core {
    pub backend: Arc<dyn ComputerBackend>,
    pub clock: Arc<dyn Clock>,
    pub limits: ManagerLimits,
    pub reg: Mutex<Registry>,
    pub wake: Condvar,
}

impl Core {
    pub(crate) fn lock(&self) -> MutexGuard<'_, Registry> {
        self.reg.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// What a create holds in the books while it works.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    /// A member popped from the pool, becoming a Computer.
    Claim,
    /// A cold create.
    Cold,
}

/// Owns the backend and every live Computer.
pub struct ComputerManager {
    core: Arc<Core>,
    audit: Option<Arc<dyn AuditFactory>>,
    admission: Option<Admission>,
    stage2: Option<Arc<Stage2>>,
    crashwatch: Mutex<Option<CrashWatch>>,
    crash_mode: Mutex<CrashWatchMode>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl ComputerManager {
    /// A manager on the real clock.
    pub fn new(backend: Arc<dyn ComputerBackend>, limits: ManagerLimits) -> Self {
        Self::with_clock(backend, limits, Arc::new(SystemClock::new()))
    }

    /// A manager on a caller-supplied clock (tests).
    pub fn with_clock(
        backend: Arc<dyn ComputerBackend>,
        limits: ManagerLimits,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            core: Arc::new(Core {
                backend,
                clock,
                limits,
                reg: Mutex::new(Registry {
                    computers: HashMap::new(),
                    origins: HashMap::new(),
                    pool: PoolBook::default(),
                }),
                wake: Condvar::new(),
            }),
            audit: None,
            admission: None,
            stage2: None,
            crashwatch: Mutex::new(None),
            crash_mode: Mutex::new(CrashWatchMode::TickPoll {
                why: "crashwatch not configured".to_string(),
            }),
            worker: Mutex::new(None),
        }
    }

    /// Makes every Computer's audit durable and anchored. A Computer whose audit cannot be opened
    /// (or whose first record cannot be made durable) is not started.
    pub fn with_audit(mut self, factory: Arc<dyn AuditFactory>) -> Self {
        self.audit = Some(factory);
        self
    }

    /// Checks every cold create against the host before anything is started: `MemAvailable`
    /// floor, memory-pressure ceiling and state-directory free space, counting the memory
    /// promised to creates still in flight (see [`admission`](crate::admission)). A refusal is
    /// [`ManagerError::Overloaded`]. Without this call nothing is checked, as before. A warm-pool
    /// claim is not checked: its desktop is already resident.
    pub fn with_admission(mut self, cfg: AdmissionConfig, probe: Arc<dyn HostMemProbe>) -> Self {
        self.admission = Some(Admission::new(cfg, probe));
        self
    }

    /// The admission controller, when one is configured (in-flight counts for metrics).
    pub fn admission(&self) -> Option<&Admission> {
        self.admission.as_ref()
    }

    /// Keeps desktops warm and hands them to tenants on request (see the [`pool`](crate::pool)
    /// module for the design and its security argument). Fails if the backend does not support
    /// pooling or the configuration is inconsistent with the limits. The pool starts filling at
    /// once, in the background unless `cfg.background` is false.
    pub fn with_pool(self, cfg: PoolConfig) -> Result<Self, ManagerError> {
        crate::pool::validate(&cfg, self.core.backend.supports_pool(), &self.core.limits)?;
        {
            let mut r = self.core.lock();
            if r.pool.configured() {
                return Err(ManagerError::Backend(
                    "warm pool: already configured".to_string(),
                ));
            }
            r.pool.max_idle_ms = u64::try_from(cfg.max_idle.as_millis()).unwrap_or(u64::MAX);
            r.pool.classes = cfg
                .classes
                .iter()
                .map(|c| ClassBook {
                    key: class_key(&c.spec),
                    spec: c.spec.clone(),
                    target: c.size,
                    ready: std::collections::VecDeque::new(),
                    creating: 0,
                    retry_after: None,
                })
                .collect();
        }
        if cfg.background {
            let core = self.core.clone();
            let h = std::thread::Builder::new()
                .name("computer-pool".into())
                .spawn(move || core.pool_worker())
                .map_err(|e| ManagerError::Backend(format!("warm pool: no worker thread: {e}")))?;
            *self.worker.lock().unwrap_or_else(|p| p.into_inner()) = Some(h);
        }
        self.core.wake.notify_all();
        Ok(self)
    }

    /// The pool's counters, or `None` when no pool is configured.
    pub fn pool_stats(&self) -> Option<PoolStats> {
        let r = self.core.lock();
        r.pool.configured().then(|| r.pool.snapshot())
    }

    /// Does the pool's pending work on the calling thread (expire, destroy, refill) until nothing
    /// is left to do. The way to run a pool configured with `manual()`.
    pub fn pool_maintain(&self) {
        self.core.pool_quiesce();
    }

    /// The internal name the pool gave the desktop that became `id`, for operators mapping a
    /// container or process back to a Computer. `None` for a Computer created cold. Never part of
    /// a tenant-facing response.
    pub fn pool_origin(&self, id: &ComputerId) -> Option<ComputerId> {
        self.core.lock().origins.get(id).cloned()
    }

    fn lock(&self) -> MutexGuard<'_, Registry> {
        self.core.lock()
    }

    /// Creates a Computer for `tenant`, optionally starting `workload` in it. Closed Computers are
    /// swept first, so they do not count against the limits. If a warm pool holds a usable desktop
    /// of the requested class it is claimed; otherwise one is created on the spot.
    pub fn create(
        &self,
        tenant: &TenantId,
        spec: &ComputerSpec,
        workload: Option<&WorkloadSpec>,
    ) -> Result<Computer, ManagerError> {
        self.create_placed(tenant, spec, workload, &Placement::default())
    }

    /// [`create`](Self::create) with a placement request (segment, image class, dial key).
    ///
    /// With stage 2 attached ([`with_stage2`](Self::with_stage2)) the order is: admission (policy,
    /// pool route, capacity, id range) refuses with a named [`Refused`] reason before anything is
    /// written or started; then `Starting` is journaled; then the desktop is created; then
    /// `Running` is journaled. A failure after `Starting` closes the record as `create_failed` and
    /// returns the id range. Without stage 2 `placement` is not checked and nothing is journaled.
    pub fn create_placed(
        &self,
        tenant: &TenantId,
        spec: &ComputerSpec,
        workload: Option<&WorkloadSpec>,
        placement: &Placement,
    ) -> Result<Computer, ManagerError> {
        spec.validate()
            .map_err(|e| ManagerError::Backend(e.to_string()))?;
        self.sweep();
        let Some(st) = self.stage2.clone() else {
            let id = ComputerId::random().map_err(|e| ManagerError::Backend(e.to_string()))?;
            return self.create_admitted(
                tenant,
                spec,
                workload,
                &self.core.backend,
                id,
                true,
                None,
            );
        };
        // 1. admission: every refusal here is before the journal and before the backend.
        let refuse = |reason: RefusedReason, detail: String| {
            Err(ManagerError::Refused(Box::new(Refused::new(
                reason, detail,
            ))))
        };
        if let Err(r) = st.policy().check(placement) {
            return Err(ManagerError::Refused(Box::new(r)));
        }
        let (pool, backend) = match &st.cfg.router {
            Some(rt) => match rt.route(placement) {
                Some((name, b)) => (Some(name.to_string()), b),
                None => {
                    return refuse(
                        RefusedReason::NoPoolOwns,
                        format!(
                            "no pool owns segment {:?} / image class {:?} (pools: {:?})",
                            placement.segment,
                            placement.image_class,
                            rt.names()
                        ),
                    )
                }
            },
            None => (None, self.core.backend.clone()),
        };
        {
            let m = self.lock();
            if m.computers.len() >= self.core.limits.max_total {
                return refuse(
                    RefusedReason::Capacity,
                    format!(
                        "{} Computers live (limit {})",
                        m.computers.len(),
                        self.core.limits.max_total
                    ),
                );
            }
            let mine = m
                .computers
                .values()
                .filter(|c| c.tenant() == tenant)
                .count();
            if mine >= self.core.limits.max_per_tenant {
                return refuse(
                    RefusedReason::Capacity,
                    format!(
                        "{mine} Computers for this tenant (limit {})",
                        self.core.limits.max_per_tenant
                    ),
                );
            }
        }
        if st.unsettled() >= st.cfg.bounds.max_unsettled {
            return refuse(
                RefusedReason::Capacity,
                format!(
                    "{} unsettled journal records (cap {})",
                    st.unsettled(),
                    st.cfg.bounds.max_unsettled
                ),
            );
        }
        if let Some(w) = workload {
            w.validate()
                .map_err(|e| ManagerError::Backend(e.to_string()))?;
        }
        let id = ComputerId::random().map_err(|e| ManagerError::Backend(e.to_string()))?;
        // Host admission (memory floor, pressure, state-directory space) is decided before the
        // journal is touched: a refusal caused by a short disk must not write to that disk. A
        // create the warm pool can serve is not a cold create and is not charged.
        let will_claim = pool.is_none() && self.pool_has_ready(spec);
        let pre = match (&self.admission, will_claim) {
            (Some(a), false) => Some(
                a.admit()
                    .map_err(|r| ManagerError::Overloaded(Box::new(r)))?,
            ),
            _ => None,
        };
        let range = match &st.cfg.idranges {
            Some(r) => match r.alloc(id.as_str()) {
                Ok(x) => Some(x),
                Err(e) if st.cfg.idranges_required => {
                    return refuse(RefusedReason::IdRangeExhausted, e.to_string())
                }
                Err(e) => {
                    // Nothing applies the range, so running out of them changes nothing for the
                    // session: it proceeds with none recorded, and the gap is written down.
                    st.event(serde_json::json!({"event": "idrange_unapplied",
                        "computer": id.as_str(), "why": e.to_string()}));
                    None
                }
            },
            None => None,
        };
        // 2. the record is durable before anything is started.
        if let Err(e) = st.begin(
            id.as_str(),
            tenant.as_str(),
            spec,
            placement,
            pool.as_deref(),
            range,
        ) {
            if let Some(r) = &st.cfg.idranges {
                r.release(id.as_str());
            }
            return Err(ManagerError::Journal(e.to_string()));
        }
        // 3. create, then record Running.
        let made = self.create_admitted(
            tenant,
            spec,
            workload,
            &backend,
            id.clone(),
            pool.is_none(),
            pre,
        );
        match made {
            Ok(c) => {
                let (primary, pids) = c.pids();
                match st.running(id.as_str(), primary, pids) {
                    Ok(()) => Ok(c),
                    Err(e) => {
                        // A Computer the journal does not know is running is not allowed to run.
                        c.close("journal_unavailable");
                        st.failed(id.as_str(), &format!("journal: {e}"));
                        Err(ManagerError::Journal(e.to_string()))
                    }
                }
            }
            Err(e) => {
                st.failed(id.as_str(), &e.to_string());
                Err(e)
            }
        }
    }

    /// Does the warm pool hold a ready desktop of `spec`'s class right now?
    fn pool_has_ready(&self, spec: &ComputerSpec) -> bool {
        let key = class_key(spec);
        let r = self.lock();
        !r.pool.stop
            && r.pool
                .classes
                .iter()
                .any(|c| c.key == key && !c.ready.is_empty())
    }

    /// The pre-stage-2 create path from the limit check on, with `id` chosen by the caller.
    #[allow(clippy::too_many_arguments)]
    fn create_admitted(
        &self,
        tenant: &TenantId,
        spec: &ComputerSpec,
        workload: Option<&WorkloadSpec>,
        backend: &Arc<dyn ComputerBackend>,
        id: ComputerId,
        allow_claim: bool,
        pre: Option<Reservation>,
    ) -> Result<Computer, ManagerError> {
        {
            let m = self.lock();
            if m.computers.len() >= self.core.limits.max_total {
                return Err(ManagerError::Limit("too many Computers"));
            }
            let mine = m
                .computers
                .values()
                .filter(|c| c.tenant() == tenant)
                .count();
            if mine >= self.core.limits.max_per_tenant {
                return Err(ManagerError::Limit("too many Computers for this tenant"));
            }
        }
        if let Some(w) = workload {
            w.validate()
                .map_err(|e| ManagerError::Backend(e.to_string()))?;
        }
        if allow_claim {
            if let Some(claimed) = self.try_claim(tenant, spec, workload, &id) {
                return claimed;
            }
        }
        // Held until the create finishes, so concurrent creates cannot each see the same free memory.
        // (Stage 2 takes it earlier, before the journal is written, and passes it in.)
        let _reservation = match (pre, &self.admission) {
            (Some(r), _) => Some(r),
            (None, Some(a)) => Some(
                a.admit()
                    .map_err(|r| ManagerError::Overloaded(Box::new(r)))?,
            ),
            (None, None) => None,
        };
        self.create_cold(tenant, spec, workload, backend, id)
    }

    fn hook(
        &self,
        id: &ComputerId,
        tenant: &TenantId,
    ) -> Result<Option<Box<dyn computer_takeover::AuditHook>>, ManagerError> {
        match &self.audit {
            Some(f) => f
                .open(id, tenant)
                .map(Some)
                .map_err(|e| ManagerError::Computer(ComputerError::Audit(e))),
            None => Ok(None),
        }
    }

    /// Builds a desktop from nothing (the path every Computer took before the pool existed).
    fn create_cold(
        &self,
        tenant: &TenantId,
        spec: &ComputerSpec,
        workload: Option<&WorkloadSpec>,
        backend: &Arc<dyn ComputerBackend>,
        id: ComputerId,
    ) -> Result<Computer, ManagerError> {
        self.reserve_cold()?;
        let made = (|| {
            let id = id.clone();
            // The audit trail's first record is made durable (an fsync) while the desktop starts:
            // neither needs the other, and both must be done before the Computer is started, so
            // the create costs the longer of the two, not their sum. If the audit cannot be
            // opened the desktop that was started meanwhile is destroyed and no Computer exists.
            let (hook, instance) = if self.audit.is_some() {
                std::thread::scope(|sc| {
                    let h = sc.spawn(|| self.hook(&id, tenant));
                    let i = self.build(backend, &id, spec);
                    let h = h.join().unwrap_or_else(|_| {
                        Err(ManagerError::Backend("audit open panicked".into()))
                    });
                    (h, i)
                })
            } else {
                (Ok(None), self.build(backend, &id, spec))
            };
            let hook = match hook {
                Ok(h) => h,
                Err(e) => {
                    if let Ok(mut i) = instance {
                        i.destroy();
                    }
                    return Err(e);
                }
            };
            let instance = instance?;
            let computer = Computer::start(
                id.clone(),
                tenant.clone(),
                instance,
                spec,
                self.core.clock.clone(),
                hook,
            )
            .map_err(ManagerError::Computer)?;
            Ok::<_, ManagerError>((id, computer))
        })();
        match made {
            Ok((id, computer)) => self.finish(Slot::Cold, id, None, tenant, computer, workload),
            Err(e) => {
                self.release(Slot::Cold);
                Err(e)
            }
        }
    }

    fn build(
        &self,
        backend: &Arc<dyn ComputerBackend>,
        id: &ComputerId,
        spec: &ComputerSpec,
    ) -> Result<Box<dyn Instance>, ManagerError> {
        backend.create(id, spec).map_err(|e| match e {
            crate::BackendError::HardeningRefused(r) => ManagerError::HardeningRefused(r),
            e => ManagerError::Backend(e.to_string()),
        })
    }

    /// Takes a slot for a cold create, evicting an idle pool member if that is what it takes.
    fn reserve_cold(&self) -> Result<(), ManagerError> {
        loop {
            let victim = {
                let mut r = self.lock();
                if r.computers.len() >= self.core.limits.max_total {
                    return Err(ManagerError::Limit("too many Computers"));
                }
                if r.computers.len() + r.pool.held() < self.core.limits.max_total {
                    r.pool.cold += 1;
                    return Ok(());
                }
                // Full, but only partly of Computers: an idle member is the cheapest thing to give up.
                let mut v = None;
                for c in &mut r.pool.classes {
                    if let Some(m) = c.ready.pop_back() {
                        v = Some(m);
                        break;
                    }
                }
                match v {
                    Some(m) => {
                        r.pool.dying += 1;
                        r.pool.stats.evicted += 1;
                        m
                    }
                    None => return Err(ManagerError::Limit("too many Computers")),
                }
            };
            let mut victim = victim;
            victim.instance.destroy();
            let mut r = self.lock();
            r.pool.dying = r.pool.dying.saturating_sub(1);
        }
    }

    fn release(&self, slot: Slot) {
        {
            let mut r = self.lock();
            match slot {
                Slot::Claim => r.pool.claiming = r.pool.claiming.saturating_sub(1),
                Slot::Cold => r.pool.cold = r.pool.cold.saturating_sub(1),
            }
        }
        // A slot came free: the pool may be able to refill.
        self.core.wake.notify_all();
    }

    /// Serves the request from the warm pool, if there is a class for it and a member that passes.
    /// `None`: nothing usable, create cold.
    fn try_claim(
        &self,
        tenant: &TenantId,
        spec: &ComputerSpec,
        workload: Option<&WorkloadSpec>,
        id: &ComputerId,
    ) -> Option<Result<Computer, ManagerError>> {
        let key = class_key(spec);
        loop {
            // 1. Pop under the lock: exactly one claimant can own a member.
            let mut member: Member = {
                let mut r = self.lock();
                if r.pool.stop {
                    return None;
                }
                let ci = r.pool.classes.iter().position(|c| c.key == key)?;
                let now = self.core.clock.now_ms();
                r.pool.expire(now);
                match r.pool.classes[ci].ready.pop_front() {
                    Some(m) => {
                        r.pool.claiming += 1;
                        m
                    }
                    None => {
                        r.pool.stats.cold_fallbacks += 1;
                        drop(r);
                        self.core.wake.notify_all();
                        return None;
                    }
                }
            };
            // 2. Verify outside the lock: it talks to the display.
            let verdict = if !member.instance.is_alive() {
                Err("not alive".to_string())
            } else if !member.instance.workloads().is_empty() {
                Err("a workload has run in it".to_string())
            } else {
                member.instance.claim_check().map_err(|e| e.to_string())
            };
            if let Err(why) = verdict {
                tracing::warn!(target: "computer_session::pool", reason = %why, "warm pool: member failed its claim check and is destroyed");
                let mut r = self.lock();
                r.pool.claiming = r.pool.claiming.saturating_sub(1);
                r.pool.stats.poisoned += 1;
                r.pool.dying += 1;
                r.pool.graveyard.push(member);
                drop(r);
                self.core.wake.notify_all();
                continue; // the next member, or cold
            }
            return Some(self.bind(tenant, spec, workload, id.clone(), member));
        }
    }

    /// Turns a verified member into `tenant`'s Computer: a new id, a new audit trail, new tokens.
    fn bind(
        &self,
        tenant: &TenantId,
        spec: &ComputerSpec,
        workload: Option<&WorkloadSpec>,
        id: ComputerId,
        member: Member,
    ) -> Result<Computer, ManagerError> {
        let put_back = |mut member: Member| {
            // Untouched by this claim: safe to offer again, unless the pool is shutting down.
            let mut r = self.lock();
            r.pool.claiming = r.pool.claiming.saturating_sub(1);
            let key = class_key(spec);
            let stopped = r.pool.stop;
            match r.pool.classes.iter_mut().find(|c| c.key == key) {
                Some(c) if !stopped => c.ready.push_front(member),
                _ => {
                    drop(r);
                    member.instance.destroy();
                }
            }
        };
        let hook = match self.hook(&id, tenant) {
            Ok(h) => h,
            Err(e) => {
                put_back(member);
                return Err(e);
            }
        };
        let Member {
            internal, instance, ..
        } = member;
        let started = Computer::start(
            id.clone(),
            tenant.clone(),
            instance,
            spec,
            self.core.clock.clone(),
            hook,
        );
        match started {
            Ok(computer) => {
                self.finish(Slot::Claim, id, Some(internal), tenant, computer, workload)
            }
            Err(e) => {
                self.release(Slot::Claim);
                Err(ManagerError::Computer(e))
            }
        }
    }

    /// Starts the workload, then registers the Computer, converting the reserved slot into a live
    /// Computer in one step under the lock.
    fn finish(
        &self,
        slot: Slot,
        id: ComputerId,
        origin: Option<ComputerId>,
        tenant: &TenantId,
        computer: Computer,
        workload: Option<&WorkloadSpec>,
    ) -> Result<Computer, ManagerError> {
        if let Some(w) = workload {
            if let Err(e) = computer.exec(w) {
                computer.close("workload_failed");
                self.release(slot);
                return Err(ManagerError::Computer(e));
            }
        }
        // Re-check the limits under the lock that inserts, so concurrent creates cannot overshoot.
        let mut m = self.lock();
        match slot {
            Slot::Claim => m.pool.claiming = m.pool.claiming.saturating_sub(1),
            Slot::Cold => m.pool.cold = m.pool.cold.saturating_sub(1),
        }
        let mine = m
            .computers
            .values()
            .filter(|c| c.tenant() == tenant)
            .count();
        if m.computers.len() >= self.core.limits.max_total
            || mine >= self.core.limits.max_per_tenant
        {
            drop(m);
            computer.close("limit_race");
            self.core.wake.notify_all();
            return Err(ManagerError::Limit("too many Computers"));
        }
        if slot == Slot::Claim {
            m.pool.stats.claimed += 1;
        }
        if let Some(o) = origin {
            m.origins.insert(id.clone(), o);
        }
        m.computers.insert(id, computer.clone());
        drop(m);
        if slot == Slot::Claim {
            // A member left the pool: refill.
            self.core.wake.notify_all();
        }
        Ok(computer)
    }

    /// Looks a Computer up for `tenant`. Another tenant's Computer is `NotFound`.
    ///
    /// With stage 2 attached this is also the validity gate before serving: a quarantined session
    /// answers [`ManagerError::Quarantined`] with its reason (not `NotFound`, so a client does not
    /// mistake it for gone and create another), and a live session whose recorded placement no
    /// longer matches the policy is quarantined here and not served.
    pub fn get(&self, tenant: &TenantId, id: &ComputerId) -> Result<Computer, ManagerError> {
        if let Some(st) = &self.stage2 {
            if let Some(rec) = st.record(id.as_str()) {
                if rec.tenant.as_deref() == Some(tenant.as_str()) {
                    if let Some(why) = st.quarantine_reason(id.as_str()) {
                        return Err(ManagerError::Quarantined(why));
                    }
                }
            }
        }
        let found = match self.lock().computers.get(id) {
            Some(c) if c.tenant() == tenant && !c.is_closed() => Some(c.clone()),
            _ => None,
        };
        match found {
            Some(c) => self.serve_gate(c),
            None => Err(ManagerError::NotFound),
        }
    }

    /// Looks a Computer up by id alone, for a capability URL whose token is bound to the tenant
    /// inside the Computer. The caller MUST authenticate a token against the result. The validity
    /// gate of [`get`](Self::get) applies.
    pub fn get_by_capability(&self, id: &ComputerId) -> Result<Computer, ManagerError> {
        if let Some(st) = &self.stage2 {
            if let Some(why) = st.quarantine_reason(id.as_str()) {
                return Err(ManagerError::Quarantined(why));
            }
        }
        let found = match self.lock().computers.get(id) {
            Some(c) if !c.is_closed() => Some(c.clone()),
            _ => None,
        };
        match found {
            Some(c) => self.serve_gate(c),
            None => Err(ManagerError::NotFound),
        }
    }

    /// The placement gate every serve passes. Pending (no record to judge by) is never valid.
    fn serve_gate(&self, c: Computer) -> Result<Computer, ManagerError> {
        let Some(st) = &self.stage2 else {
            return Ok(c);
        };
        match st.placement_gate(c.id().as_str()) {
            crate::gates::NextStep::Proceed => Ok(c),
            crate::gates::NextStep::Wait(g) => Err(ManagerError::Backend(format!(
                "validity gate pending ({g:?}): not served"
            ))),
            crate::gates::NextStep::Quarantine { .. } => {
                let why = st
                    .mismatch(c.id().as_str())
                    .map_or("placement", Mismatch::as_str);
                let reason = format!("placement:{why}");
                self.quarantine_computer(&c, &reason);
                Err(ManagerError::Quarantined(reason))
            }
        }
    }

    /// Quarantine: the reason is journaled first, then the session is stopped. It is never
    /// recreated: a quarantined id stays quarantined until the reaper proves it dead.
    fn quarantine_computer(&self, c: &Computer, reason: &str) {
        if let Some(st) = &self.stage2 {
            if let Err(e) = st.quarantine(c.id().as_str(), reason) {
                tracing::error!(target: "computer_session::stage2", computer = %c.id(), error = %e, "quarantine could not be journaled; stopping the session anyway");
            }
        }
        c.close(&format!("quarantined: {reason}"));
        if let Some(st) = &self.stage2 {
            st.retain_quarantined(c.id().as_str());
        }
        self.core.wake.notify_all();
    }

    /// Closes `c` with the journal written around it: `Closing` before, `Closed` after.
    fn close_journaled(&self, c: &Computer, reason: &str) {
        close_with(self.stage2.as_deref(), c, reason);
    }

    /// Every live Computer of `tenant`.
    pub fn list(&self, tenant: &TenantId) -> Vec<Computer> {
        self.lock()
            .computers
            .values()
            .filter(|c| c.tenant() == tenant && !c.is_closed())
            .cloned()
            .collect()
    }

    /// Closes and forgets a Computer of `tenant`.
    pub fn destroy(
        &self,
        tenant: &TenantId,
        id: &ComputerId,
        reason: &str,
    ) -> Result<(), ManagerError> {
        let c = {
            let mut m = self.lock();
            match m.computers.get(id) {
                Some(c) if c.tenant() == tenant => {
                    m.origins.remove(id);
                    m.computers.remove(id)
                }
                _ => None,
            }
        };
        match c {
            Some(c) => {
                self.close_journaled(&c, reason);
                self.core.wake.notify_all();
                Ok(())
            }
            None => Err(ManagerError::NotFound),
        }
    }

    /// Applies timeouts to every Computer and forgets the closed ones. Returns how many are live.
    /// Also runs the pool's pending work when the pool is driven by hand.
    ///
    /// With stage 2 attached each tick also: re-checks every live session's placement against the
    /// policy (a mismatch is a quarantine, not a retry), flushes `last_used`, journals sessions
    /// that closed themselves, runs one bounded lease-reaper pass over sessions the registry does
    /// not hold, and enforces the retention bounds.
    pub fn tick(&self) -> usize {
        let all: Vec<Computer> = self.lock().computers.values().cloned().collect();
        for c in &all {
            if let Some(st) = &self.stage2 {
                if !c.is_closed() {
                    if let Some(m) = st.mismatch(c.id().as_str()) {
                        self.quarantine_computer(c, &format!("placement:{}", m.as_str()));
                        continue;
                    }
                }
            }
            c.tick();
            if let Some(st) = &self.stage2 {
                if !c.is_closed() {
                    if let Some(ms) = c.last_activity_ms() {
                        let ago = self.core.clock.now_ms().saturating_sub(ms) as f64 / 1000.0;
                        st.touch(c.id().as_str(), st.now_s() - ago);
                    }
                }
            }
        }
        let n = self.sweep();
        if self.stage2.is_some() {
            self.reap();
            self.enforce_bounds();
        }
        if self
            .worker
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_none()
        {
            let manual = self.lock().pool.configured();
            if manual {
                self.core.pool_quiesce();
            }
        }
        n
    }

    fn sweep(&self) -> usize {
        let (gone, n, shrank) = {
            let mut m = self.lock();
            let before = m.computers.len();
            let ids: Vec<ComputerId> = m
                .computers
                .iter()
                .filter(|(_, c)| c.is_closed())
                .map(|(k, _)| k.clone())
                .collect();
            let gone: Vec<Computer> = ids.iter().filter_map(|k| m.computers.remove(k)).collect();
            let Registry {
                computers, origins, ..
            } = &mut *m;
            origins.retain(|k, _| computers.contains_key(k));
            let n = m.computers.len();
            (gone, n, n < before)
        };
        // A Computer that closed itself has already acted; its Closed is journaled here, after.
        if let Some(st) = &self.stage2 {
            for c in &gone {
                let reason = c.status().closed.unwrap_or_else(|| "closed".to_string());
                st.closed(c.id().as_str(), &reason);
                if reason == "idle" || reason == "max_lifetime" {
                    st.receipt_closed_by_lease(c.id().as_str(), &reason);
                }
            }
        }
        if shrank {
            self.core.wake.notify_all();
        }
        n
    }

    /// Number of live Computers.
    pub fn live(&self) -> usize {
        self.lock().computers.len()
    }

    /// Per-tenant live counts (for metrics).
    pub fn per_tenant(&self) -> HashMap<TenantId, usize> {
        let mut out = HashMap::new();
        for c in self.lock().computers.values() {
            *out.entry(c.tenant().clone()).or_insert(0) += 1;
        }
        out
    }

    /// Closes everything (shutdown): every Computer, and every warm-pool member. The pool does not
    /// refill afterwards.
    pub fn close_all(&self, reason: &str) {
        // Stop the exit watcher first: nothing should react to the exits teardown causes.
        locked(&self.crashwatch).take();
        let all: Vec<Computer> = {
            let mut m = self.lock();
            m.origins.clear();
            m.computers.drain().map(|(_, c)| c).collect()
        };
        for c in all {
            self.close_journaled(&c, reason);
        }
        self.core.pool_shutdown();
        if let Some(h) = self.worker.lock().unwrap_or_else(|p| p.into_inner()).take() {
            let _ = h.join();
        }
    }
}

/// Closes `c` with the journal written around it when there is one.
fn close_with(st: Option<&Stage2>, c: &Computer, reason: &str) {
    match st {
        Some(st) => {
            let id = c.id().as_str();
            if let Err(e) = st.closing(id, reason) {
                // The close is not skipped because the journal is unwritable: a session nobody
                // can account for is worse than one whose Closing line is missing.
                tracing::error!(target: "computer_session::stage2", computer = id, error = %e, "Closing could not be journaled; closing anyway");
            }
            c.close(reason);
            st.closed(id, reason);
        }
        None => c.close(reason),
    }
}

/// Matches an observed process exit against the registered sessions. The exit of a session's
/// primary process (the first pid it was registered with) closes the session; any other of its
/// pids is journaled as an event only. Returns whether the pid belonged to a session.
fn handle_exit(core: &Core, st: &Stage2, ev: ExitEvent) -> bool {
    let Some((id, primary)) = st.session_of_pid(ev.tgid) else {
        return false;
    };
    st.event(serde_json::json!({
        "event": "process_exit", "computer": id, "tgid": ev.tgid,
        "what": ev.describe(), "primary": primary,
    }));
    if !primary {
        return true;
    }
    let c = {
        let m = core.lock();
        m.computers
            .iter()
            .find(|(k, _)| k.as_str() == id)
            .map(|(_, c)| c.clone())
    };
    if let Some(c) = c {
        close_with(Some(st), &c, &format!("process_exit: {}", ev.describe()));
    }
    true
}

impl ComputerManager {
    /// Attaches the stage-2 lifecycle (see [`stage2`](crate::stage2)): admission by placement
    /// policy, the pool router, subuid ranges, the crash-safe journal, the validity gate with
    /// quarantine, the lease reaper and bounded retention. Opening the journal **adopts** what the
    /// previous process left (see [`startup_report`](Self::startup_report)):
    ///
    /// * `Running`, and the backend still has the desktop ([`ComputerBackend::adopt`]): re-registered
    ///   under the same id and tenant if its placement still passes the gate and its lease has not
    ///   run out. Tokens are not persisted, so none carry over.
    /// * `Running`, and the backend cannot adopt it: `Unverified` (not `Down`: nothing proved it dead).
    /// * `Starting` or `Closing` (a create or teardown was cut off): `Quarantined`, never retried.
    /// * `Running` whose lease ran out, or whose record is incomplete or contested: `Unverified` or
    ///   `Quarantined` as named in its reason, never adopted.
    /// * A record file that cannot be read (**torn**): moved aside to `<id>.json.torn`, an event
    ///   written, never adopted or guessed at.
    ///
    /// Id ranges of every unsettled record are held again so none is reused while its files may
    /// exist. Call before [`with_crashwatch_netlink`](Self::with_crashwatch_netlink).
    pub fn with_stage2(mut self, cfg: Stage2Config) -> Result<Self, ManagerError> {
        let st = Stage2::open(cfg, self.core.clock.clone())
            .map_err(|e| ManagerError::Journal(e.to_string()))?;
        self.stage2 = Some(st.clone());
        self.adopt_all(&st);
        Ok(self)
    }

    /// What startup did with the journal. `None` without stage 2.
    pub fn startup_report(&self) -> Option<StartupReport> {
        self.stage2.as_ref().map(|s| locked(&s.startup).clone())
    }

    /// Replaces the admission/validity policy (a segment withdrawn, a dial key revoked). Live
    /// sessions are re-checked on the next tick or serve and quarantined if they no longer match.
    ///
    /// A policy that fails [`AdmitPolicy::validate`] is refused and the old one stays in force.
    pub fn set_policy(&self, p: AdmitPolicy) -> Result<(), ManagerError> {
        p.validate()
            .map_err(|e| ManagerError::Backend(format!("stage2 policy: {e}")))?;
        if let Some(st) = &self.stage2 {
            st.set_policy(p);
        }
        Ok(())
    }

    /// The journal's recorded state of a session.
    pub fn record_state(&self, id: &ComputerId) -> Option<RecordState> {
        self.stage2
            .as_ref()
            .and_then(|s| s.record(id.as_str()))
            .map(|r| r.state)
    }

    /// The full journal record of a session.
    pub fn record(&self, id: &ComputerId) -> Option<crate::journal::ComputerRecord> {
        self.stage2.as_ref().and_then(|s| s.record(id.as_str()))
    }

    /// Simulates a crash for tests: the manager is leaked without running its shutdown path (so
    /// records stay as a killed process would leave them) and the journal lock, which the kernel
    /// would have released with the process, is given back.
    #[doc(hidden)]
    pub fn abandon(self) {
        if let Some(st) = &self.stage2 {
            st.release_lock();
        }
        std::mem::forget(self);
    }

    /// Journal write failures since start (a non-zero count means the journal is not trustworthy).
    pub fn journal_errors(&self) -> u64 {
        self.stage2.as_ref().map_or(0, |s| s.journal_errors())
    }

    /// One bounded lease-reaper pass; see [`stage2`](crate::stage2). Receipts are also written to
    /// the event log, one line each.
    pub fn reap(&self) -> Vec<Receipt> {
        let Some(st) = &self.stage2 else {
            return vec![];
        };
        let live: std::collections::BTreeSet<String> = self
            .lock()
            .computers
            .keys()
            .map(|k| k.as_str().to_string())
            .collect();
        let backend_of = |pool: Option<&str>| match (pool, &st.cfg.router) {
            (Some(p), Some(r)) => r.backend(p),
            (None, _) => Some(self.core.backend.clone()),
            (Some(_), None) => None,
        };
        st.reap(&|id| live.contains(id), &backend_of)
    }

    /// Applies the retention bounds now; see [`stage2`](crate::stage2) for the order.
    pub fn enforce_bounds(&self) -> BoundsReport {
        self.stage2
            .as_ref()
            .map(|s| s.enforce_bounds())
            .unwrap_or_default()
    }

    /// Which exit mechanism is in force. `TickPoll` says why the connector is not in use.
    pub fn crashwatch_mode(&self) -> CrashWatchMode {
        locked(&self.crash_mode).clone()
    }

    /// Feeds one observed process exit to the manager (what the crash watch thread does). Returns
    /// whether the pid belonged to a session.
    pub fn on_process_exit(&self, ev: ExitEvent) -> bool {
        match &self.stage2 {
            Some(st) => handle_exit(&self.core, st, ev),
            None => false,
        }
    }

    /// Watches process exits through the kernel's process-events connector. If the connector is
    /// not available (`CAP_NET_ADMIN` is needed) the mode becomes `TickPoll` with the reason, an
    /// event is journaled, and `Computer::tick`'s `is_alive` poll is what notices a dead desktop.
    /// Requires stage 2 (the pids to match are registered there).
    pub fn with_crashwatch_netlink(self) -> Self {
        match crate::crashwatch::open_netlink() {
            Ok(src) => self.with_crashwatch_mode(src, CrashWatchMode::Netlink),
            Err(why) => self.crashwatch_fallback(why),
        }
    }

    /// Watches exits from an injected source (a pidfd reaper, a runtime's event stream, a test).
    pub fn with_crashwatch_source<S: ExitSource>(self, source: S) -> Self {
        self.with_crashwatch_mode(source, CrashWatchMode::Injected)
    }

    fn crashwatch_fallback(self, why: String) -> Self {
        if let Some(st) = &self.stage2 {
            st.event(serde_json::json!({"event": "crashwatch", "mode": "tick_poll", "why": why}));
        }
        tracing::warn!(target: "computer_session::crashwatch", why = %why, "process-exit events unavailable; Computer::tick polls liveness instead");
        *locked(&self.crash_mode) = CrashWatchMode::TickPoll { why };
        self
    }

    fn with_crashwatch_mode<S: ExitSource>(self, source: S, mode: CrashWatchMode) -> Self {
        let Some(st) = self.stage2.clone() else {
            return self.crashwatch_fallback("stage 2 is not configured".to_string());
        };
        let core = self.core.clone();
        let st2 = st.clone();
        match CrashWatch::spawn(source, move |ev| {
            handle_exit(&core, &st2, ev);
        }) {
            Ok(w) => {
                st.event(serde_json::json!({"event": "crashwatch", "mode": mode.as_str()}));
                *locked(&self.crash_mode) = mode;
                *locked(&self.crashwatch) = Some(w);
                self
            }
            Err(e) => self.crashwatch_fallback(format!("watch thread: {e}")),
        }
    }

    /// Startup adoption; see [`with_stage2`](Self::with_stage2).
    fn adopt_all(&self, st: &Arc<Stage2>) {
        let now = st.now_s();
        let mut rep = locked(&st.startup).clone();
        for rec in st.records() {
            let id = rec.id.clone();
            if rec.state == RecordState::Closed {
                continue;
            }
            // Every unsettled session keeps holding its range until it is reaped.
            let range_ok = match (&st.cfg.idranges, rec.idrange) {
                (Some(r), Some(rg)) => r.adopt(&id, rg.base),
                _ => true,
            };
            let quarantine = |why: String, rep: &mut StartupReport| {
                let _ = st.settle(&id, RecordState::Quarantined, why.clone());
                rep.quarantined.push((id.clone(), why));
            };
            match rec.state {
                RecordState::Closed
                | RecordState::Down
                | RecordState::Unverified
                | RecordState::Quarantined => {}
                RecordState::Starting | RecordState::Closing => {
                    quarantine(
                        format!("restart: interrupted while {}", rec.state.as_str()),
                        &mut rep,
                    );
                }
                RecordState::Running => {
                    if !range_ok {
                        quarantine(
                            "restart: id range contested or outside the pool".into(),
                            &mut rep,
                        );
                        continue;
                    }
                    let tenant = rec.tenant.as_deref().and_then(|t| TenantId::new(t).ok());
                    let (Some(tenant), Some(sp), Ok(cid)) =
                        (tenant, rec.spec, ComputerId::parse(&id))
                    else {
                        quarantine("restart: record incomplete".into(), &mut rep);
                        continue;
                    };
                    if let Some(why) = rec.lease.expired(rec.created, rec.last_used, now) {
                        let _ = st.settle(
                            &id,
                            RecordState::Unverified,
                            format!("restart: lease ran out while unverified ({})", why.as_str()),
                        );
                        rep.unverified.push(id.clone());
                        continue;
                    }
                    let backend = match (&rec.pool, &st.cfg.router) {
                        (Some(p), Some(r)) => r.backend(p),
                        (None, _) => Some(self.core.backend.clone()),
                        (Some(_), None) => None,
                    };
                    let Some(backend) = backend else {
                        quarantine(
                            format!("restart: pool {:?} is not configured", rec.pool),
                            &mut rep,
                        );
                        continue;
                    };
                    let remaining = rec.lease.ttl_s.map_or(sp.max_lifetime_s as f64, |t| {
                        (t - (now - rec.created)).max(1.0)
                    });
                    let spec = ComputerSpec {
                        width: sp.width,
                        height: sp.height,
                        max_lifetime: Duration::from_secs_f64(remaining),
                        idle_timeout: Duration::from_secs(sp.idle_timeout_s.max(1)),
                        ..ComputerSpec::default()
                    };
                    match backend.adopt(&cid, &spec) {
                        Ok(Some(mut inst)) => {
                            if let Err(m) = st.policy().recheck(&rec.placement) {
                                inst.destroy();
                                quarantine(format!("placement:{}", m.as_str()), &mut rep);
                                continue;
                            }
                            let hook = match self.hook(&cid, &tenant) {
                                Ok(h) => h,
                                Err(e) => {
                                    inst.destroy();
                                    quarantine(
                                        format!("restart: audit unavailable: {e}"),
                                        &mut rep,
                                    );
                                    continue;
                                }
                            };
                            match Computer::start(
                                cid.clone(),
                                tenant,
                                inst,
                                &spec,
                                self.core.clock.clone(),
                                hook,
                            ) {
                                Ok(c) => {
                                    let (primary, pids) = c.pids();
                                    self.lock().computers.insert(cid, c);
                                    let _ = st.adopted(&id, primary, pids);
                                    rep.adopted.push(id.clone());
                                }
                                Err(e) => {
                                    quarantine(
                                        format!("restart: could not start Computer: {e}"),
                                        &mut rep,
                                    );
                                }
                            }
                        }
                        Ok(None) => {
                            let _ = st.settle(
                                &id,
                                RecordState::Unverified,
                                "restart: backend cannot adopt it and cannot prove it dead"
                                    .to_string(),
                            );
                            rep.unverified.push(id.clone());
                        }
                        Err(e) => quarantine(format!("restart: adopt failed: {e}"), &mut rep),
                    }
                }
            }
        }
        *locked(&st.startup) = rep;
    }
}

impl Drop for ComputerManager {
    fn drop(&mut self) {
        self.close_all("manager_dropped");
    }
}
