//! The warm pool: desktops created and started before anyone asks for one, handed over in
//! microseconds instead of being built while the caller waits.
//!
//! # What is pooled, and what never is
//!
//! A pool member is a **complete, running, unclaimed desktop** created by the backend from an
//! operator-chosen spec class. It has no tenant, no Computer id, no capability token, no audit
//! trail and no workload. All of those come into existence at **claim time**, in the claimant's
//! own request:
//!
//! 1. the member is popped from its class under the registry lock, so exactly one claimant owns
//!    it (a second claimant sees an empty queue and falls back to a cold create);
//! 2. it must be younger than `max_idle` (an older one goes to the graveyard, never to a tenant);
//! 3. the backend's [`Instance::claim_check`] verifies it is alive and untouched (no client window,
//!    no clipboard owner, no workload); a member that fails is destroyed, not repaired;
//! 4. a **new** random Computer id is generated (the member's own name stays an internal handle
//!    that no tenant-facing API returns), the audit trail is opened for *that* id and the
//!    claimant's tenant, and [`Computer::start`](crate::Computer) builds the arbiter, the token
//!    store and the input connection fresh around the instance.
//!
//! Nothing a tenant sends reaches a member before it is claimed: the class spec is the operator's,
//! cloned at configuration time; the request's own timers (`max_lifetime`, idle and takeover
//! timeouts) apply to the claimed Computer and start at claim time.
//!
//! # Accounting
//!
//! Members count against [`ManagerLimits::max_total`]: live Computers + members + members being
//! created + members being claimed + members being destroyed + cold creates in flight never
//! exceed it, all decided under one lock. When the limit is reached by that sum and some member is
//! idle, a cold create evicts one rather than failing.
//!
//! # Lifetime
//!
//! A background worker refills each class to its target (one create at a time, so it does not
//! compete with the foreground for CPU), expires members idle longer than `max_idle` and destroys
//! the dead. With `background: false` the owner calls
//! [`ComputerManager::pool_maintain`](crate::ComputerManager::pool_maintain) instead (tests do;
//! the gateway's tick may). Dropping the manager or `close_all` stops the worker and destroys
//! every member; after a crash the backend's own state-file recovery reaps them like any other
//! Computer.

use crate::backend::{ComputerSpec, Instance};
use crate::ids::ComputerId;
use crate::manager::{Core, ManagerError, ManagerLimits};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Longest a member may be configured to idle.
pub const MAX_IDLE_CEILING: Duration = Duration::from_secs(24 * 3600);

/// One spec class to keep warm.
#[derive(Clone, Debug)]
pub struct PoolClass {
    /// What the backend creates. A request is served from this class only if its backend-visible
    /// parts (size, hardening, accessibility bus) are identical; its timers are not part of it.
    pub spec: ComputerSpec,
    /// Members to keep ready.
    pub size: usize,
}

/// Warm-pool configuration.
#[derive(Clone, Debug)]
pub struct PoolConfig {
    /// The classes to keep warm.
    pub classes: Vec<PoolClass>,
    /// A member idle this long (by the manager's clock) is destroyed instead of handed out.
    pub max_idle: Duration,
    /// Run the refill/expiry worker thread. `false`: the owner drives
    /// [`ComputerManager::pool_maintain`](crate::ComputerManager::pool_maintain).
    pub background: bool,
}

impl PoolConfig {
    /// An empty pool configuration with the given idle limit and a background worker.
    pub fn new(max_idle: Duration) -> Self {
        Self {
            classes: Vec::new(),
            max_idle,
            background: true,
        }
    }

    /// Adds a class.
    #[must_use]
    pub fn class(mut self, spec: ComputerSpec, size: usize) -> Self {
        self.classes.push(PoolClass { spec, size });
        self
    }

    /// Drive maintenance by hand instead of by a background thread.
    #[must_use]
    pub fn manual(mut self) -> Self {
        self.background = false;
        self
    }
}

/// Which warm-pool class a spec belongs to: everything the backend bakes into a desktop, and
/// nothing it applies later. Derived from the spec's own `Debug` text with the per-claim timers
/// reset, so a field added to `ComputerSpec` or `Hardening` joins the key automatically instead of
/// being silently ignored.
pub fn class_key(spec: &ComputerSpec) -> String {
    let d = ComputerSpec::default();
    let mut s = spec.clone();
    s.max_lifetime = d.max_lifetime;
    s.idle_timeout = d.idle_timeout;
    s.takeover_idle_timeout = d.takeover_idle_timeout;
    s.max_takeover = d.max_takeover;
    format!("{s:?}")
}

