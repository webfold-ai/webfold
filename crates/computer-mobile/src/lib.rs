//! Shared vocabulary for mobile Computers.
//!
//! Pure data and rules, no I/O, no unsafe:
//!
//! * [`DeviceKind`], [`Profile`] presets, [`Rotation`], [`DisplayInfo`]: what a Computer *is*.
//!   A caller picks a kind and a preset name; it never supplies a program or arguments.
//! * [`keys`]: RFB keysyms to Android key actions (navigation keys, text).
//! * [`ops`]: the device operations that are gated and audited (rotate, install by digest, open a
//!   URL, clear an app's state, toggle the network), as typed values that cannot carry a shell
//!   string.
//! * [`tree`]: the UI-tree node schema and selector, and the [`UiTreeSource`] a backend offers.
//! * [`gesture`]: tap, long-press, swipe, scroll, drag and pinch as timed [`computer_takeover::input::TouchFrame`]
//!   sequences.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod tools;
pub mod scrcpy;
pub mod adb;
pub mod action;
pub mod perception;
pub mod gesture;
pub mod keys;
mod kind;
pub mod ops;
pub mod tree;

pub use kind::{profile, DeviceKind, DisplayInfo, Profile, Rotation, PROFILES};
pub use ops::{
    ApkDigest, DeviceCtl, DeviceError, DeviceOp, DeviceReceipt, NetworkState, PackageName, SafeUrl,
};
pub use tree::{
    Node, NodeFrame, NodePx, Role, Selector, TreeError, TreeOrigin, UiTree, UiTreeSource,
};
