//! [`DurableAudit`]: the [`AuditHook`] that turns a `Takeover`'s in-memory events into a durable,
//! anchored record.
//!
//! Called by the Computer under its lock, so it must be quick: a local `fsync`ed append and a local
//! anchor append. Network sinks never run here; [`crate::Replicator`] ships the local files off-box
//! from its own thread.
//!
//! Failure policy: a failed write leaves the events in the machine's memory and retries on the next
//! flush (`Degraded`); once a failure has lasted `fail_grace` the hook says `Fatal` and the Computer
//! closes rather than run unaudited. The machine's own capacity limit is the second backstop.

use crate::anchor::{Anchor, AnchorPolicy, AnchorSink, AnchorTrigger, SignedAnchor};
use crate::error::AuditError;
use crate::keys::KeyProvider;
use crate::sink::{AuditSink, Tail};
use crate::util::WallClock;
use computer_takeover::{AnchorSummary, AuditHook, Event, Flush, HookError, Op, State, Takeover};
use std::sync::Arc;
use std::time::Duration;

/// Slack added to `every_n_events` in the `max-unanchored` promise: refusals recorded between two
/// flushes are not anchored individually.
const PROMISE_SLACK: u64 = 32;

/// Configuration of the durable pipeline.
#[derive(Clone, Debug)]
pub struct DurableConfig {
    /// When anchors are published.
    pub policy: AnchorPolicy,
    /// How long persisting may keep failing before the hook reports [`HookError::Fatal`].
    pub fail_grace: Duration,
}

impl Default for DurableConfig {
    fn default() -> Self {
        Self {
            policy: AnchorPolicy::default(),
            fail_grace: Duration::from_secs(60),
        }
    }
}

/// See the module documentation.
pub struct DurableAudit {
    context: String,
    sink: Box<dyn AuditSink>,
    anchors: Box<dyn AnchorSink>,
    key: Arc<dyn KeyProvider>,
    cfg: DurableConfig,
    wall: Arc<dyn WallClock>,
    newest: Option<SignedAnchor>,
    pending: Option<SignedAnchor>,
    last_anchor_wall: u64,
    transition_since_anchor: bool,
    fail_since: Option<u64>,
}

impl std::fmt::Debug for DurableAudit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DurableAudit")
            .field("context", &self.context)
            .field("newest_anchor", &self.newest.as_ref().map(|a| a.anchor.seq))
            .finish_non_exhaustive()
    }
}

fn is_fatal(e: &AuditError) -> bool {
    matches!(
        e,
        AuditError::Poisoned
            | AuditError::Discontinuity { .. }
            | AuditError::Chain { .. }
            | AuditError::AnchorConflict { .. }
            | AuditError::TamperSuspected(_)
            | AuditError::Quarantined(_)
            | AuditError::Locked { .. }
    )
}

impl DurableAudit {
    /// The pipeline for a brand-new Computer: both the log and the anchor series must be empty
    /// (a leftover record under the same id is refused, never extended).
    pub fn create(
        context: &str,
        sink: Box<dyn AuditSink>,
        anchors: Box<dyn AnchorSink>,
        key: Arc<dyn KeyProvider>,
        cfg: DurableConfig,
        wall: Arc<dyn WallClock>,
    ) -> Result<Self, AuditError> {
        crate::sink::validate_context(context)?;
        if sink.tail().next_seq != 0 || !anchors.read_all()?.is_empty() {
            return Err(AuditError::AlreadyExists(context.into()));
        }
        Ok(Self::assemble(context, sink, anchors, key, cfg, wall, None))
    }

    /// The pipeline positioned at the end of an existing, already verified record (see
    /// [`crate::recover_and_seal`]).
    pub fn resume(
        context: &str,
        sink: Box<dyn AuditSink>,
        anchors: Box<dyn AnchorSink>,
        key: Arc<dyn KeyProvider>,
        cfg: DurableConfig,
        wall: Arc<dyn WallClock>,
    ) -> Result<Self, AuditError> {
        let newest = anchors.read_all()?.pop();
        Ok(Self::assemble(
            context, sink, anchors, key, cfg, wall, newest,
        ))
    }

    fn assemble(
        context: &str,
        sink: Box<dyn AuditSink>,
        anchors: Box<dyn AnchorSink>,
        key: Arc<dyn KeyProvider>,
        cfg: DurableConfig,
        wall: Arc<dyn WallClock>,
        newest: Option<SignedAnchor>,
    ) -> Self {
        let now = wall.now_ms();
        Self {
            context: context.to_string(),
            sink,
            anchors,
            key,
            cfg,
            wall,
            newest,
            pending: None,
            last_anchor_wall: now,
            transition_since_anchor: false,
            fail_since: None,
        }
    }

    fn anchored_size(&self) -> u64 {
        self.newest.as_ref().map_or(0, |a| a.anchor.size)
    }

    fn sealed(&self) -> bool {
        self.newest
            .as_ref()
            .is_some_and(|a| a.anchor.trigger == AnchorTrigger::Final)
    }

