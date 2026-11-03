#[cfg(feature = "uinput")]
pub mod uinput;
#[cfg(feature = "wayland")]
pub mod wayland;
#[cfg(feature = "x11")]
pub mod x11;
#[cfg(feature = "private-bus")]
pub mod private_bus;
pub mod actuate;
pub mod agent;
pub mod audit;
pub mod error;
pub mod gate;
pub mod journal;
pub mod node;
mod registry;
pub mod session;
pub mod tree;
pub mod verify;
pub mod wire;

pub use actuate::HidRequest;
pub use agent::{
    ActRequest, ActResponse, Action, ActionKind, ActionOffer, ApplicationIdentity, BackendIdentity,
    BurstResponse, BurstStep, Effect, Observation, PageIdentity, Verification, Verify, WireError,
    BURST_MAX_STEPS,
};
pub use audit::{AuditEntry, AuditLog, Outcome};
pub use error::{ActError, ActErrorCode, Error};
pub use gate::{ActGate, ActiveWindow, ActiveWindowInfo, GateFuture};
pub use journal::AuditJournal;
pub use node::{Bounds, NodeId, NodeRef, UiNode};
pub use session::{validate_burst_len, DesktopSession, Guard, UinputActuator};
pub use tree::{ApplicationEntry, Perception};
pub use wire::{burst_requests_from_json, verify_from_json};
