//! Token administration and the agent's own endpoints, as methods of [`Computer`].
//!
//! A child module of `computer` so that it shares the one lock and the private `Core` without
//! widening their visibility. Every method here takes the caller's [`Verified`] token and checks
//! three things before doing anything: the Computer is open, the token is still live *in this
//! Computer's store*, and its scope is the one the method is for. A `Verified` value produced for
//! another Computer is therefore worthless here.

use super::{lock, Computer, ComputerError, Core};
use crate::capability::{RevokeOutcome, Scope, TokenInfo, Verified};
use computer_takeover::{Actor, Epoch, Flush, Grant, State};

/// What `revoke-all` did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevokedAll {
    /// The ids of the tokens that were live and are now revoked.
    pub revoked: Vec<String>,
}

/// The answer to "may the agent inject right now?": a snapshot, not a reservation.
///
/// The authoritative decision is the one made under the Computer's lock at the moment of
/// injection (`AgentHandle::guarded`). A remote agent can use this to avoid wasted work and to learn
/// the epoch to present; it must still treat a later refusal as final.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuardReport {
    /// Arbitration state now.
    pub state: State,
    /// The current fencing epoch.
    pub epoch: Epoch,
    /// The epoch the agent presented (the current one if it presented none).
    pub presented_epoch: Epoch,
    /// Whether an injection with `presented_epoch` would be authorised right now.
    pub may_inject: bool,
    /// Why not, as a stable code (`human_holds`, `pending_resync`, `suspended`, `stale_epoch`, ...).
    pub reason: Option<&'static str>,
    /// Token id of the human who holds control, if any.
    pub holder: Option<String>,
}

impl Computer {
    /// The Computer's clock in milliseconds (the scale of token expiries).
    pub fn clock_ms(&self) -> u64 {
        self.now()
    }

    /// Checks that the Computer is open, `by` is live here, and has `scope`.
    fn authorise(&self, c: &Core, by: &Verified, scope: Scope) -> Result<(), ComputerError> {
        if c.closed.is_some() {
            return Err(ComputerError::Closed);
        }
        c.tokens.check_live(&by.id, self.now())?;
        if by.scope != scope {
            return Err(ComputerError::WrongScope);
        }
        Ok(())
    }

    /// Revokes one token on behalf of an operator. Idempotent: revoking a token that is already
    /// revoked (or expired, or never existed here) changes nothing and says so. A revocation that
    /// takes effect is audited; if the token was the human holder's, control is handed back at once.
    pub fn revoke_token_as(&self, by: &Verified, id: &str) -> Result<RevokeOutcome, ComputerError> {
        let mut c = lock(&self.shared.core);
        self.authorise(&c, by, Scope::Operator)?;
        let now = self.now();
        let outcome = c.tokens.revoke_outcome(id, now);
        if outcome == RevokeOutcome::Revoked {
            c.machine.record_token_revoked(
                now,
                &format!("operator:{}", by.id),
                &format!("token={id}"),
            );
            self.release_dead_holder(&mut c);
            c.sync_human();
            let _ = c.flush_audit(Flush::Transition);
        }
        Ok(outcome)
    }

    /// Revokes every live token except the caller's own (unless `include_self`). Audited as one
    /// event naming how many.
    pub fn revoke_all_tokens_as(
        &self,
        by: &Verified,
        include_self: bool,
    ) -> Result<RevokedAll, ComputerError> {
        let mut c = lock(&self.shared.core);
        self.authorise(&c, by, Scope::Operator)?;
        let now = self.now();
        let keep: Vec<&str> = if include_self {
            vec![]
        } else {
            vec![by.id.as_str()]
        };
        let revoked = c.tokens.revoke_all_except(&keep, now);
        if !revoked.is_empty() {
            c.machine.record_token_revoked(
                now,
                &format!("operator:{}", by.id),
                &format!("all count={} include_self={include_self}", revoked.len()),
            );
            self.release_dead_holder(&mut c);
            c.sync_human();
            let _ = c.flush_audit(Flush::Transition);
        }
        Ok(RevokedAll { revoked })
    }

    /// Lists this Computer's tokens (live and revoked, not expired): ids, scopes, expiry, state.
    /// Never a secret and never a hash.
    pub fn list_tokens(&self, by: &Verified) -> Result<Vec<TokenInfo>, ComputerError> {
        let c = lock(&self.shared.core);
        self.authorise(&c, by, Scope::Operator)?;
        Ok(c.tokens.list(self.now()))
    }

    /// The agent asks to resume after a handback (or to learn the current grant). Requires an
    /// `agent` token. Refused with `human_holds` while a human has control; audited when it moves
    /// the arbiter.
    pub fn agent_resume(&self, by: &Verified) -> Result<Grant, ComputerError> {
        let mut c = lock(&self.shared.core);
        self.authorise(&c, by, Scope::Agent)?;
        let now = self.now();
        c.last_activity_ms = now;
        let g = c
            .machine
            .agent_request_resume_with(now, &format!("token={}", by.id));
        c.sync_human();
        let _ = c.flush_audit(Flush::Transition);
        Ok(g?)
    }

    /// Whether the agent may inject right now, presenting `presented` (or the current epoch).
    /// Requires an `agent` token. Records nothing in the audit trail.
    pub fn agent_guard(
        &self,
        by: &Verified,
        presented: Option<Epoch>,
    ) -> Result<GuardReport, ComputerError> {
        let mut c = lock(&self.shared.core);
        self.authorise(&c, by, Scope::Agent)?;
        let now = self.now();
        let presented_epoch = presented.unwrap_or_else(|| c.machine.epoch());
        let verdict = c.machine.check_input(now, &Actor::Agent, presented_epoch);
        c.sync_human();
        // `check_input` applies timeouts, which can move the arbiter.
        let _ = c.flush_audit(Flush::Transition);
        Ok(GuardReport {
            state: c.machine.state(),
            epoch: c.machine.epoch(),
            presented_epoch,
            may_inject: verdict.is_ok(),
            reason: verdict.err().map(|r| r.code()),
            holder: c.machine.holder().map(|p| p.as_str().to_string()),
        })
    }
}
