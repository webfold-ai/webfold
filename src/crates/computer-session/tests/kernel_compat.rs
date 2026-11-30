#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Kernel compatibility of the process tier: what the code decides and what the REAL kernel then
//! does, on whichever kernel runs this file.
//!
//! Unlike `landlock_ladder.rs`, nothing here is scripted (`FixedProbe`): every assertion compares the
//! code's decision with the plan the same code computes for the kernel it actually found, and with
//! what a workload observes. That makes the file meaningful on any kernel, and the kernel lab
//! (`deploy/lab/desktop/`, `docs/desktop/computers/lab.md`) boots kernels of different generations under QEMU software
//! emulation and runs it, and the other hardening test files, in each.
//!
//! * `FACT key=value` lines on stdout are the machine-readable record the lab collects.
//! * `LAB_EXPECT_LANDLOCK` (optional) pins what the kernel must say: `abi:N`, `not_built`,
//!   `disabled_at_boot`. The lab sets it from the upstream release table, an independent source.
//! * `LAB_CG_DELEGATED` (optional) is a delegated, process-free cgroup v2 directory, as systemd's
//!   `Delegate=yes` gives a service; the v2 tests that need one say SKIPPED without it.

mod hardening_common;

use computer_session::landlock_plan::LandlockPlan;
use computer_session::*;
use hardening_common::*;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn fact(k: &str, v: impl std::fmt::Display) {
    // The leading newline keeps the line clear of the harness's "test name ... " prefix.
    println!("\nFACT {k}={v}");
}

