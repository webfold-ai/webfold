//! The hook that lets an embedder fence AT-SPI actions.
//!
//! An accessibility action (`do_action`, `set_text_contents`, `grab_focus`, `select_child`, a value
//! write, or synthesized input through a [`crate::UinputActuator`]) changes the desktop exactly as a
//! keystroke does, so it must obey the same arbitration. The embedder that owns the arbiter (a
//! sandbox Computer's takeover state machine) implements [`ActGate`]; a
//! [`crate::DesktopSession`] with a gate runs the side-effecting part of every act through it.
//!
//! Without a gate nothing changes: the session behaves exactly as before.

use crate::actuate::Performed;
use crate::agent::ActResult;
use crate::error::{ActError, ActErrorCode};
use std::future::Future;
use std::pin::Pin;

/// The side-effecting part of one act: the accessibility call or the synthesized input. It runs at
/// most once, and only if the gate polls it.
pub type GateFuture<'a> = Pin<Box<dyn Future<Output = ActResult<Performed>> + 'a>>;

/// Decides whether an act may touch the desktop right now.
///
/// The returned future must either poll `act` to completion (the act was permitted; its result is
/// returned as is) or drop it unpolled and resolve to an error (the act was refused; nothing was
/// sent). Use [`refused`] for the error so the session recognises a refusal. A gate may hold the
/// embedder's lock across the act so that a change of hands cannot land between the decision and
/// the effect; if it does, it must bound how long (a wedged application must not hold a takeover
/// hostage).
pub trait ActGate: Send + Sync {
    /// Runs `act` if permitted.
    fn permit_and_run<'a>(&'a self, act: GateFuture<'a>) -> GateFuture<'a>;
}

/// The error a gate returns when it refuses. The session treats this code as "the world may have
/// changed under the agent" and discards its current observation, so the agent has to look again
/// before it can act.
pub fn refused(reason: impl std::fmt::Display) -> ActError {
    ActError::new(
        ActErrorCode::SafetyGate,
        format!("refused by the input arbiter: {reason}; nothing was sent"),
        "another party holds the desktop, or control was handed back; re-observe, then resume",
    )
}

/// The window the display's window manager reports as active.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveWindowInfo {
    /// The process that owns the window, when it says.
    pub pid: Option<u32>,
    /// The window's title, when it has one.
    pub title: Option<String>,
}

/// Where the desktop's window manager says input is going. Some toolkits never report the
/// accessibility `active` state on their windows (Chromium and Electron do not), although the
/// window manager has activated them and keys reach them. An embedder that can read the window
/// manager's answer implements this so that such an application's keys are not refused for a
/// state it will never report.
///
/// It is consulted only when the element's own top-level window is not `active` **and** no
/// top-level window of the application reports `active` (so a toolkit that does report it is
/// believed over this), and only the owning process and, when both sides have one, the title must
/// match.
pub trait ActiveWindow: Send + Sync {
    /// The active window, or `None` when there is no window manager or nothing is active.
    fn active_window(&self) -> Option<ActiveWindowInfo>;
}
