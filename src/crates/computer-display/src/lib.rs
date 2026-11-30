//! A server-side RFB (VNC) implementation that is enough for noVNC.
//!
//! * Protocol 3.8 (3.7 and 3.3 handshakes are tolerated), security type **None only**: the
//!   transport must already be authenticated (see [`serve`]).
//! * 32 bpp true colour; other pixel formats are refused by ending the connection.
//! * Encodings: Raw and ZRLE (zlib), plus the DesktopSize pseudo-encoding.
//! * Updates are incremental: the server diffs 64x64 tiles against what the client already has and
//!   sends only changed tiles, coalesced into horizontal runs; at most `max_fps` per second.
//! * Pixels come from a [`FrameSource`] and input goes to an [`InputSink`]; this crate has no
//!   display dependency.
//! * Every client message is length-bounded ([`ClientParser`]); clipboard text is read and dropped.
//!
//! [`client::RfbClient`] is a small in-process client used by tests.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod client;
mod diff;
pub mod ext;
mod pace;
mod pixel;
mod proto;
mod region;
mod server;
pub mod trace;
mod types;
pub mod view;
#[cfg(feature = "x11")]
pub mod x11;
mod zrle;
#[cfg(test)]
mod zrle_reference;

pub use ext::{
    DesktopControl, PointerKind, ResizeDenied, ServeOptions, StreamTuning, TouchEvent, TouchPhase,
    TouchToPointer, ENC_EXT,
};
pub use pixel::PixelFormat;
pub use proto::{ClientMsg, ClientParser, ScreenSpec, MAX_ENCODINGS, MAX_MESSAGE_LEN, MAX_SCREENS};
pub use server::{serve, serve_with, RfbConfig, SessionStats};
pub use types::{Damage, FrameSource, InputSink, Rect, RfbError, SinkError, SourceError};
pub use view::{Rotation, ViewError, ViewSpec, ViewTransform};
pub use zrle::{decode_tiles, ZrleEncoder, TILE};
