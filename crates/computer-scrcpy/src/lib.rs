//! scrcpy, pinned to **3.3**.
//!
//! scrcpy is Genymobile's open-source Android screen mirroring and control tool (Apache-2.0). Its
//! server jar runs on the device; the client side here speaks its wire protocol:
//!
//! * [`launch`]: the server's command line, built from typed options (every argument a
//!   `computer_adb::SafeArg`), run through the typed `AppProcess` adb command;
//! * [`control`]: the control-message encoder and a strict decoder (inject keycode 14 bytes, inject
//!   touch 32 bytes, inject text, reset video), the layouts cross-checked against tapflow's
//!   `ScrcpyControl.ts` (MIT) but written from the protocol, not copied;
//! * [`video`]: the video socket's handshake (dummy byte, device name, codec meta) and frame-meta
//!   demuxer (12-byte header: config/key flags + PTS, packet size);
//! * [`sink`]: a `TouchSink` over the control socket that converts positions with the live display
//!   and releases everything it holds on `release_all`;
//! * [`fake`]: a strict fake scrcpy server for tests.
//!
//! **Not verified against a real scrcpy server**: this build host has no Android device or SDK.
//! The layouts follow the 3.3 protocol documentation and tapflow's use of it; a gated test that
//! runs against a real emulator is in `docs/desktop/computers/mobile.md` (NOT RUN).
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod control;
pub mod fake;
pub mod launch;
pub mod session;
pub mod sink;
pub mod video;

/// The scrcpy version every layout here is pinned to. The server refuses a client of another
/// version, so a mismatch is a hard error, not a subtle one.
pub const SCRCPY_VERSION: &str = "3.3";
