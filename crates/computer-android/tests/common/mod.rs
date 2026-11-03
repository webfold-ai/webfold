#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A manager over an Android backend on the simulated phone.

use computer_android::fake::{DeviceEvent, FakeConfig, FakeDevice, FakeDriver};
use computer_android::AndroidBackend;
use computer_mobile_core::DeviceKind;
use computer_session::{
    Computer, ComputerManager, ComputerSpec, ManagerLimits, ManualClock, Scope, TenantId, Verified,
};
use std::sync::Arc;
use std::time::Duration;

pub const HOUR: Duration = Duration::from_secs(3600);

pub struct Rig {
    pub mgr: ComputerManager,
    pub driver: FakeDriver,
    pub clock: Arc<ManualClock>,
    pub computer: Computer,
    pub device: FakeDevice,
}

pub fn spec() -> ComputerSpec {
    ComputerSpec {
        kind: DeviceKind::Android,
        profile: Some("pixel-6".into()),
        ..ComputerSpec::default()
    }
}

pub fn rig_with(cfg: FakeConfig) -> Rig {
    let driver = FakeDriver::new(cfg);
    let clock = Arc::new(ManualClock::new(1_000));
    let mgr = ComputerManager::with_clock(
        Arc::new(AndroidBackend::new(driver.clone())),
        ManagerLimits::default(),
        clock.clone(),
    );
    let computer = mgr
        .create(&TenantId::new("acme").unwrap(), &spec(), None)
        .unwrap();
    let device = driver.last().unwrap();
    Rig {
        mgr,
        driver,
        clock,
        computer,
        device,
    }
}

pub fn rig() -> Rig {
    rig_with(FakeConfig::default())
}

pub fn auth(c: &Computer, scope: Scope) -> Verified {
    let t = c.mint_token(scope, HOUR).unwrap();
    c.authenticate(&t.token, &[scope]).unwrap()
}

/// The touch events of a device as `(phase, id)` pairs.
pub fn touches(d: &FakeDevice) -> Vec<(computer_takeover::input::Phase, u8)> {
    d.events()
        .into_iter()
        .filter_map(|e| match e {
            DeviceEvent::Touch { phase, id, .. } => Some((phase, id)),
            _ => None,
        })
        .collect()
}