/// A snapshot of the pool for metrics and tests.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PoolStats {
    /// Members ready to be claimed.
    pub ready: usize,
    /// Members being created.
    pub creating: usize,
    /// Members popped by a claimant and not yet a Computer.
    pub claiming: usize,
    /// Members waiting to be destroyed, or being destroyed.
    pub dying: usize,
    /// Requests served from the pool.
    pub claimed: u64,
    /// Requests that matched a class but found no usable member and created cold.
    pub cold_fallbacks: u64,
    /// Members destroyed for idling past `max_idle`.
    pub expired: u64,
    /// Members destroyed because the claim check failed (dead, touched, ran a workload).
    pub poisoned: u64,
    /// Idle members evicted to make room for a cold create at the limit.
    pub evicted: u64,
    /// Member creations that failed.
    pub refill_failures: u64,
    /// Why the latest member creation failed.
    pub last_error: Option<String>,
}

/// An unclaimed desktop.
pub(crate) struct Member {
    /// The backend's name for it. Never returned by a tenant-facing API.
    pub internal: ComputerId,
    pub instance: Box<dyn Instance>,
    /// Clock time at which it became ready.
    pub ready_ms: u64,
}

pub(crate) struct ClassBook {
    pub key: String,
    pub spec: ComputerSpec,
    pub target: usize,
    pub ready: VecDeque<Member>,
    pub creating: usize,
    pub retry_after: Option<Instant>,
}

#[derive(Default)]
pub(crate) struct PoolBook {
    pub max_idle_ms: u64,
    pub classes: Vec<ClassBook>,
    pub creating: usize,
    pub claiming: usize,
    pub cold: usize,
    pub dying: usize,
    pub graveyard: Vec<Member>,
    pub stop: bool,
    pub stats: PoolStats,
}

impl PoolBook {
    pub fn configured(&self) -> bool {
        !self.classes.is_empty()
    }

    pub fn ready_total(&self) -> usize {
        self.classes.iter().map(|c| c.ready.len()).sum()
    }

    /// Everything that occupies a slot besides live Computers.
    pub fn held(&self) -> usize {
        self.ready_total() + self.creating + self.claiming + self.cold + self.dying
    }

    pub fn snapshot(&self) -> PoolStats {
        PoolStats {
            ready: self.ready_total(),
            creating: self.creating,
            claiming: self.claiming,
            dying: self.dying,
            ..self.stats.clone()
        }
    }

    /// Moves every member idle for `max_idle` or longer to the graveyard.
    pub fn expire(&mut self, now_ms: u64) {
        let max = self.max_idle_ms;
        for ci in 0..self.classes.len() {
            while self.classes[ci]
                .ready
                .front()
                .is_some_and(|m| now_ms.saturating_sub(m.ready_ms) >= max)
            {
                if let Some(m) = self.classes[ci].ready.pop_front() {
                    self.stats.expired += 1;
                    self.dying += 1;
                    self.graveyard.push(m);
                }
            }
        }
    }
}

/// Validates a configuration against the backend and the limits.
pub(crate) fn validate(
    cfg: &PoolConfig,
    supports: bool,
    limits: &ManagerLimits,
) -> Result<(), ManagerError> {
    let bad = |m: &str| Err(ManagerError::Backend(format!("warm pool: {m}")));
    if !supports {
        return bad("this backend does not support pooling");
    }
    if cfg.classes.is_empty() {
        return bad("no classes");
    }
    if cfg.max_idle.is_zero() || cfg.max_idle > MAX_IDLE_CEILING {
        return bad("max_idle must be between 1 ms and 24 h");
    }
    let mut total = 0usize;
    let mut keys = Vec::new();
    for c in &cfg.classes {
        c.spec
            .validate()
            .map_err(|e| ManagerError::Backend(format!("warm pool: {e}")))?;
        if c.size == 0 {
            return bad("a class has size 0");
        }
        total = total.saturating_add(c.size);
        let k = class_key(&c.spec);
        if keys.contains(&k) {
            return bad("two classes are the same");
        }
        keys.push(k);
    }
    if total > limits.max_total {
        return bad("the classes together are larger than max_total");
    }
    Ok(())
}

/// What one pass of the worker did.
pub(crate) enum Pass {
    /// Shut down.
    Stop,
    /// Did something; look again at once.
    Worked,
    /// Nothing to do for at most this long.
    Idle(Duration),
}

const IDLE_TICK: Duration = Duration::from_millis(250);
const RETRY_AFTER_FAILURE: Duration = Duration::from_secs(1);

