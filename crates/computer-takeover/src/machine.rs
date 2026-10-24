//! The arbitration state machine.
//!
//! Pure and deterministic: it owns no clock (callers pass `now` in milliseconds), no randomness and
//! no I/O. The *only* thing that decides whether an injector may act is
//! [`Takeover::authorize_input`]; everything else moves the machine between states.
//!
//! ```text
//!                     request_takeover                    release / force_revoke /
//!        +---------------------------------------+        idle_timeout / max_duration
//!        |                                       v        +----------------------+
//!  AgentControl <---- agent_request_resume ---- Handback <-+                      |
//!        |    ^                                  ^  |                             |
//!        |    +----------- request_takeover -----+--+---------> HumanControl -----+
//!        |                                       |                  |
//!        +-------- suspend (from any live state) +------------------+
//!                       |                  unsuspend -> Handback
//!                       v
//!                   Suspended        close (from any live state) -> Closed (terminal)
//! ```
//!
//! Safety properties (all enforced by tests, including randomised sequences):
//!
//! * at most one actor is authorised at any instant;
//! * the epoch rises exactly when the state changes, and never falls;
//! * an injector holding any epoch other than the current one is refused;
//! * `Handback`, `Suspended` and `Closed` authorise nobody;
//! * no input is authorised after a timeout has elapsed, even if `tick` was never called.

use crate::event::{genesis, Event, Outcome};
use crate::types::{
    check_text, Actor, Digest, Epoch, Op, Principal, Refusal, State, MAX_REASON_LEN,
};

/// Timing and capacity limits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// A human who injects nothing for this long loses control (milliseconds, > 0).
    pub idle_timeout_ms: u64,
    /// A takeover may last at most this long (milliseconds, > 0).
    pub max_takeover_ms: u64,
    /// Fail closed (refuse transitions other than close) when this many events are undrained.
    pub max_undrained_events: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            idle_timeout_ms: 5 * 60 * 1000,
            max_takeover_ms: 30 * 60 * 1000,
            max_undrained_events: 65_536,
        }
    }
}

impl Config {
    fn validate(&self) -> Result<(), Refusal> {
        if self.idle_timeout_ms == 0 || self.max_takeover_ms == 0 {
            return Err(Refusal::InvalidInput("timeouts must be positive"));
        }
        if self.max_undrained_events < 16 {
            return Err(Refusal::InvalidInput(
                "max_undrained_events must be at least 16",
            ));
        }
        Ok(())
    }
}

/// What a successful grant says. The holder must present `epoch` with every input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    /// The fencing token.
    pub epoch: Epoch,
    /// The state the machine is in after the grant.
    pub state: State,
    /// When the grant stops being valid regardless of activity (machine clock, ms). `None` for the agent.
    pub hard_deadline_ms: Option<u64>,
}

/// Non-transition events (denials, refused inputs) recorded per epoch, so a hostile caller cannot
/// grow the audit log without bound. Further ones are counted and summarised in the next transition.
const NOISE_PER_EPOCH: u32 = 16;

/// Last epoch a normal transition may reach; `Close` may still take the final value.
const EPOCH_LIMIT: Epoch = Epoch::MAX - 1;

/// The total transition table: the state `op` leads to from `from`, or `None` when the operation is
/// not defined there. Identity checks (who is the holder) are separate.
pub fn next_state(from: State, op: Op) -> Option<State> {
    use Op::*;
    use State::*;
    match (from, op) {
        (Closed, _) => None,
        (_, Create)
        | (_, InputRefused)
        | (_, TokenRevoked)
        | (_, TokenMinted)
        | (_, DeviceRotated)
        | (_, AppInstalled)
        | (_, UrlOpened)
        | (_, StateCleared)
        | (_, NetworkSet)
        | (_, SettingsChanged) => None,
        (AgentControl | Handback, RequestTakeover) => Some(HumanControl),
        (HumanControl, Release | ForceRevoke | IdleTimeout | MaxDuration) => Some(Handback),
        (Handback, AgentResume) => Some(AgentControl),
        (AgentControl | HumanControl | Handback, Suspend) => Some(Suspended),
        (Suspended, Unsuspend) => Some(Handback),
        (_, Close) => Some(Closed),
        (
            AgentControl | HumanControl | Handback | Suspended,
            RequestTakeover | Release | AgentResume | ForceRevoke | Suspend | Unsuspend
            | IdleTimeout | MaxDuration,
        ) => None,
    }
}

