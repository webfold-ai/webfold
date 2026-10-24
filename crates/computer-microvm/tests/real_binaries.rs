#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Checks against the **real** Firecracker, jailer and cloud-hypervisor binaries, as far as a host
//! without `/dev/kvm` lets them go. They are `#[ignore]`d and need:
//!
//! * `COMPUTERS_FC_RELEASE_DIR`: an extracted Firecracker release (`firecracker-vX-x86_64`,
//!   `jailer-vX-x86_64`),
//! * `COMPUTERS_CH_BIN`: a cloud-hypervisor binary (only for the last test),
//! * root for the jailer test.
//!
//! Run: `COMPUTERS_FC_RELEASE_DIR=... COMPUTERS_CH_BIN=... cargo test -p computer-microvm --test
//! real_binaries -- --ignored --test-threads=1`.
//!
//! What they prove: the argument and configuration forms the drivers produce are accepted by the real
//! programs, every API step up to `InstanceStart` succeeds against the real Firecracker (so the
//! read-back check is exercised against its real `GET /vm/config`), the real jailer builds the
//! chroot the plan describes, and teardown leaves nothing. What they cannot prove: that a guest
//! boots. `InstanceStart` fails here with Firecracker's own "Error creating KVM object".

mod support;

use computer_microvm::fake::firecracker::{FakeFcOptions, FakeFirecracker};
use computer_microvm::fake::http;
use computer_microvm::host::{
    CloudHypervisorDriver, FirecrackerDriver, GuestImage, JailConfig, JailMode, LaunchRequest,
    MicroVmConfig, MicroVmError, VmmDriver,
};
use serde_json::{json, Value};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

fn release_dir() -> PathBuf {
    PathBuf::from(std::env::var("COMPUTERS_FC_RELEASE_DIR").expect("set COMPUTERS_FC_RELEASE_DIR"))
}

fn find(dir: &Path, prefix: &str) -> PathBuf {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                n.starts_with(prefix)
                    && !n.ends_with(".debug")
                    && !n.ends_with(".json")
                    && !n.ends_with(".yaml")
            })
        })
        .unwrap_or_else(|| panic!("no {prefix}* in {}", dir.display()))
}

fn firecracker() -> PathBuf {
    find(&release_dir(), "firecracker-v")
}