fn release() -> String {
    std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// The Landlock ABI an upstream kernel of this release has, when Landlock is configured in
/// (`Documentation/userspace-api/landlock.rst`): 5.13 -> 1, 5.19 -> 2, 6.2 -> 3, 6.7 -> 4, 6.10 -> 5,
/// 6.12 -> 6, 6.15 -> 7. `None` below 5.13.
fn upstream_abi(release: &str) -> Option<u32> {
    let mut it = release.split(|c: char| !c.is_ascii_digit());
    let major: u32 = it.next()?.parse().ok()?;
    let minor: u32 = it.next()?.parse().ok()?;
    let v = (major, minor);
    Some(match v {
        v if v < (5, 13) => return None,
        v if v < (5, 19) => 1,
        v if v < (6, 2) => 2,
        v if v < (6, 7) => 3,
        v if v < (6, 10) => 4,
        v if v < (6, 12) => 5,
        v if v < (6, 15) => 6,
        _ => 7,
    })
}

fn caps() -> KernelCaps {
    KernelCaps::detect(&SystemProbe::default())
}

fn gap_pairs(gaps: &[NotEnforced]) -> Vec<(String, String)> {
    let mut v: Vec<_> = gaps
        .iter()
        .map(|g| (g.control.clone(), g.code.as_str().to_string()))
        .collect();
    v.sort();
    v
}

#[test]
fn the_kernel_facts_the_policy_decides_on_are_consistent() {
    let c = caps();
    let rel = release();
    fact("release", &rel);
    fact("landlock", &c.landlock);
    fact(
        "landlock_upstream_abi",
        upstream_abi(&rel).map_or("none".to_string(), |a| a.to_string()),
    );
    fact("lsm", format!("{:?}", c.lsm));
    fact("seccomp", format!("{:?}", c.seccomp));
    fact("self_seccomp_mode", format!("{:?}", c.self_seccomp_mode));

    if let Ok(want) = std::env::var("LAB_EXPECT_LANDLOCK") {
        let got = match c.landlock {
            LandlockSupport::Available { abi } => format!("abi:{abi}"),
            LandlockSupport::NotBuilt => "not_built".into(),
            LandlockSupport::DisabledAtBoot => "disabled_at_boot".into(),
            ref other => format!("{other:?}"),
        };
        assert_eq!(
            got, want,
            "the kernel's Landlock answer differs from the expectation"
        );
    }
    // The LSM list (when securityfs is mounted) agrees with the syscall: Landlock is listed exactly
    // when the version call answers with an ABI. (ENOSYS and EOPNOTSUPP both mean "not listed".)
    if let Some(listed) = c.lsm.has_landlock() {
        assert_eq!(
            listed,
            matches!(c.landlock, LandlockSupport::Available { .. }),
            "LSM list {:?} vs syscall {:?}",
            c.lsm,
            c.landlock
        );
    }
    // A kernel that has an ABI can restrict a thread, fully, at the ABI the plan would use.
    if let LandlockSupport::Available { abi } = c.landlock {
        assert!(abi >= 1);
        let plan = LandlockPlan::for_abi(abi);
        assert_eq!(plan.abi, abi.min(plan.abi.max(abi.min(6))));
        assert_eq!(
            SystemProbe::default().landlock_trial(plan.abi),
            RestrictTrial::Enforced,
            "a trial restriction at the plan's ABI must be fully enforced"
        );
        // The plan loses exactly the rights newer than the kernel.
        let expect_gaps = [
            (2, "landlock.refer"),
            (3, "landlock.truncate"),
            (5, "landlock.ioctl_dev"),
            (6, "landlock.scope_signal"),
        ]
        .iter()
        .filter(|(min, _)| abi < *min)
        .count();
        assert_eq!(plan.gaps.len(), expect_gaps, "{:?}", plan.gaps);
        if let Some(u) = upstream_abi(&rel) {
            // Distribution kernels can backport or configure Landlock out, so a difference is a note,
            // not a failure; the lab pins the exact value through LAB_EXPECT_LANDLOCK.
            if u != abi {
                eprintln!("NOTE: upstream {rel} would have ABI {u}; this kernel says {abi}");
            }
        }
    }
    assert_eq!(c.seccomp, SeccompSupport::Available);
}

/// A tiny confinement probe: what the workload sees under the Landlock the Computer got.
const MINI_PROBE: &str = r#"
    out=$HOME/out.txt
    t() { if "$@" >/dev/null 2>&1; then echo "$label=ALLOWED" >> $out; else echo "$label=DENIED" >> $out; fi; }
    label=etc_passwd t cat /etc/passwd
    label=home_write t sh -c 'echo x > $HOME/w'
    label=exec_written t sh -c 'cp /usr/bin/true $HOME/t && $HOME/t'
    label=session_dir t ls $HOME/..
    echo done >> $out
"#;

#[test]
fn best_effort_and_required_follow_the_plan_for_the_real_kernel() {
    let c = caps();
    let r = rig();
    // best effort: always starts.
    let comp = r
        .mgr
        .create(
            &tenant(),
            &spec(only_landlock(LandlockMode::BestEffort)),
            Some(&sh(MINI_PROBE)),
        )
        .unwrap();
    let st = comp.status();
    let rep = &st.enforcement.landlock;
    let res = results(&session_dir(&r));
    fact("best_effort_state", rep.state.as_str());
    fact(
        "best_effort_gaps",
        gap_pairs(&rep.gaps)
            .iter()
            .map(|(c, k)| format!("{c}:{k}"))
            .collect::<Vec<_>>()
            .join(","),
    );
    match c.landlock {
        LandlockSupport::Available { abi } => {
            let plan = LandlockPlan::for_abi(abi);
            let want = if plan.gaps.is_empty() {
                EnforcementState::Enforced
            } else {
                EnforcementState::Partial
            };
            assert_eq!(rep.state, want, "{rep:?}");
            assert_eq!(gap_pairs(&rep.gaps), gap_pairs(&plan.gaps));
            assert!(
                rep.enforced.contains(&format!("abi={}", plan.abi)),
                "{rep:?}"
            );
            assert_eq!(
                st.hardening.landlock,
                LandlockStatus::Enforced {
                    abi,
                    fully: plan.gaps.is_empty()
                }
            );
            // Whatever the ABI, the core confinement is in force.
            assert_eq!(res["etc_passwd"], "DENIED", "abi {abi}: {res:?}");
            assert_eq!(res["home_write"], "ALLOWED");
            assert_eq!(res["exec_written"], "DENIED");
            assert_eq!(res["session_dir"], "DENIED");
        }
        ref other => {
            let (code, _) = c.landlock_unavailable().expect("a reason");
            assert_eq!(rep.state, EnforcementState::Unavailable, "{other:?}");
            assert_eq!(rep.gaps.len(), 1);
            assert_eq!(rep.gaps[0].code, code);
            assert!(rep.enforced.is_empty(), "no claim of isolation: {rep:?}");
            assert!(st.enforcement.degraded());
            // The report says unconfined, and the workload really is.
            assert_eq!(res["etc_passwd"], "ALLOWED", "{res:?}");
            assert_eq!(res["exec_written"], "ALLOWED");
        }
    }
    drop(comp);
    clean_probe_files();

    // required: starts only if nothing is missing; otherwise a typed refusal before anything exists.
    let r = rig();
    let before = footprint(&r);
    let out = r.mgr.create(
        &tenant(),
        &spec(only_landlock(LandlockMode::Required)),
        None,
    );
    match (&c.landlock, out) {
        (LandlockSupport::Available { abi }, Ok(comp)) => {
            assert!(
                LandlockPlan::for_abi(*abi).gaps.is_empty(),
                "required started on ABI {abi}, which lacks rights"
            );
            assert_eq!(
                comp.status().enforcement.landlock.state,
                EnforcementState::Enforced
            );
            fact("required", "started");
        }
        (LandlockSupport::Available { abi }, Err(ManagerError::HardeningRefused(refusal))) => {
            let plan = LandlockPlan::for_abi(*abi);
            assert!(
                !plan.gaps.is_empty(),
                "refused on ABI {abi} with nothing missing"
            );
            assert_eq!(gap_pairs(&refusal.gaps), gap_pairs(&plan.gaps));
            fact("required", format!("refused({})", refusal.gaps.len()));
            assert_eq!(
                footprint(&r),
                before,
                "a refused Computer leaves nothing behind"
            );
        }
        (support, Err(ManagerError::HardeningRefused(refusal))) => {
            let (code, _) = c.landlock_unavailable().expect("a reason");
            assert_eq!(refusal.gaps.len(), 1, "{support:?}");
            assert_eq!(refusal.gaps[0].code, code);
            fact("required", format!("refused({})", code.as_str()));
            assert_eq!(footprint(&r), before);
        }
        (support, Ok(_)) => panic!("required started on a kernel whose Landlock is {support:?}"),
        (support, Err(e)) => panic!("{support:?}: unexpected {e}"),
    }
}

// ---- seccomp on this kernel ------------------------------------------------------------------

#[test]
fn the_desktop_deny_list_is_answered_by_the_filter_whatever_the_kernel_knows() {
    // A syscall newer than the kernel returns ENOSYS without a filter; with the filter the answer
    // must still be EPERM, because the filter answers before the kernel dispatches. Counted for the
    // record (a 5.4 kernel lacks several of the denied calls).
    let denied = computer_session::seccomp::unconditionally_denied(SeccompProfile::Desktop);
    assert!(denied.len() >= 40, "{}", denied.len());
    // Only calls that are harmless with all-zero arguments are made (they fail with EFAULT, EBADF,
    // EINVAL or EPERM, or at worst open a descriptor this short-lived process never uses).
    const HARMLESS: &[&str] = &[
        "add_key",
        "bpf",
        "io_uring_enter",
        "io_uring_register",
        "io_uring_setup",
        "kcmp",
        "keyctl",
        "open_by_handle_at",
        "perf_event_open",
        "pidfd_getfd",
        "process_madvise",
        "process_vm_readv",
        "process_vm_writev",
        "request_key",
        "userfaultfd",
    ];
    let mut probed = 0;
    let mut enosys_without_filter = Vec::new();
    for name in denied.iter().filter(|n| HARMLESS.contains(n)) {
        let Some(nr) = computer_session::seccomp::syscall_nr(name) else {
            continue;
        };
        probed += 1;
        // SAFETY: a raw system call with six zero arguments, limited to the HARMLESS set above.
        let r = unsafe { libc::syscall(nr, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize) };
        if r == -1 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ENOSYS) {
            enosys_without_filter.push(*name);
        }
    }
    fact("denied_probed_without_filter", probed);
    fact("denied_total", denied.len());
    fact(
        "denied_enosys_without_filter",
        enosys_without_filter.join(","),
    );
    // The strong claim (EPERM from the filter on every denied call, ENOSYS or not) is made by
    // `seccomp_real.rs`, which runs in the same lab boot.
}

