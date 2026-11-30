//! Touch, device operations and the UI tree, as methods of [`Computer`] and [`AgentHandle`].
//!
//! A child module of `computer` so that it shares the one lock and the private `Core`. The rules
//! are the desktop's, applied to a device with fingers:
//!
//! * the decision to inject and the injection happen under the Computer's lock, with the fence
//!   (`computer_takeover::input`) cancelling a gesture whose grant ended;
//! * a `view` token never injects (the event is dropped and audited as `view_only`);
//! * device operations (rotate, install, open URL, clear state, network) are decided under the lock,
//!   run **outside** it (an install takes seconds and a device can hang; the tick's wedge detector
//!   is for sub-second injections), and recorded after, as their own audit kinds. They are never
//!   atomic with a takeover: one decided just before a takeover may finish just after it, and the
//!   event's epoch says which side it landed on.

use super::{lock, AgentHandle, Computer, Shared};
use crate::capability::{Scope, TokenError, Verified};
use crate::lane::{lane_lock, pack_size};
use computer_mobile::{DeviceError, DeviceOp, DeviceReceipt, NetworkState, TreeError, UiTree};
use computer_takeover::input::{
    Holder, InputOutcome, KeyEvent, SinkError, TouchFrame, TouchSink, Verdict,
};
use computer_takeover::{Actor, Epoch, Flush, Op, Principal, Refusal};
use std::fmt;
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// A stable number for a token id, used by the fence to tell holders apart.
pub(super) fn holder_key(id: &str) -> u64 {
    u64::from_str_radix(id, 16).unwrap_or_else(|_| {
        // FNV-1a: any stable function will do; ids are 16 hex digits in practice.
        id.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
        })
    })
}

/// Why a touch frame did not reach the device.
#[derive(Debug, PartialEq, Eq)]
pub enum TouchError {
    /// The token's scope is view-only (or operator): the frame was dropped and logged.
    ViewOnly,
    /// The arbiter refused (not the holder, stale epoch, ...).
    Refused(Refusal),
    /// The token is no longer valid.
    Token(TokenError),
    /// The Computer is closed.
    Closed,
    /// This Computer has no touch device (it is a desktop).
    NoTouchDevice,
    /// The injector refused or failed.
    Sink(SinkError),
}

