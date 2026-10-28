#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! cgroup placement and limits against the real kernel.
//!
//! The host decides which of these can run: they work on cgroup v1 (including the hybrid layout of
//! the sandbox they were written in) and on cgroup v2 when the gateway has a delegated, process-free
//! parent. Where the host offers neither, the test says SKIPPED with the reason instead of passing.
//! The v2 file layout is additionally covered against a scripted kernel in the unit tests of
//! `src/cgroup.rs`; on THIS host the v2 hierarchy offers no memory/pids/cpu controller (they are
//! bound to v1), so nothing here exercised a real v2 memory.max.

mod hardening_common;

use computer_session::*;
use hardening_common::*;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn cg_only(limits: CgroupLimits, mode: EnforceMode) -> Hardening {
    Hardening {
        landlock: LandlockMode::Off,
        seccomp: SeccompPolicy {
            mode: EnforceMode::Off,
            ..SeccompPolicy::default()
        },
        cgroup: CgroupPolicy { mode, limits },
        ..Hardening::default()
    }
}

fn lim(mem_mib: u64, pids: u64, cpu: Option<u32>) -> CgroupLimits {
    CgroupLimits {
        memory_max_bytes: Some(mem_mib << 20),
        pids_max: Some(pids),
        cpu_percent: cpu,
    }
}

/// controller -> directory of the cgroup `pid` is in (`"v2"` for the unified hierarchy).
fn cgroup_dirs(pid: u32) -> std::collections::BTreeMap<String, PathBuf> {
    let mountinfo = std::fs::read_to_string("/proc/self/mountinfo").unwrap();
    let mut v1: Vec<(PathBuf, Vec<String>)> = Vec::new();
    let mut v2: Option<PathBuf> = None;
    for line in mountinfo.lines() {
        let Some((l, r)) = line.split_once(" - ") else {
            continue;
        };
        let l: Vec<&str> = l.split_whitespace().collect();
        let r: Vec<&str> = r.split_whitespace().collect();
        match r.first() {
            Some(&"cgroup2") => v2 = v2.or_else(|| Some(PathBuf::from(l[4]))),
            Some(&"cgroup") => v1.push((
                PathBuf::from(l[4]),
                r[2].split(',').map(String::from).collect(),
            )),
            _ => {}
        }
    }
    let mut out = std::collections::BTreeMap::new();
    let Ok(text) = std::fs::read_to_string(format!("/proc/{pid}/cgroup")) else {
        return out;
    };
    for line in text.lines() {
        let mut it = line.splitn(3, ':');
        let (_, ctrls, path) = (it.next(), it.next().unwrap_or(""), it.next().unwrap_or("/"));
        let rel = path.trim_start_matches('/');
        if ctrls.is_empty() {
            if let Some(m) = &v2 {
                out.insert("v2".to_string(), m.join(rel));
            }
        } else {
            for c in ctrls.split(',') {
                if let Some((m, _)) = v1.iter().find(|(_, o)| o.iter().any(|x| x == c)) {
                    out.insert(c.to_string(), m.join(rel));
                }
            }
        }
    }
    out
}

/// The directories of `pid`'s cgroups that belong to a Computer (not the hierarchy roots).
fn computer_dirs(pid: u32) -> Vec<PathBuf> {
    cgroup_dirs(pid)
        .into_values()
        .filter(|d| d.to_string_lossy().contains("computer-cmp_"))
        .collect()
}

fn read(pid: u32, controller: &str, v1_file: &str, v2_file: &str) -> Option<String> {
    let dirs = cgroup_dirs(pid);
    let (dir, file) = match dirs.get(controller) {
        Some(d) if d.join(v1_file).exists() => (d, v1_file),
        _ => (dirs.get("v2")?, v2_file),
    };
    std::fs::read_to_string(dir.join(file))
        .ok()
        .map(|s| s.trim().to_string())
}

/// True once `pid` leads its own session, i.e. it has really left the workload's process group.
fn escaped(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| {
        s.rsplit_once(')')
            .and_then(|(_, r)| r.split_whitespace().nth(3).map(str::to_string))
            .is_some_and(|sid| sid == pid.to_string())
    })
}

