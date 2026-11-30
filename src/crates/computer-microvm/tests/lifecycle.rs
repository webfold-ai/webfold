#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Lifecycle and failure paths of the micro-VM backend against the fake VMM: nothing may leak, and
//! every failure must be a clean error rather than a half-started machine.

mod support;

use computer_microvm::host::MicroVmError;
use computer_session::{ComputerBackend, ComputerId, ManagerError, Scope};
use std::time::{Duration, Instant};
use support::*;

fn threads() -> usize {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|l| {
            l.strip_prefix("Threads:")
                .and_then(|v| v.trim().parse().ok())
        })
        .unwrap()
}

fn leftover_displays(r: &Rig) -> Vec<u32> {
    let needle = r.base.display().to_string();
    pids_with("Xvfb")
        .into_iter()
        .filter(|p| {
            std::fs::read(format!("/proc/{p}/cmdline"))
                .map(|c| String::from_utf8_lossy(&c).contains(&needle))
                .unwrap_or(false)
        })
        .collect()
}

fn assert_clean(r: &Rig, what: &str) {
    wait_for(&format!("{what}: the state directory to go"), || {
        r.state_dirs().is_empty()
    });
    wait_for(&format!("{what}: the display to go"), || {
        leftover_displays(r).is_empty()
    });
    let needle = r.base.display().to_string();
    wait_for(&format!("{what}: no process of this rig"), || {
        pids_with(&needle).is_empty()
    });
}

#[test]
fn close_leaves_no_process_directory_socket_descriptor_or_thread_behind() {
    let r = Rig::new();
    // Warm up once so lazily created process-wide things (the tokio-free runtime, getrandom) are
    // not counted as leaks.
    r.mgr
        .create(&tenant(), &spec(), None)
        .unwrap()
        .close("warm-up");
    assert_clean(&r, "warm-up");
    let (fds, thr) = (open_fds(), threads());
    for i in 0..5 {
        let c = r
            .mgr
            .create(&tenant(), &spec(), Some(&sh("sleep 300")))
            .unwrap();
        let st = c.status();
        assert_eq!(
            st.pids.len(),
            1,
            "the VMM is the one host process of a micro-VM Computer"
        );
        let vmm = st.pids[0];
        assert!(!gone(vmm));
        let mut f = c.frame_source().unwrap();
        let _ = computer_display::FrameSource::grab(&mut f, computer_display::Rect::full(64, 64))
            .unwrap();
        drop(f);
        c.close("test");
        wait_for("the VMM to be reaped", || gone(vmm));
        assert_clean(&r, &format!("round {i}"));
    }
    wait_for("descriptors and threads to settle", || {
        open_fds() <= fds && threads() <= thr
    });
}

#[test]
fn dropping_the_last_handle_asks_the_guest_to_shut_down_and_the_vmm_follows() {
    let r = Rig::new();
    let c = r
        .mgr
        .create(&tenant(), &spec(), Some(&sh("sleep 300")))
        .unwrap();
    let id = c.id().as_str().to_string();
    // Remove it from the manager's table and drop the last handle: no terminator ran first, so the
    // graceful path is the one that stops the machine.
    r.mgr.destroy(&tenant(), c.id(), "drop-test").ok();
    drop(c);
    let t = Instant::now();
    assert_clean(&r, "graceful");
    assert!(t.elapsed() < Duration::from_secs(8));
    let _ = id;
}

#[test]
fn the_graceful_path_ends_the_vmm_by_itself_not_by_killing_it() {
    let r = Rig::new();
    // Build an instance directly so no terminator is involved, and destroy it.
    let id = ComputerId::random().unwrap();
    let mut inst = r.backend.create(&id, &spec()).unwrap();
    let pid = inst.process_ids()[0];
    inst.destroy();
    assert!(gone(pid));
    assert!(
        r.fault
            .join(format!(
                "exit-clean-{}",
                format_args!("cmp-{}", &id.as_str()[4..])
            ))
            .exists(),
        "the fake VMM ended because its guest powered off"
    );
    assert!(r.state_dirs().is_empty());
    inst.destroy(); // idempotent
}

