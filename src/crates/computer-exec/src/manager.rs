//! [`ExecManager`]: admission, idempotency, audit, a watchdog and retention in front of any
//! [`ExecBackend`]. Every gateway uses this, so the rules are the same for every tier.

use crate::audit::{AuditBody, Auditor};
use crate::backend::{check_against_caps, ExecBackend, ExecContext, ExecHandle};
use crate::event::{CancelReason, ExecEventBody};
use crate::log::{EventLog, LogConfig, Terminal};
use crate::request::{ExecError, ExecId, ExecRequest};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Limits of a manager.
#[derive(Clone, Debug)]
pub struct ManagerConfig {
    /// Most execs running at once.
    pub max_total: usize,
    /// Most running at once for one tenant.
    pub max_per_tenant: usize,
    /// Wall-clock limit when the request names none.
    pub default_timeout_ms: u64,
    /// Largest `timeout_ms` accepted.
    pub max_timeout_ms: u64,
    /// Bounds of each exec's event log.
    pub log: LogConfig,
    /// Finished execs kept for late readers, at most.
    pub retain_finished: usize,
    /// How long a finished exec stays readable.
    pub finished_ttl: Duration,
    /// How long past `timeout_ms` the watchdog waits before it forces the end.
    pub watchdog_grace: Duration,
}

impl Default for ManagerConfig {
    fn default() -> Self {
        Self {
            max_total: 64,
            max_per_tenant: 16,
            default_timeout_ms: 30_000,
            max_timeout_ms: 300_000,
            log: LogConfig::default(),
            retain_finished: 256,
            finished_ttl: Duration::from_secs(600),
            watchdog_grace: Duration::from_secs(5),
        }
    }
}

/// Who is asking (from authenticated facts).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Admit {
    /// The tenant.
    pub tenant: String,
    /// Public id of the capability token.
    pub token_id: String,
    /// The Computer, for tiers inside one.
    pub computer: Option<String>,
    /// Takeover epoch at admission.
    pub epoch: u64,
}

/// What `submit` returns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Submitted {
    /// The exec.
    pub exec_id: ExecId,
    /// True when `client_ref` matched an earlier identical request and no new exec was started.
    pub existing: bool,
}

/// A readable exec.
#[derive(Clone)]
pub struct ExecView {
    /// The id.
    pub exec_id: ExecId,
    /// Its event log.
    pub log: Arc<EventLog>,
    /// Whether the request said to kill on disconnect.
    pub kill_on_disconnect: bool,
    /// Whether it has finished (resources released).
    pub finished: bool,
}

/// Counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ManagerStats {
    /// Running now.
    pub active: usize,
    /// Started since the manager was built.
    pub started: u64,
    /// Refused for a limit.
    pub busy: u64,
    /// Audit appends that failed after the exec had started (the exec is not unwound).
    pub audit_failures: u64,
    /// Execs the watchdog had to force.
    pub watchdog_fired: u64,
}

type Running = (Arc<EventLog>, Option<Arc<dyn ExecHandle>>);

struct Entry {
    tenant: String,
    log: Arc<EventLog>,
    handle: Option<Arc<dyn ExecHandle>>,
    pending_cancel: Option<CancelReason>,
    kill_on_disconnect: bool,
    finished_at: Option<Instant>,
    client_ref: Option<String>,
}

#[derive(Default)]
struct State {
    by_id: HashMap<ExecId, Entry>,
    idem: HashMap<(String, String), (ExecId, String)>,
}

struct Shared {
    backend: Arc<dyn ExecBackend>,
    auditor: Arc<Auditor>,
    cfg: ManagerConfig,
    state: Mutex<State>,
    started: AtomicU64,
    busy: AtomicU64,
    audit_failures: AtomicU64,
    watchdog: AtomicU64,
}

/// See the module documentation. Cheap to clone.
#[derive(Clone)]
pub struct ExecManager {
    s: Arc<Shared>,
}

impl ExecManager {
    /// A manager over `backend`, recording to `auditor`.
    pub fn new(backend: Arc<dyn ExecBackend>, auditor: Arc<Auditor>, cfg: ManagerConfig) -> Self {
        Self {
            s: Arc::new(Shared {
                backend,
                auditor,
                cfg,
                state: Mutex::new(State::default()),
                started: AtomicU64::new(0),
                busy: AtomicU64::new(0),
                audit_failures: AtomicU64::new(0),
                watchdog: AtomicU64::new(0),
            }),
        }
    }

