//! Changing the settings of a running Computer.
//!
//! [`Computer::apply_settings`] is the one door: the scope, the monotone-hardening rule and the
//! ranges are decided by [`crate::settings::plan`], this file puts the result into effect in the
//! right order and records it. A child module of `computer` so that it shares the one lock and the
//! private `Core`.
//!
//! The order, and why:
//!
//! 1. Under the Computer's lock: the token must be live, the patch is planned (a refusal is
//!    recorded in the audit, rate-limited like any other refusal), and the cgroup limits are
//!    changed (a few small file writes). A patch that changes nothing ends here.
//! 2. **Without** the lock: the screen is changed. It is a round trip to the X server; if that
//!    server is wedged this call blocks, but input, takeover and the tick are not held up behind
//!    it (and `close` still kills the server, which ends the wait). Only one settings change runs
//!    at a time.
//! 3. Under the lock again: the arbiter's timeouts, the lifetimes and the settings themselves are
//!    stored, and the change is written to the audit (old and new value of every field, no
//!    secret) and made durable before the call returns.
//!
//! If step 2 fails, step 1's cgroup change is undone and nothing is recorded as applied.

use super::{lock, Computer, ComputerError, Core, Flush};
use crate::backend::Geometry;
use crate::capability::Verified;
use crate::cgroup::CgroupLimits;
use crate::lane::pack_size;
use crate::settings::{
    plan, Change, Code, ComputerSettings, Field, Plan, SettingsError, SettingsPatch, Val, Who,
};
use std::sync::atomic::Ordering;
use std::time::Duration;

/// The exact milliseconds of `d` when the settings still hold it (in whole seconds, at least
/// one); otherwise what the settings say. Lets a spec keep sub-second timeouts while the API
/// speaks seconds.
pub(super) fn exact_ms(d: Duration, secs: u32) -> u64 {
    let rounded = u32::try_from(d.as_secs().max(1)).unwrap_or(u32::MAX);
    if rounded == secs {
        u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
    } else {
        u64::from(secs) * 1000
    }
}

/// Token bucket for screen changes.
pub(super) struct ResizeBucket {
    tokens: f64,
    capacity: f64,
    per_ms: f64,
    last_ms: u64,
}

impl ResizeBucket {
    pub(super) fn new(s: &ComputerSettings, now: u64) -> Self {
        let mut b = Self {
            tokens: 0.0,
            capacity: 1.0,
            per_ms: 0.0,
            last_ms: now,
        };
        b.configure(s);
        b.tokens = b.capacity;
        b
    }

    fn configure(&mut self, s: &ComputerSettings) {
        self.capacity = f64::from(s.viewport.resize_burst.max(1));
        self.per_ms = f64::from(s.viewport.resize_per_min.max(1)) / 60_000.0;
        self.tokens = self.tokens.min(self.capacity);
    }

