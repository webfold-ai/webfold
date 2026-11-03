#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The container tier against a real runtime: lifecycle, namespaces, filesystem, seccomp.

mod support;

use computer_session::{ComputerBackend, Instance};
use serde_json::Value;
use std::path::Path;
use support::*;

fn num(v: &Value, k: &str) -> i64 {
    v[k].as_i64()
        .unwrap_or_else(|| panic!("{k} is not a number in {v}"))
}

#[test]
fn a_computer_starts_serves_pixels_runs_a_workload_and_leaves_nothing_behind() {
    if !can_run("lifecycle") {
        return;
    }
    let r = rig();
    let host_x_before: Vec<_> = std::fs::read_dir("/tmp/.X11-unix")
        .map(|d| d.flatten().map(|e| e.file_name()).collect())
        .unwrap_or_default();
    let t0 = std::time::Instant::now();
    let mut inst = create(&r);
    eprintln!("start latency: {:?}", t0.elapsed());
    let leaks = leaks_of(&inst);
    assert!(inst.is_alive());
    assert_eq!(inst.size(), (640, 480));
    let mut frames = inst.frame_source().unwrap();
    assert_eq!(frames.size().unwrap(), (640, 480));
    let px = frames
        .grab(computer_display::Rect {
            x: 0,
            y: 0,
            w: 640,
            h: 480,
        })
        .unwrap();
    assert_eq!(px.len(), 640 * 480 * 4, "a frame came out of the container");
    let mut input = inst.input_sink().unwrap();
    input.pointer(0, 10, 10).unwrap();
    input.key(true, 0x61).unwrap();
    input.key(false, 0x61).unwrap();
    // A workload runs, and its exit code comes back.
    let ok = probe(&mut inst, &["ready"]);
    assert_eq!(ok["ready"], true);
    let id = probe_bg(&mut inst, &["exit", "7"]);
    wait_for("exit", || {
        inst.workloads().iter().any(|w| w.id == id && !w.running)
    });
    assert_eq!(
        inst.workloads()
            .iter()
            .find(|w| w.id == id)
            .unwrap()
            .exit_code,
        Some(7)
    );
    // The display never touched the host's shared socket directory.
    let host_x_after: Vec<_> = std::fs::read_dir("/tmp/.X11-unix")
        .map(|d| d.flatten().map(|e| e.file_name()).collect())
        .unwrap_or_default();
    // (Other tests may add and remove their own decoys; ours is the display number 1.)
    let x1 = std::ffi::OsString::from("X1");
    assert_eq!(host_x_before.contains(&x1), host_x_after.contains(&x1));
    assert!(
        inst.dir().join("x11/X1").exists(),
        "the socket lives in the Computer's own directory"
    );
    drop(frames);
    drop(input);
    inst.destroy();
    assert_no_leaks(&r, &leaks);
    assert!(!inst.is_alive());
    inst.destroy(); // idempotent
}

#[test]
fn the_trait_object_path_works_like_the_concrete_one() {
    if !can_run("trait object") {
        return;
    }
    let r = rig();
    let b: &dyn ComputerBackend = &r.backend;
    assert_eq!(b.name(), "oci");
    let mut i = b.create(&new_id(), &spec()).unwrap();
    let h = i.hardening();
    assert_eq!(h.tier, "container");
    assert!(
        h.shared_kernel,
        "a container shares the host kernel, and says so"
    );
    assert!(h.pid_isolated && h.network_isolated && h.no_new_privs);
    assert!(i.x11_addr().is_some());
    assert!(i.usage().is_some());
    assert!(i.fault().is_none());
    i.destroy();
}

