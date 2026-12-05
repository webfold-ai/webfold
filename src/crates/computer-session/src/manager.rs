//! The registry of Computers. Every lookup takes the tenant, and a Computer owned by another tenant
//! is indistinguishable from one that does not exist: the tenant boundary is enforced here, at the
//! resolver, not by the URL.

use crate::admission::{Admission, AdmissionConfig, HostMemProbe};
use crate::audit_factory::AuditFactory;
use crate::backend::{ComputerBackend, ComputerSpec, Instance, WorkloadSpec};
use crate::clock::{Clock, SystemClock};
use crate::computer::{Computer, ComputerError};
use crate::ids::{ComputerId, TenantId};
use crate::pool::{class_key, ClassBook, Member, PoolBook, PoolConfig, PoolStats};
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;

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
        spec.validate()
            .map_err(|e| ManagerError::Backend(e.to_string()))?;
        self.sweep();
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
        if let Some(claimed) = self.try_claim(tenant, spec, workload) {
            return claimed;
        }
        // Held until the create finishes, so concurrent creates cannot each see the same free memory.
        let _reservation = match &self.admission {
            Some(a) => Some(
                a.admit()
                    .map_err(|r| ManagerError::Overloaded(Box::new(r)))?,
            ),
            None => None,
        };
        self.create_cold(tenant, spec, workload)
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
    ) -> Result<Computer, ManagerError> {
        self.reserve_cold()?;
        let made = (|| {
            let id = ComputerId::random().map_err(|e| ManagerError::Backend(e.to_string()))?;
            // The audit trail's first record is made durable (an fsync) while the desktop starts:
            // neither needs the other, and both must be done before the Computer is started, so
            // the create costs the longer of the two, not their sum. If the audit cannot be
            // opened the desktop that was started meanwhile is destroyed and no Computer exists.
            let (hook, instance) = if self.audit.is_some() {
                std::thread::scope(|sc| {
                    let h = sc.spawn(|| self.hook(&id, tenant));
                    let i = self.build(&id, spec);
                    let h = h.join().unwrap_or_else(|_| {
                        Err(ManagerError::Backend("audit open panicked".into()))
                    });
                    (h, i)
                })
            } else {
                (Ok(None), self.build(&id, spec))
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
        id: &ComputerId,
        spec: &ComputerSpec,
    ) -> Result<Box<dyn Instance>, ManagerError> {
        self.core.backend.create(id, spec).map_err(|e| match e {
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
            return Some(self.bind(tenant, spec, workload, member));
        }
    }

    /// Turns a verified member into `tenant`'s Computer: a new id, a new audit trail, new tokens.
    fn bind(
        &self,
        tenant: &TenantId,
        spec: &ComputerSpec,
        workload: Option<&WorkloadSpec>,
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
        let id = match ComputerId::random() {
            Ok(id) => id,
            Err(e) => {
                put_back(member);
                return Err(ManagerError::Backend(e.to_string()));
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
    pub fn get(&self, tenant: &TenantId, id: &ComputerId) -> Result<Computer, ManagerError> {
        match self.lock().computers.get(id) {
            Some(c) if c.tenant() == tenant && !c.is_closed() => Ok(c.clone()),
            _ => Err(ManagerError::NotFound),
        }
    }

    /// Looks a Computer up by id alone, for a capability URL whose token is bound to the tenant
    /// inside the Computer. The caller MUST authenticate a token against the result.
    pub fn get_by_capability(&self, id: &ComputerId) -> Result<Computer, ManagerError> {
        match self.lock().computers.get(id) {
            Some(c) if !c.is_closed() => Ok(c.clone()),
            _ => Err(ManagerError::NotFound),
        }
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
                c.close(reason);
                self.core.wake.notify_all();
                Ok(())
            }
            None => Err(ManagerError::NotFound),
        }
    }

    /// Applies timeouts to every Computer and forgets the closed ones. Returns how many are live.
    /// Also runs the pool's pending work when the pool is driven by hand.
    pub fn tick(&self) -> usize {
        let all: Vec<Computer> = self.lock().computers.values().cloned().collect();
        for c in &all {
            c.tick();
        }
        let n = self.sweep();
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
        let mut m = self.lock();
        let before = m.computers.len();
        m.computers.retain(|_, c| !c.is_closed());
        let Registry {
            computers, origins, ..
        } = &mut *m;
        origins.retain(|k, _| computers.contains_key(k));
        let n = m.computers.len();
        drop(m);
        if n < before {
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
        let all: Vec<Computer> = {
            let mut m = self.lock();
            m.origins.clear();
            m.computers.drain().map(|(_, c)| c).collect()
        };
        for c in all {
            c.close(reason);
        }
        self.core.pool_shutdown();
        if let Some(h) = self.worker.lock().unwrap_or_else(|p| p.into_inner()).take() {
            let _ = h.join();
        }
    }
}

impl Drop for ComputerManager {
    fn drop(&mut self) {
        self.close_all("manager_dropped");
    }
}
