//! The traits a tier implements.

use crate::event::CancelReason;
use crate::log::EventLog;
use crate::request::{ExecError, ExecId, ExecLimits, ExecRequest};
use std::sync::Arc;
use std::time::Duration;

/// Who is running this exec. Set by the gateway from authenticated facts, never from the request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExecContext {
    /// The tenant.
    pub tenant: String,
    /// The exec's id.
    pub exec_id: ExecId,
    /// Public id of the capability token that asked (safe to log).
    pub token_id: String,
    /// The Computer, for tiers that run inside one. `None` for the headless, Computer-less exec.
    pub computer: Option<String>,
    /// The takeover epoch at admission (`0` where there is no takeover).
    pub epoch: u64,
}

/// What a tier can do, so a request it cannot honour is refused up front rather than quietly
/// weakened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExecCaps {
    /// `"wasm"`, `"container"`, `"microvm"`, `"process"`.
    pub tier: &'static str,
    /// Ceilings the tier enforces. A limit that is `None` here is one the tier does **not**
    /// enforce; a request that sets it is refused as unsupported.
    pub limit_ceilings: ExecLimits,
    /// Whether the tier can show a display.
    pub display: bool,
    /// Whether the tier has a human who can take over (and so emits `paused`/`resumed`).
    pub pause: bool,
    /// Whether `cwd` is meaningful.
    pub cwd: bool,
    /// Whether each exec gets a fresh, isolated state (no bleed between calls).
    pub fresh_state_per_exec: bool,
}

/// A running exec, as the manager and the gateway hold it.
pub trait ExecHandle: Send + Sync {
    /// Stops the exec. Idempotent, never blocks on the program. The backend ends the stream with
    /// `cancelled { reason }` unless the program had already ended.
    fn cancel(&self, reason: CancelReason);

    /// Waits until the exec's resources are released (the process reaped, the instance dropped,
    /// the guest slot freed), at most `timeout`. `true` when released.
    fn wait(&self, timeout: Duration) -> bool;
}

/// A sandbox tier that can run a program to completion and stream what it does.
///
/// **Contract.** `start` validates the request itself ([`ExecRequest::validate`] plus its own
/// limits, `display`, `cwd`, `profile`, program form) and returns an error without emitting
/// anything if it cannot honour it. On `Ok` it has appended `started` to `log`, and it ends the
/// stream with exactly one terminal event: `exit` when the program ended by itself, `cancelled`
/// when [`ExecHandle::cancel`] or the request's `timeout_ms` stopped it (or the output budget did:
/// when `log.stdout/stderr` answers [`crate::OutputFlow::Stop`], cancel with
/// `OutputLimit`), `error` for a limit or a failure. `timeout_ms` is the tier's to enforce; the
/// manager adds a watchdog behind it. Each exec starts from a fresh state unless
/// [`ExecCaps::fresh_state_per_exec`] says otherwise. Nothing the program writes may reach another
/// exec, another tenant or the host.
pub trait ExecBackend: Send + Sync {
    /// What this tier can do.
    fn caps(&self) -> ExecCaps;

    /// Starts an exec. Must return promptly: the program runs on the backend's own threads.
    fn start(
        &self,
        ctx: &ExecContext,
        req: ExecRequest,
        log: Arc<EventLog>,
    ) -> Result<Box<dyn ExecHandle>, ExecError>;
}

/// Checks a request against a tier's [`ExecCaps`]. Backends call this first; the manager calls it
/// before auditing.
pub fn check_against_caps(req: &ExecRequest, caps: &ExecCaps) -> Result<(), ExecError> {
    req.validate()?;
    if req.display && !caps.display {
        return Err(ExecError::Unsupported("display"));
    }
    if req.cwd.is_some() && !caps.cwd {
        return Err(ExecError::Unsupported("cwd"));
    }
    if !req.limits.within(&caps.limit_ceilings) {
        return Err(ExecError::Unsupported(
            "a limit above the tier's ceiling, or one the tier does not enforce",
        ));
    }
    Ok(())
}