#[test]
fn every_namespace_is_a_new_one_and_the_user_namespace_maps_no_host_root() {
    if !can_run("namespaces") {
        return;
    }
    let r = rig();
    let mut inst = create(&r);
    let pid = inst.report().init_pid;
    for ns in ["pid", "mnt", "net", "ipc", "uts", "user", "cgroup"] {
        let host = std::fs::read_link(format!("/proc/self/ns/{ns}")).unwrap();
        let theirs = std::fs::read_link(format!("/proc/{pid}/ns/{ns}")).unwrap();
        assert_ne!(
            host, theirs,
            "the container shares the host's {ns} namespace"
        );
    }
    // The id range is this Computer's own and starts above every system id.
    let (base, width) = inst.report().id_range.unwrap();
    assert!(base >= 65536 && width == 65536);
    let map = std::fs::read_to_string(format!("/proc/{pid}/uid_map")).unwrap();
    let f: Vec<u64> = map.split_whitespace().map(|x| x.parse().unwrap()).collect();
    assert_eq!(f, vec![0, u64::from(base), 65536], "{map}");
    // The workload's files on the host belong to the mapped uid, not to root.
    let md = std::fs::metadata(inst.dir().join("home")).unwrap();
    assert_eq!(std::os::unix::fs::MetadataExt::uid(&md), base + 65532);
    let info = probe(&mut inst, &["info"]);
    assert_eq!(num(&info, "uid"), 65532);
    assert_eq!(num(&info, "euid"), 65532);
    assert_eq!(info["hostname"], "computer");
    assert_eq!(
        num(&info, "ppid"),
        0,
        "its parent is outside its pid namespace"
    );
    // Only this Computer's processes are visible: init, the display, the probe (+ xkbcomp's shell
    // while it lasts).
    let pids = info["pids_visible"].as_array().unwrap();
    assert!(pids.len() <= 5, "{pids:?}");
    assert!(info["proc1_cmdline"]
        .as_str()
        .unwrap()
        .starts_with("/usr/libexec/computer-init"));
    // /proc/self/cgroup shows the cgroup namespace's root, not the host path.
    assert!(
        !info["cgroup"].as_str().unwrap().contains("tascloud"),
        "{}",
        info["cgroup"]
    );
    // Two Computers get disjoint host ranges and cannot see each other's processes.
    let mut other = create(&r);
    let (b2, _) = other.report().id_range.unwrap();
    assert!(b2 >= base + 65536 || b2 + 65536 <= base, "ranges overlap");
    let info2 = probe(&mut other, &["info"]);
    assert!(info2["pids_visible"].as_array().unwrap().len() <= 5);
    assert_ne!(
        std::fs::read_link(format!("/proc/{}/ns/pid", other.report().init_pid)).unwrap(),
        std::fs::read_link(format!("/proc/{pid}/ns/pid")).unwrap()
    );
    drop(other);
    drop(inst);
}

#[test]
fn the_filesystem_is_read_only_noexec_and_private() {
    if !can_run("filesystem") {
        return;
    }
    // A decoy in the host's shared X directory must be invisible inside.
    let decoy_dir = Path::new("/tmp/.X11-unix");
    let created_dir = !decoy_dir.exists();
    std::fs::create_dir_all(decoy_dir).unwrap();
    let decoy = decoy_dir.join("X31337");
    std::fs::write(&decoy, b"host").unwrap();
    let r = rig();
    let mut inst = create(&r);
    let info = probe(&mut inst, &["info"]);
    let _ = std::fs::remove_file(&decoy);
    if created_dir {
        let _ = std::fs::remove_dir(decoy_dir);
    }
    assert_eq!(
        info["x11_dir"],
        serde_json::json!(["X1"]),
        "only this Computer's socket"
    );
    // Read-only root: EROFS (30).
    for k in ["write_usr", "write_etc", "write_root"] {
        assert_eq!(num(&info, k), 30, "{k}: {}", info[k]);
    }
    // Writable, but not executable, in the places a workload may write.
    assert_eq!(info["write_tmp"], "ok");
    assert_eq!(info["write_scratch"], "ok");
    assert_eq!(num(&info, "exec_from_tmp"), 13, "EACCES: /tmp is noexec");
    assert_eq!(
        num(&info, "exec_from_scratch"),
        13,
        "EACCES: /scratch is noexec"
    );
    // The cookie is readable by the workload but not writable; resolv.conf is read-only.
    assert_eq!(info["read_xauth"], "ok");
    assert_ne!(info["write_xauth"], "ok");
    assert_ne!(info["write_resolv"], "ok");
    assert_ne!(info["write_proc_sys"], "ok");
    // No sysfs, masked kernel memory, no way to become another user.
    assert_eq!(info["sys_exists"], false);
    assert!(
        info["kcore"].get("errno").is_some() || num(&info["kcore"], "read_bytes") == 0,
        "{}",
        info["kcore"]
    );
    assert_eq!(num(&info, "setuid_0"), 1);
    // Mount flags as the container sees them.
    let mounts = info["mounts"].as_array().unwrap();
    let find = |mp: &str| {
        mounts
            .iter()
            .find(|m| m["mp"] == mp)
            .unwrap_or_else(|| panic!("no mount {mp}"))
    };
    assert!(
        find("/")["opts"].as_str().unwrap().starts_with("ro"),
        "{}",
        find("/")
    );
    for mp in [
        "/tmp",
        "/scratch",
        "/tmp/.X11-unix",
        "/dev/shm",
        "/var/lib/xkb",
    ] {
        let o = find(mp)["opts"].as_str().unwrap();
        for need in ["nosuid", "noexec", "nodev"] {
            assert!(o.contains(need), "{mp} lacks {need}: {o}");
        }
    }
    assert_eq!(find("/tmp")["fstype"], "tmpfs");
    // Capabilities and flags.
    let st = &info["status"];
    for cap in ["CapInh", "CapPrm", "CapEff", "CapBnd", "CapAmb"] {
        assert_eq!(st[cap], "0000000000000000", "{cap}");
    }
    assert_eq!(st["NoNewPrivs"], "1");
    assert_eq!(st["Seccomp"], "2");
    drop(inst);
}