    /// Publishes the signed-but-unpublished anchor, if there is one.
    fn publish_pending(&mut self) -> Result<(), AuditError> {
        if let Some(p) = self.pending.take() {
            if let Err(e) = self.anchors.publish(&p) {
                self.pending = Some(p);
                return Err(e);
            }
            self.last_anchor_wall = self.wall.now_ms();
            self.transition_since_anchor = false;
            self.newest = Some(p);
        }
        Ok(())
    }

    fn make_anchor(
        &mut self,
        tail: &Tail,
        last: &Event,
        trigger: AnchorTrigger,
    ) -> Result<(), AuditError> {
        let prev = self.newest.as_ref();
        let now = self.wall.now_ms();
        let anchor = Anchor {
            computer: self.context.clone(),
            size: tail.next_seq,
            head: tail.head,
            seq: prev.map_or(0, |p| p.anchor.seq + 1),
            epoch: last.epoch,
            state: last.to,
            // Never earlier than the previous anchor, even if the wall clock stepped back.
            time_ms: prev.map_or(now, |p| now.max(p.anchor.time_ms)),
            trigger,
            prev: prev.map(|p| p.anchor.digest()),
            max_unanchored: self.cfg.policy.every_n_events.saturating_add(PROMISE_SLACK),
        };
        self.pending = Some(SignedAnchor::sign(anchor, self.key.as_ref())?);
        self.publish_pending()
    }

    /// Decides whether an anchor is due and publishes it.
    fn anchor_if_due(&mut self, why: Flush) -> Result<(), AuditError> {
        self.publish_pending()?;
        if self.sealed() {
            return Ok(());
        }
        let tail = self.sink.tail();
        let Some(last) = self.sink.last_event() else {
            return Ok(());
        };
        let behind = tail.next_seq.saturating_sub(self.anchored_size());
        let now = self.wall.now_ms();
        let trigger = if why == Flush::Seal && last.to == State::Closed {
            Some(AnchorTrigger::Final)
        } else if self.newest.is_none() {
            // The very first anchor commits to the record's existence.
            Some(AnchorTrigger::Transition)
        } else if behind == 0 {
            None
        } else if self.cfg.policy.on_transition && self.transition_since_anchor {
            Some(AnchorTrigger::Transition)
        } else if behind >= self.cfg.policy.every_n_events {
            Some(AnchorTrigger::EveryN)
        } else if why == Flush::Periodic
            && now.saturating_sub(self.last_anchor_wall)
                >= u64::try_from(self.cfg.policy.interval.as_millis()).unwrap_or(u64::MAX)
        {
            Some(AnchorTrigger::Periodic)
        } else {
            None
        };
        match trigger {
            Some(t) => self.make_anchor(&tail, &last, t),
            None => Ok(()),
        }
    }

    fn note_result(&mut self, r: Result<(), AuditError>) -> Result<(), HookError> {
        let now = self.wall.now_ms();
        match r {
            Ok(()) => {
                self.fail_since = None;
                Ok(())
            }
            Err(e) => {
                let since = *self.fail_since.get_or_insert(now);
                let grace = u64::try_from(self.cfg.fail_grace.as_millis()).unwrap_or(u64::MAX);
                if is_fatal(&e) || now.saturating_sub(since) >= grace {
                    Err(HookError::Fatal(e.to_string()))
                } else {
                    Err(HookError::Degraded(e.to_string()))
                }
            }
        }
    }

    /// Publishes the final anchor for a record that already ends in its `Close` event (a crash
    /// between the event and the anchor).
    pub fn seal_existing(&mut self) -> Result<(), AuditError> {
        self.anchor_if_due(Flush::Seal)
    }

    /// The newest published anchor.
    pub fn newest_anchor(&self) -> Option<&SignedAnchor> {
        self.newest.as_ref()
    }

    /// Where the durable log ends.
    pub fn tail(&self) -> Tail {
        self.sink.tail()
    }
}

impl AuditHook for DurableAudit {
    fn flush(&mut self, machine: &mut Takeover, why: Flush) -> Result<(), HookError> {
        let batch = machine.events().to_vec();
        let mut result = Ok(());
        if !batch.is_empty() {
            match self.sink.append(&batch) {
                Ok(()) => {
                    machine.acknowledge(batch.len());
                    if batch
                        .iter()
                        .any(|e| e.from != e.to || e.op == Op::TokenRevoked)
                    {
                        self.transition_since_anchor = true;
                    }
                }
                Err(e) => result = Err(e),
            }
        }
        if result.is_ok() {
            result = self.anchor_if_due(why);
        }
        self.note_result(result)
    }

    fn persisted(&self) -> Result<Vec<Event>, HookError> {
        self.sink
            .read_all()
            .map_err(|e| HookError::Degraded(e.to_string()))
    }

    fn last_anchor(&self) -> Option<AnchorSummary> {
        self.newest.as_ref().map(|a| AnchorSummary {
            seq: a.anchor.seq,
            size: a.anchor.size,
            head: a.anchor.head,
            wall_ms: a.anchor.time_ms,
            sealed: a.anchor.trigger == AnchorTrigger::Final,
        })
    }
}
