//! Arbitration between an AI agent and a human over the input of one sandbox Computer.
//!
//! A Computer is an isolated Linux desktop that an agent drives. A human may *watch* it at any
//! time, and may *take over* the mouse and keyboard and later hand control back. This crate is the
//! rule book for who may inject input when. It is a pure library: no clock, no I/O, no unsafe.
//!
//! * [`Takeover`] is the state machine (`AgentControl`, `HumanControl`, `Handback`, `Suspended`,
//!   `Closed`). [`next_state`] is its total transition table.
//! * Every grant carries a monotone **fencing token** (the epoch). Injectors present the epoch they
//!   were granted to [`Takeover::authorize_input`]; a slow agent action issued before a takeover is
//!   refused after it because its epoch is stale.
//! * Every transition and every (rate-limited) refusal is appended to a hash-chained log
//!   ([`Event`], [`verify_chain`]).
//!
//! # Using it correctly
//!
//! Decision and injection must be atomic with respect to transitions. Keep the machine and the
//! injector behind **one** lock and inject while holding it; otherwise a takeover can land between
//! `authorize_input` and the injection and one stale action gets through. `computer-session` does
//! this; its tests exercise it.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod event;
mod hook;
/// The zero-dependency input seam (the `InputGate` trait, the multi-touch `TouchSink`, and the fence
/// that cancels a gesture when its grant ends), formerly the separate `input-gate` crate.
pub mod input;
mod machine;
mod types;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;

pub use event::{genesis, verify_chain, verify_segment, ChainError, Event, Outcome};
pub use hook::{AnchorSummary, AuditHook, Flush, HookError};
pub use machine::{next_state, Config, Grant, Takeover};
pub use types::{
    Actor, Digest, Epoch, Op, Principal, Refusal, State, MAX_PRINCIPAL_LEN, MAX_REASON_LEN,
};