// ---- cgroup v2 with a delegated parent ------------------------------------------------------

fn delegated() -> Option<PathBuf> {
    match std::env::var("LAB_CG_DELEGATED") {
        Ok(p) if !p.is_empty() => Some(PathBuf::from(p)),
        _ => {
            eprintln!("SKIPPED: LAB_CG_DELEGATED is not set (no delegated cgroup v2 parent)");
            None
        }
    }
}

fn cg_rig(parent: &std::path::Path) -> Rig {
    rig_with(|c| c.cgroup_host.root = Some(parent.to_path_buf()))
}

fn cg_hardening(mem_mib: u64, pids: u64, cpu: Option<u32>, mode: EnforceMode) -> Hardening {
    Hardening {
        landlock: LandlockMode::Off,
        seccomp: SeccompPolicy {
            mode: EnforceMode::Off,
            ..SeccompPolicy::default()
        },
        cgroup: CgroupPolicy {
            mode,
            limits: CgroupLimits {
                memory_max_bytes: Some(mem_mib << 20),
                pids_max: Some(pids),
                cpu_percent: cpu,
            },
        },
        ..Hardening::default()
    }
}

fn computer_cgroup(parent: &std::path::Path) -> Option<PathBuf> {
    std::fs::read_dir(parent)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("computer-"))
        })
}