#[test]
fn close_by_the_terminator_is_a_hard_stop() {
    let r = Rig::new();
    let c = r.mgr.create(&tenant(), &spec(), None).unwrap();
    let id = format!("cmp-{}", &c.id().as_str()[4..]);
    c.close("hard");
    assert_clean(&r, "hard");
    assert!(
        !r.fault.join(format!("exit-clean-{id}")).exists(),
        "killed, not powered off"
    );
}

#[test]
fn a_vmm_that_dies_while_booting_is_a_clean_error() {
    let r = Rig::new();
    std::fs::write(r.fault.join("die"), b"").unwrap();
    let e = r.mgr.create(&tenant(), &spec(), None).unwrap_err();
    assert!(matches!(e, ManagerError::Backend(_)), "{e:?}");
    assert_clean(&r, "boot death");
}

#[test]
fn a_vmm_that_never_serves_its_api_times_out_and_is_killed() {
    let r = Rig::with_vmm_script("exec sleep 121", |c| {
        c.timeouts.api_ready = Duration::from_millis(600)
    });
    let t = Instant::now();
    let e = r.mgr.create(&tenant(), &spec(), None).unwrap_err();
    assert!(e.to_string().contains("timed out"), "{e}");
    assert!(t.elapsed() < Duration::from_secs(5));
    wait_for("the stuck VMM to be killed", || {
        pids_with("sleep 121").is_empty()
    });
    assert_clean(&r, "api timeout");
}

#[test]
fn a_vmm_that_exits_at_once_reports_its_output() {
    let r = Rig::with_vmm_script("echo 'boom: no kvm here' >&2; exit 3", |_| {});
    let e = r.mgr.create(&tenant(), &spec(), None).unwrap_err();
    assert!(e.to_string().contains("boom: no kvm here"), "{e}");
    assert_clean(&r, "early exit");
}

#[test]
fn a_rejected_configuration_midway_kills_the_half_configured_vmm() {
    let r = Rig::new();
    // The kernel vanishes after the backend was validated: the API refuses /boot-source.
    std::fs::remove_file(r.dir.path().join("vmlinux")).unwrap();
    let e = r.mgr.create(&tenant(), &spec(), None).unwrap_err();
    assert!(
        e.to_string().contains("kernel file cannot be opened"),
        "{e}"
    );
    assert_clean(&r, "partial config");
}

#[test]
fn a_guest_that_reports_a_network_device_never_comes_up() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("eth0")).unwrap();
    std::fs::create_dir_all(d.path().join("lo")).unwrap();
    let r = Rig::build(
        "firecracker",
        &[("FAKE_VMM_NET_DIR", d.path().to_str().unwrap())],
        |_| {},
    );
    let e = r.mgr.create(&tenant(), &spec(), None).unwrap_err();
    assert!(e.to_string().contains("agent did not become ready"), "{e}");
    assert_clean(&r, "nic in guest");
}

#[test]
fn a_guest_missing_required_capabilities_is_refused() {
    let r = Rig::with(|c| c.required_caps |= computer_microvm::proto::Caps::WORKLOAD_UNPRIVILEGED);
    let e = r.mgr.create(&tenant(), &spec(), None).unwrap_err();
    assert!(e.to_string().contains("capabilities"), "{e}");
    assert_clean(&r, "caps");
}

#[test]
fn creating_the_same_computer_twice_fails_and_leaves_the_first_alone() {
    let r = Rig::new();
    let id = ComputerId::random().unwrap();
    let mut first = r.backend.create(&id, &spec()).unwrap();
    assert!(r.backend.create(&id, &spec()).is_err());
    assert!(
        first.is_alive(),
        "the failed second create did not disturb the first"
    );
    assert_eq!(r.state_dirs().len(), 1);
    first.destroy();
    assert_clean(&r, "double create");
}

