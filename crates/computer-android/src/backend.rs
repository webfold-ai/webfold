use crate::driver::{DeviceDriver, DeviceHandle};
use computer_mobile_core::{DeviceCtl, DeviceKind, UiTreeSource};
use computer_rfb::{FrameSource, InputSink};
use computer_session::{
    BackendError, ComputerBackend, ComputerId, ComputerSpec, HardeningReport, Instance,
    LandlockStatus, Terminator, WorkloadId, WorkloadSpec, WorkloadStatus,
};
use computer_x11::DisplayAddr;
use input_gate::TouchSink;
use std::sync::Arc;

/// Creates Android Computers on a [`DeviceDriver`].
pub struct AndroidBackend<D: DeviceDriver> {
    driver: D,
}

impl<D: DeviceDriver> AndroidBackend<D> {
    /// A backend booting devices with `driver`.
    pub fn new(driver: D) -> Self {
        Self { driver }
    }
}

impl<D: DeviceDriver> ComputerBackend for AndroidBackend<D> {
    fn name(&self) -> &'static str {
        "android"
    }

    fn create(
        &self,
        id: &ComputerId,
        spec: &ComputerSpec,
    ) -> Result<Box<dyn Instance>, BackendError> {
        if spec.kind != DeviceKind::Android {
            return Err(BackendError::Invalid(format!(
                "this backend creates android Computers, not {}",
                spec.kind
            )));
        }
        spec.validate()?;
        let name = spec.profile.as_deref().ok_or_else(|| {
            BackendError::Invalid("a mobile Computer needs a device profile".into())
        })?;
        let profile = computer_mobile_core::profile(name)
            .ok_or_else(|| BackendError::Invalid("unknown device profile".into()))?;
        let handle = self
            .driver
            .boot(id, profile)
            .map_err(|e| BackendError::Failed(e.to_string()))?;
        Ok(Box::new(AndroidInstance { handle }))
    }
}

/// One Android device as a Computer.
struct AndroidInstance {
    handle: Box<dyn DeviceHandle>,
}

impl Instance for AndroidInstance {
    fn size(&self) -> (u16, u16) {
        let d = self.handle.display();
        (d.width, d.height)
    }

    fn frame_source(&self) -> Result<Box<dyn FrameSource>, BackendError> {
        self.handle
            .frame_source()
            .map_err(|e| BackendError::Failed(e.to_string()))
    }

    fn input_sink(&self) -> Result<Box<dyn InputSink>, BackendError> {
        // A touch Computer routes input through its fenced lane (`touch_sink`); an unfenced
        // pointer sink must not exist.
        Err(BackendError::Invalid(
            "a mobile Computer takes input through its touch lane".into(),
        ))
    }

    fn touch_sink(&self) -> Result<Option<Box<dyn TouchSink>>, BackendError> {
        self.handle
            .touch_sink()
            .map(Some)
            .map_err(|e| BackendError::Failed(e.to_string()))
    }

    fn device_ctl(&self) -> Option<Arc<dyn DeviceCtl>> {
        Some(self.handle.device_ctl())
    }

    fn perception(&self) -> Option<Arc<dyn UiTreeSource>> {
        Some(self.handle.tree_source())
    }

    fn x11_addr(&self) -> Option<DisplayAddr> {
        None
    }

    fn vm_guest(&self) -> bool {
        self.handle.isolation().vm_guest
    }

    fn exec(&mut self, _spec: &WorkloadSpec) -> Result<WorkloadId, BackendError> {
        Err(BackendError::Invalid(
            "a mobile Computer runs APKs installed by digest, not programs".into(),
        ))
    }

    fn workloads(&mut self) -> Vec<WorkloadStatus> {
        Vec::new()
    }

    fn is_alive(&mut self) -> bool {
        self.handle.is_alive()
    }

    fn hardening(&self) -> HardeningReport {
        let iso = self.handle.isolation();
        HardeningReport {
            tier: iso.tier,
            shared_kernel: iso.shared_kernel,
            network_isolated: iso.network_isolated,
            pid_isolated: true,
            no_new_privs: false,
            process_group: false,
            env_scrubbed: false,
            fds_closed: false,
            rlimits: Vec::new(),
            landlock: LandlockStatus::Off,
        }
    }

    fn process_ids(&self) -> Vec<u32> {
        self.handle.process_ids()
    }

    fn terminator(&self) -> Terminator {
        self.handle.terminator()
    }

    fn destroy(&mut self) {
        self.handle.destroy();
    }
}