    fn allow(&mut self, now: u64) -> bool {
        let dt = now.saturating_sub(self.last_ms) as f64;
        self.last_ms = self.last_ms.max(now);
        self.tokens = (self.tokens + dt * self.per_ms).min(self.capacity);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// Why a settings change was not made.
#[derive(Debug)]
pub enum ApplyError {
    /// The Computer or the token was not in a state to be asked (closed, token expired or revoked).
    Computer(ComputerError),
    /// The change itself was refused or failed; the field is named.
    Settings(SettingsError),
}

impl std::fmt::Display for ApplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApplyError::Computer(e) => write!(f, "{e}"),
            ApplyError::Settings(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ApplyError {}

impl From<ComputerError> for ApplyError {
    fn from(e: ComputerError) -> Self {
        ApplyError::Computer(e)
    }
}

/// What a successful call did.
#[derive(Clone, Debug)]
pub struct SettingsOutcome {
    /// The change: the new settings and one entry per field that moved (empty: nothing changed).
    pub plan: Plan,
    /// The settings generation after the change (it grows with every applied change).
    pub generation: u64,
}

fn first_field(changes: &[Change], pred: impl Fn(Field) -> bool) -> String {
    changes.iter().find(|c| pred(c.field)).map_or_else(
        || "display.width".to_string(),
        |c| c.field.name().to_string(),
    )
}

fn cgroup_of(s: &ComputerSettings) -> CgroupLimits {
    CgroupLimits {
        memory_max_bytes: s.limits.memory_max_bytes,
        pids_max: s.limits.pids_max,
        cpu_percent: s.limits.cpu_percent,
    }
}

impl Computer {
    /// The settings in force now.
    pub fn settings(&self) -> ComputerSettings {
        lock(&self.shared.core).settings.clone()
    }

    /// True when this Computer's backend can change the screen at run time.
    pub fn can_change_display(&self) -> bool {
        lock(&self.shared.core).display.is_some()
    }

    /// Writes a note into the audit on behalf of an operator: the change of something that is
    /// not a setting but should leave a trace (a view pushed to a viewer). Bounded and free of
    /// control characters like every record.
    pub fn audit_note(&self, by: &Verified, detail: &str) -> Result<(), ComputerError> {
        let mut c = lock(&self.shared.core);
        if c.closed.is_some() {
            return Err(ComputerError::Closed);
        }
        let now = self.now();
        c.tokens.check_live(&by.id, now)?;
        if by.scope != crate::capability::Scope::Operator {
            return Err(ComputerError::WrongScope);
        }
        let actor = format!("{}:{}", by.scope.as_str(), by.id);
        c.machine.record_settings(now, &actor, Ok(()), detail);
        let _ = c.flush_audit(Flush::Transition);
        Ok(())
    }

    /// Counts applied settings changes (a stream compares it with the last one it saw).
    pub fn settings_generation(&self) -> u64 {
        self.shared.settings_gen.load(Ordering::SeqCst)
    }

    /// The settings, for a caller holding any live token of this Computer (every scope may read).
    pub fn read_settings(&self, by: &Verified) -> Result<ComputerSettings, ComputerError> {
        let c = lock(&self.shared.core);
        if c.closed.is_some() {
            return Err(ComputerError::Closed);
        }
        c.tokens.check_live(&by.id, self.now())?;
        Ok(c.settings.clone())
    }

    /// Applies `patch` on behalf of the holder of `by`. See the module documentation for the
    /// order of events and [`crate::settings`] for the rules.
    pub fn apply_settings(
        &self,
        by: &Verified,
        patch: &SettingsPatch,
    ) -> Result<SettingsOutcome, ApplyError> {
        let _one_at_a_time = self
            .shared
            .settings_gate
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let actor = format!("{}:{}", by.scope.as_str(), by.id);

        // 1. Plan, under the lock.
        let (plan, display, old) = {
            let mut c = lock(&self.shared.core);
            if c.closed.is_some() {
                return Err(ComputerError::Closed.into());
            }
            let now = self.now();
            c.tokens
                .check_live(&by.id, now)
                .map_err(ComputerError::from)?;
            let plan = match plan(&c.settings, patch, Who::Token(by.scope)) {
                Ok(p) => p,
                Err(e) => {
                    self.refuse(&mut c, now, &actor, &e);
                    return Err(ApplyError::Settings(e));
                }
            };
            if plan.is_noop() {
                return Ok(SettingsOutcome {
                    plan,
                    generation: self.settings_generation(),
                });
            }
            c.last_activity_ms = now;
            if plan.touches_display() && c.display.is_none() {
                let e = SettingsError {
                    field: first_field(&plan.changes, Field::is_display),
                    code: Code::Unsupported,
                    detail: "this Computer's backend cannot change the display".into(),
                };
                self.refuse(&mut c, now, &actor, &e);
                return Err(ApplyError::Settings(e));
            }
            if plan.touches_cgroup() {
                if let Err(e) = c.instance.apply_cgroup_limits(&cgroup_of(&plan.next)) {
                    let e = SettingsError {
                        field: first_field(&plan.changes, |f| {
                            matches!(
                                f,
                                Field::LimitsMemoryMaxBytes
                                    | Field::LimitsPidsMax
                                    | Field::LimitsCpuPercent
                            )
                        }),
                        code: Code::Unsupported,
                        detail: e.to_string().chars().take(120).collect(),
                    };
                    self.refuse(&mut c, now, &actor, &e);
                    return Err(ApplyError::Settings(e));
                }
            }
            (plan, c.display.clone(), c.settings.clone())
        };

        // 2. The display, without the lock.
        if plan.touches_display() {
            let d = &plan.next.display;
            let allowed = lock_bucket(&self.shared.resize_bucket).allow(self.now());
            let failure = if !allowed {
                self.shared
                    .metrics
                    .resizes_rate_limited
                    .fetch_add(1, Ordering::Relaxed);
                Some(SettingsError {
                    field: first_field(&plan.changes, Field::is_display),
                    code: Code::RateLimited,
                    detail: "too many screen changes; try again shortly".into(),
                })
            } else if let Some(dc) = display {
                dc.set_geometry(Geometry {
                    width: d.width,
                    height: d.height,
                    refresh_hz: d.refresh_hz,
                    dpi: d.dpi,
                })
                .err()
                .map(|e| SettingsError {
                    field: first_field(&plan.changes, Field::is_display),
                    code: match e {
                        crate::BackendError::Invalid(_) => Code::OutOfRange,
                        _ => Code::ApplyFailed,
                    },
                    detail: e.to_string().chars().take(120).collect(),
                })
            } else {
                None
            };
            if let Some(e) = failure {
                let mut c = lock(&self.shared.core);
                if plan.touches_cgroup() && c.closed.is_none() {
                    let _ = c.instance.apply_cgroup_limits(&cgroup_of(&old));
                }
                if c.closed.is_none() && e.code != Code::RateLimited {
                    let now = self.now();
                    self.refuse(&mut c, now, &actor, &e);
                }
                return Err(ApplyError::Settings(e));
            }
            // The live size (the touch lane converts coordinates with it) follows the display.
            self.shared
                .size
                .store(pack_size(d.width, d.height), Ordering::Release);
        }

        // 3. Record, under the lock.
        let mut c = lock(&self.shared.core);
        if c.closed.is_some() {
            return Err(ComputerError::Closed.into());
        }
        let now = self.now();
        if plan.touches_takeover_timeouts() {
            let l = &plan.next.limits;
            let _ = c.machine.set_timeouts(
                u64::from(l.takeover_idle_timeout_secs) * 1000,
                u64::from(l.max_takeover_secs) * 1000,
            );
        }
        for ch in &plan.changes {
            match (ch.field, ch.new) {
                (Field::LimitsMaxLifetimeSecs, Val::U(n)) => {
                    self.shared
                        .max_lifetime_ms
                        .store(n * 1000, Ordering::Relaxed);
                }
                (Field::LimitsIdleTimeoutSecs, Val::U(n)) => {
                    self.shared
                        .idle_timeout_ms
                        .store(n * 1000, Ordering::Relaxed);
                }
                (Field::DisplayDpi, _) => c.instance.set_workload_dpi(plan.next.display.dpi),
                (Field::ViewportResizePerMin | Field::ViewportResizeBurst, _) => {
                    lock_bucket(&self.shared.resize_bucket).configure(&plan.next);
                }
                _ => {}
            }
        }
        c.settings = plan.next.clone();
        let generation = self.shared.settings_gen.fetch_add(1, Ordering::SeqCst) + 1;
        self.shared
            .metrics
            .settings_applied
            .fetch_add(1, Ordering::Relaxed);
        c.machine
            .record_settings(now, &actor, Ok(()), &plan.audit_detail());
        let _ = c.flush_audit(Flush::Transition);
        Ok(SettingsOutcome { plan, generation })
    }

    /// Records a refused settings change and counts it.
    fn refuse(&self, c: &mut Core, now: u64, actor: &str, e: &SettingsError) {
        self.shared
            .metrics
            .settings_refused
            .fetch_add(1, Ordering::Relaxed);
        let detail = format!("{} {}", e.field, e.detail);
        c.machine
            .record_settings(now, actor, Err(e.code.as_str()), &detail);
        let _ = c.flush_audit(Flush::Periodic);
    }
}

fn lock_bucket(m: &std::sync::Mutex<ResizeBucket>) -> std::sync::MutexGuard<'_, ResizeBucket> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}
