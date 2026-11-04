//! The seam between "who may inject" and "what injects".
//!
//! No dependencies, no I/O, no clock, no unsafe. Three things live here:
//!
//! * [`InputGate`]: the trait `atspi-perception::x11` puts every XTEST action behind (moved here from
//!   `atspi-perception::x11`, which re-exports it, so nothing that named `atspi_perception::x11::InputGate` breaks).
//! * [`TouchFrame`] and [`TouchSink`]: multi-touch input for devices that have fingers instead of
//!   a pointer, with the outcome vocabulary a socket write can honestly claim ([`InputOutcome`]).
//! * [`TouchFence`]: the rule that makes a gesture safe to run next to a takeover. The Down of a
//!   gesture must be permitted and records the fencing epoch; every later frame is checked against
//!   that epoch; when the epoch moved (takeover, suspend, revoke) the fence cancels every pointer
//!   that is down and drops the rest of the gesture. The arbiter lives elsewhere
//!   (`computer-session`); the fence only needs its per-frame [`Verdict`].
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod fence;
mod gate;
mod touch;

pub use fence::{Holder, TouchFence, Verdict};
pub use gate::InputGate;
pub use touch::{
    InputOutcome, KeyEvent, Phase, Pointer, SinkError, TouchFrame, TouchSink, MAX_POINTERS,
    MAX_POINTER_ID,
};