fn in_computer_cgroup(pid: u32) -> bool {
    let t = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).unwrap_or_default();
    t.lines()
        .any(|l| l.contains("/computer-cmp_") || l.contains("computer-cmp_"))
}

/// Creates a Computer, or reports why this host cannot run the test.
fn create_or_skip(r: &Rig, h: Hardening, w: Option<&WorkloadSpec>) -> Option<Computer> {
    match r.mgr.create(&tenant(), &spec(h), w) {
        Ok(c) => Some(c),
        Err(ManagerError::HardeningRefused(refusal)) => {
            eprintln!("SKIPPED: this host cannot give the gateway these cgroup limits: {refusal}");
            None
        }
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn every_process_of_a_computer_lands_in_its_cgroup_and_the_kernel_reports_the_limits() {
    let r = rig();
    let Some(c) = create_or_skip(
        &r,
        cg_only(lim(256, 128, Some(50)), EnforceMode::Required),
        Some(&sh("sleep 120")),
    ) else {
        return;
    };
    let st = c.status();
    let report = &st.enforcement.cgroup;
    assert_eq!(report.state, EnforcementState::Enforced, "{report:?}");
    assert!(report.gaps.is_empty());
    let layout = st.enforcement.kernel.cgroup_layout.clone();
    eprintln!(
        "REAL cgroup layout on this host: {layout}; report: {:?}",
        report.enforced
    );
    for pid in &st.pids {
        assert!(
            in_computer_cgroup(*pid),
            "pid {pid} is not in the Computer's cgroup: {}",
            std::fs::read_to_string(format!("/proc/{pid}/cgroup")).unwrap()
        );
    }
    let pid = st.pids[1];
    let mem = read(pid, "memory", "memory.limit_in_bytes", "memory.max").unwrap();
    assert_eq!(
        mem.parse::<u64>().unwrap(),
        256 << 20,
        "memory limit as the kernel reports it"
    );
    assert_eq!(read(pid, "pids", "pids.max", "pids.max").unwrap(), "128");
    let cpu = read(pid, "cpu", "cpu.cfs_quota_us", "cpu.max").unwrap();
    assert!(cpu == "50000" || cpu == "50000 100000", "{cpu}");
    // Only what was applied is claimed.
    assert!(
        report.enforced.iter().any(|e| e.contains("pids.max=128")),
        "{:?}",
        report.enforced
    );
    // The directories go away with the Computer.
    let dirs = computer_dirs(pid);
    assert!(!dirs.is_empty() && dirs.iter().all(|d| d.exists()));
    assert_eq!(dirs.len(), if layout == "v1" { 3 } else { 1 }, "{dirs:?}");
    let pids = st.pids.clone();
    r.mgr.destroy(&tenant(), c.id(), "test").unwrap();
    wait_for("processes to exit", || pids.iter().all(|p| gone(*p)));
    wait_for("the cgroup directories to be removed", || {
        dirs.iter().all(|d| !d.exists())
    });
}

const BOMB: &str = r#"
    i=0
    while [ $i -lt 400 ]; do sleep 4040 & i=$((i+1)); done 2>/dev/null
    echo done >> $HOME/out.txt
    sleep 4041
"#;

/// Processes (anywhere on the host) whose command line starts with `sleep 4040`.
fn sleepers() -> usize {
    let mut n = 0;
    for e in std::fs::read_dir("/proc").unwrap().flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let Ok(cmd) = std::fs::read(format!("/proc/{pid}/cmdline")) else {
            continue;
        };
        if cmd.starts_with(b"sleep\x004040") && !gone(pid) {
            n += 1;
        }
    }
    n
}

#[test]
fn a_fork_bomb_is_stopped_by_the_pids_limit_and_runs_free_without_it() {
    let r = rig();
    let Some(c) = create_or_skip(
        &r,
        cg_only(lim(512, 48, None), EnforceMode::Required),
        Some(&sh(BOMB)),
    ) else {
        return;
    };
    let st = c.status();
    let anchor = st.pids[0]; // Xvfb outlives the shell the bomb kills
                             // Sample the kernel's own count while the bomb goes off, until it stops growing.
    let mut max_current = 0u64;
    let end = Instant::now() + Duration::from_secs(20);
    let (mut last, mut stable_since) = (0usize, Instant::now());
    while Instant::now() < end {
        if let Some(v) = read(anchor, "pids", "pids.current", "pids.current") {
            max_current = max_current.max(v.parse().unwrap_or(0));
        }
        let now = sleepers();
        if now != last {
            (last, stable_since) = (now, Instant::now());
        } else if now > 0 && stable_since.elapsed() > Duration::from_millis(1500) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let limited = sleepers();
    eprintln!("REAL fork bomb with pids.max=48: pids.current peaked at {max_current}, {limited} sleepers alive");
    assert!(
        max_current <= 48,
        "pids.current {max_current} exceeded pids.max"
    );
    assert!(
        max_current >= 40,
        "the bomb really ran into the limit (peak {max_current})"
    );
    assert!(limited <= 48);
    r.mgr.destroy(&tenant(), c.id(), "test").unwrap();
    wait_for("every bomb child to die with the Computer", || {
        sleepers() == 0
    });

    // Control (same script, no cgroup): the shell forks everything it asks for.
    let r = rig();
    let c = r
        .mgr
        .create(
            &tenant(),
            &spec(cg_only(lim(512, 48, None), EnforceMode::Off)),
            Some(&sh(BOMB)),
        )
        .unwrap();
    wait_for("the bomb to finish forking", || {
        std::fs::read_to_string(session_dir(&r).join("home/out.txt"))
            .is_ok_and(|s| s.contains("done"))
    });
    let free = sleepers();
    eprintln!("REAL fork bomb, no cgroup: {free} sleepers alive");
    assert!(
        free >= 300,
        "teeth: without the limit the same script forks {free} children"
    );
    r.mgr.destroy(&tenant(), c.id(), "test").unwrap();
    wait_for("every bomb child to die", || sleepers() == 0);
}

const HOG: &str = r#"
    out=$HOME/out.txt
    x=$(head -c 300000000 /dev/zero | tr '\0' a)
    echo len=${#x} >> $out
    echo done >> $out
"#;

fn failcnt(pid: u32) -> u64 {
    if let Some(v) = read(pid, "memory", "memory.failcnt", "memory.events").map(|s| {
        s.lines()
            .find_map(|l| l.strip_prefix("oom_kill "))
            .map_or_else(|| s.clone(), String::from)
    }) {
        v.trim().parse().unwrap_or(0)
    } else {
        0
    }
}

#[test]
fn a_memory_hog_is_killed_inside_its_cgroup_and_completes_without_one() {
    let r = rig();
    let mut w = sh(HOG);
    w.limits.address_space_bytes = 16 << 30; // out of the way: the cgroup is what is being tested
    let Some(c) = create_or_skip(
        &r,
        cg_only(lim(128, 256, None), EnforceMode::Required),
        Some(&w),
    ) else {
        return;
    };
    let leader = c.status().pids[1];
    wait_for("the hog to be killed", || {
        let st = c.status();
        st.workloads.iter().any(|x| !x.running)
    });
    let st = c.status();
    let out = std::fs::read_to_string(session_dir(&r).join("home/out.txt")).unwrap_or_default();
    eprintln!(
        "REAL memory hog, memory limit 128 MiB: exit {:?}, output {out:?}, failcnt/oom_kill {}",
        st.workloads[0].exit_code,
        failcnt(st.pids[0])
    );
    assert!(!out.contains("done"), "the hog must not complete: {out:?}");
    assert_eq!(
        st.workloads[0].exit_code,
        Some(128 + 9),
        "SIGKILL from the cgroup OOM killer"
    );
    assert!(
        failcnt(st.pids[0]) > 0,
        "the kernel counted hitting the limit"
    );
    let _ = leader;
    // The gateway's own memory is untouched. What happens to Xvfb depends on the layout: on v1 only
    // the hog dies; on v2 the module sets `memory.oom.group=1`, so the OOM killer takes the whole
    // cgroup and the Computer dies as a unit (found by running this file on a real v2 kernel in the
    // kernel lab).
    if st.enforcement.kernel.cgroup_layout == "v2" {
        eprintln!("REAL v2: the OOM kill takes the whole Computer (memory.oom.group=1)");
        assert!(c.frame_source().is_err(), "Xvfb died with the hog on v2");
    } else {
        assert!(
            c.frame_source().is_ok(),
            "Xvfb survived (it is in the cgroup but small)"
        );
    }
    r.mgr.destroy(&tenant(), c.id(), "test").unwrap();

    // Control: no cgroup, same script, completes.
    let r = rig();
    let mut w = sh(HOG);
    w.limits.address_space_bytes = 16 << 30;
    let c = r
        .mgr
        .create(
            &tenant(),
            &spec(cg_only(lim(128, 256, None), EnforceMode::Off)),
            Some(&w),
        )
        .unwrap();
    let res = results(&session_dir(&r));
    assert_eq!(
        res["len"], "300000000",
        "teeth: without the limit the same script completes"
    );
    drop(c);
}

#[test]
fn a_workload_that_escapes_its_process_group_is_still_killed_with_the_computer() {
    let script =
        "setsid sleep 300 & echo $! > $HOME/escapee.pid; echo done >> $HOME/out.txt; sleep 300";
    let run = |h: Hardening| -> (u32, Option<Computer>, Rig) {
        let r = rig();
        let Some(c) = create_or_skip(&r, h, Some(&sh(script))) else {
            return (0, None, r);
        };
        let dir = session_dir(&r);
        wait_for("the escapee", || {
            dir.join("home/escapee.pid").exists()
                && std::fs::read_to_string(dir.join("home/out.txt"))
                    .is_ok_and(|s| s.contains("done"))
        });
        let pid: u32 = std::fs::read_to_string(dir.join("home/escapee.pid"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        wait_for("the escapee to leave the process group", || escaped(pid));
        (pid, Some(c), r)
    };
    let (pid, c, r) = run(cg_only(lim(256, 128, None), EnforceMode::Required));
    let Some(c) = c else { return };
    assert!(!gone(pid));
    assert!(
        in_computer_cgroup(pid),
        "the escapee left the process group, not the cgroup"
    );
    let pgid_differs = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    eprintln!(
        "escapee stat: {}",
        pgid_differs
            .split_whitespace()
            .take(6)
            .collect::<Vec<_>>()
            .join(" ")
    );
    r.mgr.destroy(&tenant(), c.id(), "test").unwrap();
    wait_for("the escapee to die with the Computer", || gone(pid));

    // Control: documented limitation without a cgroup.
    let (pid, c, r) = run(cg_only(lim(256, 128, None), EnforceMode::Off));
    let c = c.unwrap();
    r.mgr.destroy(&tenant(), c.id(), "test").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let survived = !gone(pid);
    // Clean up whatever survived.
    // SAFETY: test-only; the pid is the escapee this test started.
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    assert!(
        survived,
        "teeth: without the cgroup the setsid escapee survives the close (the documented limit)"
    );
}

#[test]
fn a_cpu_quota_throttles_a_busy_loop() {
    let r = rig();
    let busy = "while :; do :; done";
    let Some(c) = create_or_skip(
        &r,
        cg_only(lim(256, 128, Some(25)), EnforceMode::Required),
        Some(&sh(busy)),
    ) else {
        return;
    };
    let leader = c.status().pids[1];
    let ticks = |pid: u32| -> u64 {
        let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
        let f: Vec<&str> = s.rsplit_once(')').unwrap().1.split_whitespace().collect();
        f[11].parse::<u64>().unwrap() + f[12].parse::<u64>().unwrap()
    };
    std::thread::sleep(Duration::from_millis(500));
    let (t0, w0) = (ticks(leader), Instant::now());
    std::thread::sleep(Duration::from_secs(3));
    let used = (ticks(leader) - t0) as f64 / 100.0;
    let wall = w0.elapsed().as_secs_f64();
    let throttled: u64 = read(leader, "cpu", "cpu.stat", "cpu.stat")
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("nr_throttled "))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    eprintln!(
        "REAL cpu quota 25%: used {used:.2}s of {wall:.2}s wall ({:.0}%), nr_throttled {throttled}",
        100.0 * used / wall
    );
    assert!(throttled > 0, "the kernel throttled the cgroup");
    assert!(
        used / wall < 0.6,
        "a loop that would use 100% used {:.0}%",
        100.0 * used / wall
    );
}

#[test]
fn required_refuses_without_a_cgroup_hierarchy_and_best_effort_says_so_and_runs() {
    let missing = |c: &mut LocalConfig| {
        c.cgroup_host = CgroupHost {
            proc_self_cgroup: PathBuf::from("/nonexistent/cgroup"),
            mountinfo: PathBuf::from("/nonexistent/mountinfo"),
            root: None,
        };
    };
    let r = rig_with(missing);
    let before = footprint(&r);
    let refused_before = hardening_metrics().refused("cgroup");
    let Err(ManagerError::HardeningRefused(refusal)) = r.mgr.create(
        &tenant(),
        &spec(cg_only(lim(64, 64, None), EnforceMode::Required)),
        None,
    ) else {
        panic!("must be refused")
    };
    assert_eq!(refusal.gaps[0].code, GapCode::CgroupUnavailable);
    assert_eq!(footprint(&r), before);
    assert!(hardening_metrics().refused("cgroup") > refused_before);

    let r = rig_with(missing);
    let c = r
        .mgr
        .create(
            &tenant(),
            &spec(cg_only(lim(64, 64, None), EnforceMode::BestEffort)),
            Some(&sh("echo done >> $HOME/out.txt")),
        )
        .unwrap();
    let st = c.status();
    assert_eq!(st.enforcement.cgroup.state, EnforcementState::Unavailable);
    assert_eq!(
        st.enforcement.cgroup.gaps[0].code,
        GapCode::CgroupUnavailable
    );
    assert!(st.enforcement.cgroup.enforced.is_empty());
    assert!(st.enforcement.degraded());
    assert!(
        st.enforcement.log_line().contains("cgroup=unavailable"),
        "{}",
        st.enforcement.log_line()
    );
    assert!(st.pids.iter().all(|p| !in_computer_cgroup(*p)));
    results(&session_dir(&r));
}

#[test]
fn a_stale_cgroup_and_its_processes_are_removed_by_the_next_gateway() {
    let r = rig();
    let Some(c) = create_or_skip(
        &r,
        cg_only(lim(256, 128, None), EnforceMode::Required),
        Some(&sh(
            "setsid sleep 300 & echo $! > $HOME/escapee.pid; sleep 300",
        )),
    ) else {
        return;
    };
    let dir = session_dir(&r);
    wait_for("the escapee", || {
        std::fs::read_to_string(dir.join("home/escapee.pid")).is_ok_and(|s| !s.trim().is_empty())
    });
    let escapee: u32 = std::fs::read_to_string(dir.join("home/escapee.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    wait_for("the escapee to leave the process group", || {
        escaped(escapee)
    });
    let pid = c.status().pids[0];
    let cg_dirs = computer_dirs(pid);
    assert!(!cg_dirs.is_empty());
    // The gateway "crashes": nothing is cleaned up, no destructor runs.
    std::mem::forget(c);
    std::mem::forget(r.mgr);
    assert!(!gone(escapee));
    // A new gateway on the same base directory.
    let backend = LocalXvfbBackend::new(LocalConfig::new(r.base.path().join("sessions"))).unwrap();
    assert_eq!(backend.reap_stale(), 1);
    wait_for("the stale processes to die", || gone(escapee) && gone(pid));
    wait_for("the stale cgroup directories to be removed", || {
        cg_dirs.iter().all(|d| !d.exists())
    });
}
