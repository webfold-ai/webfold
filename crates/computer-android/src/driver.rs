use computer_mobile_core::{DeviceCtl, DisplayInfo, Profile, UiTreeSource};
use computer_rfb::FrameSource;
use computer_session::ComputerId;
use computer_takeover::input::TouchSink;
use std::fmt;
use std::sync::Arc;

/// Why a driver could not do something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DriverError {
    /// The request was invalid for this driver (unknown profile, ...).
    Invalid(String),
    /// The device could not be started or reached.
    Failed(String),
}

impl fmt::Display for DriverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DriverError::Invalid(m) => write!(f, "invalid: {m}"),
            DriverError::Failed(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for DriverError {}

/// What isolation the device sits in, reported verbatim by the status endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Isolation {
    /// `"fake-device"`, `"container"`, `"microvm"`, `"remote-device"`, ...
    pub tier: &'static str,
    /// The device's code runs on the host's kernel. False for a guest VM (Cuttlefish, an
    /// emulator under KVM).
    pub shared_kernel: bool,
    /// The device is itself a VM guest (an emulator under KVM inside a container is
    /// `tier: "container"` with `vm_guest: true`).
    pub vm_guest: bool,
    /// The device has no network but what the platform gives it.
    pub network_isolated: bool,
}

/// Boots devices.
pub trait DeviceDriver: Send + Sync + 'static {
    /// Short name for logs.
    fn name(&self) -> &'static str;

    /// Boots (or attaches to) a device for `profile`. The device is the Computer's alone until the
    /// handle is destroyed; a physical device is wiped on destroy.
    fn boot(
        &self,
        id: &ComputerId,
        profile: &Profile,
    ) -> Result<Box<dyn DeviceHandle>, DriverError>;
}

/// One running device.
pub trait DeviceHandle: Send {
    /// The display as it is now, read fresh (a rotation changes it).
    fn display(&self) -> DisplayInfo;

    /// A new frame source. `size()` follows the live display.
    fn frame_source(&self) -> Result<Box<dyn FrameSource>, DriverError>;

    /// The device's one touch injector. Converts `0..1` to pixels with the live display.
    fn touch_sink(&self) -> Result<Box<dyn TouchSink>, DriverError>;

    /// The control plane.
    fn device_ctl(&self) -> Arc<dyn DeviceCtl>;

    /// The UI-tree reader.
    fn tree_source(&self) -> Arc<dyn UiTreeSource>;

    /// True while the device is up.
    fn is_alive(&mut self) -> bool;

    /// Kills the device without needing access to the handle (callable while another thread is
    /// blocked in it). Only kills; `destroy` still has to run.
    fn terminator(&self) -> Arc<dyn Fn() + Send + Sync>;

    /// Process ids to report to operators.
    fn process_ids(&self) -> Vec<u32> {
        Vec::new()
    }

    /// What isolation the device is in.
    fn isolation(&self) -> Isolation;

    /// Stops the device and removes everything of it. Idempotent.
    fn destroy(&mut self);
}