#[test]
fn seccomp_blocks_the_escape_and_pivot_syscalls_and_allows_what_a_desktop_needs() {
    if !can_run("seccomp") {
        return;
    }
    let r = rig();
    let mut inst = create(&r);
    let s = probe(&mut inst, &["syscalls"]);
    eprintln!("{s:#}");
    // Each of these would reach the kernel and do something else (succeed, EBADF, EFAULT, EINVAL)
    // without the filter; EPERM here is the filter.
    for name in [
        "ptrace_traceme",
        "unshare_newuser",
        "unshare_newns",
        "setns",
        "bpf",
        "keyctl",
        "add_key",
        "perf_event_open",
        "userfaultfd",
        "io_uring_setup",
        "process_vm_readv",
        "kcmp",
        "memfd_create",
        "execveat_empty_path",
        "clone_newuser",
        "clone_newnet",
        "clone_newns",
        "clone_newpid",
        "socket_netlink",
        "socket_alg",
        "socket_vsock",
        "mmap_rwx",
        "mprotect_rwx",
        "mount",
        "umount2",
        "pivot_root",
        "chroot",
        "kexec_load",
        "init_module",
        "finit_module",
        "reboot_badmagic",
        "swapon",
        "settimeofday",
        "sethostname",
        "open_by_handle_at",
        "socket_packet",
        "socket_key",
    ] {
        assert_eq!(
            num(&s, name),
            1,
            "{name} must be refused with EPERM, got {}",
            s[name]
        );
    }
    // clone3 cannot be filtered by flag, so it reports ENOSYS and libc falls back to clone.
    assert_eq!(num(&s, "clone3"), 38);
    // What a desktop needs still works.
    for name in ["fork", "socket_unix", "socket_inet", "mmap_rw", "mmap_rx"] {
        assert_eq!(num(&s, name), 0, "{name} must work, got {}", s[name]);
    }
    // IPv6 passes the filter; the host kernel may simply not have it (EAFNOSUPPORT, 97, here).
    assert!(
        matches!(num(&s, "socket_inet6"), 0 | 97),
        "socket_inet6: {}",
        s["socket_inet6"]
    );
    drop(inst);
}