fn cg_read(dir: &std::path::Path, file: &str) -> String {
    std::fs::read_to_string(dir.join(file))
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn count_cmd(needle: &[u8]) -> usize {
    let mut n = 0;
    for e in std::fs::read_dir("/proc").unwrap().flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        if std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|c| c.starts_with(needle))
            && !gone(pid)
        {
            n += 1;
        }
    }
    n
}

#[test]
fn a_delegated_v2_parent_gives_real_limits_and_kills_everything_with_the_computer() {
    let Some(parent) = delegated() else { return };
    let r = cg_rig(&parent);
    let bomb = sh(r#"
        setsid sleep 4051 &
        i=0
        while [ $i -lt 300 ]; do sleep 4050 & i=$((i+1)); done 2>/dev/null
        echo done >> $HOME/out.txt
        sleep 4052
    "#);
    let comp = r
        .mgr
        .create(
            &tenant(),
            &spec(cg_hardening(256, 40, Some(50), EnforceMode::Required)),
            Some(&bomb),
        )
        .unwrap_or_else(|e| panic!("a delegated v2 parent must be usable: {e}"));
    let st = comp.status();
    assert_eq!(st.enforcement.kernel.cgroup_layout, "v2");
    assert_eq!(st.enforcement.cgroup.state, EnforcementState::Enforced);
    let dir = computer_cgroup(&parent).expect("the Computer's cgroup directory");
    // The kernel's own values.
    assert_eq!(cg_read(&dir, "memory.max"), (256u64 << 20).to_string());
    assert_eq!(cg_read(&dir, "pids.max"), "40");
    assert_eq!(cg_read(&dir, "cpu.max"), "50000 100000");
    // `memory.swap.max` exists only when swap accounting is on (Ubuntu's 5.4 boots with it off); the
    // module treats it as optional, so it is checked where the kernel has it.
    if dir.join("memory.swap.max").exists() {
        assert_eq!(cg_read(&dir, "memory.swap.max"), "0");
    } else {
        fact(
            "memory_swap_max",
            "absent: swap accounting is off on this kernel",
        );
    }
    let procs = cg_read(&dir, "cgroup.procs");
    for pid in &st.pids {
        assert!(
            procs.lines().any(|l| l == pid.to_string()),
            "pid {pid} not in {procs:?}"
        );
    }
    // The bomb runs into pids.max and stops there.
    let mut peak = 0u64;
    let end = Instant::now() + Duration::from_secs(60);
    let (mut last, mut since) = (0usize, Instant::now());
    while Instant::now() < end {
        peak = peak.max(cg_read(&dir, "pids.current").parse().unwrap_or(0));
        let now = count_cmd(b"sleep\x004050");
        if now != last {
            (last, since) = (now, Instant::now());
        } else if now > 0 && since.elapsed() > Duration::from_millis(2500) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    fact("v2_forkbomb_peak", peak);
    fact("v2_forkbomb_pids_max", 40);
    fact("v2_forkbomb_sleepers", count_cmd(b"sleep\x004050"));
    assert!(peak <= 40, "pids.current {peak} exceeded pids.max");
    assert!(peak >= 30, "the bomb really hit the limit (peak {peak})");
    assert!(
        cg_read(&dir, "pids.events")
            .lines()
            .any(|l| l.starts_with("max ") && l != "max 0"),
        "the kernel counted the refused forks: {:?}",
        cg_read(&dir, "pids.events")
    );
    // A process that left the process group is still in the cgroup.
    wait_for("the setsid escapee", || count_cmd(b"sleep\x004051") == 1);
    let all = st.pids.clone();
    // `cgroup.kill` exists from Linux 5.14; before it the cgroup.procs fallback does the killing.
    fact("v2_cgroup_kill_file", dir.join("cgroup.kill").exists());
    r.mgr.destroy(&tenant(), comp.id(), "test").unwrap();
    // cgroup.kill (or the cgroup.procs fallback on kernels without it) took every member.
    wait_for("every member to die", || {
        count_cmd(b"sleep\x004050") + count_cmd(b"sleep\x004051") + count_cmd(b"sleep\x004052") == 0
            && all.iter().all(|p| gone(*p))
    });
    wait_for("the cgroup directory to go", || !dir.exists());
}

#[test]
fn a_delegated_v2_parent_kills_a_memory_hog_with_its_cgroup_and_nothing_else() {
    let Some(parent) = delegated() else { return };
    let r = cg_rig(&parent);
    let mut hog = sh(r#"
        x=$(head -c 300000000 /dev/zero | tr '\0' a)
        echo len=${#x} >> $HOME/out.txt
        echo done >> $HOME/out.txt
    "#);
    hog.limits.address_space_bytes = 16 << 30; // out of the way: the cgroup is what is tested
    let comp = r
        .mgr
        .create(
            &tenant(),
            &spec(cg_hardening(128, 256, None, EnforceMode::Required)),
            Some(&hog),
        )
        .unwrap_or_else(|e| panic!("a delegated v2 parent must be usable: {e}"));
    let dir = computer_cgroup(&parent).expect("cgroup dir");
    wait_for("the hog to be killed", || {
        comp.status().workloads.iter().any(|w| !w.running)
    });
    let st = comp.status();
    let out = std::fs::read_to_string(session_dir(&r).join("home/out.txt")).unwrap_or_default();
    let events = cg_read(&dir, "memory.events");
    fact("v2_hog_exit", format!("{:?}", st.workloads[0].exit_code));
    fact("v2_hog_events", events.replace('\n', ";"));
    assert!(!out.contains("done"), "the hog must not complete: {out:?}");
    assert_eq!(
        st.workloads[0].exit_code,
        Some(128 + 9),
        "SIGKILL from the cgroup OOM killer"
    );
    assert!(
        events
            .lines()
            .any(|l| l.starts_with("oom_kill ") && l != "oom_kill 0"),
        "the kernel counted the OOM kill: {events}"
    );
    // `memory.oom.group=1` (set by the module on v2) makes the OOM killer take the cgroup as a
    // unit: the Computer's Xvfb dies with the hog (on v1 only the hog dies; `cgroup_real.rs` pins
    // that). The gateway itself is outside the cgroup and untouched.
    assert!(
        events
            .lines()
            .any(|l| l.starts_with("oom_group_kill ") && l != "oom_group_kill 0")
            || comp.frame_source().is_err(),
        "the Computer is killed as a unit on v2: {events}"
    );
    fact("v2_hog_computer_survives", comp.frame_source().is_ok());
    r.mgr.destroy(&tenant(), comp.id(), "test").unwrap();
}

/// The directory of this process's own v2 cgroup.
fn own_cgroup_dir() -> Option<PathBuf> {
    let own = std::fs::read_to_string("/proc/self/cgroup").ok()?;
    let path = own.lines().find_map(|l| l.strip_prefix("0::"))?;
    Some(PathBuf::from("/sys/fs/cgroup").join(path.trim_start_matches('/')))
}

fn in_leaf() -> Option<PathBuf> {
    let dir = own_cgroup_dir()?;
    if std::env::var("LAB_CG_LEAF").is_err() || dir == std::path::Path::new("/sys/fs/cgroup") {
        eprintln!("SKIPPED: not running in a non-root v2 leaf cgroup (LAB_CG_LEAF unset)");
        return None;
    }
    Some(dir)
}

fn computer_dirs_in(dir: &std::path::Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.starts_with("computer-"))
                .collect()
        })
        .unwrap_or_default()
}

fn leaf_hardening(mem: bool, pids: bool, mode: EnforceMode) -> Hardening {
    let mut h = cg_hardening(128, 64, None, mode);
    if !mem {
        h.cgroup.limits.memory_max_bytes = None;
    }
    if !pids {
        h.cgroup.limits.pids_max = None;
    }
    h
}

#[test]
fn a_gateway_inside_a_leaf_cgroup_cannot_delegate_a_domain_controller_and_degrades_cleanly() {
    // The documented v2 trap: the gateway's own cgroup has processes (the gateway), and a cgroup
    // with processes cannot enable *domain* controllers such as memory for its children (EBUSY).
    // Needs a v2 hierarchy in which this process sits in a non-root leaf: the lab's `lab.leaf=1` boot.
    let Some(own) = in_leaf() else { return };
    let r = rig();
    let before = footprint(&r);
    let comp = r
        .mgr
        .create(
            &tenant(),
            &spec(leaf_hardening(true, false, EnforceMode::BestEffort)),
            None,
        )
        .unwrap();
    let rep = comp.status().enforcement.cgroup;
    fact("leaf_memory_best_effort_state", rep.state.as_str());
    assert_eq!(rep.state, EnforcementState::Unavailable, "{rep:?}");
    assert!(rep.enforced.is_empty(), "nothing is claimed: {rep:?}");
    assert!(
        rep.gaps
            .iter()
            .any(|g| g.code == GapCode::CgroupNotDelegated
                && g.detail.contains("empty delegated cgroup")),
        "the EBUSY explanation must reach the operator: {rep:?}"
    );
    r.mgr.destroy(&tenant(), comp.id(), "test").unwrap();
    assert!(
        computer_dirs_in(&own).is_empty(),
        "no cgroup directory left behind"
    );
    // required: a typed refusal, nothing left behind.
    let r2 = rig();
    let before2 = footprint(&r2);
    let Err(e) = r2.mgr.create(
        &tenant(),
        &spec(leaf_hardening(true, false, EnforceMode::Required)),
        None,
    ) else {
        panic!("required must refuse")
    };
    let ManagerError::HardeningRefused(refusal) = e else {
        panic!("{e}")
    };
    assert!(
        refusal
            .gaps
            .iter()
            .all(|g| g.code == GapCode::CgroupNotDelegated),
        "{refusal:?}"
    );
    assert_eq!(footprint(&r2), before2);
    assert_eq!(footprint(&r).procs.len(), before.procs.len());
    assert!(computer_dirs_in(&own).is_empty());
}

#[test]
fn a_gateway_inside_a_leaf_cgroup_that_also_wants_pids_degrades_cleanly_instead_of_failing_the_spawn(
) {
    // Found by the kernel lab (6.8, cgroup v2), fixed in `cgroup.rs`: in a populated leaf, enabling
    // even the threaded `pids` controller for children turned them "domain invalid" and the forked
    // child died writing `cgroup.procs` (EOPNOTSUPP), failing the Xvfb spawn. The module now leaves
    // the controllers alone, reports why, and the Computer runs without cgroup limits.
    let Some(own) = in_leaf() else { return };
    let r = rig();
    let before = footprint(&r);
    let comp = r
        .mgr
        .create(
            &tenant(),
            &spec(leaf_hardening(true, true, EnforceMode::BestEffort)),
            None,
        )
        .expect("best_effort must degrade, never fail the spawn");
    let rep = comp.status().enforcement.cgroup;
    fact("leaf_pids_best_effort_state", rep.state.as_str());
    assert_eq!(rep.state, EnforcementState::Unavailable, "{rep:?}");
    assert!(
        rep.gaps
            .iter()
            .all(|g| g.code == GapCode::CgroupNotDelegated),
        "{rep:?}"
    );
    assert!(
        rep.gaps
            .iter()
            .any(|g| g.detail.contains("holds processes")),
        "{rep:?}"
    );
    assert!(
        comp.frame_source().is_ok(),
        "the desktop works without cgroup limits"
    );
    // The parent's controllers were not touched.
    let sc = std::fs::read_to_string(own.join("cgroup.subtree_control")).unwrap_or_default();
    assert!(
        sc.trim().is_empty(),
        "controllers enabled in the leaf: {sc:?}"
    );
    r.mgr.destroy(&tenant(), comp.id(), "test").unwrap();
    assert_eq!(footprint(&r), before, "nothing left behind");
    assert!(
        computer_dirs_in(&own).is_empty(),
        "no cgroup directory left behind"
    );
    // required: refused before any process exists.
    let r2 = rig();
    let before2 = footprint(&r2);
    let Err(e) = r2.mgr.create(
        &tenant(),
        &spec(leaf_hardening(true, true, EnforceMode::Required)),
        None,
    ) else {
        panic!("required must refuse")
    };
    assert!(matches!(e, ManagerError::HardeningRefused(_)), "{e}");
    assert_eq!(footprint(&r2), before2);
}
