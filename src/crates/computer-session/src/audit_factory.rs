//! How a manager obtains the durable audit for each new Computer.

use crate::ids::{ComputerId, TenantId};
use computer_takeover::AuditHook;

/// Creates the [`AuditHook`] of a new Computer. Implemented where the sinks, anchors and signing key
/// are configured (the gateway, with `computer-audit`); this crate stays free of file and network
/// dependencies for audit.
pub trait AuditFactory: Send + Sync {
    /// A fresh hook for a Computer that has just been admitted. An error refuses the Computer: one
    /// whose existence cannot be recorded durably is not started.
    fn open(&self, computer: &ComputerId, tenant: &TenantId) -> Result<Box<dyn AuditHook>, String>;
}
