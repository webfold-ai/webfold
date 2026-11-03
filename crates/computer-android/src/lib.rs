//! The Android backend.
//!
//! [`AndroidBackend`] is a `computer_session::ComputerBackend` over a [`DeviceDriver`]: the driver
//! boots (or attaches to) one device and hands back a [`DeviceHandle`] with its screen, its touch
//! injector, its control plane and its UI-tree reader. The backend turns that into an
//! [`computer_session::Instance`] and refuses everything a mobile Computer must not do (run a
//! program, expose an X display).
//!
//! Drivers:
//!
//! * [`fake::FakeDriver`]: a simulated phone with a framebuffer, widgets, a touch protocol checker
//!   and a log of everything the device saw. It is what the tests in this repository run against.
//! * [`adb_driver::AdbDeviceDriver`]: any device or emulator that adb can reach, driven only through
//!   the typed `computer-mobile::adb` vocabulary and `computer-mobile::scrcpy`'s control channel. Tested here
//!   against the strict fake adb and scrcpy servers; **never run against a real device** (this
//!   build host has none): that is phase P2 in `docs/desktop/computers/mobile.md`.
//! * `EmulatorDriver` (Android emulator in an OCI container with `/dev/kvm`, with the emulator's
//!   gRPC frames): a later phase, **not built**, because it needs hardware this host does not have.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod adb_driver;
mod backend;
mod driver;
pub mod fake;

pub use backend::{AndroidBackend, RouteByKind};
pub use driver::{DeviceDriver, DeviceHandle, DriverError, Isolation};
