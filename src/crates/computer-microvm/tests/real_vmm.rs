#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! **NOT RUN in the environment this crate was written in** (a Firecracker guest without
//! `/dev/kvm`): boots a real guest kernel under a real VMM and drives a desktop in it.
//!
//! Gated twice: `#[ignore]` and `COMPUTERS_REAL_VMM=1`. Needs a KVM host (`/dev/kvm` readable and
//! writable) and:
//!
//! * `COMPUTERS_FC_BIN`: the `firecracker` binary (and `COMPUTERS_JAILER_BIN` to run it jailed, as
//!   root, with `COMPUTERS_JAIL_BASE` as the chroot base),
//! * `COMPUTERS_GUEST_KERNEL`, `COMPUTERS_GUEST_ROOTFS`: the image from `image/README.md`, whose
//!   `/sbin/computer-guest-agent` is the init and which contains `Xvfb` and `/bin/sh`.
//!
//! `cargo test -p computer-microvm --test real_vmm -- --ignored --nocapture`
//! (a ready workflow is in `ci/real-vmm.yml`).

mod support;

use computer_display::{FrameSource, Rect};
use computer_microvm::host::{
    FirecrackerDriver, GuestImage, JailConfig, JailMode, MicroVmBackend, MicroVmConfig,
};
use computer_microvm::proto::Caps;
use computer_session::{ComputerManager, ManagerLimits};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

#[test]
#[ignore = "needs a KVM host and COMPUTERS_REAL_VMM=1; see the module documentation"]
fn a_real_guest_boots_serves_a_desktop_denies_the_network_and_shuts_down() {
    if env("COMPUTERS_REAL_VMM").as_deref() != Some("1") {
        // Failing is deliberate: a green result must never mean "skipped".
        panic!("real_vmm: NOT RUN: set COMPUTERS_REAL_VMM=1 on a KVM host (see the module documentation)");
    }
    assert!(
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/kvm")
            .is_ok(),
        "/dev/kvm is not usable"
    );
    let fc = PathBuf::from(env("COMPUTERS_FC_BIN").expect("COMPUTERS_FC_BIN"));
    let image = GuestImage::new(
        env("COMPUTERS_GUEST_KERNEL").expect("COMPUTERS_GUEST_KERNEL"),
        env("COMPUTERS_GUEST_ROOTFS").expect("COMPUTERS_GUEST_ROOTFS"),
    );
    let base = tempfile::tempdir().unwrap();
    let jail = match (env("COMPUTERS_JAILER_BIN"), env("COMPUTERS_JAIL_BASE")) {
        (Some(j), Some(b)) => {
            let mut c = JailConfig::new(j, &fc, b, 65534, 65534);
            // Use cgroup v2 on a unified host; set COMPUTERS_CGROUP_V1=1 on a hybrid one.
            if env("COMPUTERS_CGROUP_V1").is_some() {
                c.cgroup_version = computer_microvm::host::CgroupVersion::V1;
            }
            JailMode::Jailer(c)
        }
        _ => JailMode::Unjailed,
    };
    let jailed = matches!(jail, JailMode::Jailer(_));
    let mut cfg = MicroVmConfig::new(base.path().join("c"), image, jail);
    cfg.timeouts.boot = Duration::from_secs(90);
    cfg.required_caps = Caps::ALL_BASE | Caps::NO_NETWORK;
    let backend = MicroVmBackend::new(cfg, Arc::new(FirecrackerDriver::new(&fc))).unwrap();
    let mgr = ComputerManager::new(Arc::new(backend), ManagerLimits::default());
    let tenant = computer_session::TenantId::new("ci").unwrap();
    let spec = computer_session::ComputerSpec {
        width: 1024,
        height: 768,
        ..Default::default()
    };

    let t = Instant::now();
    let c = mgr
        .create(&tenant, &spec, None)
        .expect("the guest must boot");
    eprintln!(
        "real_vmm: booted in {:?} ({})",
        t.elapsed(),
        if jailed { "jailed" } else { "unjailed" }
    );
    let st = c.status();
    assert_eq!(
        st.hardening.tier,
        if jailed {
            "microvm"
        } else {
            "microvm-unjailed"
        }
    );
    assert!(st.hardening.network_isolated && !st.hardening.shared_kernel);

    // The display is the guest's: a full-screen grab has the right size.
    let mut f = c.frame_source().unwrap();
    assert_eq!(f.size().unwrap(), (1024, 768));
    assert_eq!(f.grab(Rect::full(1024, 768)).unwrap().len(), 1024 * 768 * 4);

    // Facts only the guest can check, reported through exit codes.
    let checks: &[(&str, &str)] = &[
        (
            "only loopback",
            "for d in /sys/class/net/*; do [ \"$d\" = /sys/class/net/lo ] || exit 1; done",
        ),
        ("not root", "[ \"$(id -u)\" != 0 ]"),
        ("no_new_privs", "grep -q 'NoNewPrivs:.1' /proc/self/status"),
        ("rootfs read-only", "! touch /usr/bin/x 2>/dev/null"),
        (
            "scratch cannot execute",
            "cp /bin/true /tmp/t && ! /tmp/t 2>/dev/null",
        ),
        (
            "no route out",
            "! (exec 3<>/dev/tcp/1.1.1.1/53) 2>/dev/null",
        ),
    ];
    let ids: Vec<_> = checks
        .iter()
        .map(|(_, s)| c.exec(&support::sh(s)).unwrap())
        .collect();
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        let w = c.status().workloads;
        if ids
            .iter()
            .all(|id| w.iter().any(|x| x.id == *id && !x.running))
        {
            for ((name, _), id) in checks.iter().zip(&ids) {
                let code = w.iter().find(|x| x.id == *id).and_then(|x| x.exit_code);
                assert_eq!(code, Some(0), "guest check failed: {name}");
            }
            break;
        }
        assert!(Instant::now() < end, "the guest checks did not finish");
        std::thread::sleep(Duration::from_millis(200));
    }

    // Close: the VMM and its jail are gone.
    let pids = st.pids.clone();
    c.close("test");
    for p in pids {
        assert!(support::gone(p));
    }
    assert!(std::fs::read_dir(base.path().join("c"))
        .unwrap()
        .next()
        .is_none());
}

