#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! cgroup limits and accounting, measured against the real kernel: a fork bomb, a memory hog, a CPU
//! burner and an out-of-memory display server must all be contained by the limits the bundle sets.

mod support;

use computer_oci::*;
use computer_session::{ComputerManager, Instance, InstanceFault, ManagerLimits, TenantId};
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};
use support::*;

const MIB: u64 = 1 << 20;

fn limited(mem_mib: u64, pids: u64, cpu_millis: u32) -> impl FnOnce(&mut OciConfig) {
    move |c: &mut OciConfig| {
        c.limits.memory_bytes = mem_mib * MIB;
        c.limits.pids = pids;
        c.limits.cpu_millis = cpu_millis;
        c.limits.tmpfs_bytes = 16 * MIB;
    }
}

fn wait_done(inst: &mut OciInstance, id: computer_session::WorkloadId, secs: u64) -> Option<i32> {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if let Some(w) = inst
            .workloads()
            .into_iter()
            .find(|w| w.id == id && !w.running)
        {
            return w.exit_code;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("workload did not finish in {secs}s");
}

#[test]
fn the_kernel_holds_exactly_the_limits_the_bundle_asked_for() {
    if !can_run("limits in force") {
        return;
    }
    let r = rig_with(limited(192, 64, 500));
    let mut inst = create(&r);
    let l = inst.cgroup().observed_limits();
    assert_eq!(l.memory, Some(192 * MIB));
    assert_eq!(
        l.memory_swap, l.memory,
        "memory+swap equal to memory: no swap"
    );
    assert_eq!(l.pids, Some(64));
    assert_eq!(l.cpu_quota_us, Some((50_000, 100_000)));
    let u = inst.usage().unwrap();
    assert_eq!(u.memory_limit_bytes, Some(192 * MIB));
    assert_eq!(u.pids_limit, Some(64));
    assert!(u.memory_bytes.unwrap() > 0 && u.memory_bytes.unwrap() < 192 * MIB);
    assert!(u.pids.unwrap() >= 1 && u.pids.unwrap() < 10, "{u:?}");
    assert!(
        u.cpu_usage_ns.unwrap() > 0,
        "starting a desktop costs CPU: {u:?}"
    );
    assert_eq!(u.oom_kills, Some(0));
    // The I/O weight is set where the host has the controller file, and reported absent otherwise.
    let has_io = r.backend.host_caps().limits.io_weight;
    assert_eq!(
        inst.config()["linux"]["resources"].get("blockIO").is_some(),
        has_io
    );
    eprintln!("io weight enforced on this host: {has_io}");
    // Every process of the Computer is in the leaf.
    let procs = inst.cgroup().procs();
    assert!(procs.contains(&inst.report().init_pid));
    assert_eq!(inst.process_ids(), procs);
    inst.destroy();
}

#[test]
fn a_fork_bomb_is_stopped_by_the_pids_limit() {
    if !can_run("fork bomb") {
        return;
    }
    let r = rig_with(limited(256, 64, 2000));
    let mut inst = create(&r);
    let leaks = leaks_of(&inst);
    let host_procs_before = std::fs::read_dir("/proc").unwrap().count();
    let id = probe_bg(&mut inst, &["forkbomb", "3000"]);
    // Watch the leaf while it runs: the count must never pass the limit.
    let mut peak = 0;
    let out = inst.dir().join("home/probe-forkbomb.json");
    let end = Instant::now() + Duration::from_secs(30);
    while Instant::now() < end {
        peak = peak.max(inst.usage().unwrap().pids.unwrap_or(0));
        if read_json(&out).is_some_and(|v| v["done"] == true) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    wait_done(&mut inst, id, 20);
    let res = read_json(&out).expect("the bomb reported");
    let forked = res["forked"].as_u64().unwrap();
    eprintln!(
        "fork bomb: {forked} children, errno {}, peak pids {peak}",
        res["errno"]
    );
    assert_eq!(
        res["errno"], 11,
        "fork must fail with EAGAIN at the limit: {res}"
    );
    assert!(forked < 64, "{forked} children got past a limit of 64");
    assert!(
        forked > 40,
        "the bomb should have used most of its allowance: {forked}"
    );
    assert!(peak <= 64, "pids.current reached {peak}");
    // Contained: the desktop is alive and the host has not grown a process herd.
    assert!(inst.is_alive());
    assert!(inst.frame_source().is_ok());
    let host_procs_after = std::fs::read_dir("/proc").unwrap().count();
    assert!(
        host_procs_after < host_procs_before + 40,
        "{host_procs_before} -> {host_procs_after}"
    );
    inst.destroy();
    assert_no_leaks(&r, &leaks);
}

#[test]
fn a_memory_hog_is_killed_at_the_limit_and_the_desktop_survives() {
    if !can_run("memory hog") {
        return;
    }
    let r = rig_with(limited(160, 256, 2000));
    let mut inst = create(&r);
    let id = probe_bg(&mut inst, &["memhog", "1024"]);
    let code = wait_done(&mut inst, id, 60);
    let progress: u64 = std::fs::read_to_string(inst.dir().join("home/probe-memhog-progress.json"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let u = inst.usage().unwrap();
    eprintln!("hog reached {progress} MiB of a 160 MiB limit; usage {u:?}");
    assert_eq!(code, Some(137), "SIGKILL from the OOM killer");
    assert!(
        progress < 160,
        "the hog got {progress} MiB past a 160 MiB limit"
    );
    assert!(
        progress > 40,
        "it should have used much of its allowance: {progress}"
    );
    assert!(u.oom_kills.unwrap() >= 1);
    assert!(u.memory_peak_bytes.unwrap() <= 160 * MIB);
    // The hog loses to the desktop (oom_score_adj): the Computer lives on.
    assert!(inst.is_alive());
    assert!(inst.fault().is_none());
    assert!(inst.frame_source().unwrap().size().is_ok());
    inst.destroy();
}

#[test]
fn a_cpu_burner_is_throttled_to_its_quota() {
    if !can_run("cpu quota") {
        return;
    }
    if std::thread::available_parallelism().map_or(1, usize::from) < 2 {
        skip(
            "cpu quota",
            "needs at least two CPUs to tell a quota from the machine's size",
        );
        return;
    }
    let r = rig_with(limited(256, 256, 250));
    let mut inst = create(&r);
    let id = probe_bg(&mut inst, &["cpuburn", "4", "4"]);
    std::thread::sleep(Duration::from_millis(1000));
    let t1 = Instant::now();
    let c1 = inst.usage().unwrap().cpu_usage_ns.unwrap();
    std::thread::sleep(Duration::from_millis(2000));
    let c2 = inst.usage().unwrap().cpu_usage_ns.unwrap();
    let wall = t1.elapsed().as_secs_f64();
    let used = (c2 - c1) as f64 / 1e9;
    let cores = used / wall;
    eprintln!("cpu quota 0.25 core: used {used:.2}s over {wall:.2}s = {cores:.2} cores");
    assert!(
        cores < 0.40,
        "four spinning threads used {cores:.2} cores under a 0.25 quota"
    );
    assert!(
        cores > 0.10,
        "the burner should have used its quota: {cores:.2}"
    );
    assert!(inst.usage().unwrap().cpu_throttled_periods.unwrap() > 0);
    wait_done(&mut inst, id, 20);
    inst.destroy();
}

#[test]
fn tmpfs_space_is_capped_and_charged_to_the_computer() {
    if !can_run("tmpfs cap") {
        return;
    }
    // The default scratch is a tmpfs; this test therefore reads results through /proc/<pid>/root,
    // which is acceptable for a fixture that wrote the file itself.
    let r = rig_with(|c| {
        limited(256, 256, 2000)(c);
        c.scratch = ScratchKind::Tmpfs;
    });
    let mut inst = create(&r);
    assert!(
        !inst.dir().join("home").exists(),
        "no host directory backs a tmpfs scratch"
    );
    let pid = inst.report().init_pid;
    let before = inst.usage().unwrap().memory_bytes.unwrap();
    for dir in ["/tmp", "/scratch"] {
        let id = probe_bg(&mut inst, &["fill", dir, "100"]);
        wait_done(&mut inst, id, 30);
        let res: Value = serde_json::from_str(
            &std::fs::read_to_string(format!("/proc/{pid}/root/scratch/probe-fill.json"))
                .or_else(|_| {
                    std::fs::read_to_string(format!("/proc/{pid}/root/tmp/probe-fill.json"))
                })
                .unwrap_or_else(|_| "{}".into()),
        )
        .unwrap_or(Value::Null);
        // The probe writes its result to $HOME (/scratch), which may itself be full: fall back to
        // measuring through the cgroup.
        eprintln!("{dir}: {res}");
    }
    let after = inst.usage().unwrap().memory_bytes.unwrap();
    // Two 16 MiB tmpfses filled: about 32 MiB charged, and never the 200 MiB the probe tried.
    let grew = (after - before) / MIB;
    eprintln!("memory grew by {grew} MiB");
    assert!((24..=48).contains(&grew), "grew {grew} MiB");
    inst.destroy();
}

#[test]
fn a_display_server_killed_for_memory_is_a_typed_fault_and_closes_the_computer() {
    if !can_run("desktop oom") {
        return;
    }
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConnectionExt, CreateGCAux, Rectangle};
    let r = rig_with(limited(128, 256, 2000));
    let mgr = ComputerManager::new(Arc::new(r.backend.clone()), ManagerLimits::default());
    let tenant = TenantId::new("acme").unwrap();
    let computer = mgr.create(&tenant, &spec(), None).unwrap();
    assert!(computer.usage().is_some());
    let addr = computer.x11_addr().unwrap();
    let (conn, screen) = addr.connect().unwrap();
    let root = conn.setup().roots[screen].root;
    let gc = conn.generate_id().unwrap();
    conn.create_gc(gc, root, &CreateGCAux::new().foreground(0x00ff_00ff))
        .unwrap();
    // Ask the display server for more pixmap memory than the Computer may have, touching every page.
    for _ in 0..16 {
        let pm = conn.generate_id().unwrap();
        if conn.create_pixmap(24, pm, root, 4096, 4096).is_err() {
            break;
        }
        let _ = conn.poly_fill_rectangle(
            pm,
            gc,
            &[Rectangle {
                x: 0,
                y: 0,
                width: 4096,
                height: 4096,
            }],
        );
        if conn.flush().is_err()
            || conn
                .get_input_focus()
                .map(|c| c.reply().is_err())
                .unwrap_or(true)
        {
            break;
        }
    }
    // The server is gone; the next tick notices, names the cause and closes the Computer.
    wait_for("the Computer to be closed", || {
        computer.tick();
        computer.is_closed()
    });
    let st = computer.status();
    eprintln!("closed: {:?}", st.closed);
    assert_eq!(st.closed.as_deref(), Some("oom_killed"));
    mgr.tick();
    assert_eq!(mgr.live(), 0, "the manager drops the closed Computer");
    // And the runtime holds nothing for it.
    assert!(r.backend.runtime().list().unwrap().is_empty());
}

#[test]
fn the_instance_names_an_oom_killed_desktop_with_the_kill_count() {
    if !can_run("typed oom fault") {
        return;
    }
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConnectionExt, CreateGCAux, Rectangle};
    let r = rig_with(limited(128, 256, 2000));
    let mut inst = create(&r);
    let addr = inst.x11_addr().unwrap();
    let (conn, screen) = addr.connect().unwrap();
    let root = conn.setup().roots[screen].root;
    let gc = conn.generate_id().unwrap();
    conn.create_gc(gc, root, &CreateGCAux::new().foreground(1))
        .unwrap();
    for _ in 0..16 {
        let pm = conn.generate_id().unwrap();
        if conn.create_pixmap(24, pm, root, 4096, 4096).is_err() {
            break;
        }
        let _ = conn.poly_fill_rectangle(
            pm,
            gc,
            &[Rectangle {
                x: 0,
                y: 0,
                width: 4096,
                height: 4096,
            }],
        );
        if conn.flush().is_err()
            || conn
                .get_input_focus()
                .map(|c| c.reply().is_err())
                .unwrap_or(true)
        {
            break;
        }
    }
    wait_for("the desktop to die", || !inst.is_alive());
    match inst.fault() {
        Some(InstanceFault::OomKilled { kills }) => assert!(kills >= 1),
        other => panic!("expected an OOM fault, got {other:?}"),
    }
    inst.destroy();
    assert!(
        inst.fault().is_none(),
        "a destroyed Computer reports no fault"
    );
}

#[test]
fn a_desktop_that_exits_by_itself_is_a_different_fault() {
    if !can_run("desktop exit") {
        return;
    }
    let r = rig();
    let mut inst = create(&r);
    // Kill only the display server (as a hostile same-uid workload could): not an OOM.
    let id = inst
        .exec(&computer_session::WorkloadSpec::new(
            "/bin/sh",
            &["-c", "kill -TERM 1"],
        ))
        .unwrap();
    wait_done(&mut inst, id, 20);
    wait_for("the desktop to die", || !inst.is_alive());
    // computer-init forwards SIGTERM to Xvfb and exits with its status.
    match inst.fault() {
        Some(InstanceFault::DesktopExited { code: Some(c) }) => eprintln!("exit status {c}"),
        other => panic!("expected DesktopExited, got {other:?}"),
    }
}

#[test]
fn hosts_that_cannot_enforce_limits_are_refused_not_run_unbounded() {
    let mut h = HostCaps::detect();
    // The refusals are checked in order, so each case has to satisfy the preconditions of the ones
    // before it: this case is about the pids controller, and on a host without cgroup delegation the
    // delegation refusal would answer first and hide it.
    h.cgroup_writable = true;
    h.limits.pids = false;
    let base = tempfile::tempdir().unwrap();
    let mut cfg = config(&base.path().join("s"));
    cfg.host = Some(h.clone());
    let e = match OciBackend::new(cfg) {
        Err(e) => e.to_string(),
        Ok(_) => panic!("a host without a pids controller must be refused"),
    };
    assert!(e.contains("pids"), "{e}");
    h.limits.pids = true;
    h.cgroup_writable = false;
    let mut cfg = config(&base.path().join("s2"));
    cfg.host = Some(h);
    let e = match OciBackend::new(cfg) {
        Err(e) => e.to_string(),
        Ok(_) => panic!("a host without cgroup delegation must be refused"),
    };
    assert!(e.contains("delegation"), "{e}");
}