impl fmt::Display for TouchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TouchError::ViewOnly => f.write_str("view_only"),
            TouchError::Refused(r) => write!(f, "refused: {r}"),
            TouchError::Token(e) => write!(f, "token: {e}"),
            TouchError::Closed => f.write_str("closed"),
            TouchError::NoTouchDevice => f.write_str("no touch device"),
            TouchError::Sink(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for TouchError {}

/// Why a device operation did not happen (or was not confirmed).
#[derive(Debug, PartialEq, Eq)]
pub enum DeviceOpError {
    /// The token's scope is view-only: dropped and logged.
    ViewOnly,
    /// The arbiter refused.
    Refused(Refusal),
    /// The token is no longer valid.
    Token(TokenError),
    /// The Computer is closed.
    Closed,
    /// This Computer has no device control plane (it is a desktop).
    NoDevice,
    /// The device failed or did not confirm.
    Device(DeviceError),
}

impl fmt::Display for DeviceOpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeviceOpError::ViewOnly => f.write_str("view_only"),
            DeviceOpError::Refused(r) => write!(f, "refused: {r}"),
            DeviceOpError::Token(e) => write!(f, "token: {e}"),
            DeviceOpError::Closed => f.write_str("closed"),
            DeviceOpError::NoDevice => f.write_str("no device"),
            DeviceOpError::Device(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for DeviceOpError {}

fn op_kind(op: &DeviceOp) -> Op {
    match op {
        DeviceOp::Rotate(_) => Op::DeviceRotated,
        DeviceOp::Install(_) => Op::AppInstalled,
        DeviceOp::OpenUrl(_) => Op::UrlOpened,
        DeviceOp::ClearState(_) => Op::StateCleared,
        DeviceOp::SetNetwork { .. } => Op::NetworkSet,
    }
}

/// Who asks for a device operation.
enum Who<'a> {
    Human(&'a Verified),
    Agent(Epoch),
}

impl Computer {
    /// Injects a multi-touch frame from the human holder. Requires a `control` token that holds the
    /// takeover and presents its epoch; the scope check, the arbiter decision and the injection are
    /// one critical section. A `view` token's frame is dropped and audited as `view_only`.
    pub fn human_touch(
        &self,
        token: &Verified,
        frame: &TouchFrame,
    ) -> Result<InputOutcome, TouchError> {
        let sh = &self.shared;
        let mut c = lock(&sh.core);
        if c.closed.is_some() {
            return Err(TouchError::Closed);
        }
        let now = self.now();
        if let Err(e) = c.tokens.check_live(&token.id, now) {
            self.release_dead_holder(&mut c);
            let _ = c.flush_audit(Flush::Transition);
            return Err(TouchError::Token(e));
        }
        if token.scope != Scope::Control {
            c.machine
                .record_refusal(now, &format!("viewer:{}", token.id), "view_only");
            sh.metrics
                .view_input_dropped
                .fetch_add(1, Ordering::Relaxed);
            return Err(TouchError::ViewOnly);
        }
        let Ok(who) = Principal::new(token.id.clone()) else {
            return Err(TouchError::Token(TokenError::Malformed));
        };
        let Some(lane) = c.touch.clone() else {
            return Err(TouchError::NoTouchDevice);
        };
        let grant = c.grants.get(&token.id).copied().unwrap_or(0);
        let verdict = c.machine.authorize_input(now, &Actor::Human(who), grant);
        c.sync_human();
        let holder = Holder::Human(holder_key(&token.id));
        let permit = match verdict {
            Ok(()) => Verdict::Permit {
                epoch: c.machine.epoch(),
            },
            Err(r) => {
                sh.metrics
                    .human_input_refused
                    .fetch_add(1, Ordering::Relaxed);
                // The holder's own refused frame ends their gesture; a stranger's never does.
                let _ = lane_lock(&lane).apply(frame, holder, Verdict::Deny);
                return Err(TouchError::Refused(r));
            }
        };
        c.last_activity_ms = now;
        sh.injecting_since.store(now + 1, Ordering::SeqCst);
        let r = lane_lock(&lane).apply(frame, holder, permit);
        sh.injecting_since.store(0, Ordering::SeqCst);
        match r {
            Ok(o) => {
                if o == InputOutcome::Delivered {
                    sh.metrics
                        .human_input_accepted
                        .fetch_add(1, Ordering::Relaxed);
                }
                Ok(o)
            }
            Err(SinkError::Refused) => Err(TouchError::Refused(Refusal::NotHolder)),
            Err(e) => Err(TouchError::Sink(e)),
        }
    }

    /// Performs a device operation for the human holder. Requires a `control` token that holds the
    /// takeover; `view` is dropped and audited. See the module docs for what "gated" does and does
    /// not mean here.
    pub fn human_device_op(
        &self,
        token: &Verified,
        op: &DeviceOp,
    ) -> Result<DeviceReceipt, DeviceOpError> {
        run_device_op(&self.shared, Who::Human(token), op)
    }

    /// Performs a device operation for a remote agent. Requires an `agent` token and the fencing
    /// epoch the agent was granted (`agent/resume`, `agent/guard`); the decision is made under the
    /// Computer's lock with that epoch, like an in-process [`AgentHandle`] action.
    pub fn agent_device_op(
        &self,
        token: &Verified,
        epoch: Epoch,
        op: &DeviceOp,
    ) -> Result<DeviceReceipt, DeviceOpError> {
        if token.scope != Scope::Agent {
            return Err(DeviceOpError::Token(TokenError::WrongScope));
        }
        {
            let c = lock(&self.shared.core);
            if let Err(e) = c.tokens.check_live(&token.id, self.now()) {
                return Err(DeviceOpError::Token(e));
            }
        }
        run_device_op(&self.shared, Who::Agent(epoch), op)
    }

    /// The Computer's screen reader, run now. May take seconds; never called under the lock.
    pub fn ui_tree(&self) -> Result<UiTree, TreeError> {
        let src = {
            let c = lock(&self.shared.core);
            if c.closed.is_some() {
                return Err(TreeError::Unavailable("the Computer is closed".into()));
            }
            c.tree.clone()
        };
        src.ok_or(TreeError::Unsupported)?.dump()
    }
}

impl AgentHandle {
    /// A touch injector for the agent: every frame is authorised with the handle's epoch under the
    /// Computer's lock, and a gesture the agent started is cancelled on the device when the
    /// agent's grant ends. Hand it to `computer-mobile::action`.
    pub fn touch_sink(&self) -> AgentTouch {
        AgentTouch {
            agent: self.clone(),
        }
    }

    /// Performs a device operation for the agent. Authorised with the handle's epoch.
    pub fn device_op(&self, op: &DeviceOp) -> Result<DeviceReceipt, DeviceOpError> {
        run_device_op(&self.shared, Who::Agent(self.epoch()), op)
    }
}

/// The agent's touch injector (see [`AgentHandle::touch_sink`]).
pub struct AgentTouch {
    agent: AgentHandle,
}

impl AgentTouch {
    /// Authorises one agent action and runs `f` on the lane under the verdict, all under the lock.
    fn guarded<R>(
        &self,
        f: impl FnOnce(&mut crate::lane::Lane, Verdict) -> R,
    ) -> Result<R, SinkError> {
        let sh = &self.agent.shared;
        let mut c = lock(&sh.core);
        if c.closed.is_some() {
            return Err(SinkError::Fatal("the Computer is closed".into()));
        }
        let Some(lane) = c.touch.clone() else {
            return Err(SinkError::Fatal("this Computer has no touch device".into()));
        };
        let now = sh.clock.now_ms();
        let verdict = c
            .machine
            .authorize_input(now, &Actor::Agent, self.agent.epoch());
        c.sync_human();
        let v = match verdict {
            Ok(()) => {
                c.last_activity_ms = now;
                sh.metrics.agent_accepted.fetch_add(1, Ordering::Relaxed);
                Verdict::Permit {
                    epoch: c.machine.epoch(),
                }
            }
            Err(_) => {
                sh.metrics.agent_refused.fetch_add(1, Ordering::Relaxed);
                Verdict::Deny
            }
        };
        sh.injecting_since.store(now + 1, Ordering::SeqCst);
        let r = f(&mut lane_lock(&lane), v);
        sh.injecting_since.store(0, Ordering::SeqCst);
        Ok(r)
    }
}

impl TouchSink for AgentTouch {
    fn touch(&mut self, f: &TouchFrame) -> Result<InputOutcome, SinkError> {
        self.guarded(|lane, v| lane.apply(f, Holder::Agent, v))?
    }

    fn key(&mut self, k: &KeyEvent) -> Result<InputOutcome, SinkError> {
        self.guarded(|lane, v| match v {
            Verdict::Permit { .. } => lane.key(k),
            Verdict::Deny => Err(SinkError::Refused),
        })?
    }

    fn release_all(&mut self) {
        // Cancelling is always allowed: it needs no authority, it gives one up.
        let c = lock(&self.agent.shared.core);
        if let Some(l) = &c.touch {
            lane_lock(l).cancel_all();
        }
    }
}

fn run_device_op(
    sh: &Arc<Shared>,
    who: Who<'_>,
    op: &DeviceOp,
) -> Result<DeviceReceipt, DeviceOpError> {
    // 1. Decide, under the lock.
    let (ctl, actor_label) = {
        let mut c = lock(&sh.core);
        if c.closed.is_some() {
            return Err(DeviceOpError::Closed);
        }
        let now = sh.clock.now_ms();
        let (actor, epoch) = match &who {
            Who::Human(token) => {
                if let Err(e) = c.tokens.check_live(&token.id, now) {
                    return Err(DeviceOpError::Token(e));
                }
                if token.scope != Scope::Control {
                    c.machine
                        .record_refusal(now, &format!("viewer:{}", token.id), "view_only");
                    sh.metrics
                        .view_input_dropped
                        .fetch_add(1, Ordering::Relaxed);
                    return Err(DeviceOpError::ViewOnly);
                }
                let Ok(p) = Principal::new(token.id.clone()) else {
                    return Err(DeviceOpError::Token(TokenError::Malformed));
                };
                (
                    Actor::Human(p),
                    c.grants.get(&token.id).copied().unwrap_or(0),
                )
            }
            Who::Agent(epoch) => (Actor::Agent, *epoch),
        };
        let verdict = c.machine.authorize_input(now, &actor, epoch);
        c.sync_human();
        if let Err(r) = verdict {
            match actor {
                Actor::Agent => sh.metrics.agent_refused.fetch_add(1, Ordering::Relaxed),
                Actor::Human(_) => sh
                    .metrics
                    .human_input_refused
                    .fetch_add(1, Ordering::Relaxed),
            };
            return Err(DeviceOpError::Refused(r));
        }
        c.last_activity_ms = now;
        let Some(ctl) = c.device.clone() else {
            return Err(DeviceOpError::NoDevice);
        };
        if matches!(op, DeviceOp::Rotate(_)) {
            // Positions are converted with the live display: no finger may be down across a change.
            c.release_touch();
        }
        (ctl, actor.label())
    };

    // 2. Run, outside the lock.
    let result = ctl.apply(op);

    // 3. Record, under the lock.
    let mut c = lock(&sh.core);
    let now = sh.clock.now_ms();
    let mut detail = op.audit_detail();
    let mut outcome = result;
    if let DeviceOp::SetNetwork { offline: want } = op {
        // The toggle counts only when the read-back agrees; anything else is "unavailable".
        let confirmed = matches!(
            &outcome,
            Ok(DeviceReceipt::Network(NetworkState { offline })) if offline == want
        );
        match &outcome {
            Ok(_) | Err(DeviceError::Unconfirmed) => {
                detail.push_str(&format!(" confirmed={confirmed}"));
                if !confirmed {
                    outcome = Err(DeviceError::Unconfirmed);
                }
            }
            Err(_) => {}
        }
    }
    if let (Ok(DeviceReceipt::Display(info)), DeviceOp::Rotate(_)) = (&outcome, op) {
        sh.size
            .store(pack_size(info.width, info.height), Ordering::Release);
    }
    let record = outcome.is_ok() || matches!(outcome, Err(DeviceError::Unconfirmed));
    if record && c.closed.is_none() {
        c.machine
            .record_device_event(now, op_kind(op), &actor_label, &detail);
        let _ = c.flush_audit(Flush::Transition);
    }
    outcome.map_err(DeviceOpError::Device)
}