/// The refusal that goes with a `None` from [`next_state`].
fn refusal_for(from: State, op: Op) -> Refusal {
    use Op::*;
    use State::*;
    match (from, op) {
        (Closed, _) => Refusal::Closed,
        (Suspended, _) => Refusal::Suspended,
        (HumanControl, RequestTakeover) => Refusal::AlreadyHeld,
        (HumanControl, AgentResume) => Refusal::HumanHolds,
        (AgentControl | Handback, Release) => Refusal::NothingToRelease,
        (AgentControl | Handback, ForceRevoke) => Refusal::NothingToRevoke,
        _ => Refusal::InvalidTransition { from, op },
    }
}

/// The arbitration state machine for one Computer.
#[derive(Clone, Debug)]
pub struct Takeover {
    cfg: Config,
    state: State,
    epoch: Epoch,
    holder: Option<Principal>,
    taken_at: u64,
    last_input_at: u64,
    clock: u64,
    log: Vec<Event>,
    next_seq: u64,
    head: Digest,
    noise_epoch: Epoch,
    noise_count: u32,
    suppressed: u64,
}

impl Takeover {
    /// Creates a machine in `AgentControl` at epoch 1 and records the genesis event. `context`
    /// (the Computer id) is bound into the audit chain.
    pub fn new(context: &str, cfg: Config, now: u64) -> Result<Self, Refusal> {
        cfg.validate()?;
        check_text(context, crate::MAX_PRINCIPAL_LEN, false)?;
        let mut t = Self {
            cfg,
            state: State::AgentControl,
            epoch: 1,
            holder: None,
            taken_at: 0,
            last_input_at: 0,
            clock: now,
            log: Vec::new(),
            next_seq: 0,
            head: genesis(context),
            noise_epoch: 0,
            noise_count: 0,
            suppressed: 0,
        };
        t.append(
            Op::Create,
            Outcome::Applied,
            State::AgentControl,
            "system",
            "created",
        );
        Ok(t)
    }

    /// Current state.
    pub fn state(&self) -> State {
        self.state
    }

    /// Current epoch.
    pub fn epoch(&self) -> Epoch {
        self.epoch
    }

    /// The human who holds control, if any.
    pub fn holder(&self) -> Option<&Principal> {
        self.holder.as_ref()
    }

    /// Digest of the newest event; anchor this somewhere the log writer cannot rewrite.
    pub fn head(&self) -> Digest {
        self.head
    }

    /// Number of events recorded so far (drained or not).
    pub fn event_count(&self) -> u64 {
        self.next_seq
    }

    /// The events not yet drained.
    pub fn events(&self) -> &[Event] {
        &self.log
    }

