//! The touch lane of a mobile Computer: the one touch injector of the device, the fence that cancels
//! a gesture when its grant ends, and the adapter that turns a viewer's RFB pointer and keys into
//! touch frames and key events.
//!
//! The lane is shared by the human (`Computer::human_input` through [`RfbTouchAdapter`], and
//! `Computer::human_touch` for multi-touch) and the agent ([`crate::AgentTouch`]). It lives behind
//! the Computer's one lock: every method that reaches it is called with that lock held, in that
//! order (Computer lock, then lane lock), so a takeover cannot land between an authorisation and the
//! frame it authorised.

use computer_mobile_core::keys::{keysym_action, KeyAction};
use computer_rfb::{InputSink, SinkError as RfbSinkError};
use computer_takeover::input::{
    Holder, InputOutcome, KeyEvent, Phase, Pointer, SinkError, TouchFence, TouchFrame, TouchSink,
    Verdict,
};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

pub(crate) type SharedLane = Arc<Mutex<Lane>>;

pub(crate) fn lane_lock(l: &Mutex<Lane>) -> MutexGuard<'_, Lane> {
    // A poisoned lane is still the best record of what is down; cancelling must keep working.
    l.lock().unwrap_or_else(|p| p.into_inner())
}

/// Packs a size into the atomic the Computer keeps for the live display.
pub(crate) fn pack_size(w: u16, h: u16) -> u32 {
    (u32::from(w) << 16) | u32::from(h)
}

pub(crate) fn unpack_size(v: u32) -> (u16, u16) {
    ((v >> 16) as u16, (v & 0xffff) as u16)
}

pub(crate) struct Lane {
    sink: Box<dyn TouchSink>,
    fence: TouchFence,
    /// Set by `Computer::human_input` around one injection, after the arbiter permitted it.
    ctx: Option<(Holder, Verdict)>,
    seq: u32,
    size: Arc<AtomicU32>,
}

impl Lane {
    pub(crate) fn new(sink: Box<dyn TouchSink>, size: Arc<AtomicU32>) -> Self {
        Self {
            sink,
            fence: TouchFence::new(),
            ctx: None,
            seq: 0,
            size,
        }
    }

    pub(crate) fn set_ctx(&mut self, ctx: Option<(Holder, Verdict)>) {
        self.ctx = ctx;
    }

    pub(crate) fn apply(
        &mut self,
        frame: &TouchFrame,
        holder: Holder,
        verdict: Verdict,
    ) -> Result<InputOutcome, SinkError> {
        self.fence.apply(self.sink.as_mut(), frame, holder, verdict)
    }

    pub(crate) fn key(&mut self, ev: &KeyEvent) -> Result<InputOutcome, SinkError> {
        self.sink.key(ev)
    }

    pub(crate) fn cancel_all(&mut self) {
        self.fence.cancel_all(self.sink.as_mut());
    }

    pub(crate) fn cancel_if_stale(&mut self, epoch: u64) -> bool {
        self.fence.cancel_if_stale(self.sink.as_mut(), epoch)
    }

    fn next_seq(&mut self) -> u32 {
        self.seq = self.seq.wrapping_add(1);
        self.seq
    }
}

/// Turns RFB pointer and key events into touch and key input on the lane. Only usable inside
/// `Computer::human_input`, which sets the lane's context after the arbiter has permitted the
/// event; with no context every event is refused.
pub(crate) struct RfbTouchAdapter {
    pub(crate) lane: SharedLane,
}

/// What the RFB layer should do with the outcome of one injection.
fn settle(r: Result<InputOutcome, SinkError>) -> Result<(), RfbSinkError> {
    match r {
        Ok(InputOutcome::Delivered | InputOutcome::NoGesture) => Ok(()),
        Ok(InputOutcome::Failed | InputOutcome::Unsupported) => Ok(()),
        Ok(InputOutcome::ChannelDown) => Err(RfbSinkError::Fatal("device channel is down".into())),
        Ok(InputOutcome::NotBooted) => Err(RfbSinkError::Fatal("device is not booted".into())),
        Err(SinkError::Refused) => Err(RfbSinkError::Refused),
        Err(SinkError::Invalid(_)) => Ok(()),
        Err(SinkError::Fatal(m)) => Err(RfbSinkError::Fatal(m)),
    }
}

impl InputSink for RfbTouchAdapter {
    fn key(&mut self, down: bool, keysym: u32) -> Result<(), RfbSinkError> {
        let mut l = lane_lock(&self.lane);
        if l.ctx.is_none() {
            return Err(RfbSinkError::Refused);
        }
        let ev = match keysym_action(keysym) {
            None => return Ok(()),
            Some(KeyAction::Nav(k)) => KeyEvent::Keycode {
                code: k.keycode(),
                down,
            },
            Some(KeyAction::Keycode(code)) => KeyEvent::Keycode { code, down },
            // Text is typed once, on the press.
            Some(KeyAction::Text(_)) if !down => return Ok(()),
            Some(KeyAction::Text(c)) => KeyEvent::Text(c),
        };
        settle(l.key(&ev))
    }

    fn pointer(&mut self, buttons: u8, x: u16, y: u16) -> Result<(), RfbSinkError> {
        let mut l = lane_lock(&self.lane);
        let Some((holder, verdict)) = l.ctx else {
            return Err(RfbSinkError::Refused);
        };
        let want = buttons & 1 != 0;
        let down = l.fence.down_ids().contains(&0);
        let phase = match (down, want) {
            (false, true) => Phase::Down,
            (true, true) => Phase::Move,
            (true, false) => Phase::Up,
            // Hovering: a touch screen has no hover.
            (false, false) => return Ok(()),
        };
        let (w, h) = unpack_size(l.size.load(Ordering::Acquire));
        let unit = |v: u16, size: u16| ((f32::from(v) + 0.5) / f32::from(size.max(1))).min(1.0);
        let seq = l.next_seq();
        let frame = TouchFrame::new(seq, vec![Pointer::new(0, unit(x, w), unit(y, h), phase)]);
        settle(l.apply(&frame, holder, verdict))
    }

    fn release_all(&mut self) {
        lane_lock(&self.lane).cancel_all();
    }
}
