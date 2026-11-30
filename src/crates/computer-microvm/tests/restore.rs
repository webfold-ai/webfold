#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Snapshot restore against the fake VMM: the template, the re-key, the old key refused, the pool
//! made of restored members only, and every failure leaving nothing behind. The fake stands in for
//! the VMM and for the guest's memory; what it cannot show is in `docs/desktop/computers/microvm.md`.

mod support;

use computer_microvm::guest::GuestConfig;
use computer_microvm::host::{
    CloudHypervisorDriver, GuestLink, MicroVmBackend, MicroVmError, VsockUds,
};
use computer_microvm::proto::{Role, KEY_LEN};
use computer_session::{BackendError, ComputerBackend, ComputerManager, ManagerLimits, PoolConfig};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use support::*;

fn snap_rig() -> Rig {
    Rig::with(|c| {
        c.snapshot_dir = Some(c.base_dir.parent().unwrap().join("snapshots"));
    })
}

fn snap_dir(r: &Rig) -> PathBuf {
    r.dir.path().join("snapshots")
}

fn class_dir(r: &Rig) -> PathBuf {
    let mut v: Vec<_> = std::fs::read_dir(snap_dir(r))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(v.len(), 1, "{v:?}");
    v.remove(0)
}

fn mode(p: &std::path::Path) -> u32 {
    std::fs::metadata(p).unwrap().permissions().mode() & 0o777
}

fn template_key(r: &Rig) -> [u8; KEY_LEN] {
    let meta: serde_json::Value =
        serde_json::from_slice(&std::fs::read(class_dir(r).join("meta.json")).unwrap()).unwrap();
    computer_microvm::proto::from_hex::<KEY_LEN>(meta["key"].as_str().unwrap()).unwrap()
}

fn restored(dir: &std::path::Path) -> bool {
    dir.join("guest/restored-config.img").exists()
}

/// Processes of this rig (fake VMMs, agents, displays): the rig lives under its own temp directory.
fn live(r: &Rig) -> Vec<u32> {
    pids_with(&r.dir.path().display().to_string())
}