#[test]
fn a_hung_guest_is_noticed_and_the_computer_is_closed() {
    let r = Rig::new();
    let c = r
        .mgr
        .create(&tenant(), &spec(), Some(&sh("sleep 300")))
        .unwrap();
    let pid: i32 = std::fs::read_to_string(r.guest_dir().join("agent.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    // Freeze the guest agent: the machine is up, nothing in it answers.
    rustix::process::kill_process(
        rustix::process::Pid::from_raw(pid).unwrap(),
        rustix::process::Signal::STOP,
    )
    .unwrap();
    wait_for("the agent to be stopped", || {
        std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| {
            s.rsplit_once(')')
                .is_some_and(|(_, r)| r.trim_start().starts_with('T'))
        })
    });
    let t = Instant::now();
    // Asking a hung guest for its status must not hang the caller: the deadline applies.
    let st = c.status();
    assert!(
        t.elapsed() < Duration::from_secs(10),
        "status took {:?}",
        t.elapsed()
    );
    assert!(
        st.workloads.iter().all(|w| !w.running),
        "a guest that cannot answer is not claimed to be running a workload: {:?}",
        st.workloads
    );
    wait_for("the hang to be detected and the Computer closed", || {
        r.mgr.tick();
        c.is_closed()
    });
    assert_eq!(c.status().closed.as_deref(), Some("desktop_died"));
    // Let the frozen "guest" finish dying with its machine, then nothing is left.
    rustix::process::kill_process(
        rustix::process::Pid::from_raw(pid).unwrap(),
        rustix::process::Signal::CONT,
    )
    .unwrap();
    assert_clean(&r, "hung guest");
}

#[test]
fn a_vmm_crash_mid_session_closes_the_computer() {
    let r = Rig::new();
    let c = r
        .mgr
        .create(&tenant(), &spec(), Some(&sh("sleep 300")))
        .unwrap();
    assert!(!c.tick());
    std::fs::write(r.fault.join("die"), b"").unwrap();
    wait_for("the crash to be noticed", || {
        r.mgr.tick();
        c.is_closed()
    });
    assert_eq!(c.status().closed.as_deref(), Some("desktop_died"));
    assert_clean(&r, "vmm crash");
}

#[test]
fn workload_requests_are_validated_on_the_host_before_the_guest_sees_them() {
    let r = Rig::new();
    let c = r.mgr.create(&tenant(), &spec(), None).unwrap();
    let mut w = sh("true");
    w.env = vec![("LD_PRELOAD".into(), "/tmp/x.so".into())];
    assert!(c.exec(&w).is_err());
    let mut w = sh("true");
    w.program = "relative/sh".into();
    assert!(c.exec(&w).is_err());
    for _ in 0..computer_session::MAX_WORKLOADS {
        c.exec(&sh("sleep 300")).unwrap();
    }
    assert!(c.exec(&sh("sleep 300")).is_err(), "too many workloads");
    assert_eq!(c.status().workloads.len(), computer_session::MAX_WORKLOADS);
    c.close("test");
}

#[test]
fn a_workload_runs_with_no_new_privs_and_the_requested_limits() {
    let r = Rig::new();
    let c = r.mgr.create(&tenant(), &spec(), None).unwrap();
    let mut w = sh("grep NoNewPrivs /proc/self/status > $HOME/nnp; ulimit -n > $HOME/nofile; ulimit -f > $HOME/fsize; ulimit -c > $HOME/core; echo $DISPLAY > $HOME/display; env > $HOME/env; echo done > $HOME/done");
    w.limits.open_files = 77;
    w.limits.file_size_bytes = 5 << 20;
    c.exec(&w).unwrap();
    let home = r.guest_dir().join("home");
    wait_for("the workload", || home.join("done").exists());
    let read = |n: &str| std::fs::read_to_string(home.join(n)).unwrap();
    assert!(read("nnp").contains("NoNewPrivs:\t1"), "{}", read("nnp"));
    assert_eq!(read("nofile").trim(), "77");
    assert_eq!(
        read("fsize").trim(),
        "10240",
        "RLIMIT_FSIZE in 512-byte blocks for sh"
    );
    assert_eq!(read("core").trim(), "0");
    assert!(read("display").trim().starts_with(':'));
    let env = read("env");
    for forbidden in ["FAKE_VMM", "RUST_", "CARGO"] {
        assert!(
            !env.contains(forbidden),
            "the workload environment is scrubbed: {env}"
        );
    }
    c.close("test");
}

#[test]
fn many_computers_at_once_do_not_interfere_and_all_clean_up() {
    let r = std::sync::Arc::new(Rig::new());
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let r = r.clone();
            std::thread::spawn(move || {
                let c = r
                    .mgr
                    .create(&tenant(), &spec(), Some(&sh("sleep 300")))
                    .unwrap();
                let mut f = c.frame_source().unwrap();
                assert_eq!(
                    computer_display::FrameSource::size(&mut f).unwrap(),
                    (640, 480)
                );
                c
            })
        })
        .collect();
    let cs: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(r.state_dirs().len(), 4);
    let ids: std::collections::HashSet<_> =
        cs.iter().map(|c| c.id().as_str().to_string()).collect();
    assert_eq!(ids.len(), 4);
    for c in &cs {
        c.close("test");
    }
    assert_clean(&r, "parallel");
}

