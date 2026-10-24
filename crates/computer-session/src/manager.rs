//! The registry of Computers. Every lookup takes the tenant, and a Computer owned by another tenant
//! is indistinguishable from one that does not exist: the tenant boundary is enforced here, at the
//! resolver, not by the URL.

use crate::audit_factory::AuditFactory;
use crate::backend::{ComputerBackend, ComputerSpec, WorkloadSpec};
use crate::clock::{Clock, SystemClock};
use crate::computer::{Computer, ComputerError};
use crate::ids::{ComputerId, TenantId};
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};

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
            ManagerError::Computer(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ManagerError {}

/// Owns the backend and every live Computer.
pub struct ComputerManager {
    backend: Arc<dyn ComputerBackend>,
    clock: Arc<dyn Clock>,
    limits: ManagerLimits,
    computers: Mutex<HashMap<ComputerId, Computer>>,
    audit: Option<Arc<dyn AuditFactory>>,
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
            backend,
            clock,
            limits,
            computers: Mutex::new(HashMap::new()),
            audit: None,
        }
    }

    /// Makes every Computer's audit durable and anchored. A Computer whose audit cannot be opened
    /// (or whose first record cannot be made durable) is not started.
    pub fn with_audit(mut self, factory: Arc<dyn AuditFactory>) -> Self {
        self.audit = Some(factory);
        self
    }

    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<ComputerId, Computer>> {
        self.computers.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Creates a Computer for `tenant`, optionally starting `workload` in it. Closed Computers are
    /// swept first, so they do not count against the limits.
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
            let m = self.map();
            if m.len() >= self.limits.max_total {
                return Err(ManagerError::Limit("too many Computers"));
            }
            let mine = m.values().filter(|c| c.tenant() == tenant).count();
            if mine >= self.limits.max_per_tenant {
                return Err(ManagerError::Limit("too many Computers for this tenant"));
            }
        }
        if let Some(w) = workload {
            w.validate()
                .map_err(|e| ManagerError::Backend(e.to_string()))?;
        }
        let id = ComputerId::random().map_err(|e| ManagerError::Backend(e.to_string()))?;
        let hook = match &self.audit {
            Some(f) => Some(
                f.open(&id, tenant)
                    .map_err(|e| ManagerError::Computer(ComputerError::Audit(e)))?,
            ),
            None => None,
        };
        let instance = self.backend.create(&id, spec).map_err(|e| match e {
            crate::BackendError::HardeningRefused(r) => ManagerError::HardeningRefused(r),
            e => ManagerError::Backend(e.to_string()),
        })?;
        let computer = Computer::start(
            id.clone(),
            tenant.clone(),
            instance,
            spec,
            self.clock.clone(),
            hook,
        )
        .map_err(ManagerError::Computer)?;
        if let Some(w) = workload {
            if let Err(e) = computer.exec(w) {
                computer.close("workload_failed");
                return Err(ManagerError::Computer(e));
            }
        }
        // Re-check the limits under the lock that inserts, so concurrent creates cannot overshoot.
        let mut m = self.map();
        let mine = m.values().filter(|c| c.tenant() == tenant).count();
        if m.len() >= self.limits.max_total || mine >= self.limits.max_per_tenant {
            drop(m);
            computer.close("limit_race");
            return Err(ManagerError::Limit("too many Computers"));
        }
        m.insert(id, computer.clone());
        Ok(computer)
    }

    /// Looks a Computer up for `tenant`. Another tenant's Computer is `NotFound`.
    pub fn get(&self, tenant: &TenantId, id: &ComputerId) -> Result<Computer, ManagerError> {
        match self.map().get(id) {
            Some(c) if c.tenant() == tenant && !c.is_closed() => Ok(c.clone()),
            _ => Err(ManagerError::NotFound),
        }
    }

    /// Looks a Computer up by id alone, for a capability URL whose token is bound to the tenant
    /// inside the Computer. The caller MUST authenticate a token against the result.
    pub fn get_by_capability(&self, id: &ComputerId) -> Result<Computer, ManagerError> {
        match self.map().get(id) {
            Some(c) if !c.is_closed() => Ok(c.clone()),
            _ => Err(ManagerError::NotFound),
        }
    }

    /// Every live Computer of `tenant`.
    pub fn list(&self, tenant: &TenantId) -> Vec<Computer> {
        self.map()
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
            let mut m = self.map();
            match m.get(id) {
                Some(c) if c.tenant() == tenant => m.remove(id),
                _ => None,
            }
        };
        match c {
            Some(c) => {
                c.close(reason);
                Ok(())
            }
            None => Err(ManagerError::NotFound),
        }
    }

    /// Applies timeouts to every Computer and forgets the closed ones. Returns how many are live.
    pub fn tick(&self) -> usize {
        let all: Vec<Computer> = self.map().values().cloned().collect();
        for c in &all {
            c.tick();
        }
        self.sweep()
    }

    fn sweep(&self) -> usize {
        let mut m = self.map();
        m.retain(|_, c| !c.is_closed());
        m.len()
    }

    /// Number of live Computers.
    pub fn live(&self) -> usize {
        self.map().len()
    }

    /// Per-tenant live counts (for metrics).
    pub fn per_tenant(&self) -> HashMap<TenantId, usize> {
        let mut out = HashMap::new();
        for c in self.map().values() {
            *out.entry(c.tenant().clone()).or_insert(0) += 1;
        }
        out
    }

    /// Closes everything (shutdown).
    pub fn close_all(&self, reason: &str) {
        let all: Vec<Computer> = self.map().drain().map(|(_, c)| c).collect();
        for c in all {
            c.close(reason);
        }
    }
}

impl Drop for ComputerManager {
    fn drop(&mut self) {
        self.close_all("manager_dropped");
    }
}