    /// The tier's capabilities.
    pub fn caps(&self) -> crate::ExecCaps {
        self.s.backend.caps()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.s.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Counters.
    pub fn stats(&self) -> ManagerStats {
        let active = self
            .lock()
            .by_id
            .values()
            .filter(|e| e.finished_at.is_none())
            .count();
        ManagerStats {
            active,
            started: self.s.started.load(Ordering::Relaxed),
            busy: self.s.busy.load(Ordering::Relaxed),
            audit_failures: self.s.audit_failures.load(Ordering::Relaxed),
            watchdog_fired: self.s.watchdog.load(Ordering::Relaxed),
        }
    }

    /// Admits and starts an exec.
    pub fn submit(&self, who: &Admit, mut req: ExecRequest) -> Result<Submitted, ExecError> {
        let s = &self.s;
        let caps = s.backend.caps();
        check_against_caps(&req, &caps)?;
        let timeout_ms = req.timeout_ms.unwrap_or(s.cfg.default_timeout_ms);
        if timeout_ms > s.cfg.max_timeout_ms {
            return Err(ExecError::invalid("timeout_ms", "above the maximum"));
        }
        req.timeout_ms = Some(timeout_ms);
        let fingerprint = format!("{:?}", (&req, &who.computer));

        let exec_id = ExecId::random()?;
        let log = EventLog::new(s.cfg.log);
        {
            let mut st = self.lock();
            purge(&mut st, &s.cfg);
            if let Some(r) = &req.client_ref {
                if let Some((id, fp)) = st.idem.get(&(who.tenant.clone(), r.clone())) {
                    return if *fp == fingerprint {
                        Ok(Submitted {
                            exec_id: id.clone(),
                            existing: true,
                        })
                    } else {
                        Err(ExecError::ClientRefConflict)
                    };
                }
            }
            let running: Vec<&Entry> = st
                .by_id
                .values()
                .filter(|e| e.finished_at.is_none())
                .collect();
            if running.len() >= s.cfg.max_total {
                s.busy.fetch_add(1, Ordering::Relaxed);
                return Err(ExecError::Busy("too many execs running"));
            }
            if running.iter().filter(|e| e.tenant == who.tenant).count() >= s.cfg.max_per_tenant {
                s.busy.fetch_add(1, Ordering::Relaxed);
                return Err(ExecError::Busy("too many execs running for this tenant"));
            }
            st.by_id.insert(
                exec_id.clone(),
                Entry {
                    tenant: who.tenant.clone(),
                    log: log.clone(),
                    handle: None,
                    pending_cancel: None,
                    kill_on_disconnect: req.kill_on_disconnect,
                    finished_at: None,
                    client_ref: req.client_ref.clone(),
                },
            );
            if let Some(r) = &req.client_ref {
                st.idem.insert(
                    (who.tenant.clone(), r.clone()),
                    (exec_id.clone(), fingerprint),
                );
            }
        }

        let ctx = ExecContext {
            tenant: who.tenant.clone(),
            exec_id: exec_id.clone(),
            token_id: who.token_id.clone(),
            computer: who.computer.clone(),
            epoch: who.epoch,
        };
        let body = s.auditor.started_body(&ctx, caps.tier, &req, timeout_ms);
        if s.auditor
            .record(&ctx.tenant, exec_id.as_str(), body)
            .is_err()
        {
            self.forget(&exec_id);
            return Err(ExecError::AuditUnavailable);
        }
        match s.backend.start(&ctx, req, log.clone()) {
            Err(e) => {
                let _ = s.auditor.record(
                    &ctx.tenant,
                    exec_id.as_str(),
                    AuditBody::ExecExited {
                        code: None,
                        signal: None,
                        error: Some(e.code().to_string()),
                        stdout_bytes: 0,
                        stderr_bytes: 0,
                        truncated: false,
                    },
                );
                self.forget(&exec_id);
                Err(e)
            }
            Ok(handle) => {
                s.started.fetch_add(1, Ordering::Relaxed);
                let handle: Arc<dyn ExecHandle> = Arc::from(handle);
                let pending = {
                    let mut st = self.lock();
                    st.by_id.get_mut(&exec_id).and_then(|e| {
                        e.handle = Some(handle.clone());
                        e.pending_cancel.take()
                    })
                };
                if let Some(r) = pending {
                    handle.cancel(r);
                }
                self.watch(ctx, log, handle, timeout_ms);
                Ok(Submitted {
                    exec_id,
                    existing: false,
                })
            }
        }
    }

    fn forget(&self, id: &ExecId) {
        let mut st = self.lock();
        if let Some(e) = st.by_id.remove(id) {
            if let Some(r) = e.client_ref {
                st.idem.remove(&(e.tenant, r));
            }
        }
    }

    fn watch(
        &self,
        ctx: ExecContext,
        log: Arc<EventLog>,
        handle: Arc<dyn ExecHandle>,
        timeout_ms: u64,
    ) {
        let me = self.clone();
        let spawned = std::thread::Builder::new()
            .name("exec-watch".into())
            .spawn(move || me.watch_loop(&ctx, &log, handle.as_ref(), timeout_ms));
        if spawned.is_err() {
            self.s.audit_failures.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn watch_loop(
        &self,
        ctx: &ExecContext,
        log: &EventLog,
        handle: &dyn ExecHandle,
        timeout_ms: u64,
    ) {
        let s = &self.s;
        let t0 = Instant::now();
        let soft = t0 + Duration::from_millis(timeout_ms) + s.cfg.watchdog_grace;
        let hard = soft + s.cfg.watchdog_grace;
        let (mut seq, mut cancelled_by_watchdog, mut forced) = (0u64, false, false);
        let id = ctx.exec_id.as_str();
        let rec = |body: AuditBody| {
            if s.auditor.record(&ctx.tenant, id, body).is_err() {
                s.audit_failures.fetch_add(1, Ordering::Relaxed);
            }
        };
        loop {
            let r = log.wait_from(seq, 64, Duration::from_millis(100));
            for e in &r.events {
                match &e.body {
                    ExecEventBody::Paused { epoch, .. } => {
                        rec(AuditBody::ExecFrozen { epoch: *epoch })
                    }
                    ExecEventBody::Resumed { epoch } => {
                        rec(AuditBody::ExecThawed { epoch: *epoch })
                    }
                    _ => {}
                }
            }
            seq = r.next;
            if r.done {
                break;
            }
            let now = Instant::now();
            if now >= hard && !forced {
                forced = true;
                s.watchdog.fetch_add(1, Ordering::Relaxed);
                if !log.error("watchdog") {
                    break; // never started: nothing more will come
                }
            } else if now >= soft && !cancelled_by_watchdog {
                cancelled_by_watchdog = true;
                s.watchdog.fetch_add(1, Ordering::Relaxed);
                handle.cancel(CancelReason::Timeout);
            }
        }
        let st = log.stats();
        let body = match st.terminal {
            Some(Terminal::Exit { code, signal }) => AuditBody::ExecExited {
                code,
                signal,
                error: None,
                stdout_bytes: st.stdout_bytes,
                stderr_bytes: st.stderr_bytes,
                truncated: st.truncated,
            },
            Some(Terminal::Cancelled(reason)) => AuditBody::ExecCancelled {
                reason,
                stdout_bytes: st.stdout_bytes,
                stderr_bytes: st.stderr_bytes,
                truncated: st.truncated,
            },
            Some(Terminal::Error(code)) => AuditBody::ExecExited {
                code: None,
                signal: None,
                error: Some(code),
                stdout_bytes: st.stdout_bytes,
                stderr_bytes: st.stderr_bytes,
                truncated: st.truncated,
            },
            None => AuditBody::ExecExited {
                code: None,
                signal: None,
                error: Some("never_started".into()),
                stdout_bytes: 0,
                stderr_bytes: 0,
                truncated: false,
            },
        };
        rec(body);
        // The slot is held until the backend says its resources are back.
        if !handle.wait(s.cfg.watchdog_grace) {
            s.watchdog.fetch_add(1, Ordering::Relaxed);
        }
        if let Some(e) = self.lock().by_id.get_mut(&ctx.exec_id) {
            e.finished_at = Some(Instant::now());
        }
    }

    /// The exec, if it belongs to `tenant`. Another tenant's exec does not exist.
    pub fn get(&self, tenant: &str, id: &ExecId) -> Result<ExecView, ExecError> {
        let st = self.lock();
        match st.by_id.get(id) {
            Some(e) if e.tenant == tenant => Ok(ExecView {
                exec_id: id.clone(),
                log: e.log.clone(),
                kill_on_disconnect: e.kill_on_disconnect,
                finished: e.finished_at.is_some(),
            }),
            _ => Err(ExecError::NotFound),
        }
    }

    /// Cancels an exec of `tenant`. Cancelling a finished exec is a no-op.
    pub fn cancel(&self, tenant: &str, id: &ExecId, reason: CancelReason) -> Result<(), ExecError> {
        let handle = {
            let mut st = self.lock();
            match st.by_id.get_mut(id) {
                Some(e) if e.tenant == tenant => match &e.handle {
                    Some(h) => Some(h.clone()),
                    None => {
                        e.pending_cancel = Some(reason);
                        None
                    }
                },
                _ => return Err(ExecError::NotFound),
            }
        };
        if let Some(h) = handle {
            h.cancel(reason);
        }
        Ok(())
    }

    /// Cancels everything running and waits (at most `grace`) for it to end.
    pub fn shutdown(&self, grace: Duration) {
        let handles: Vec<Running> = self
            .lock()
            .by_id
            .values()
            .filter(|e| e.finished_at.is_none())
            .map(|e| (e.log.clone(), e.handle.clone()))
            .collect();
        for (_, h) in &handles {
            if let Some(h) = h {
                h.cancel(CancelReason::Shutdown);
            }
        }
        let deadline = Instant::now() + grace;
        for (l, _) in &handles {
            let left = deadline.saturating_duration_since(Instant::now());
            let _ = l.wait_done(left);
        }
    }
}

fn purge(st: &mut State, cfg: &ManagerConfig) {
    let now = Instant::now();
    let mut done: Vec<(ExecId, Instant)> = st
        .by_id
        .iter()
        .filter_map(|(id, e)| e.finished_at.map(|t| (id.clone(), t)))
        .collect();
    done.sort_by_key(|(_, t)| *t);
    let over = done.len().saturating_sub(cfg.retain_finished);
    for (i, (id, t)) in done.iter().enumerate() {
        if i < over || now.duration_since(*t) > cfg.finished_ttl {
            if let Some(e) = st.by_id.remove(id) {
                if let Some(r) = e.client_ref {
                    st.idem.remove(&(e.tenant, r));
                }
            }
        }
    }
}
