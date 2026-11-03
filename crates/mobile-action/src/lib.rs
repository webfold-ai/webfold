//! The agent face for touch devices, the counterpart of `atspi-perception::x11`.
//!
//! An [`Actor`] turns an intent (tap here, swipe there, press Back, type this) into a timed
//! sequence of [`computer_takeover::input::TouchFrame`]s from `computer-mobile-core` and sends **every frame**
//! through a [`TouchSink`]. In a Computer that sink is `computer-session`'s `AgentTouch`, so each
//! frame is authorised under the Computer's lock with the agent's fencing epoch. There is no
//! shortcut: nothing here ever uses `adb input swipe`, which would run a whole gesture inside the
//! device where no takeover could cut it short.
//!
//! What the actor does when the gate says no is the point of the crate: the first refusal ends the
//! gesture, the rest of its frames are **not sent**, the sink is told to release, and the report
//! says how far it got. A device that stops answering does the same.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

use computer_mobile_core::gesture::{self, Direction, Easing, Gesture, GestureError, Pt};
use computer_mobile_core::keys::NavKey;
use computer_mobile_core::Node;
use computer_takeover::input::{InputOutcome, KeyEvent, SinkError, TouchSink};
use std::time::{Duration, Instant};

/// Longest text typed in one call.
pub const MAX_TEXT_CHARS: usize = 1024;

/// Waits until a gesture frame is due.
pub trait Pacer {
    /// Returns when `at_ms` milliseconds have passed since the gesture began.
    fn wait_until(&mut self, at_ms: u32);
}

/// Sleeps to the frame times (60 Hz moves reach the device 60 times a second).
pub struct RealtimePacer {
    start: Option<Instant>,
}

impl RealtimePacer {
    /// A pacer for one gesture.
    pub fn new() -> Self {
        Self { start: None }
    }
}

impl Default for RealtimePacer {
    fn default() -> Self {
        Self::new()
    }
}

impl Pacer for RealtimePacer {
    fn wait_until(&mut self, at_ms: u32) {
        let start = *self.start.get_or_insert_with(Instant::now);
        let due = start + Duration::from_millis(u64::from(at_ms));
        if let Some(left) = due.checked_duration_since(Instant::now()) {
            std::thread::sleep(left);
        }
    }
}

/// Sends frames as fast as the gate takes them (tests, and devices that pace themselves).
pub struct NoPacer;

impl Pacer for NoPacer {
    fn wait_until(&mut self, _at_ms: u32) {}
}

/// How a gesture ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Every frame was delivered.
    Completed,
    /// The gate refused a frame (a takeover, a suspension, a revoked grant). The remaining frames
    /// were not sent and anything that was down has been cancelled.
    Refused,
    /// The gate dropped a frame because the gesture was no longer alive (it was cancelled by a
    /// transition between two of our frames).
    Interrupted,
    /// The device answered something other than `Delivered`.
    Device(InputOutcome),
    /// The frame was malformed or the sink broke.
    Error(String),
}

/// What happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// Frames the gate accepted.
    pub frames_delivered: usize,
    /// Frames the gesture had.
    pub frames_total: usize,
    /// How it ended.
    pub outcome: Outcome,
}

impl Report {
    /// True when the whole gesture reached the device.
    pub fn completed(&self) -> bool {
        self.outcome == Outcome::Completed
    }
}

/// Why an intent could not even start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionError {
    /// A parameter is out of range.
    Invalid(GestureError),
    /// Text longer than [`MAX_TEXT_CHARS`], or with a control character.
    BadText,
}

impl From<GestureError> for ActionError {
    fn from(e: GestureError) -> Self {
        ActionError::Invalid(e)
    }
}

impl std::fmt::Display for ActionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ActionError::Invalid(e) => write!(f, "{e}"),
            ActionError::BadText => f.write_str("text is too long or has a control character"),
        }
    }
}

impl std::error::Error for ActionError {}