impl Core {
    /// One unit of pool work: destroy the dead, expire the old, and create one missing member.
    pub(crate) fn pool_pass(&self) -> Pass {
        enum Job {
            None,
            Create {
                class: usize,
                spec: Box<ComputerSpec>,
            },
        }
        let (dead, job, stop, wait) = {
            let mut r = self.lock();
            let now = self.clock.now_ms();
            r.pool.expire(now);
            let dead = std::mem::take(&mut r.pool.graveyard);
            if r.pool.stop {
                (dead, Job::None, true, IDLE_TICK)
            } else {
                let live = r.computers.len();
                let mut job = Job::None;
                let mut wait = IDLE_TICK;
                if live + r.pool.held() < self.limits.max_total {
                    let at = Instant::now();
                    for ci in 0..r.pool.classes.len() {
                        let c = &r.pool.classes[ci];
                        if c.ready.len() + c.creating >= c.target {
                            continue;
                        }
                        if let Some(t) = c.retry_after {
                            if at < t {
                                wait = wait.min(t - at);
                                continue;
                            }
                        }
                        let spec = Box::new(c.spec.clone());
                        r.pool.classes[ci].creating += 1;
                        r.pool.creating += 1;
                        job = Job::Create { class: ci, spec };
                        break;
                    }
                }
                (dead, job, false, wait)
            }
        };
        let mut worked = !dead.is_empty();
        let n_dead = dead.len();
        for mut m in dead {
            m.instance.destroy();
        }
        if n_dead > 0 {
            let mut r = self.lock();
            r.pool.dying = r.pool.dying.saturating_sub(n_dead);
        }
        if stop {
            return Pass::Stop;
        }
        if let Job::Create { class, spec } = job {
            worked = true;
            self.create_member(class, &spec);
        }
        if worked {
            Pass::Worked
        } else {
            Pass::Idle(wait)
        }
    }

    fn create_member(&self, class: usize, spec: &ComputerSpec) {
        let made = ComputerId::random()
            .map_err(|e| e.to_string())
            .and_then(|id| {
                self.backend
                    .create_pooled(&id, spec)
                    .map(|i| (id, i))
                    .map_err(|e| e.to_string())
            });
        let mut doomed: Option<Member> = None;
        {
            let mut r = self.lock();
            let ready_ms = self.clock.now_ms();
            r.pool.creating = r.pool.creating.saturating_sub(1);
            if let Some(c) = r.pool.classes.get_mut(class) {
                c.creating = c.creating.saturating_sub(1);
            }
            match made {
                Ok((internal, instance)) => {
                    let m = Member {
                        internal,
                        instance,
                        ready_ms,
                    };
                    if r.pool.stop {
                        r.pool.dying += 1;
                        doomed = Some(m);
                    } else if let Some(c) = r.pool.classes.get_mut(class) {
                        c.retry_after = None;
                        c.ready.push_back(m);
                    }
                }
                Err(e) => {
                    r.pool.stats.refill_failures += 1;
                    r.pool.stats.last_error = Some(e.clone());
                    if let Some(c) = r.pool.classes.get_mut(class) {
                        c.retry_after = Some(Instant::now() + RETRY_AFTER_FAILURE);
                    }
                    tracing::warn!(target: "computer_session::pool", error = %e, "warm pool: creating a member failed");
                }
            }
        }
        if let Some(mut m) = doomed {
            m.instance.destroy();
            let mut r = self.lock();
            r.pool.dying = r.pool.dying.saturating_sub(1);
        }
    }

    /// Runs passes until there is nothing left to do right now.
    pub(crate) fn pool_quiesce(&self) {
        while matches!(self.pool_pass(), Pass::Worked) {}
    }

    /// The worker thread body.
    pub(crate) fn pool_worker(self: &std::sync::Arc<Self>) {
        loop {
            match self.pool_pass() {
                Pass::Stop => return,
                Pass::Worked => {}
                Pass::Idle(d) => {
                    let r = self.lock();
                    if r.pool.stop {
                        return;
                    }
                    let _ = self
                        .wake
                        .wait_timeout(r, d)
                        .unwrap_or_else(|p| p.into_inner());
                }
            }
        }
    }

    /// Stops the pool for good and destroys every member, ready or dying.
    pub(crate) fn pool_shutdown(&self) {
        let doomed: Vec<Member> = {
            let mut r = self.lock();
            r.pool.stop = true;
            let mut all = std::mem::take(&mut r.pool.graveyard);
            for c in &mut r.pool.classes {
                all.extend(c.ready.drain(..));
            }
            r.pool.dying += all.len();
            all
        };
        self.wake.notify_all();
        let n = doomed.len();
        for mut m in doomed {
            m.instance.destroy();
        }
        let mut r = self.lock();
        r.pool.dying = r.pool.dying.saturating_sub(n);
    }
}