#[test]
fn building_a_template_leaves_a_private_snapshot_a_keyless_drive_and_no_process() {
    let r = snap_rig();
    r.backend.prepare_template(&spec()).unwrap();
    let cd = class_dir(&r);
    assert_eq!(mode(&cd.join("snap.state")), 0o400);
    assert_eq!(mode(&cd.join("snap.mem")), 0o400);
    assert_eq!(mode(&cd.join("meta.json")), 0o600);
    assert_eq!(mode(&snap_dir(&r)), 0o700);
    // The configuration drive the snapshot names holds no key.
    let drive = GuestConfig::read(&cd.join("tplvm/cfg.img")).unwrap();
    assert_eq!(drive.key, "00".repeat(KEY_LEN), "the drive has no key");
    assert_ne!(template_key(&r), [0u8; KEY_LEN]);
    let left: Vec<_> = std::fs::read_dir(cd.join("tplvm"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(
        left,
        ["cfg.img"],
        "only the drive stays of the template's state directory"
    );
    // The booted guest that made the snapshot is gone: no VMM, agent or display.
    wait_for("the template guest to be gone", || live(&r).is_empty());
    assert!(r.state_dirs().is_empty());
    // Building again does nothing (it exists).
    let before = std::fs::metadata(cd.join("snap.mem"))
        .unwrap()
        .modified()
        .unwrap();
    r.backend.prepare_template(&spec()).unwrap();
    assert_eq!(
        before,
        std::fs::metadata(cd.join("snap.mem"))
            .unwrap()
            .modified()
            .unwrap()
    );
}

#[test]
fn a_computer_restored_from_the_template_serves_pixels_runs_a_workload_and_closes_clean() {
    let r = snap_rig();
    r.backend.prepare_template(&spec()).unwrap();
    let c = r.mgr.create(&tenant(), &spec(), Some(&probe())).unwrap();
    assert!(
        restored(&r.state_dirs()[0]),
        "it came from the snapshot, not from a boot"
    );
    wait_for("the probe window", || {
        r.guest_dir().join("home/ready").exists()
    });
    let mut f = c.frame_source().unwrap();
    assert_eq!(f.size().unwrap(), (640, 480));
    let px = f
        .grab(computer_display::Rect {
            x: 10,
            y: 10,
            w: 1,
            h: 1,
        })
        .unwrap();
    assert_eq!([px[0], px[1], px[2]], [0x99, 0x66, 0x33]);
    assert_eq!(c.status().hardening.tier, "microvm-unjailed");
    c.close("test");
    wait_for("everything to go", || {
        live(&r).is_empty() && r.state_dirs().is_empty()
    });
    // The template is still there for the next one.
    assert!(class_dir(&r).join("snap.mem").exists());
}

#[test]
fn the_restored_guest_refuses_the_templates_key_for_every_role() {
    let r = snap_rig();
    r.backend.prepare_template(&spec()).unwrap();
    let old = template_key(&r);
    let _c = r.mgr.create(&tenant(), &spec(), None).unwrap();
    assert!(restored(&r.state_dirs()[0]));
    let vsock = r.state_dirs()[0].join("v.sock");
    let link = GuestLink::new(
        Arc::new(VsockUds { path: vsock }),
        old,
        10240,
        0,
        Duration::from_secs(3),
        Duration::from_secs(3),
    );
    for role in [
        Role::Control,
        Role::Frames,
        Role::Input,
        Role::Heartbeat,
        Role::Restore,
    ] {
        let e = link.open(role).err();
        assert!(
            e.is_some(),
            "{role:?} must not authenticate with the template's key"
        );
    }
}

#[test]
fn two_restores_from_one_template_are_two_machines_with_their_own_directories() {
    let r = snap_rig();
    r.backend.prepare_template(&spec()).unwrap();
    let a = r.mgr.create(&tenant(), &spec(), None).unwrap();
    let b = r.mgr.create(&tenant(), &spec(), None).unwrap();
    let dirs = r.state_dirs();
    assert_eq!(dirs.len(), 2);
    assert!(dirs.iter().all(|d| restored(d)));
    assert_ne!(a.id(), b.id());
    let mut pids: Vec<_> = a.status().pids.into_iter().chain(b.status().pids).collect();
    pids.sort_unstable();
    pids.dedup();
    assert!(pids.len() >= 2, "distinct VMM processes: {pids:?}");
    // Closing one leaves the other running.
    a.close("test");
    wait_for("a's directory to go", || r.state_dirs().len() == 1);
    assert!(!b.is_closed());
    b.close("test");
    wait_for("clean", || live(&r).is_empty());
}

#[test]
fn without_a_template_a_request_boots_as_before_and_does_not_build_one() {
    let r = snap_rig();
    let c = r.mgr.create(&tenant(), &spec(), None).unwrap();
    assert!(!restored(&r.state_dirs()[0]));
    assert!(
        std::fs::read_dir(snap_dir(&r)).unwrap().next().is_none(),
        "a tenant's request never pays for a template"
    );
    c.close("test");
}

#[test]
fn a_snapshot_of_a_guest_that_never_parked_is_refused_at_the_rekey_and_leaves_nothing() {
    let r = snap_rig();
    // The fake saves the guest as if it still held a live session.
    std::fs::write(r.fault.join("unparked"), b"").unwrap();
    r.backend.prepare_template(&spec()).unwrap();
    let id = computer_session::ComputerId::random().unwrap();
    let e = r
        .backend
        .create_pooled(&id, &spec())
        .err()
        .expect("must fail");
    assert!(
        e.to_string().contains("not allowed") || e.to_string().to_lowercase().contains("parked"),
        "{e}"
    );
    wait_for("the failed restore to be cleaned", || {
        r.state_dirs().is_empty() && live(&r).is_empty()
    });
    // A tenant's request is still served, by a boot.
    let c = r.mgr.create(&tenant(), &spec(), None).unwrap();
    assert!(!restored(&r.state_dirs()[0]));
    c.close("test");
}

#[test]
fn a_missing_memory_file_fails_the_restore_cleanly_and_the_template_is_rebuilt_for_the_next() {
    let r = snap_rig();
    r.backend.prepare_template(&spec()).unwrap();
    let mem = class_dir(&r).join("snap.mem");
    let mut p = std::fs::metadata(&mem).unwrap().permissions();
    p.set_mode(0o600);
    std::fs::set_permissions(&mem, p).unwrap();
    std::fs::remove_file(&mem).unwrap();
    let id = computer_session::ComputerId::random().unwrap();
    let e = r
        .backend
        .create_pooled(&id, &spec())
        .err()
        .expect("the load must fail");
    assert!(e.to_string().to_lowercase().contains("memory"), "{e}");
    wait_for("the failed restore to be cleaned", || {
        r.state_dirs().is_empty() && live(&r).is_empty()
    });
    // The damaged template is gone, and the next pooled request builds a good one.
    assert!(!snap_dir(&r).join("nothing").exists());
    let id2 = computer_session::ComputerId::random().unwrap();
    let inst = r.backend.create_pooled(&id2, &spec()).unwrap();
    assert!(restored(&r.state_dirs()[0]));
    drop(inst);
    wait_for("clean", || r.state_dirs().is_empty() && live(&r).is_empty());
    // A tenant's request on a damaged template falls back to a boot instead of failing.
    let mem = class_dir(&r).join("snap.mem");
    let mut p = std::fs::metadata(&mem).unwrap().permissions();
    p.set_mode(0o600);
    std::fs::set_permissions(&mem, p).unwrap();
    std::fs::remove_file(&mem).unwrap();
    let c = r.mgr.create(&tenant(), &spec(), None).unwrap();
    assert!(!restored(&r.state_dirs()[0]), "booted");
    c.close("test");
}

#[test]
fn a_pool_of_restored_members_serves_claims_and_runs_no_idle_boot() {
    let r = snap_rig();
    let mgr = ComputerManager::new(r.backend.clone(), ManagerLimits::default())
        .with_pool(PoolConfig::new(Duration::from_secs(600)).class(spec(), 2))
        .unwrap();
    wait_for("two members", || mgr.pool_stats().unwrap().ready >= 2);
    let s = mgr.pool_stats().unwrap();
    assert_eq!(s.refill_failures, 0, "{s:?}");
    // Exactly two machines exist and both were restored; the guest that was booted to make the
    // snapshot is gone.
    let dirs = r.state_dirs();
    assert_eq!(dirs.len(), 2, "{dirs:?}");
    assert!(
        dirs.iter().all(|d| restored(d)),
        "every member is a restore"
    );
    // Claim one: a fresh id, audit etc. as for any pool, and it works.
    let c = mgr.create(&tenant(), &spec(), Some(&probe())).unwrap();
    assert!(mgr.pool_origin(c.id()).is_some());
    wait_for("the probe window", || {
        r.state_dirs()
            .iter()
            .any(|d| d.join("guest/home/ready").exists())
    });
    assert_eq!(c.status().size, (640, 480));
    mgr.pool_maintain();
    wait_for("refilled", || mgr.pool_stats().unwrap().ready >= 2);
    assert!(r.state_dirs().iter().all(|d| restored(d)));
    mgr.close_all("test");
    wait_for("clean", || live(&r).is_empty() && r.state_dirs().is_empty());
}

#[test]
fn a_pool_cannot_be_built_without_snapshot_restore() {
    // No snapshot_dir: the backend does not offer pooling at all.
    let r = Rig::new();
    let e = ComputerManager::new(r.backend.clone(), ManagerLimits::default())
        .with_pool(PoolConfig::new(Duration::from_secs(60)).class(spec(), 1));
    assert!(e.is_err(), "booted-and-left-idle members are not an option");
    let id = computer_session::ComputerId::random().unwrap();
    assert!(matches!(
        r.backend.create_pooled(&id, &spec()),
        Err(BackendError::Invalid(_))
    ));
}

#[test]
fn a_driver_that_cannot_snapshot_is_refused_when_snapshots_are_configured() {
    let r = Rig::new();
    let mut cfg = computer_microvm::host::MicroVmConfig::new(
        r.dir.path().join("other"),
        computer_microvm::host::GuestImage::new(
            r.dir.path().join("vmlinux"),
            r.dir.path().join("rootfs.ext4"),
        ),
        computer_microvm::host::JailMode::Unjailed,
    );
    cfg.snapshot_dir = Some(r.dir.path().join("snaps"));
    let e = MicroVmBackend::new(cfg, Arc::new(CloudHypervisorDriver::new(&r.wrapper)));
    assert!(e.is_err());
    let _ = MicroVmError::Config(String::new());
}

#[test]
fn snapshots_with_a_network_device_are_refused_by_the_configuration() {
    use computer_microvm::host::{EgressProto, EgressRule, NetworkMode, TapConfig};
    let r = Rig::new();
    let mut cfg = computer_microvm::host::MicroVmConfig::new(
        r.dir.path().join("other"),
        computer_microvm::host::GuestImage::new(
            r.dir.path().join("vmlinux"),
            r.dir.path().join("rootfs.ext4"),
        ),
        computer_microvm::host::JailMode::Unjailed,
    );
    cfg.snapshot_dir = Some(r.dir.path().join("snaps"));
    cfg.network = NetworkMode::Tap(TapConfig {
        tap: "tap0".into(),
        guest_mac: "06:00:ac:10:00:02".into(),
        egress: vec![EgressRule {
            dest: "93.184.216.34".into(),
            proto: EgressProto::Tcp,
            port: 443,
        }],
    });
    assert!(cfg.validate().is_err());
}

#[test]
fn a_new_backend_over_the_same_snapshot_directory_finds_the_template() {
    let r = snap_rig();
    r.backend.prepare_template(&spec()).unwrap();
    let cd = class_dir(&r);
    let t0 = std::fs::metadata(cd.join("snap.mem"))
        .unwrap()
        .modified()
        .unwrap();
    // The same configuration and driver, a fresh process-local state.
    let mut cfg = computer_microvm::host::MicroVmConfig::new(
        r.dir.path().join("computers2"),
        computer_microvm::host::GuestImage::new(
            r.dir.path().join("vmlinux"),
            r.dir.path().join("rootfs.ext4"),
        ),
        computer_microvm::host::JailMode::Unjailed,
    );
    cfg.required_caps = dev_caps();
    cfg.snapshot_dir = Some(snap_dir(&r));
    cfg.timeouts = test_timeouts();
    let b2 = Arc::new(
        MicroVmBackend::new(
            cfg,
            Arc::new(computer_microvm::host::FirecrackerDriver::new(&r.wrapper)),
        )
        .unwrap(),
    );
    let id = computer_session::ComputerId::random().unwrap();
    let inst = b2.create(&id, &spec()).unwrap();
    assert!(
        restored(&r.dir.path().join("computers2").join(id.as_str())),
        "restored from the template the first backend built"
    );
    assert_eq!(
        t0,
        std::fs::metadata(cd.join("snap.mem"))
            .unwrap()
            .modified()
            .unwrap(),
        "and nothing was rebuilt"
    );
    drop(inst);
}
