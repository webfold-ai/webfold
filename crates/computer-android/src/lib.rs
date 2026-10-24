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
//! * `EmulatorDriver` (Android emulator in an OCI container with `/dev/kvm`), `AdbDeviceDriver`
//!   (a device or emulator reached through the typed `computer-adb` client and `computer-scrcpy`):
//!   later phases, documented in `docs/computers/mobile.md`, **not built here** because they need
//!   hardware this build host does not have.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod backend;
mod driver;
pub mod fake;

pub use backend::AndroidBackend;
pub use driver::{DeviceDriver, DeviceHandle, DriverError, Isolation};