#[test]
fn tokens_and_the_arbiter_are_unaffected_by_the_tier() {
    // The manager's tenant boundary, the token scopes and the takeover state machine are the
    // session crate's; this only proves the micro-VM Computer is wired into them.
    let r = Rig::new();
    let c = r.mgr.create(&tenant(), &spec(), None).unwrap();
    let other = computer_session::TenantId::new("globex").unwrap();
    assert!(r.mgr.get(&other, c.id()).is_err());
    let view = c.mint_token(Scope::View, Duration::from_secs(60)).unwrap();
    let v = c.authenticate(&view.token, &[Scope::View]).unwrap();
    assert!(
        c.human_input(&v, |s| s.key(true, 0x61)).is_err(),
        "view tokens never inject"
    );
    c.close("test");
}

#[test]
fn a_stale_computer_left_by_a_dead_gateway_is_reaped() {
    use computer_microvm::host::vmm::ReapRecord;
    let r = Rig::new();
    // Simulate what a crashed gateway leaves behind: a state directory with a record naming a dead
    // owner, a still-running "VMM" (a sleep, recorded with its start time), and a directory.
    let id = ComputerId::random().unwrap();
    let dir = r.base.join(id.as_str());
    std::fs::create_dir_all(&dir).unwrap();
    let mut sleeper = std::process::Command::new("sleep")
        .arg("300")
        .spawn()
        .unwrap();
    let start = computer_microvm::host::jail::process_start_time(sleeper.id());
    let jail = r.dir.path().join("jail-leftover");
    std::fs::create_dir_all(jail.join("root")).unwrap();
    let rec = ReapRecord {
        owner_pid: 4_000_000, // not a live process
        owner_start: 1,
        child_pid: Some(sleeper.id()),
        child_start: start,
        pid_file: None,
        exec_name: "sleep".into(),
        cgroup: None,
        remove_dirs: vec![jail.clone()],
    };
    std::fs::write(dir.join("vm.json"), serde_json::to_vec(&rec).unwrap()).unwrap();
    // A live computer of this gateway must be left alone.
    let live = r.mgr.create(&tenant(), &spec(), None).unwrap();
    assert_eq!(r.backend.reap_stale(), 1);
    let st = sleeper.wait().unwrap();
    use std::os::unix::process::ExitStatusExt;
    assert_eq!(st.signal(), Some(9), "the recorded process was killed");
    assert!(!dir.exists() && !jail.exists());
    assert!(!live.is_closed() && r.state_dirs().len() == 1);
    live.close("test");
    let _ = MicroVmError::Timeout("keep the import used");
}

#[test]
fn a_recycled_pid_is_never_signalled() {
    use computer_microvm::host::vmm::ReapRecord;
    let r = Rig::new();
    let id = ComputerId::random().unwrap();
    let dir = r.base.join(id.as_str());
    std::fs::create_dir_all(&dir).unwrap();
    let mut bystander = std::process::Command::new("sleep")
        .arg("300")
        .spawn()
        .unwrap();
    let rec = ReapRecord {
        owner_pid: 4_000_000,
        owner_start: 1,
        child_pid: Some(bystander.id()),
        child_start: Some(1), // not this process's start time: the pid was recycled
        pid_file: None,
        exec_name: "sleep".into(),
        cgroup: None,
        remove_dirs: vec![],
    };
    std::fs::write(dir.join("vm.json"), serde_json::to_vec(&rec).unwrap()).unwrap();
    assert_eq!(r.backend.reap_stale(), 1);
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        bystander.try_wait().unwrap().is_none(),
        "an unrelated process with a recycled pid survives"
    );
    bystander.kill().unwrap();
    let _ = bystander.wait();
}
