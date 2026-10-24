//! A typed adb client.
//!
//! **No caller-supplied text reaches a device shell.** Every command a Computer can send is a
//! variant of [`AdbCmd`]; rendering one produces an adb service string built from fixed fragments
//! and values that were validated into types that cannot carry shell syntax (integers, a
//! [`computer_mobile_core::PackageName`], a [`computer_mobile_core::Rotation`], a [`SafeArg`] drawn
//! from `[A-Za-z0-9._:/@=-]`). Free-form data (a URL, an APK, a jar) travels as **bytes on the
//! command's stdin**, never as an argument: a URL is base64 on stdin, read by a fixed script.
//!
//! The device-side shell does interpret the service string (adbd runs `exec:` and `shell:` through
//! `sh -c`), which is exactly why the vocabulary is closed: [`AdbCmd::parse_service`] is the
//! inverse of [`AdbCmd::service`] and accepts only the canonical image of the encoder, and the
//! [`fake::FakeAdbServer`] uses it to refuse every request that is not in it. The injection corpus
//! in `tests/injection.rs` runs hostile values through the encoder and through the fake server and
//! shows that metacharacters are either refused at construction or never reach a shell.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod b64;
mod client;
mod cmd;
pub mod fake;
pub mod parse;

pub use client::{AbstractSocket, AdbClient, AdbError, ClientConfig, MAX_SERIAL_LEN};
pub use cmd::{
    AdbCmd, AppClass, Jar, PushTarget, Reject, Request, SafeArg, Stdin, SvcTarget, DUMP_FILE,
    MAX_ARGS, MAX_SAFE_ARG_LEN, URL_SERVICE,
};
