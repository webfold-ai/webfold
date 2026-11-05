#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The cloud-hypervisor driver against the fake cloud-hypervisor REST server (which follows the
//! upstream OpenAPI document; it could not be compared with a real binary, see the document).

mod support;

use computer_display::{FrameSource, Rect};
use computer_session::ComputerId;
use support::*;

fn rig() -> Rig {
    Rig::build("cloud-hypervisor", &[], |_| {})
}

#[test]
fn a_computer_boots_through_the_rest_api_and_serves_pixels() {
    let r = rig();
    let c = r.mgr.create(&tenant(), &spec(), Some(&probe())).unwrap();
    wait_for("the probe", || r.guest_dir().join("home/ready").exists());
    let st = c.status();
    assert_eq!(st.hardening.tier, "microvm-unjailed");
    assert!(st.hardening.network_isolated && !st.hardening.shared_kernel);
    let mut f = c.frame_source().unwrap();
    let d = f
        .grab(Rect {
            x: 10,
            y: 10,
            w: 1,
            h: 1,
        })
        .unwrap();
    assert_eq!(&d[..3], &[0x99, 0x66, 0x33]);
    c.close("test");
    wait_for("cleanup", || r.state_dirs().is_empty());
}

#[test]
fn destroy_shuts_the_guest_down_through_the_api_and_the_vmm_exits() {
    let r = rig();
    let id = ComputerId::random().unwrap();
    let mut inst = r.backend_create(&id);
    let pid = inst.process_ids()[0];
    inst.destroy();
    assert!(gone(pid));
    assert!(r.state_dirs().is_empty());
}

#[test]
fn the_jailer_shape_is_refused_for_cloud_hypervisor() {
    let r = Rig::build("cloud-hypervisor", &[], |_| {});
    drop(r);
    let dir = tempfile::tempdir().unwrap();
    for f in ["vmlinux", "rootfs.ext4"] {
        use std::os::unix::fs::PermissionsExt;
        let p = dir.path().join(f);
        std::fs::write(&p, b"x").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    let img = computer_microvm::host::GuestImage::new(
        dir.path().join("vmlinux"),
        dir.path().join("rootfs.ext4"),
    );
    let mut cfg = computer_microvm::host::MicroVmConfig::new(
        dir.path().join("c"),
        img,
        computer_microvm::host::JailMode::Jailer(computer_microvm::host::JailConfig::new(
            "/bin/true",
            "/bin/true",
            dir.path().join("j"),
            1000,
            1000,
        )),
    );
    cfg.required_caps = dev_caps();
    // Root is needed for the jailer shape at all; the driver's own refusal is what is under test, and
    // it fires before anything is started.
    if rustix::process::geteuid().as_raw() == 0 {
        let b = computer_microvm::host::MicroVmBackend::new(
            cfg,
            std::sync::Arc::new(computer_microvm::host::CloudHypervisorDriver::new(
                "/bin/true",
            )),
        )
        .unwrap();
        let e =
            computer_session::ComputerBackend::create(&b, &ComputerId::random().unwrap(), &spec())
                .err()
                .unwrap();
        assert!(e.to_string().contains("no jailer"), "{e}");
    }
}