#[test]
fn the_relaxations_are_real_and_off_by_default() {
    if !can_run("seccomp relaxations") {
        return;
    }
    let r = rig_with(|c| {
        c.seccomp = computer_oci::SeccompOptions {
            allow_wx: true,
            allow_memfd: true,
        }
    });
    let mut inst = create(&r);
    let s = probe(&mut inst, &["syscalls"]);
    assert_eq!(num(&s, "mmap_rwx"), 0);
    assert_eq!(num(&s, "mprotect_rwx"), 0);
    assert_eq!(num(&s, "memfd_create"), 0);
    // The namespace and escape rules do not move with the relaxations.
    assert_eq!(num(&s, "unshare_newuser"), 1);
    assert_eq!(num(&s, "ptrace_traceme"), 1);
    assert_eq!(num(&s, "clone_newnet"), 1);
    drop(inst);
}

#[test]
fn landlock_required_is_refused_rather_than_silently_skipped() {
    if !can_run("landlock required") {
        return;
    }
    let r = rig();
    let mut s = spec();
    s.hardening.landlock = computer_session::LandlockMode::Required;
    let e = r.backend.create(&new_id(), &s).err().unwrap();
    assert!(
        matches!(e, computer_session::BackendError::HardeningUnavailable(_)),
        "{e}"
    );
    // And nothing was left behind by the refusal.
    assert!(r.backend.runtime().list().unwrap().is_empty());
    // Best effort starts and reports honestly that nothing was applied.
    let mut s = spec();
    s.hardening.landlock = computer_session::LandlockMode::BestEffort;
    let i = r.backend.create(&new_id(), &s).unwrap();
    assert!(matches!(
        i.hardening().landlock,
        computer_session::LandlockStatus::Unavailable(_)
    ));
}

#[test]
fn bad_requests_are_refused_before_anything_starts() {
    if !can_run("bad requests") {
        return;
    }
    let r = rig();
    let mut s = spec();
    s.width = 10;
    assert!(r.backend.create(&new_id(), &s).is_err());
    let mut i = create(&r);
    for bad in [computer_session::WorkloadSpec::new("relative", &[]), {
        let mut w = computer_session::WorkloadSpec::new("/bin/true", &[]);
        w.env = vec![("LD_PRELOAD".into(), "/x".into())];
        w
    }] {
        assert!(i.exec(&bad).is_err());
    }
    for _ in 0..8 {
        i.exec(&computer_session::WorkloadSpec::new(
            PROBE,
            &["sleep", "30"],
        ))
        .unwrap();
    }
    assert!(
        i.exec(&computer_session::WorkloadSpec::new(
            PROBE,
            &["sleep", "30"]
        ))
        .is_err(),
        "too many workloads"
    );
    assert!(r.backend.runtime().list().unwrap().len() == 1);
}

#[test]
fn a_missing_program_is_reported_as_a_failed_workload_not_a_hang() {
    if !can_run("missing program") {
        return;
    }
    let r = rig();
    let mut i = create(&r);
    let id = i
        .exec(&computer_session::WorkloadSpec::new(
            "/usr/bin/does-not-exist",
            &[],
        ))
        .unwrap();
    wait_for("the failed exec", || {
        i.workloads().iter().any(|w| w.id == id && !w.running)
    });
    assert_ne!(
        i.workloads().iter().find(|w| w.id == id).unwrap().exit_code,
        Some(0)
    );
    assert!(
        i.is_alive(),
        "a bad workload does not take the desktop down"
    );
}

#[test]
fn every_workload_can_be_started_through_a_launcher() {
    if !can_run("exec wrapper") {
        return;
    }
    // The Landlock hook: a launcher that confines the workload and then execs it. Here it only
    // leaves a mark, which proves the workload really ran through it.
    let r = rig_with(|c| {
        c.exec_wrapper = vec![
            "/bin/sh".into(),
            "-c".into(),
            "echo wrapped > /scratch/wrapped; exec \"$@\"".into(),
            "sh".into(),
        ];
    });
    let mut inst = create(&r);
    let v = probe(&mut inst, &["ready"]);
    assert_eq!(v["ready"], true);
    assert_eq!(
        std::fs::read_to_string(inst.dir().join("home/wrapped"))
            .unwrap()
            .trim(),
        "wrapped"
    );
    // A relative launcher is refused up front.
    let base = tempfile::tempdir().unwrap();
    let mut cfg = config(&base.path().join("s"));
    cfg.exec_wrapper = vec!["sh".into()];
    assert!(computer_oci::OciBackend::new(cfg).is_err());
}