/// Drives one touch sink.
pub struct Actor<'a> {
    sink: &'a mut dyn TouchSink,
    pacer: &'a mut dyn Pacer,
}

impl<'a> Actor<'a> {
    /// An actor on `sink`, paced by `pacer`.
    pub fn new(sink: &'a mut dyn TouchSink, pacer: &'a mut dyn Pacer) -> Self {
        Self { sink, pacer }
    }

    /// Sends a gesture frame by frame. The first frame that is not delivered ends it.
    pub fn run(&mut self, g: &Gesture) -> Report {
        let total = g.frames.len();
        let mut delivered = 0;
        for tf in &g.frames {
            self.pacer.wait_until(tf.at_ms);
            let outcome = match self.sink.touch(&tf.frame) {
                Ok(InputOutcome::Delivered) => {
                    delivered += 1;
                    continue;
                }
                Ok(InputOutcome::NoGesture) => Outcome::Interrupted,
                Ok(other) => Outcome::Device(other),
                Err(SinkError::Refused) => Outcome::Refused,
                Err(e) => Outcome::Error(e.to_string()),
            };
            // Whatever ended it, nothing of this gesture may stay down on the device.
            self.sink.release_all();
            return Report {
                frames_delivered: delivered,
                frames_total: total,
                outcome,
            };
        }
        Report {
            frames_delivered: delivered,
            frames_total: total,
            outcome: Outcome::Completed,
        }
    }

    /// Taps `at` (fractions of the display).
    pub fn tap(&mut self, at: Pt) -> Result<Report, ActionError> {
        Ok(self.run(&gesture::tap(at)?))
    }

    /// Taps the centre of a node from a UI tree.
    pub fn tap_node(&mut self, node: &Node) -> Result<Report, ActionError> {
        self.tap(node.frame.center())
    }

    /// Presses and holds `at` for `hold_ms`.
    pub fn long_press(&mut self, at: Pt, hold_ms: u32) -> Result<Report, ActionError> {
        Ok(self.run(&gesture::long_press(at, hold_ms)?))
    }

    /// Swipes from `from` to `to`.
    pub fn swipe(&mut self, from: Pt, to: Pt, duration_ms: u32) -> Result<Report, ActionError> {
        Ok(self.run(&gesture::swipe(from, to, duration_ms, Easing::EaseInOut)?))
    }

    /// Scrolls so that content in `direction` is revealed.
    pub fn scroll(&mut self, direction: Direction, amount: f32) -> Result<Report, ActionError> {
        Ok(self.run(&gesture::scroll(direction, amount)?))
    }

    /// Presses at `from`, holds, and drags to `to`.
    pub fn drag(
        &mut self,
        from: Pt,
        to: Pt,
        hold_ms: u32,
        duration_ms: u32,
    ) -> Result<Report, ActionError> {
        Ok(self.run(&gesture::drag(from, to, hold_ms, duration_ms)?))
    }

    /// Two-finger pinch about `center`.
    pub fn pinch(
        &mut self,
        center: Pt,
        from_span: f32,
        to_span: f32,
        duration_ms: u32,
    ) -> Result<Report, ActionError> {
        Ok(self.run(&gesture::pinch(center, from_span, to_span, duration_ms)?))
    }

    fn key_event(&mut self, ev: &KeyEvent) -> Outcome {
        match self.sink.key(ev) {
            Ok(InputOutcome::Delivered) => Outcome::Completed,
            Ok(other) => Outcome::Device(other),
            Err(SinkError::Refused) => Outcome::Refused,
            Err(e) => Outcome::Error(e.to_string()),
        }
    }

    /// Presses a navigation key (down, then up).
    pub fn press(&mut self, key: NavKey) -> Report {
        let code = key.keycode();
        for (delivered, down) in [true, false].into_iter().enumerate() {
            let o = self.key_event(&KeyEvent::Keycode { code, down });
            if o != Outcome::Completed {
                // A key left down must come up.
                self.sink.release_all();
                return Report {
                    frames_delivered: delivered,
                    frames_total: 2,
                    outcome: o,
                };
            }
        }
        Report {
            frames_delivered: 2,
            frames_total: 2,
            outcome: Outcome::Completed,
        }
    }