    /// Removes and returns the undrained events (to persist them). The chain continues from
    /// [`Takeover::head`]; verify a drained segment with [`crate::verify_segment`].
    pub fn drain_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.log)
    }

    /// Discards the first `n` undrained events once they are durable somewhere else. Unlike
    /// [`Takeover::drain_events`] this is the second half of a two-step hand-off: read
    /// [`Takeover::events`], persist, then acknowledge, so a failed write loses nothing (the events
    /// stay in memory, and the capacity limit fails the machine closed if the sink stays broken).
    pub fn acknowledge(&mut self, n: usize) {
        let n = n.min(self.log.len());
        self.log.drain(..n);
    }

    /// Rebuilds a machine from the last event of a durable, already verified log, for the sole
    /// purpose of sealing it after a crash. The state, epoch, sequence number and chain head
    /// continue from `last`; the holder is unknown (nobody is authorised: call
    /// [`Takeover::close`] next) and the timeouts are disarmed. The caller must have verified the
    /// chain up to `last` (`verify_chain`); this constructor trusts it.
    ///
    /// `at_ms` of the events recorded afterwards never goes below `last.at_ms`: the machine clock
    /// is per process, so after a restart it is floored at the previous process's last reading.
    pub fn recover_for_sealing(
        context: &str,
        cfg: Config,
        now: u64,
        last: &Event,
    ) -> Result<Self, Refusal> {
        cfg.validate()?;
        check_text(context, crate::MAX_PRINCIPAL_LEN, false)?;
        if last.to == State::Closed {
            return Err(Refusal::Closed);
        }
        let next_seq = last
            .seq
            .checked_add(1)
            .ok_or(Refusal::InvalidInput("sequence overflow"))?;
        let clock = now.max(last.at_ms);
        Ok(Self {
            cfg,
            state: last.to,
            epoch: last.epoch,
            holder: None,
            taken_at: clock,
            last_input_at: clock,
            clock,
            log: Vec::new(),
            next_seq,
            head: last.hash,
            noise_epoch: 0,
            noise_count: 0,
            suppressed: 0,
        })
    }

    /// How many repeated denials/refusals were counted but not individually recorded.
    pub fn suppressed_records(&self) -> u64 {
        self.suppressed
    }

    fn tick_clock(&mut self, now: u64) -> u64 {
        self.clock = self.clock.max(now);
        self.clock
    }

    fn append(&mut self, op: Op, outcome: Outcome, from: State, actor: &str, detail: &str) {
        self.append_to(op, outcome, from, self.state, actor, detail);
    }

    fn append_to(
        &mut self,
        op: Op,
        outcome: Outcome,
        from: State,
        to: State,
        actor: &str,
        detail: &str,
    ) {
        let detail = if self.suppressed > 0 && matches!(outcome, Outcome::Applied) {
            let note = format!("{detail}; suppressed_records={}", self.suppressed);
            self.suppressed = 0;
            note
        } else {
            detail.to_string()
        };
        let mut e = Event {
            seq: self.next_seq,
            at_ms: self.clock,
            op,
            outcome,
            from,
            to,
            epoch: self.epoch,
            actor: actor.to_string(),
            detail,
            prev: self.head,
            hash: Digest::ZERO,
        };
        e.hash = e.compute_hash();
        self.head = e.hash;
        self.next_seq = self.next_seq.saturating_add(1);
        self.log.push(e);
    }

    /// Records a refusal (rate-limited) and hands it back.
    fn deny(&mut self, op: Op, actor: &str, detail: &str, refusal: Refusal) -> Refusal {
        if self.noise_epoch != self.epoch {
            self.noise_epoch = self.epoch;
            self.noise_count = 0;
        }
        if self.noise_count < NOISE_PER_EPOCH && self.log.len() < self.cfg.max_undrained_events {
            self.noise_count += 1;
            let code = refusal.code().to_string();
            self.append(op, Outcome::Denied(code), self.state, actor, detail);
        } else {
            self.suppressed = self.suppressed.saturating_add(1);
        }
        refusal
    }

    /// Applies a state change: capacity and epoch checks, then the event. Fails closed.
    fn commit(&mut self, op: Op, to: State, actor: &str, detail: &str) -> Result<(), Refusal> {
        let from = self.state;
        let closing = to == State::Closed;
        if !closing && self.log.len() >= self.cfg.max_undrained_events {
            return Err(Refusal::AuditFull);
        }
        if from == to {
            // The table has no self-loops; refuse rather than record a non-transition as one.
            return Err(Refusal::InvalidTransition { from, op });
        }
        if !closing && self.epoch >= EPOCH_LIMIT {
            return Err(Refusal::EpochExhausted);
        }
        let epoch = self.epoch.checked_add(1).ok_or(Refusal::EpochExhausted)?;
        self.state = to;
        self.epoch = epoch;
        if to != State::HumanControl {
            self.holder = None;
        }
        self.append_to(op, Outcome::Applied, from, to, actor, detail);
        Ok(())
    }

    /// Applies elapsed timeouts. Returns the operation that fired, if any.
    pub fn tick(&mut self, now: u64) -> Option<Op> {
        let now = self.tick_clock(now);
        if self.state != State::HumanControl {
            return None;
        }
        let op = if now.saturating_sub(self.taken_at) >= self.cfg.max_takeover_ms {
            Op::MaxDuration
        } else if now.saturating_sub(self.last_input_at) >= self.cfg.idle_timeout_ms {
            Op::IdleTimeout
        } else {
            return None;
        };
        let target = next_state(self.state, op)?;
        let who = self
            .holder
            .as_ref()
            .map(|p| format!("human:{}", p.as_str()));
        let detail = who.unwrap_or_default();
        // If the audit log is full the timeout still has to take effect; closing the gap is more
        // important than the record, so bypass the capacity check for this one transition.
        if self.commit(op, target, "system", &detail).is_err() {
            self.force_handback(op);
        }
        Some(op)
    }

    /// Last-resort revocation when `commit` itself refuses (audit full or epoch exhausted): drop the
    /// human anyway so a timeout can never be blocked by bookkeeping. The state still changes and the
    /// epoch is bumped when possible.
    fn force_handback(&mut self, op: Op) {
        let from = self.state;
        self.state = State::Handback;
        self.holder = None;
        self.epoch = self.epoch.saturating_add(1);
        if self.log.len() < self.cfg.max_undrained_events.saturating_add(8) {
            self.append_to(
                op,
                Outcome::Applied,
                from,
                State::Handback,
                "system",
                "forced",
            );
        }
    }

    /// A human asks to take control.
    pub fn request_takeover(
        &mut self,
        now: u64,
        who: &Principal,
        reason: &str,
    ) -> Result<Grant, Refusal> {
        check_text(reason, MAX_REASON_LEN, true)?;
        self.tick(now);
        let now = self.clock;
        let actor = Actor::Human(who.clone()).label();
        let Some(target) = next_state(self.state, Op::RequestTakeover) else {
            let r = refusal_for(self.state, Op::RequestTakeover);
            return Err(self.deny(Op::RequestTakeover, &actor, reason, r));
        };
        self.commit(Op::RequestTakeover, target, &actor, reason)?;
        self.holder = Some(who.clone());
        self.taken_at = now;
        self.last_input_at = now;
        Ok(self.grant())
    }

    /// The holder hands control back; the agent must then call [`Takeover::agent_request_resume`].
    pub fn release(&mut self, now: u64, who: &Principal) -> Result<(), Refusal> {
        self.tick(now);
        let actor = Actor::Human(who.clone()).label();
        let Some(target) = next_state(self.state, Op::Release) else {
            let r = refusal_for(self.state, Op::Release);
            return Err(self.deny(Op::Release, &actor, "", r));
        };
        if self.holder.as_ref() != Some(who) {
            return Err(self.deny(Op::Release, &actor, "", Refusal::NotHolder));
        }
        self.commit(Op::Release, target, &actor, "")
    }

    /// The agent asks to resume after a handback. In `AgentControl` this just returns the current
    /// grant (idempotent); in `HumanControl` it is refused.
    pub fn agent_request_resume(&mut self, now: u64) -> Result<Grant, Refusal> {
        self.agent_request_resume_with(now, "")
    }

    /// Like [`Takeover::agent_request_resume`], recording `detail` (for example the id of the
    /// credential the agent used) in the event.
    pub fn agent_request_resume_with(&mut self, now: u64, detail: &str) -> Result<Grant, Refusal> {
        check_text(detail, MAX_REASON_LEN, true)?;
        self.tick(now);
        if self.state == State::AgentControl {
            return Ok(self.grant());
        }
        let Some(target) = next_state(self.state, Op::AgentResume) else {
            let r = refusal_for(self.state, Op::AgentResume);
            return Err(self.deny(Op::AgentResume, "agent", detail, r));
        };
        self.commit(Op::AgentResume, target, "agent", detail)?;
        Ok(self.grant())
    }

    /// An operator removes the human holder. The machine goes to `Handback`.
    pub fn force_revoke(
        &mut self,
        now: u64,
        operator: &Principal,
        reason: &str,
    ) -> Result<(), Refusal> {
        check_text(reason, MAX_REASON_LEN, true)?;
        self.tick(now);
        let actor = format!("operator:{}", operator.as_str());
        let Some(target) = next_state(self.state, Op::ForceRevoke) else {
            let r = refusal_for(self.state, Op::ForceRevoke);
            return Err(self.deny(Op::ForceRevoke, &actor, reason, r));
        };
        self.commit(Op::ForceRevoke, target, &actor, reason)
    }

    /// An operator freezes the Computer: nobody may inject until [`Takeover::unsuspend`].
    pub fn suspend(&mut self, now: u64, operator: &Principal, reason: &str) -> Result<(), Refusal> {
        check_text(reason, MAX_REASON_LEN, true)?;
        self.tick(now);
        let actor = format!("operator:{}", operator.as_str());
        let Some(target) = next_state(self.state, Op::Suspend) else {
            let r = refusal_for(self.state, Op::Suspend);
            return Err(self.deny(Op::Suspend, &actor, reason, r));
        };
        self.commit(Op::Suspend, target, &actor, reason)
    }

    /// An operator lifts a suspension. The machine lands in `Handback`: the agent must re-sync.
    pub fn unsuspend(
        &mut self,
        now: u64,
        operator: &Principal,
        reason: &str,
    ) -> Result<(), Refusal> {
        check_text(reason, MAX_REASON_LEN, true)?;
        self.tick(now);
        let actor = format!("operator:{}", operator.as_str());
        let Some(target) = next_state(self.state, Op::Unsuspend) else {
            let r = refusal_for(self.state, Op::Unsuspend);
            return Err(self.deny(Op::Unsuspend, &actor, reason, r));
        };
        self.commit(Op::Unsuspend, target, &actor, reason)
    }

    /// Closes the Computer. Terminal; always allowed from a live state.
    pub fn close(&mut self, now: u64, reason: &str) -> Result<(), Refusal> {
        check_text(reason, MAX_REASON_LEN, true)?;
        self.tick(now);
        let Some(target) = next_state(self.state, Op::Close) else {
            return Err(refusal_for(self.state, Op::Close));
        };
        self.commit(Op::Close, target, "system", reason)
    }

    fn grant(&self) -> Grant {
        Grant {
            epoch: self.epoch,
            state: self.state,
            hard_deadline_ms: (self.state == State::HumanControl)
                .then(|| self.taken_at.saturating_add(self.cfg.max_takeover_ms)),
        }
    }

    /// Records that an input was refused by a rule outside this machine (for example a view-only
    /// token). Rate-limited exactly like refusals decided here, so it cannot flood the log.
    pub fn record_refusal(&mut self, now: u64, actor: &str, code: &'static str) {
        self.tick(now);
        if self.noise_epoch != self.epoch {
            self.noise_epoch = self.epoch;
            self.noise_count = 0;
        }
        if self.noise_count < NOISE_PER_EPOCH && self.log.len() < self.cfg.max_undrained_events {
            self.noise_count += 1;
            self.append(
                Op::InputRefused,
                Outcome::Denied(code.to_string()),
                self.state,
                actor,
                "",
            );
        } else {
            self.suppressed = self.suppressed.saturating_add(1);
        }
    }

    /// Records that token(s) were revoked by `actor` (`detail` names them; never a secret). A note:
    /// it changes neither the state nor the epoch. Not rate-limited as noise (revoking is a rare,
    /// operator-only act that must always be recorded), but bounded: past the capacity limit plus
    /// a small reserve it is counted in the next transition's `suppressed_records` instead.
    pub fn record_token_revoked(&mut self, now: u64, actor: &str, detail: &str) {
        self.tick(now);
        if self.log.len() < self.cfg.max_undrained_events.saturating_add(8) {
            let detail: String = detail.chars().take(MAX_REASON_LEN).collect();
            self.append(
                Op::TokenRevoked,
                Outcome::Applied,
                self.state,
                actor,
                &detail,
            );
        } else {
            self.suppressed = self.suppressed.saturating_add(1);
        }
    }

    /// Records that a setting of the Computer was changed (`Ok`) or that a change was refused
    /// (`Err(code)`, a stable code). `detail` names the fields with their old and new values and
    /// never a secret. A note: it changes neither the state nor the epoch. An applied change is
    /// always recorded (an operator-only act, bounded like token revocation); refusals are
    /// rate-limited like any other refusal so a hostile caller cannot flood the log.
    pub fn record_settings(
        &mut self,
        now: u64,
        actor: &str,
        outcome: Result<(), &'static str>,
        detail: &str,
    ) {
        self.tick(now);
        let detail: String = detail
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_REASON_LEN)
            .collect();
        match outcome {
            Ok(()) => {
                if self.log.len() < self.cfg.max_undrained_events.saturating_add(8) {
                    self.append(
                        Op::SettingsChanged,
                        Outcome::Applied,
                        self.state,
                        actor,
                        &detail,
                    );
                } else {
                    self.suppressed = self.suppressed.saturating_add(1);
                }
            }
            Err(code) => {
                if self.noise_epoch != self.epoch {
                    self.noise_epoch = self.epoch;
                    self.noise_count = 0;
                }
                if self.noise_count < NOISE_PER_EPOCH
                    && self.log.len() < self.cfg.max_undrained_events
                {
                    self.noise_count += 1;
                    self.append(
                        Op::SettingsChanged,
                        Outcome::Denied(code.to_string()),
                        self.state,
                        actor,
                        &detail,
                    );
                } else {
                    self.suppressed = self.suppressed.saturating_add(1);
                }
            }
        }
    }

    /// Changes the takeover timeouts for the rest of this Computer's life (milliseconds, both
    /// positive). Deadlines are computed from the grant time, so a shorter maximum applies to a
    /// takeover already running.
    pub fn set_timeouts(
        &mut self,
        idle_timeout_ms: u64,
        max_takeover_ms: u64,
    ) -> Result<(), Refusal> {
        if idle_timeout_ms == 0 || max_takeover_ms == 0 {
            return Err(Refusal::InvalidInput("timeouts must be positive"));
        }
        self.cfg.idle_timeout_ms = idle_timeout_ms;
        self.cfg.max_takeover_ms = max_takeover_ms;
        Ok(())
    }

    /// The timeouts now in force: (idle, maximum takeover), milliseconds.
    pub fn timeouts(&self) -> (u64, u64) {
        (self.cfg.idle_timeout_ms, self.cfg.max_takeover_ms)
    }

    /// Records that a capability token was minted by `actor` (`detail` names the token id, scope
    /// and lifetime; never the token). A note like [`Takeover::record_token_revoked`]: it changes
    /// neither the state nor the epoch, is always recorded (minting is a rare, security-relevant
    /// act), and is bounded the same way: past the capacity limit plus a small reserve it is
    /// counted in the next transition's `suppressed_records` instead.
    pub fn record_token_minted(&mut self, now: u64, actor: &str, detail: &str) {
        self.tick(now);
        if self.log.len() < self.cfg.max_undrained_events.saturating_add(8) {
            let detail: String = detail.chars().take(MAX_REASON_LEN).collect();
            self.append(
                Op::TokenMinted,
                Outcome::Applied,
                self.state,
                actor,
                &detail,
            );
        } else {
            self.suppressed = self.suppressed.saturating_add(1);
        }
    }

    /// Records a change made to a mobile device (`op` must be one of [`Op::DEVICE_NOTES`]; any
    /// other op is ignored, so this cannot be used to forge a transition). A note like
    /// [`Takeover::record_token_minted`]: it changes neither the state nor the epoch, is always
    /// recorded, and is bounded the same way. `detail` is built by the caller from typed values and
    /// never carries a URL query or typed text.
    pub fn record_device_event(&mut self, now: u64, op: Op, actor: &str, detail: &str) {
        if !Op::DEVICE_NOTES.contains(&op) {
            return;
        }
        self.tick(now);
        if self.log.len() < self.cfg.max_undrained_events.saturating_add(8) {
            let detail: String = detail.chars().take(MAX_REASON_LEN).collect();
            self.append(op, Outcome::Applied, self.state, actor, &detail);
        } else {
            self.suppressed = self.suppressed.saturating_add(1);
        }
    }

    /// Whether `actor` presenting `epoch` could inject right now, without recording anything: a
    /// query, not an attempt. Timeouts are applied first, as in [`Takeover::authorize_input`]. The
    /// answer is a snapshot: only the decision made under the injector's lock is authoritative.
    pub fn check_input(&mut self, now: u64, actor: &Actor, epoch: Epoch) -> Result<(), Refusal> {
        self.tick(now);
        self.verdict(actor, epoch)
    }

    /// Decides whether `actor` may inject input right now, presenting fencing token `epoch`.
    ///
    /// Timeouts are applied first, so an expired takeover is refused even if [`Takeover::tick`] was
    /// never called. A human's accepted input counts as activity for the idle timeout.
    ///
    /// The caller must perform the injection *while still holding whatever lock guards this
    /// machine*, otherwise a transition could slip between the decision and the injection.
    pub fn authorize_input(
        &mut self,
        now: u64,
        actor: &Actor,
        epoch: Epoch,
    ) -> Result<(), Refusal> {
        let now = {
            self.tick(now);
            self.clock
        };
        let verdict = self.verdict(actor, epoch);
        match verdict {
            Ok(()) => {
                if matches!(actor, Actor::Human(_)) {
                    self.last_input_at = now;
                }
                Ok(())
            }
            Err(r) => {
                let detail = format!("presented_epoch={epoch}");
                Err(self.deny(Op::InputRefused, &actor.label(), &detail, r))
            }
        }
    }

    fn verdict(&self, actor: &Actor, epoch: Epoch) -> Result<(), Refusal> {
        match (self.state, actor) {
            (State::Closed, _) => Err(Refusal::Closed),
            (State::Suspended, _) => Err(Refusal::Suspended),
            (State::Handback, Actor::Agent) => Err(Refusal::PendingResync),
            (State::Handback, Actor::Human(_)) => Err(Refusal::NotHolder),
            (State::AgentControl, Actor::Human(_)) => Err(Refusal::AgentHolds),
            (State::HumanControl, Actor::Agent) => Err(Refusal::HumanHolds),
            (State::AgentControl, Actor::Agent) => self.check_epoch(epoch),
            (State::HumanControl, Actor::Human(p)) => {
                if self.holder.as_ref() != Some(p) {
                    return Err(Refusal::NotHolder);
                }
                self.check_epoch(epoch)
            }
        }
    }

    fn check_epoch(&self, presented: Epoch) -> Result<(), Refusal> {
        if presented == self.epoch {
            Ok(())
        } else {
            Err(Refusal::StaleEpoch {
                presented,
                current: self.epoch,
            })
        }
    }

    /// Test hook: a machine whose epoch is close to exhaustion.
    #[cfg(test)]
    pub(crate) fn set_epoch_for_test(&mut self, epoch: Epoch) {
        self.epoch = epoch;
    }
}