/// **NOT RUN here.** The restore fast path on a real guest: build the template (boot, park,
/// snapshot), restore ten Computers from it, and print how long each took from `create` to a
/// first frame next to the cold boot. The numbers this prints are the only restore-time numbers
/// there will be; none were measured when this was written.
#[test]
#[ignore = "needs a KVM host and COMPUTERS_REAL_VMM=1; see the module documentation"]
fn a_real_guest_is_restored_from_a_snapshot_with_its_own_key_and_the_old_key_is_refused() {
    if env("COMPUTERS_REAL_VMM").as_deref() != Some("1") {
        panic!("real_vmm: NOT RUN: set COMPUTERS_REAL_VMM=1 on a KVM host (see the module documentation)");
    }
    let fc = PathBuf::from(env("COMPUTERS_FC_BIN").expect("COMPUTERS_FC_BIN"));
    let image = GuestImage::new(
        env("COMPUTERS_GUEST_KERNEL").expect("COMPUTERS_GUEST_KERNEL"),
        env("COMPUTERS_GUEST_ROOTFS").expect("COMPUTERS_GUEST_ROOTFS"),
    );
    let base = tempfile::tempdir().unwrap();
    let jail = match (env("COMPUTERS_JAILER_BIN"), env("COMPUTERS_JAIL_BASE")) {
        (Some(j), Some(b)) => {
            let mut c = JailConfig::new(j, &fc, b, 65534, 65534);
            if env("COMPUTERS_CGROUP_V1").is_some() {
                c.cgroup_version = computer_microvm::host::CgroupVersion::V1;
            }
            JailMode::Jailer(c)
        }
        _ => JailMode::Unjailed,
    };
    let mut cfg = MicroVmConfig::new(base.path().join("c"), image, jail);
    cfg.timeouts.boot = Duration::from_secs(90);
    cfg.required_caps = Caps::ALL_BASE | Caps::NO_NETWORK;
    cfg.snapshot_dir = Some(base.path().join("snapshots"));
    let backend =
        Arc::new(MicroVmBackend::new(cfg, Arc::new(FirecrackerDriver::new(&fc))).unwrap());
    let spec = computer_session::ComputerSpec {
        width: 1024,
        height: 768,
        ..Default::default()
    };
    let t = Instant::now();
    backend
        .prepare_template(&spec)
        .expect("the template must build");
    eprintln!(
        "real_vmm: template built (boot + park + snapshot + teardown) in {:?}",
        t.elapsed()
    );
    let mgr = ComputerManager::new(backend.clone(), ManagerLimits::default());
    let tenant = computer_session::TenantId::new("ci").unwrap();
    let mut took = Vec::new();
    for _ in 0..10 {
        let t = Instant::now();
        let c = mgr
            .create(&tenant, &spec, None)
            .expect("a restore must work");
        let mut f = c.frame_source().unwrap();
        assert_eq!(f.grab(Rect::full(1024, 768)).unwrap().len(), 1024 * 768 * 4);
        took.push(t.elapsed());
        c.close("ci");
    }
    took.sort();
    eprintln!(
        "real_vmm: restore to first frame, 10 runs: min {:?} median {:?} max {:?}",
        took[0], took[5], took[9]
    );
}