    /// Types free text as text events (bytes on the control channel). It never becomes a command
    /// line: there is no shell on this path.
    pub fn type_text(&mut self, text: &str) -> Result<Report, ActionError> {
        if text.chars().count() > MAX_TEXT_CHARS
            || text.chars().any(|c| c.is_control() && c != '\n')
        {
            return Err(ActionError::BadText);
        }
        let total = text.chars().count();
        let mut delivered = 0;
        for c in text.chars() {
            // A newline is the Enter key, not a character of text.
            let ev = if c == '\n' {
                KeyEvent::Keycode {
                    code: 66,
                    down: true,
                }
            } else {
                KeyEvent::Text(c)
            };
            let mut o = self.key_event(&ev);
            if c == '\n' && o == Outcome::Completed {
                o = self.key_event(&KeyEvent::Keycode {
                    code: 66,
                    down: false,
                });
            }
            if o != Outcome::Completed {
                self.sink.release_all();
                return Ok(Report {
                    frames_delivered: delivered,
                    frames_total: total,
                    outcome: o,
                });
            }
            delivered += 1;
        }
        Ok(Report {
            frames_delivered: delivered,
            frames_total: total,
            outcome: Outcome::Completed,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use computer_takeover::input::{Phase, TouchFrame};

    #[derive(Default)]
    struct Script {
        frames: Vec<TouchFrame>,
        keys: Vec<KeyEvent>,
        releases: u32,
        /// After this many frames, answer this instead.
        fail_after: Option<(usize, Result<InputOutcome, SinkError>)>,
    }
    impl TouchSink for Script {
        fn touch(&mut self, f: &TouchFrame) -> Result<InputOutcome, SinkError> {
            if let Some((n, r)) = &self.fail_after {
                if self.frames.len() >= *n {
                    return r.clone();
                }
            }
            self.frames.push(f.clone());
            Ok(InputOutcome::Delivered)
        }
        fn key(&mut self, k: &KeyEvent) -> Result<InputOutcome, SinkError> {
            if let Some((n, r)) = &self.fail_after {
                if self.keys.len() >= *n {
                    return r.clone();
                }
            }
            self.keys.push(*k);
            Ok(InputOutcome::Delivered)
        }
        fn release_all(&mut self) {
            self.releases += 1;
        }
    }

    fn actor<'a>(s: &'a mut Script, p: &'a mut NoPacer) -> Actor<'a> {
        Actor::new(s, p)
    }

    #[test]
    fn every_frame_of_a_swipe_goes_through_the_sink_in_order() {
        let (mut s, mut p) = (Script::default(), NoPacer);
        let r = actor(&mut s, &mut p)
            .swipe((0.5, 0.8), (0.5, 0.2), 300)
            .unwrap();
        assert!(r.completed());
        assert_eq!(r.frames_delivered, r.frames_total);
        assert_eq!(s.frames.len(), r.frames_total);
        assert_eq!(s.frames[0].pointers[0].phase, Phase::Down);
        assert_eq!(s.frames.last().unwrap().pointers[0].phase, Phase::Up);
        assert!(s.frames.windows(2).all(|w| w[1].seq == w[0].seq + 1));
        assert_eq!(s.releases, 0);
    }

    #[test]
    fn the_first_refusal_ends_the_gesture_and_the_rest_is_not_sent() {
        let mut s = Script {
            fail_after: Some((5, Err(SinkError::Refused))),
            ..Script::default()
        };
        let mut p = NoPacer;
        let r = actor(&mut s, &mut p)
            .swipe((0.5, 0.8), (0.5, 0.2), 300)
            .unwrap();
        assert_eq!(r.outcome, Outcome::Refused);
        assert_eq!(r.frames_delivered, 5);
        assert_eq!(s.frames.len(), 5);
        assert_eq!(s.releases, 1);
    }

    #[test]
    fn a_dropped_frame_means_the_gesture_was_cut() {
        let mut s = Script {
            fail_after: Some((3, Ok(InputOutcome::NoGesture))),
            ..Script::default()
        };
        let mut p = NoPacer;
        let r = actor(&mut s, &mut p)
            .swipe((0.5, 0.8), (0.5, 0.2), 300)
            .unwrap();
        assert_eq!(r.outcome, Outcome::Interrupted);
        assert_eq!(s.releases, 1);
    }

    #[test]
    fn a_dead_channel_stops_and_is_reported() {
        let mut s = Script {
            fail_after: Some((1, Ok(InputOutcome::ChannelDown))),
            ..Script::default()
        };
        let mut p = NoPacer;
        let r = actor(&mut s, &mut p).tap((0.5, 0.5)).unwrap();
        assert_eq!(r.outcome, Outcome::Device(InputOutcome::ChannelDown));
        assert_eq!(s.releases, 1);
    }

    #[test]
    fn bad_parameters_never_reach_the_sink() {
        let (mut s, mut p) = (Script::default(), NoPacer);
        let mut a = actor(&mut s, &mut p);
        assert!(a.tap((2.0, 0.5)).is_err());
        assert!(a.swipe((0.5, 0.5), (0.5, 0.5), 1).is_err());
        assert!(a.type_text(&"a".repeat(MAX_TEXT_CHARS + 1)).is_err());
        assert!(a.type_text("bell\u{7}").is_err());
        assert!(s.frames.is_empty() && s.keys.is_empty());
    }

    #[test]
    fn navigation_keys_press_and_release_and_a_refusal_releases() {
        let (mut s, mut p) = (Script::default(), NoPacer);
        let r = actor(&mut s, &mut p).press(NavKey::Back);
        assert!(r.completed());
        assert_eq!(
            s.keys,
            vec![
                KeyEvent::Keycode {
                    code: 4,
                    down: true
                },
                KeyEvent::Keycode {
                    code: 4,
                    down: false
                }
            ]
        );
        let mut s = Script {
            fail_after: Some((1, Err(SinkError::Refused))),
            ..Script::default()
        };
        let r = actor(&mut s, &mut p).press(NavKey::Home);
        assert_eq!(r.outcome, Outcome::Refused);
        assert_eq!(s.releases, 1);
    }

    #[test]
    fn text_is_sent_as_text_events_whatever_it_contains() {
        let (mut s, mut p) = (Script::default(), NoPacer);
        let hostile = "a; rm -rf /sdcard && $(reboot) `id` 'x' \"y\" | cat";
        let r = actor(&mut s, &mut p).type_text(hostile).unwrap();
        assert!(r.completed());
        let typed: String = s
            .keys
            .iter()
            .map(|k| match k {
                KeyEvent::Text(c) => *c,
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        assert_eq!(typed, hostile);
    }

    #[test]
    fn a_newline_is_the_enter_key() {
        let (mut s, mut p) = (Script::default(), NoPacer);
        actor(&mut s, &mut p).type_text("a\nb").unwrap();
        assert_eq!(
            s.keys,
            vec![
                KeyEvent::Text('a'),
                KeyEvent::Keycode {
                    code: 66,
                    down: true
                },
                KeyEvent::Keycode {
                    code: 66,
                    down: false
                },
                KeyEvent::Text('b'),
            ]
        );
    }

    #[test]
    fn realtime_pacing_spaces_frames() {
        let (mut s, mut p) = (Script::default(), RealtimePacer::new());
        let t = Instant::now();
        let mut a = Actor::new(&mut s, &mut p);
        a.swipe((0.5, 0.8), (0.5, 0.2), 100).unwrap();
        assert!(
            t.elapsed() >= Duration::from_millis(95),
            "{:?}",
            t.elapsed()
        );
    }
}