fn files(dir: &Path) -> GuestImage {
    for (f, n) in [("vmlinux", 1 << 20), ("rootfs.ext4", 4 << 20)] {
        let p = dir.join(f);
        std::fs::write(&p, vec![0u8; n]).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    GuestImage::new(dir.join("vmlinux"), dir.join("rootfs.ext4"))
}

#[test]
#[ignore = "needs COMPUTERS_FC_RELEASE_DIR"]
fn firecracker_version_and_the_flag_the_plan_does_not_pass() {
    let fc = firecracker();
    let v = Command::new(&fc).arg("--version").output().unwrap();
    assert!(v.status.success());
    let text = String::from_utf8_lossy(&v.stdout);
    assert!(text.starts_with("Firecracker v"), "{text}");
    eprintln!("REAL: {}", text.lines().next().unwrap());
    // `--seccomp-level` no longer exists: seccomp is simply on by default, which is what the plan relies on.
    let old = Command::new(&fc)
        .args(["--seccomp-level", "2", "--api-sock", "/tmp/never.sock"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&old.stderr).contains("seccomp-level")
            || String::from_utf8_lossy(&old.stdout).contains("seccomp-level")
    );
    assert!(!old.status.success());
    let help = Command::new(&fc).arg("--help").output().unwrap();
    let help = String::from_utf8_lossy(&help.stdout);
    assert!(
        help.contains("--no-seccomp"),
        "the opt-out is explicit, so the default is on"
    );
    assert!(help.contains("--api-sock") && help.contains("--id"));
}

fn launch_unjailed(dir: &Path) -> Result<(), MicroVmError> {
    let state = dir.join("state");
    std::fs::create_dir(&state).unwrap();
    let mut cfg = MicroVmConfig::new(dir.join("base"), files(dir), JailMode::Unjailed);
    cfg.timeouts.api_ready = Duration::from_secs(10);
    let drv = FirecrackerDriver::new(firecracker());
    let block = computer_microvm::guest::GuestConfig {
        v: 1,
        key: "ab".repeat(32),
        width: 1280,
        height: 800,
        port: 10240,
        uid: 1000,
        gid: 1000,
        network: false,
        scratch_noexec: true,
        exit: computer_microvm::guest::ExitMode::Reset,
    }
    .to_block()
    .unwrap();
    drv.launch(&LaunchRequest {
        computer_id: "cmp_00000000000000000000000000000001",
        cfg: &cfg,
        state_dir: &state,
        guest_cfg_block: block,
    })
    .map(|_| ())
}

#[test]
#[ignore = "needs COMPUTERS_FC_RELEASE_DIR"]
fn the_driver_configures_the_real_firecracker_up_to_instance_start() {
    let d = tempfile::tempdir().unwrap();
    let err = launch_unjailed(d.path()).expect_err("without KVM the start must fail");
    // Every request before the start was accepted by the real server, and the read-back of its
    // real GET /vm/config matched; the failure is exactly the missing /dev/kvm.
    match &err {
        MicroVmError::Api { status: 400, fault } => {
            assert!(fault.contains("PUT /actions"), "{fault}");
            assert!(fault.contains("Kvm error"), "{fault}");
        }
        other => panic!("unexpected: {other}"),
    }
    eprintln!("REAL: stopped at: {err}");
    // Dropping the half-started VMM killed it and removed its sockets.
    let leftovers: Vec<_> = std::fs::read_dir(d.path().join("state"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert!(
        !leftovers.iter().any(|n| n == "api.sock" || n == "v.sock"),
        "{leftovers:?}"
    );
    assert!(support::pids_with(d.path().to_str().unwrap()).is_empty());
}

#[test]
#[ignore = "needs COMPUTERS_FC_RELEASE_DIR and root"]
fn the_real_jailer_builds_the_planned_chroot_and_teardown_removes_it() {
    if rustix::process::geteuid().as_raw() != 0 {
        panic!("needs root");
    }
    let rel = release_dir();
    let d = tempfile::tempdir().unwrap();
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    let img = files(d.path());
    let fc = firecracker();
    // cgroup v1 or v2, whichever this host runs.
    let v2 = std::fs::read_to_string("/proc/mounts")
        .unwrap()
        .lines()
        .any(|l| l.starts_with("cgroup2 /sys/fs/cgroup "));
    let mut j = JailConfig::new(
        find(&rel, "jailer-v"),
        &fc,
        d.path().join("jail"),
        65534,
        65534,
    );
    j.cgroup_version = if v2 {
        computer_microvm::host::CgroupVersion::V2
    } else {
        computer_microvm::host::CgroupVersion::V1
    };
    let mut cfg = MicroVmConfig::new(d.path().join("base"), img, JailMode::Jailer(j.clone()));
    cfg.timeouts.api_ready = Duration::from_secs(10);
    let state = d.path().join("state");
    std::fs::create_dir(&state).unwrap();
    let block = computer_microvm::guest::GuestConfig {
        v: 1,
        key: "cd".repeat(32),
        width: 1280,
        height: 800,
        port: 10240,
        uid: 1000,
        gid: 1000,
        network: false,
        scratch_noexec: true,
        exit: computer_microvm::guest::ExitMode::Reset,
    }
    .to_block()
    .unwrap();
    let r = FirecrackerDriver::new(&fc).launch(&LaunchRequest {
        computer_id: "cmp_00000000000000000000000000000002",
        cfg: &cfg,
        state_dir: &state,
        guest_cfg_block: block,
    });
    let err = r.err().expect("no KVM");
    eprintln!("REAL jailer: stopped at: {err}");
    match &err {
        MicroVmError::Api { fault, .. } => assert!(fault.contains("Kvm error"), "{fault}"),
        // On a host whose cgroup2 has no controllers delegated the real jailer refuses first.
        MicroVmError::VmmExited(m) => assert!(m.contains("ontroller"), "{m}"),
        other => panic!("{other}"),
    }
    // Torn down: no jail directory, no processes of the jail, no cgroup left.
    assert!(
        !d.path()
            .join("jail/firecracker-v1.17.0-x86_64")
            .join("cmp-00000000000000000000000000000002")
            .exists()
            || {
                let n = std::fs::read_dir(d.path().join("jail"))
                    .unwrap()
                    .flatten()
                    .flat_map(|e| std::fs::read_dir(e.path()).unwrap().flatten())
                    .count();
                n == 0
            }
    );
    assert!(support::pids_with("cmp-00000000000000000000000000000002").is_empty());
    let any = std::fs::read_dir("/sys/fs/cgroup")
        .unwrap()
        .flatten()
        .any(|e| {
            e.path()
                .join(fc.file_name().unwrap())
                .join("cmp-00000000000000000000000000000002")
                .exists()
        });
    assert!(!any, "a cgroup was left behind");
}

#[test]
#[ignore = "needs COMPUTERS_FC_RELEASE_DIR"]
fn the_real_firecracker_runs_with_its_seccomp_filters_on_by_default() {
    let d = tempfile::tempdir().unwrap();
    let sock = d.path().join("a.sock");
    let mut child = Command::new(firecracker())
        .arg("--api-sock")
        .arg(&sock)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    for _ in 0..200 {
        if sock.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    // Seccomp mode 2 is "filter": the status of the main thread and of the API thread.
    let status = |tid: &str| {
        std::fs::read_to_string(format!("/proc/{}/task/{tid}/status", child.id())).unwrap()
    };
    let main = status(&child.id().to_string());
    let tasks: Vec<String> = std::fs::read_dir(format!("/proc/{}/task", child.id()))
        .unwrap()
        .flatten()
        .map(|e| status(&e.file_name().to_string_lossy()))
        .collect();
    let seccomp: Vec<&str> = tasks
        .iter()
        .filter_map(|t| t.lines().find(|l| l.starts_with("Seccomp:")))
        .collect();
    eprintln!("REAL: threads' seccomp lines: {seccomp:?}");
    let _ = child.kill();
    let _ = child.wait();
    // Before boot the process has the main thread (no filter, it only waits) and the API thread
    // (filtered). The VMM and vCPU threads, which carry the larger filters, exist only after a start,
    // which needs KVM: not observed here.
    let _ = main;
    assert!(
        seccomp.iter().any(|l| l.ends_with('2')),
        "the API thread has no seccomp filter: {seccomp:?}"
    );
}

const PROBES: &[(&str, &str, &str)] = &[
    ("GET", "/", ""),
    ("GET", "/version", ""),
    ("GET", "/machine-config", ""),
    ("GET", "/nothing", ""),
    ("DELETE", "/boot-source", ""),
    ("PUT", "/boot-source", "{}"),
    (
        "PUT",
        "/boot-source",
        r#"{"kernel_image_path":"/nonexistent"}"#,
    ),
    (
        "PUT",
        "/boot-source",
        r#"{"kernel_image_path":"@K","bogus":1}"#,
    ),
    (
        "PUT",
        "/boot-source",
        r#"{"kernel_image_path":"@K","boot_args":"console=ttyS0"}"#,
    ),
    (
        "PUT",
        "/machine-config",
        r#"{"vcpu_count":0,"mem_size_mib":128}"#,
    ),
    (
        "PUT",
        "/machine-config",
        r#"{"vcpu_count":33,"mem_size_mib":128}"#,
    ),
    (
        "PUT",
        "/machine-config",
        r#"{"vcpu_count":32,"mem_size_mib":128}"#,
    ),
    (
        "PUT",
        "/machine-config",
        r#"{"vcpu_count":3,"mem_size_mib":128}"#,
    ),
    (
        "PUT",
        "/machine-config",
        r#"{"vcpu_count":3,"mem_size_mib":128,"smt":true}"#,
    ),
    ("PUT", "/machine-config", r#"{"vcpu_count":2}"#),
    (
        "PUT",
        "/machine-config",
        r#"{"vcpu_count":2,"mem_size_mib":0}"#,
    ),
    (
        "PUT",
        "/machine-config",
        r#"{"vcpu_count":256,"mem_size_mib":128}"#,
    ),
    (
        "PUT",
        "/machine-config",
        r#"{"vcpu_count":"2","mem_size_mib":128}"#,
    ),
    (
        "PUT",
        "/machine-config",
        r#"{"vcpu_count":2,"mem_size_mib":128,"x":1}"#,
    ),
    (
        "PUT",
        "/machine-config",
        r#"{"vcpu_count":1,"mem_size_mib":129,"huge_pages":"2M"}"#,
    ),
    (
        "PUT",
        "/drives/a",
        r#"{"drive_id":"b","is_root_device":true,"path_on_host":"@R"}"#,
    ),
    (
        "PUT",
        "/drives/a",
        r#"{"drive_id":"a","is_root_device":true,"path_on_host":"/nonexistent"}"#,
    ),
    (
        "PUT",
        "/drives/a",
        r#"{"drive_id":"a","path_on_host":"@R"}"#,
    ),
    (
        "PUT",
        "/drives/a",
        r#"{"drive_id":"a","is_root_device":true,"path_on_host":"@R","is_read_only":true,"cache_type":"Bogus"}"#,
    ),
    (
        "PUT",
        "/drives/a",
        r#"{"drive_id":"a","is_root_device":true,"path_on_host":"@R","is_read_only":true}"#,
    ),
    (
        "PUT",
        "/drives/b",
        r#"{"drive_id":"b","is_root_device":true,"path_on_host":"@R","is_read_only":true}"#,
    ),
    (
        "PUT",
        "/drives/b",
        r#"{"drive_id":"b","is_root_device":false,"path_on_host":"@R","is_read_only":true}"#,
    ),
    (
        "PUT",
        "/drives/c",
        r#"{"drive_id":"c","is_root_device":false,"is_read_only":true}"#,
    ),
    ("PUT", "/vsock", r#"{"guest_cid":3}"#),
    ("PUT", "/vsock", r#"{"guest_cid":2,"uds_path":"@S1"}"#),
    (
        "PUT",
        "/vsock",
        r#"{"guest_cid":3,"uds_path":"/nonexistent-dir/v.sock"}"#,
    ),
    (
        "PUT",
        "/vsock",
        r#"{"guest_cid":4294967296,"uds_path":"@S2"}"#,
    ),
    (
        "PUT",
        "/network-interfaces/eth0",
        r#"{"iface_id":"eth1","host_dev_name":"tap0"}"#,
    ),
    ("PUT", "/network-interfaces/eth0", r#"{"iface_id":"eth0"}"#),
    (
        "PUT",
        "/network-interfaces/eth0",
        r#"{"iface_id":"eth0","host_dev_name":"tap0","guest_mac":"zz"}"#,
    ),
    (
        "PUT",
        "/network-interfaces/eth0",
        r#"{"iface_id":"eth0","host_dev_name":"tap0"}"#,
    ),
    ("PUT", "/actions", r#"{"action_type":"Bogus"}"#),
    ("PUT", "/actions", ""),
    ("PUT", "/actions", r#"{"action_type":"SendCtrlAltDel"}"#),
    (
        "PUT",
        "/actions",
        r#"{"action_type":"InstanceStart","extra":1}"#,
    ),
];

fn http_call(sock: &Path, method: &str, path: &str, body: &str) -> u16 {
    let c = computer_microvm::host::api::ApiClient::new(sock, Duration::from_secs(5));
    let v: Option<Value> = if body.is_empty() {
        None
    } else {
        serde_json::from_str(body).ok()
    };
    match (body.is_empty(), &v) {
        (false, None) => unreachable!("probe bodies are valid JSON"),
        _ => c.call(method, path, v.as_ref()).unwrap().status,
    }
}

#[test]
#[ignore = "needs COMPUTERS_FC_RELEASE_DIR"]
fn the_fake_firecracker_answers_every_probe_with_the_same_status_as_the_real_one() {
    let d = tempfile::tempdir().unwrap();
    let img = files(d.path());
    let (k, r) = (
        img.kernel.display().to_string(),
        img.rootfs.display().to_string(),
    );
    // Real.
    let real_sock = d.path().join("real.sock");
    let mut child = Command::new(firecracker())
        .args(["--api-sock"])
        .arg(&real_sock)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // Fake (no KVM, like this host).
    let fake_sock = d.path().join("fake.sock");
    let listener = std::os::unix::net::UnixListener::bind(&fake_sock).unwrap();
    listener.set_nonblocking(true).unwrap();
    let fake = Arc::new(FakeFirecracker::new(FakeFcOptions {
        id: "t".into(),
        kvm: false,
    }));
    let stop = Arc::new(AtomicBool::new(false));
    let (f2, s2) = (fake.clone(), stop.clone());
    let server = std::thread::spawn(move || http::serve(&listener, &s2, &move |rq| f2.handle(&rq)));
    for _ in 0..200 {
        if real_sock.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut mismatches = Vec::new();
    for (i, (m, p, b)) in PROBES.iter().enumerate() {
        let sub = |s: &str, tag: &str| {
            s.replace("@K", &k)
                .replace("@R", &r)
                .replace(
                    "@S1",
                    &d.path()
                        .join(format!("{tag}-s1.sock"))
                        .display()
                        .to_string(),
                )
                .replace(
                    "@S2",
                    &d.path()
                        .join(format!("{tag}-s2.sock"))
                        .display()
                        .to_string(),
                )
        };
        let (rs, fs) = (
            http_call(&real_sock, m, p, &sub(b, "real")),
            http_call(&fake_sock, m, p, &sub(b, "fake")),
        );
        if rs != fs {
            mismatches.push(format!("#{i} {m} {p} {b}: real {rs}, fake {fs}"));
        }
    }
    // The start, with a kernel and a root drive configured, fails the same way in both.
    let (rs, fs) = (
        http_call(
            &real_sock,
            "PUT",
            "/actions",
            r#"{"action_type":"InstanceStart"}"#,
        ),
        http_call(
            &fake_sock,
            "PUT",
            "/actions",
            r#"{"action_type":"InstanceStart"}"#,
        ),
    );
    if rs != fs {
        mismatches.push(format!("InstanceStart: real {rs}, fake {fs}"));
    }
    // And the configuration the two hold afterwards has the same shape.
    let shape = |sock: &Path| {
        let c = computer_microvm::host::api::ApiClient::new(sock, Duration::from_secs(5));
        let v = c.get("/vm/config").unwrap().json().unwrap();
        let mut keys: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    };
    let (rk, fk) = (shape(&real_sock), shape(&fake_sock));
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = child.kill();
    let _ = child.wait();
    server.join().unwrap();
    eprintln!(
        "REAL: {} probes compared, {} mismatches",
        PROBES.len() + 1,
        mismatches.len()
    );
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    assert_eq!(rk, fk, "GET /vm/config has the same top-level keys");
    let _ = json!(null);
}

#[test]
#[ignore = "needs COMPUTERS_CH_BIN"]
fn cloud_hypervisor_accepts_the_launch_arguments_and_stops_at_the_missing_hypervisor() {
    let ch = PathBuf::from(std::env::var("COMPUTERS_CH_BIN").expect("set COMPUTERS_CH_BIN"));
    let v = Command::new(&ch).arg("--version").output().unwrap();
    let text = String::from_utf8_lossy(&v.stdout).into_owned();
    assert!(text.starts_with("cloud-hypervisor"), "{text}");
    eprintln!("REAL: {}", text.trim());
    let d = tempfile::tempdir().unwrap();
    let cfg = MicroVmConfig::new(d.path().join("b"), files(d.path()), JailMode::Unjailed);
    let state = d.path().join("s");
    std::fs::create_dir(&state).unwrap();
    for landlock in [false, true] {
        // Landlock is configured over REST, so the command line is the same either way.
        let drv = CloudHypervisorDriver::new(&ch).with_landlock(landlock);
        let plan = computer_microvm::host::jail::build_plan(
            &cfg,
            "cmp_00000000000000000000000000000003",
            &state,
            vec![],
            &ch,
        )
        .unwrap();
        let args = drv.args(&plan);
        let out = Command::new(&ch)
            .args(&args)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        // Argument parsing succeeded (it would say "unexpected argument" / "invalid value"); the
        // failure is the missing /dev/kvm, reported after parsing.
        assert!(
            !err.contains("unexpected argument")
                && !err.contains("invalid value")
                && !err.contains("Usage:"),
            "landlock={landlock}: {err}"
        );
        assert!(err.contains("hypervisor"), "landlock={landlock}: {err}");
        assert!(!out.status.success());
    }
}

// ---- snapshot requests ---------------------------------------------------------------------------
//
// Firecracker v1.17.0 answered each of these (probed by hand and recorded here). Every one is a 400;
// what is compared is the status and the *kind* of refusal, because the words differ.

fn http_fault(sock: &Path, method: &str, path: &str, body: &str) -> (u16, String) {
    let c = computer_microvm::host::api::ApiClient::new(sock, Duration::from_secs(5));
    let v: Option<Value> = if body.is_empty() {
        None
    } else {
        serde_json::from_str(body).ok()
    };
    let r = c.call(method, path, v.as_ref()).unwrap();
    let fault = r.fault();
    (r.status, fault)
}

fn kind(fault: &str) -> &'static str {
    if fault.contains("deserializing the json body") {
        "bad body"
    } else if fault.contains("not supported before starting") {
        "needs a started VM"
    } else if fault.contains("not allowed after configuring") {
        "not after configuring"
    } else if fault.contains("Invalid request method and/or path") {
        "no such route"
    } else if fault.contains("Empty PUT request") {
        "empty body"
    } else if fault.starts_with("Load snapshot error") {
        "load failed"
    } else {
        "other"
    }
}

const SNAP_MEM: &str = r#""mem_backend":{"backend_type":"File","backend_path":"@M"}"#;

fn snapshot_probes() -> Vec<(&'static str, &'static str, String)> {
    let m = SNAP_MEM;
    vec![
        ("PUT", "/snapshot/load", r#"{"snapshot_path":"@S"}"#.into()),
        ("PUT", "/snapshot/load", r#"{"mem_file_path":"@M"}"#.into()),
        (
            "PUT",
            "/snapshot/load",
            format!(r#"{{"snapshot_path":"@S","mem_file_path":"@M",{m}}}"#),
        ),
        (
            "PUT",
            "/snapshot/load",
            r#"{"snapshot_path":"@S","mem_backend":{"backend_type":"Bogus","backend_path":"@M"}}"#
                .into(),
        ),
        (
            "PUT",
            "/snapshot/load",
            format!(r#"{{"snapshot_path":"@S",{m},"surprise":1}}"#),
        ),
        (
            "PUT",
            "/snapshot/load",
            format!(r#"{{"snapshot_path":"@S",{m},"resume_vm":"yes"}}"#),
        ),
        (
            "PUT",
            "/snapshot/load",
            format!(r#"{{"snapshot_path":"@S",{m},"huge_pages":"Bogus"}}"#),
        ),
        (
            "PUT",
            "/snapshot/load",
            format!(r#"{{"snapshot_path":"@S",{m},"vsock_override":{{}}}}"#),
        ),
        (
            "PUT",
            "/snapshot/load",
            format!(r#"{{"snapshot_path":"@S",{m},"vsock_override":{{"uds_path":5}}}}"#),
        ),
        (
            "PUT",
            "/snapshot/load",
            format!(r#"{{"snapshot_path":5,{m}}}"#),
        ),
        ("PUT", "/snapshot/load", "[]".into()),
        ("PUT", "/snapshot/create", r#"{"snapshot_path":"a"}"#.into()),
        (
            "PUT",
            "/snapshot/create",
            r#"{"snapshot_path":"a","mem_file_path":"b","x":1}"#.into(),
        ),
        (
            "PUT",
            "/snapshot/create",
            r#"{"snapshot_path":"a","mem_file_path":"b","snapshot_type":"Bogus"}"#.into(),
        ),
        (
            "PUT",
            "/snapshot/create",
            r#"{"snapshot_path":"a","mem_file_path":"b"}"#.into(),
        ),
        (
            "PUT",
            "/snapshot/create",
            r#"{"snapshot_path":"a","mem_file_path":"b","snapshot_type":"Full","sync_snapshot_files":false}"#
                .into(),
        ),
        ("PATCH", "/vm", r#"{"state":"Paused"}"#.into()),
        ("PATCH", "/vm", r#"{"state":"Resumed"}"#.into()),
        ("PATCH", "/vm", r#"{"state":"Bogus"}"#.into()),
        ("PATCH", "/vm", "{}".into()),
        ("PATCH", "/vm", r#"{"state":"Paused","x":1}"#.into()),
        ("GET", "/vm", String::new()),
    ]
}

#[test]
#[ignore = "needs COMPUTERS_FC_RELEASE_DIR"]
fn the_fake_firecracker_answers_snapshot_requests_like_the_real_one() {
    let d = tempfile::tempdir().unwrap();
    let (st, mem) = (d.path().join("st.snap"), d.path().join("mem.snap"));
    std::fs::write(&st, b"").unwrap();
    std::fs::write(&mem, b"").unwrap();
    let real_sock = d.path().join("real.sock");
    let mut child = Command::new(firecracker())
        .args(["--api-sock"])
        .arg(&real_sock)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let fake_sock = d.path().join("fake.sock");
    let listener = std::os::unix::net::UnixListener::bind(&fake_sock).unwrap();
    listener.set_nonblocking(true).unwrap();
    let fake = Arc::new(FakeFirecracker::new(FakeFcOptions {
        id: "t".into(),
        kvm: false,
    }));
    let stop = Arc::new(AtomicBool::new(false));
    let (f2, s2) = (fake.clone(), stop.clone());
    let server = std::thread::spawn(move || http::serve(&listener, &s2, &move |rq| f2.handle(&rq)));
    for _ in 0..200 {
        if real_sock.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let sub = |s: &str| {
        s.replace("@S", &st.display().to_string())
            .replace("@M", &mem.display().to_string())
    };
    let mut mismatches = Vec::new();
    let probes = snapshot_probes();
    for (m, p, b) in &probes {
        let b = sub(b);
        let (rs, rf) = http_fault(&real_sock, m, p, &b);
        let (fs, ff) = http_fault(&fake_sock, m, p, &b);
        if rs != fs || kind(&rf) != kind(&ff) {
            mismatches.push(format!(
                "{m} {p} {b}\n   real {rs} [{}] {rf}\n   fake {fs} [{}] {ff}",
                kind(&rf),
                kind(&ff)
            ));
        }
    }
    // Once a boot-specific resource is configured, a load is refused by both.
    let cfgbody = r#"{"vcpu_count":1,"mem_size_mib":128}"#;
    let load = sub(&format!(r#"{{"snapshot_path":"@S",{SNAP_MEM}}}"#));
    http_call(&real_sock, "PUT", "/machine-config", cfgbody);
    http_call(&fake_sock, "PUT", "/machine-config", cfgbody);
    let (rs, rf) = http_fault(&real_sock, "PUT", "/snapshot/load", &load);
    let (fs, ff) = http_fault(&fake_sock, "PUT", "/snapshot/load", &load);
    if rs != fs || kind(&rf) != kind(&ff) {
        mismatches.push(format!(
            "load after machine-config: real {rs} [{rf}], fake {fs} [{ff}]"
        ));
    }
    let _ = child.kill();
    let _ = child.wait();
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    server.join().unwrap();
    eprintln!(
        "REAL: {} snapshot probes compared, {} mismatches",
        probes.len() + 1,
        mismatches.len()
    );
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

/// A load that is accepted for processing and then fails ends the real process. The fake says it
/// would have exited.
#[test]
#[ignore = "needs COMPUTERS_FC_RELEASE_DIR"]
fn a_snapshot_load_that_fails_ends_the_process_in_the_real_firecracker_and_the_fake() {
    let d = tempfile::tempdir().unwrap();
    let mem = d.path().join("mem.snap");
    std::fs::write(&mem, b"").unwrap();
    let empty = d.path().join("empty.snap");
    std::fs::write(&empty, b"").unwrap();
    let short = d.path().join("short.snap");
    std::fs::write(&short, b"abc").unwrap();
    let cases = [d.path().join("no-such-file.snap"), empty, short];
    for (i, state) in cases.iter().enumerate() {
        let body = format!(
            r#"{{"snapshot_path":"{}","mem_backend":{{"backend_type":"File","backend_path":"{}"}}}}"#,
            state.display(),
            mem.display()
        );
        let sock = d.path().join(format!("real{i}.sock"));
        let mut child = Command::new(firecracker())
            .args(["--api-sock"])
            .arg(&sock)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        for _ in 0..200 {
            if sock.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let (rs, rf) = http_fault(&sock, "PUT", "/snapshot/load", &body);
        let mut exited = false;
        for _ in 0..100 {
            if child.try_wait().unwrap().is_some() {
                exited = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = child.kill();
        let _ = child.wait();
        let fake = FakeFirecracker::new(FakeFcOptions {
            id: "t".into(),
            kvm: false,
        });
        let resp = fake.handle(&http::Request {
            method: "PUT".into(),
            path: "/snapshot/load".into(),
            body: body.clone().into_bytes(),
        });
        let fake_exit = fake.exit.load(std::sync::atomic::Ordering::SeqCst);
        eprintln!(
            "REAL case {i}: real {rs} exited={exited} [{rf}]; fake {} exit={fake_exit}",
            resp.status
        );
        assert_eq!(rs, resp.status, "case {i}");
        assert!(exited, "case {i}: the real Firecracker ends the process");
        assert!(fake_exit, "case {i}: and the fake says it would have");
        assert!(rf.starts_with("Load snapshot error"), "{rf}");
    }
}

/// The driver's own restore request, sent to the real Firecracker: the body is accepted (the real
/// server gets as far as reading the state file) and a state file that is not a snapshot is
/// refused with the load error, not with a complaint about the request. A valid snapshot needs a
/// guest, which needs KVM: not exercised.
#[test]
#[ignore = "needs COMPUTERS_FC_RELEASE_DIR"]
fn the_drivers_restore_request_reaches_the_real_firecrackers_snapshot_reader() {
    use computer_microvm::host::jail::SnapshotFiles;
    use computer_microvm::host::RestoreRequest;
    let d = tempfile::tempdir().unwrap();
    let state = d.path().join("state");
    std::fs::create_dir(&state).unwrap();
    let cfg = {
        let mut c = MicroVmConfig::new(d.path().join("base"), files(d.path()), JailMode::Unjailed);
        c.timeouts.api_ready = Duration::from_secs(10);
        c
    };
    let (st, mem) = (d.path().join("snap.state"), d.path().join("snap.mem"));
    std::fs::write(&st, b"not a snapshot, but longer than a checksum").unwrap();
    std::fs::write(&mem, b"memory").unwrap();
    let files = SnapshotFiles {
        state: st,
        mem,
        template_state_dir: d.path().join("tplvm"),
    };
    let drv = FirecrackerDriver::new(firecracker());
    let err = drv
        .restore(&RestoreRequest {
            computer_id: "cmp_00000000000000000000000000000002",
            cfg: &cfg,
            state_dir: &state,
            files: &files,
            keyless_block: vec![0; 4096],
        })
        .err()
        .expect("a state file that is not a snapshot must be refused");
    let text = err.to_string();
    eprintln!("REAL: restore of a bogus snapshot: {text}");
    assert!(
        text.contains("Load snapshot error"),
        "the request itself was refused instead of the snapshot: {text}"
    );
    assert!(!text.contains("deserializing"), "{text}");
}
