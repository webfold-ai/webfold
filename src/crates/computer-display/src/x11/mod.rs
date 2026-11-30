//! X11 plumbing for sandbox Computers: a private Xvfb, a `FrameSource` and an `InputSink`.
//!
//! * [`XvfbServer`] starts Xvfb with `-nolisten tcp` and a fresh MIT-MAGIC-COOKIE and stops it on
//!   drop.
//! * [`X11Frames`] reads pixels with MIT-SHM (or `GetImage`) and change hints from the DAMAGE
//!   extension.
//! * [`X11Display`] changes the screen size, refresh rate and physical size at run time (RandR).
//! * [`X11Input`] injects keys and pointer events with XTEST, translating keysyms to keycodes with
//!   the server's own keyboard table.
//!
//! Connections use the cookie handed to them directly; nothing reads `$DISPLAY` or `$XAUTHORITY`.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod connect;
mod frames;
mod input;
mod pristine;
mod randr;
mod ready;
mod xvfb;

pub use connect::{
    write_xauthority, ActiveWindow, Cookie, DisplayAddr, X11Error, AUTH_NAME, COOKIE_LEN,
};
pub use frames::{CaptureMode, FrameOptions, ShmPolicy, X11Frames};
pub use input::X11Input;
pub use pristine::assert_pristine;
pub use randr::{
    dpi_for, mm_for, DisplayError, DisplayState, X11Display, DPI_RANGE, MAX_MODES, REFRESH_RANGE,
};
pub use ready::{pidfd_of, wait_serving, Liveness};
pub use xvfb::{default_extra_args, ConfigureFn, XvfbOptions, XvfbServer};
