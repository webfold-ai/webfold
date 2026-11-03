#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! GATED: runs only against a real device or emulator reached through a real adb server.
//!
//! Set `TC_REAL_ADB_SERVER=127.0.0.1:5037` and `TC_REAL_ADB_SERIAL=<serial>` (and, optionally,
//! `TC_REAL_SCRCPY_JAR=<path to the pinned scrcpy 3.3 server jar>`). Without them the test returns
//! at once and says so. It has NEVER been run: this build host has no Android device, no SDK and
//! no KVM. See docs/desktop/computers/mobile.md, phase P2, for what it needs and what it would prove.

use computer_android::adb_driver::{AdbConfig, AdbDeviceDriver, MemoryApkStore};
use computer_android::{AndroidBackend, Isolation};
use computer_mobile::{DeviceKind, DeviceOp, Rotation};
use computer_session::{ComputerManager, ComputerSpec, ManagerLimits, TenantId};
use computer_mobile::action::{Actor, NoPacer, Outcome};
use std::sync::Arc;
use std::time::Duration;

#[test]
fn real_device_tap_rotate_and_tree() {
    let (Ok(server), Ok(serial)) = (
        std::env::var("TC_REAL_ADB_SERVER"),
        std::env::var("TC_REAL_ADB_SERIAL"),
    ) else {
        eprintln!("real_device: NOT RUN (TC_REAL_ADB_SERVER / TC_REAL_ADB_SERIAL not set)");
        return;
    };
    let scrcpy_jar = std::env::var("TC_REAL_SCRCPY_JAR")
        .ok()
        .map(|p| std::fs::read(p).expect("TC_REAL_SCRCPY_JAR is unreadable"))
        .expect("TC_REAL_SCRCPY_JAR must name the pinned scrcpy 3.3 server jar");
    let driver = AdbDeviceDriver::new(AdbConfig {
        server: server.parse().expect("TC_REAL_ADB_SERVER"),
        serial,
        scrcpy_jar,
        uidump_jar: None,
        apks: Arc::new(MemoryApkStore::default()),
        isolation: Isolation {
            tier: "real-device",
            shared_kernel: false,
            vm_guest: false,
            network_isolated: false,
        },
        boot_wait: Duration::from_secs(300),
        scrcpy_wait: Duration::from_secs(20),
        frame_min_interval: Duration::from_millis(100),
    });
    let mgr = ComputerManager::new(
        Arc::new(AndroidBackend::new(driver)),
        ManagerLimits::default(),
    );
    let spec = ComputerSpec {
        kind: DeviceKind::Android,
        profile: Some("pixel-6".into()),
        ..ComputerSpec::default()
    };
    let c = mgr
        .create(&TenantId::new("real").unwrap(), &spec, None)
        .expect("create");
    let tree = c.ui_tree().expect("a UI tree from the real device");
    assert!(
        !tree.nodes.is_empty(),
        "an empty tree from a real device is a failure"
    );
    let agent = c.agent_handle().unwrap();
    let mut sink = agent.touch_sink();
    let mut pacer = NoPacer;
    let r = Actor::new(&mut sink, &mut pacer).tap((0.5, 0.5)).unwrap();
    assert_eq!(r.outcome, Outcome::Completed);
    agent
        .device_op(&DeviceOp::Rotate(Rotation::new(1).unwrap()))
        .expect("rotate and read back");
    agent
        .device_op(&DeviceOp::Rotate(Rotation::new(0).unwrap()))
        .expect("rotate back");
    c.close("test done");
}
