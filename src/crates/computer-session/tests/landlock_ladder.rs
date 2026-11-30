#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The Landlock ladder: every ABI, every way a kernel can lack Landlock, and the two policy
//! knobs. Each test says in its name or comment what is REAL (the host's kernel enforces it) and
//! what is SCRIPTED (a `FixedProbe` stands in for a kernel we do not have).
//!
//! Real here: ABI-limited rulesets enforced by this host's kernel; `landlock_*` system calls that
//! really return ENOSYS / EPERM / EOPNOTSUPP because a seccomp filter in a re-executed child says
//! so; a process that really has 16 stacked Landlock domains; a process really confined by an
//! outer domain. Scripted: a kernel ABI newer or older than this host's; the boot-time LSM list.

mod hardening_common;

use computer_session::*;
use hardening_common::*;
use seccompiler::{SeccompAction, SeccompFilter, SeccompRule, TargetArch};
use std::collections::BTreeMap;

fn host_abi() -> u32 {
    match SystemProbe::default().landlock() {
        LandlockSupport::Available { abi } => abi,
        other => {
            eprintln!("SKIPPED: this host has no usable Landlock ({other})");
            0
        }
    }
}

fn first_gap_code(r: &ControlReport) -> &'static str {
    r.gaps.first().map_or("none", |g| g.code.as_str())
}

// ---- the ABI ladder: the real kernel enforces exactly the rights each ABI knows --------------

/// Run as the workload at every ABI. `python3` is used for the two syscalls no shell tool makes
/// on its own (`truncate(2)` by path, an `ioctl` on a device file).
const ABI_PROBE: &str = r#"
    out=$HOME/out.txt
    t() { if "$@" >/dev/null 2>&1; then echo "$label=ALLOWED" >> $out; else echo "$label=DENIED" >> $out; fi; }
    label=etc_passwd t cat /etc/passwd
    label=home_write t sh -c 'echo x > $HOME/w'
    label=exec_written t sh -c 'cp /usr/bin/true $HOME/t && $HOME/t'
    label=xauth_write t sh -c 'echo x >> $XAUTHORITY'
    label=session_dir t ls $HOME/..
    mkdir $HOME/d1 $TMPDIR/d2 && echo x > $HOME/d1/f
    label=refer_link t ln $HOME/d1/f $TMPDIR/d2/g
    if [ -n "$PY" ]; then
      $PY -c 'import os,sys
try:
    os.truncate(sys.argv[1], 0); print("truncate_foreign=ALLOWED")
except OSError as e:
    print("truncate_foreign=DENIED:%d" % e.errno)' "$VICTIM" >> $out
      $PY -c 'import fcntl,termios
f = open("/dev/null", "rb")
try:
    fcntl.ioctl(f, termios.TCGETS, b"\0" * 64); print("ioctl_dev=ALLOWED")
except OSError as e:
    print("ioctl_dev=DENIED:%d" % e.errno)' >> $out
      $PY -c 'import os,sys,signal
try:
    os.kill(int(sys.argv[1]), signal.SIGURG); print("signal_foreign=ALLOWED")
except OSError as e:
    print("signal_foreign=DENIED:%d" % e.errno)' "$XVFB_PID" >> $out
    fi
    echo done >> $out
"#;

fn python3_path() -> Option<String> {
    ["/usr/bin/python3", "/usr/local/bin/python3"]
        .into_iter()
        .find(|p| std::path::Path::new(p).exists())
        .map(String::from)
}

/// (abi, expectations) for what the probe observes. `None` = not asserted.
struct Expect {
    refer_link: &'static str,
    truncate: &'static str,
    ioctl: &'static str,
    signal: &'static str,
}

fn expect_for(abi: u32) -> Expect {
    Expect {
        // ABI 1 domains cannot reparent at all: cross-directory link/rename is refused outright.
        refer_link: if abi >= 2 { "ALLOWED" } else { "DENIED" },
        // truncate(2) by path is only mediated from ABI 3. Below, any file the uid may write can
        // be emptied even though opening it for writing is denied.
        truncate: if abi >= 3 { "DENIED:13" } else { "ALLOWED" },
        // The ioctl on an already opened device is only mediated from ABI 5: ENOTTY (the driver
        // answers) below, EACCES (Landlock answers) from 5.
        ioctl: if abi >= 5 { "DENIED:13" } else { "DENIED:25" },
        // Signals to processes outside the domain: scope, ABI 6.
        signal: if abi >= 6 { "DENIED:1" } else { "ALLOWED" },
    }
}

#[test]
fn real_kernel_enforces_exactly_what_each_abi_knows_and_the_report_says_so() {
    // REAL: this host's kernel enforces rulesets built for ABI n (a FixedProbe lowers the ABI the
    // policy is built for). It cannot show how a kernel that really is ABI n behaves in its own
    // syscall handling.
    let host = host_abi();
    if host == 0 {
        return;
    }
    let py = python3_path();
    if py.is_none() {
        eprintln!("SKIPPED the truncate/ioctl/signal columns: no python3 on this host");
    }
    let mut ran = Vec::new();
    for abi in 1..=9u32 {
        if abi > host {
            eprintln!("SKIPPED abi {abi}: the host kernel is ABI {host}; the policy would be capped there");
            continue;
        }
        let r = rig_probe(FixedProbe::landlock_abi(abi));
        let c = r
            .mgr
            .create(
                &tenant(),
                &spec(only_landlock(LandlockMode::BestEffort)),
                None,
            )
            .unwrap();
        let victim = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(victim.path(), b"important").unwrap();
        let xvfb = c.status().pids[0];
        let mut w = sh(ABI_PROBE);
        w.env = vec![
            ("VICTIM".into(), victim.path().display().to_string()),
            ("XVFB_PID".into(), xvfb.to_string()),
            ("PY".into(), py.clone().unwrap_or_default()),
        ];
        c.exec(&w).unwrap();
        let res = results(&session_dir(&r));

        // What every ABI enforces.
        assert_eq!(res["etc_passwd"], "DENIED", "abi {abi}: {res:?}");
        assert_eq!(res["home_write"], "ALLOWED", "abi {abi}");
        assert_eq!(res["exec_written"], "DENIED", "abi {abi}");
        assert_eq!(res["xauth_write"], "DENIED", "abi {abi}");
        assert_eq!(res["session_dir"], "DENIED", "abi {abi}");
        let want = expect_for(abi);
        assert_eq!(res["refer_link"], want.refer_link, "abi {abi}: refer");
        let report = c.status().enforcement.landlock;
        if py.is_some() {
            assert_eq!(
                res["truncate_foreign"], want.truncate,
                "abi {abi}: truncate"
            );
            assert_eq!(res["ioctl_dev"], want.ioctl, "abi {abi}: ioctl_dev");
            assert_eq!(
                res["signal_foreign"], want.signal,
                "abi {abi}: scope_signal"
            );
            // The victim really was (not) emptied.
            let emptied = std::fs::read(victim.path()).unwrap().is_empty();
            assert_eq!(emptied, want.truncate == "ALLOWED", "abi {abi}");
            // The report and the behaviour agree: a right is listed as not enforced exactly when
            // the workload could do what that right forbids.
            let listed = |g: &str| {
                report
                    .gaps
                    .iter()
                    .any(|x| x.control == format!("landlock.{g}"))
            };
            assert_eq!(
                listed("truncate"),
                res["truncate_foreign"] == "ALLOWED",
                "abi {abi}"
            );
            assert_eq!(
                listed("ioctl_dev"),
                res["ioctl_dev"] == "DENIED:25",
                "abi {abi}"
            );
            assert_eq!(
                listed("scope_signal"),
                res["signal_foreign"] == "ALLOWED",
                "abi {abi}"
            );
        }
        // refer: unhandled means "always refused" (stricter, not weaker), and the report says
        // that is what the gap means.
        let refer = report.gaps.iter().find(|g| g.control == "landlock.refer");
        assert_eq!(refer.is_some(), abi < 2, "abi {abi}");

        let hard = c.status().hardening.landlock;
        match (abi >= 6, &hard) {
            (
                true,
                LandlockStatus::Enforced {
                    abi: a,
                    fully: true,
                },
            ) => assert_eq!(*a, abi),
            (
                false,
                LandlockStatus::Enforced {
                    abi: a,
                    fully: false,
                },
            ) => assert_eq!(*a, abi),
            other => panic!("abi {abi}: {other:?}"),
        }
        assert_eq!(
            report.state,
            if abi >= 6 {
                EnforcementState::Enforced
            } else {
                EnforcementState::Partial
            },
            "abi {abi}"
        );
        ran.push(abi);
        c.close("done");
    }
    eprintln!("REAL-KERNEL ABI ladder ran for ABIs {ran:?} on a host with ABI {host}");
    assert!(ran.contains(&host.min(6)));
}

#[test]
fn the_unprivileged_tools_in_the_probe_are_not_what_makes_the_ladder_pass() {
    // Teeth: without Landlock the same probe sees everything, including the foreign truncate.
    let Some(py) = python3_path() else {
        eprintln!("SKIPPED: no python3");
        return;
    };
    let r = rig();
    let c = r.mgr.create(&tenant(), &spec(nothing()), None).unwrap();
    let victim = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(victim.path(), b"important").unwrap();
    let mut w = sh(ABI_PROBE);
    w.env = vec![
        ("VICTIM".into(), victim.path().display().to_string()),
        ("XVFB_PID".into(), c.status().pids[0].to_string()),
        ("PY".into(), py),
    ];
    c.exec(&w).unwrap();
    let res = results(&session_dir(&r));
    assert_eq!(res["etc_passwd"], "ALLOWED", "{res:?}");
    assert_eq!(res["truncate_foreign"], "ALLOWED");
    assert_eq!(res["signal_foreign"], "ALLOWED");
    assert_eq!(res["ioctl_dev"], "DENIED:25");
    assert_eq!(res["xauth_write"], "ALLOWED");
    assert_eq!(c.status().enforcement.landlock.state, EnforcementState::Off);
    assert_eq!(c.status().hardening.landlock, LandlockStatus::Off);
}

// ---- the two knobs against scripted kernels (SCRIPTED: no kernel of that ABI is available) ----

fn backend(probe: FixedProbe) -> Rig {
    rig_probe(probe)
}

fn create_raw(r: &Rig, h: Hardening) -> Result<Box<dyn Instance>, BackendError> {
    r.backend.create(&ComputerId::random().unwrap(), &spec(h))
}

#[test]
fn required_refuses_old_abis_with_a_typed_error_naming_the_missing_rights_and_leaks_nothing() {
    // SCRIPTED kernels ABI 1..5; the refusal path itself is real code. A scripted ABI above the real
    // kernel's is skipped: the trial restriction runs on the real kernel and rightly reports such a
    // policy as only partly enforced (`landlock_partial`), which is a different refusal. Found by
    // running this file on a real ABI 4 kernel in the kernel lab (`deploy/lab/desktop/`).
    let host = host_abi();
    for abi in 1..=5u32 {
        if abi > host {
            eprintln!("SKIPPED abi {abi}: the host kernel is ABI {host}");
            continue;
        }
        let r = backend(FixedProbe::landlock_abi(abi));
        let before = footprint(&r);
        let Err(e) = create_raw(&r, only_landlock(LandlockMode::Required)) else {
            panic!("abi {abi} must be refused")
        };
        let BackendError::HardeningRefused(refusal) = e else {
            panic!("abi {abi}: not typed: {e}")
        };
        assert!(!refusal.gaps.is_empty());
        assert!(refusal
            .gaps
            .iter()
            .all(|g| g.code == GapCode::LandlockAbiTooOld));
        assert!(refusal
            .gaps
            .iter()
            .any(|g| g.control == "landlock.scope_signal"));
        assert_eq!(
            refusal
                .gaps
                .iter()
                .any(|g| g.control == "landlock.ioctl_dev"),
            abi < 5
        );
        assert_eq!(
            refusal
                .gaps
                .iter()
                .any(|g| g.control == "landlock.truncate"),
            abi < 3
        );
        assert_eq!(
            footprint(&r),
            before,
            "abi {abi}: a refused Computer leaves nothing behind"
        );
        // Through the manager the type survives.
        match r.mgr.create(
            &tenant(),
            &spec(only_landlock(LandlockMode::Required)),
            None,
        ) {
            Err(ManagerError::HardeningRefused(x)) => assert_eq!(x, refusal),
            other => panic!("{:?}", other.err()),
        }
        assert_eq!(footprint(&r), before);
    }
}

#[test]
fn required_starts_from_abi_6_and_reports_full_enforcement() {
    let host = host_abi();
    if host < 6 {
        eprintln!("SKIPPED: needs a kernel with ABI >= 6 to enforce; host is {host}");
        return;
    }
    for abi in [6, 7, 8, 9] {
        let r = backend(FixedProbe::landlock_abi(abi));
        let c = r
            .mgr
            .create(
                &tenant(),
                &spec(only_landlock(LandlockMode::Required)),
                None,
            )
            .unwrap();
        let st = c.status();
        assert_eq!(
            st.enforcement.landlock.state,
            EnforcementState::Enforced,
            "abi {abi}"
        );
        assert!(st.enforcement.landlock.gaps.is_empty());
        assert!(
            st.enforcement
                .landlock
                .enforced
                .contains(&"abi=6".to_string()),
            "newer ABIs are capped at the policy"
        );
        assert!(!st.enforcement.degraded());
    }
}

#[test]
fn best_effort_starts_on_every_old_abi_and_lists_exactly_what_it_cannot_enforce() {
    // SCRIPTED ABIs below the host's, enforced for real (see the ladder test for behaviour).
    let host = host_abi();
    for abi in 1..=5u32 {
        if abi > host {
            continue;
        }
        let r = backend(FixedProbe::landlock_abi(abi));
        let c = r
            .mgr
            .create(
                &tenant(),
                &spec(only_landlock(LandlockMode::BestEffort)),
                None,
            )
            .unwrap();
        let e = c.status().enforcement;
        assert_eq!(e.landlock.state, EnforcementState::Partial);
        assert!(e.degraded());
        let json = e.to_json();
        let listed: Vec<&str> = json["landlock"]["not_enforced"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g["control"].as_str().unwrap())
            .collect();
        assert!(
            listed.contains(&"landlock.scope_signal"),
            "abi {abi}: {listed:?}"
        );
        assert_eq!(listed.contains(&"landlock.truncate"), abi < 3);
        assert_eq!(json["degraded"], true);
        assert_eq!(json["kernel"]["landlock_abi"], abi);
        assert!(
            e.log_line().contains("landlock=partial"),
            "{}",
            e.log_line()
        );
        assert!(e
            .log_line()
            .contains("landlock.scope_signal:landlock_abi_too_old"));
    }
}

#[test]
fn every_kernel_without_landlock_is_reported_and_required_refuses_before_any_process() {
    // SCRIPTED: ENOSYS, EOPNOTSUPP (disabled at boot, LSM list without landlock), EPERM, other.
    let without = LsmList::parse("lockdown,capability,selinux,bpf\n");
    let cases = [
        (
            FixedProbe {
                landlock: Some(LandlockSupport::NotBuilt),
                lsm: Some(without.clone()),
                ..FixedProbe::default()
            },
            GapCode::LandlockNotBuilt,
            "no landlock",
        ),
        (
            FixedProbe {
                landlock: Some(LandlockSupport::DisabledAtBoot),
                lsm: Some(without.clone()),
                ..FixedProbe::default()
            },
            GapCode::LandlockDisabledAtBoot,
            "leaves landlock out",
        ),
        (
            FixedProbe {
                landlock: Some(LandlockSupport::DisabledAtBoot),
                lsm: Some(LsmList::Unreadable("no securityfs".into())),
                ..FixedProbe::default()
            },
            GapCode::LandlockDisabledAtBoot,
            "EOPNOTSUPP",
        ),
        (
            FixedProbe {
                landlock: Some(LandlockSupport::Blocked),
                self_seccomp_mode: Some(Some(2)),
                ..FixedProbe::default()
            },
            GapCode::LandlockBlocked,
            "seccomp filter",
        ),
        (
            FixedProbe {
                landlock: Some(LandlockSupport::Unknown(libc_efault())),
                ..FixedProbe::default()
            },
            GapCode::LandlockProbeError,
            "EFAULT",
        ),
    ];
    for (probe, code, fragment) in cases {
        let r = backend(probe.clone());
        // best effort: starts, runs UNCONFINED, and says so everywhere.
        let c = r
            .mgr
            .create(
                &tenant(),
                &spec(only_landlock(LandlockMode::BestEffort)),
                Some(&sh(PROBE)),
            )
            .unwrap();
        let st = c.status();
        assert_eq!(st.enforcement.landlock.state, EnforcementState::Unavailable);
        assert_eq!(first_gap_code(&st.enforcement.landlock), code.as_str());
        assert!(
            st.enforcement.landlock.gaps[0].detail.contains(fragment),
            "{:?}",
            st.enforcement.landlock
        );
        assert!(
            st.enforcement.landlock.enforced.is_empty(),
            "no claim of isolation: {:?}",
            st.enforcement.landlock
        );
        assert!(st.enforcement.degraded());
        match &st.hardening.landlock {
            LandlockStatus::Unavailable(why) => assert!(why.contains(fragment), "{why}"),
            other => panic!("{other:?}"),
        }
        let res = results(&session_dir(&r));
        assert_eq!(
            res["etc_passwd"], "ALLOWED",
            "the report says unconfined, and it is: {res:?}"
        );
        assert_eq!(res["repo_source"], "ALLOWED");
        clean_probe_files();
        drop(c);

        // required: a typed refusal before anything exists.
        let r = backend(probe);
        let before = footprint(&r);
        let Err(BackendError::HardeningRefused(refusal)) =
            create_raw(&r, only_landlock(LandlockMode::Required))
        else {
            panic!("must be refused")
        };
        assert_eq!(refusal.gaps.len(), 1);
        assert_eq!(refusal.gaps[0].code, code);
        assert_eq!(
            footprint(&r),
            before,
            "no process, session directory or X socket left behind"
        );
    }
}

fn libc_efault() -> i32 {
    14
}

#[test]
fn a_failing_trial_restriction_beats_a_good_version_probe() {
    // SCRIPTED trial result (the real E2BIG case is in the nested-domain test below).
    let probe = FixedProbe {
        landlock: Some(LandlockSupport::Available { abi: 7 }),
        trial: Some(RestrictTrial::Failed {
            errno: Some(7),
            detail: "too many".into(),
        }),
        ..FixedProbe::default()
    };
    let r = backend(probe.clone());
    let c = r
        .mgr
        .create(
            &tenant(),
            &spec(only_landlock(LandlockMode::BestEffort)),
            None,
        )
        .unwrap();
    let l = c.status().enforcement.landlock;
    assert_eq!(l.state, EnforcementState::Unavailable);
    assert_eq!(l.gaps[0].code, GapCode::LandlockRestrictFailed);
    assert!(l.gaps[0].detail.contains("E2BIG"));
    let r = backend(probe);
    assert!(matches!(
        create_raw(&r, only_landlock(LandlockMode::Required)),
        Err(BackendError::HardeningRefused(_))
    ));
}

#[test]
fn off_is_off_and_is_reported_as_a_choice_not_as_a_failure() {
    let r = rig();
    let c = r.mgr.create(&tenant(), &spec(nothing()), None).unwrap();
    let e = c.status().enforcement;
    assert_eq!(e.landlock.state, EnforcementState::Off);
    assert_eq!(e.landlock.gaps[0].code, GapCode::DisabledByPolicy);
    assert!(!e.degraded(), "turning a control off is not degradation");
}

#[test]
fn the_status_json_names_mode_state_rights_and_the_kernel_it_decided_on() {
    let r = rig();
    let c = r
        .mgr
        .create(
            &tenant(),
            &spec(only_landlock(LandlockMode::BestEffort)),
            None,
        )
        .unwrap();
    let j = c.status().enforcement.to_json();
    assert_eq!(j["landlock"]["mode"], "best_effort");
    assert!(
        j["kernel"]["landlock"]
            .as_str()
            .unwrap()
            .starts_with("available (ABI ")
            || j["landlock"]["state"] == "unavailable"
    );
    for k in [
        "landlock",
        "seccomp",
        "cgroup",
        "not_enforced",
        "degraded",
        "kernel",
    ] {
        assert!(j.get(k).is_some(), "{k}: {j}");
    }
    assert_eq!(j["seccomp"]["state"], "off");
}

// ---- landlock_* system calls that REALLY fail: a seccomp filter in a re-executed child --------

fn apply_filter(blocked: &[i64], errno: i32) {
    let rules: BTreeMap<i64, Vec<SeccompRule>> = blocked.iter().map(|n| (*n, vec![])).collect();
    let arch = if cfg!(target_arch = "x86_64") {
        TargetArch::x86_64
    } else {
        TargetArch::aarch64
    };
    let f = SeccompFilter::new(
        rules,
        SeccompAction::Allow,
        SeccompAction::Errno(errno as u32),
        arch,
    )
    .unwrap();
    let prog: seccompiler::BpfProgram = f.try_into().unwrap();
    seccompiler::apply_filter(&prog).unwrap();
}

fn blocked_set(name: &str) -> Vec<i64> {
    match name {
        "create" => vec![libc::SYS_landlock_create_ruleset],
        "all" => vec![
            libc::SYS_landlock_create_ruleset,
            libc::SYS_landlock_add_rule,
            libc::SYS_landlock_restrict_self,
        ],
        "restrict_self" => vec![libc::SYS_landlock_restrict_self],
        "add_rule" => vec![libc::SYS_landlock_add_rule],
        other => panic!("{other}"),
    }
}

fn errno_of(name: &str) -> i32 {
    match name {
        "ENOSYS" => libc::ENOSYS,
        "EPERM" => libc::EPERM,
        "EOPNOTSUPP" => libc::EOPNOTSUPP,
        other => panic!("{other}"),
    }
}

/// The child half of every re-executed case. Does nothing unless `LADDER_CASE` is set.
#[test]
#[ignore = "re-executed by the tests that need a process with a filter"]
fn child_entry() {
    let Ok(case) = std::env::var("LADDER_CASE") else {
        return;
    };
    let parts: Vec<&str> = case.split(':').collect();
    match parts.as_slice() {
        ["blocked", set, errno] => child_blocked(set, errno),
        ["nested16"] => child_nested(16),
        ["seccomp_denied"] => child_seccomp_denied(),
        ["confined_parent"] => child_confined_parent(),
        other => panic!("unknown case {other:?}"),
    }
}

fn child_blocked(set: &str, errno: &str) {
    apply_filter(&blocked_set(set), errno_of(errno));
    emit("probe", format!("{:?}", SystemProbe::default().landlock()));
    let r = rig();
    // best effort: starts, unconfined, says so.
    let c = r
        .mgr
        .create(
            &tenant(),
            &spec(only_landlock(LandlockMode::BestEffort)),
            Some(&sh(PROBE)),
        )
        .unwrap();
    let st = c.status();
    emit("state", st.enforcement.landlock.state.as_str());
    emit("code", first_gap_code(&st.enforcement.landlock));
    emit(
        "detail",
        st.enforcement
            .landlock
            .gaps
            .first()
            .map_or(String::new(), |g| g.detail.clone()),
    );
    emit("hardening", format!("{:?}", st.hardening.landlock));
    emit("log_line", st.enforcement.log_line());
    emit("degraded", st.enforcement.degraded());
    let res = results(&session_dir(&r));
    emit("etc_passwd", &res["etc_passwd"]);
    emit(
        "metric_unavailable",
        hardening_metrics().created("landlock", EnforcementState::Unavailable),
    );
    clean_probe_files();
    // required: typed, before any process, nothing leaked.
    let before = footprint(&r);
    let refused_before = hardening_metrics().refused("landlock");
    let e = r
        .mgr
        .create(
            &tenant(),
            &spec(only_landlock(LandlockMode::Required)),
            None,
        )
        .err()
        .unwrap();
    let ManagerError::HardeningRefused(refusal) = e else {
        panic!("not typed: {e}")
    };
    emit("refused_code", refusal.gaps[0].code.as_str());
    assert_eq!(
        footprint(&r),
        before,
        "a refused Computer leaves nothing behind"
    );
    emit(
        "metric_refused",
        hardening_metrics().refused("landlock") - refused_before,
    );
    let _ = c;
}

#[test]
fn landlock_syscalls_that_return_enosys_eperm_or_eopnotsupp_are_classified_and_never_claimed() {
    // REAL: the child's `landlock_create_ruleset` genuinely fails with this errno.
    let host = host_abi();
    if host == 0 {
        return;
    }
    for (errno, code, probe_text, detail_fragment) in [
        ("ENOSYS", "landlock_not_built", "NotBuilt", "ENOSYS"),
        ("EPERM", "landlock_blocked", "Blocked", "EPERM"),
        (
            "EOPNOTSUPP",
            "landlock_disabled_at_boot",
            "DisabledAtBoot",
            "EOPNOTSUPP",
        ),
    ] {
        let out = reported(&rerun(
            "child_entry",
            &[("LADDER_CASE", &format!("blocked:create:{errno}"))],
        ));
        eprintln!("REAL errno {errno}: {out:?}");
        assert_eq!(out["probe"], probe_text, "{errno}");
        assert_eq!(out["state"], "unavailable", "{errno}");
        assert_eq!(out["code"], code, "{errno}");
        assert!(
            out["detail"].contains(detail_fragment),
            "{errno}: {}",
            out["detail"]
        );
        assert!(
            out["hardening"].starts_with("Unavailable("),
            "{errno}: {}",
            out["hardening"]
        );
        assert!(
            out["log_line"].contains(&format!("landlock:{code}")),
            "{errno}: {}",
            out["log_line"]
        );
        assert_eq!(out["degraded"], "true");
        assert_eq!(
            out["etc_passwd"], "ALLOWED",
            "{errno}: unconfined and reported as such"
        );
        assert_eq!(out["metric_unavailable"], "1");
        assert_eq!(out["refused_code"], code);
        assert_eq!(out["metric_refused"], "1");
    }
}

#[test]
fn landlock_that_probes_fine_but_cannot_restrict_is_caught_by_the_trial() {
    // REAL: the version probe works; `restrict_self` / `add_rule` fail in the child with the
    // errno the filter returns.
    if host_abi() == 0 {
        return;
    }
    for (set, errno) in [
        ("restrict_self", "EPERM"),
        ("add_rule", "EPERM"),
        ("restrict_self", "ENOSYS"),
        ("add_rule", "EOPNOTSUPP"),
    ] {
        let out = reported(&rerun(
            "child_entry",
            &[("LADDER_CASE", &format!("blocked:{set}:{errno}"))],
        ));
        eprintln!("REAL {set} -> {errno}: {out:?}");
        assert!(
            out["probe"].starts_with("Available"),
            "{set}: {}",
            out["probe"]
        );
        assert_eq!(out["state"], "unavailable", "{set} {errno}");
        assert_eq!(out["code"], "landlock_restrict_failed", "{set} {errno}");
        assert!(out["detail"].contains(errno), "{set}: {}", out["detail"]);
        assert_eq!(out["etc_passwd"], "ALLOWED", "{set} {errno}");
        assert_eq!(
            out["refused_code"], "landlock_restrict_failed",
            "{set} {errno}"
        );
    }
}

// ---- a process that is already restricted ------------------------------------------------------

fn child_nested(layers: usize) {
    use landlock::{AccessFs, Ruleset, RulesetAttr};
    for i in 0..layers {
        // A harmless layer: it handles one right nobody here uses.
        Ruleset::default()
            .handle_access(AccessFs::MakeBlock)
            .unwrap()
            .create()
            .unwrap()
            .restrict_self()
            .unwrap_or_else(|e| panic!("layer {i}: {e}"));
    }
    emit("probe", format!("{:?}", SystemProbe::default().landlock()));
    let r = rig();
    let c = r
        .mgr
        .create(
            &tenant(),
            &spec(only_landlock(LandlockMode::BestEffort)),
            Some(&sh(PROBE)),
        )
        .unwrap();
    let st = c.status();
    emit("state", st.enforcement.landlock.state.as_str());
    emit("code", first_gap_code(&st.enforcement.landlock));
    emit(
        "detail",
        st.enforcement
            .landlock
            .gaps
            .first()
            .map_or(String::new(), |g| g.detail.clone()),
    );
    emit("etc_passwd", &results(&session_dir(&r))["etc_passwd"]);
    clean_probe_files();
    let before = footprint(&r);
    let e = r
        .mgr
        .create(
            &tenant(),
            &spec(only_landlock(LandlockMode::Required)),
            None,
        )
        .err()
        .unwrap();
    let ManagerError::HardeningRefused(refusal) = e else {
        panic!("{e}")
    };
    emit("refused_code", refusal.gaps[0].code.as_str());
    assert_eq!(footprint(&r), before);
}

#[test]
fn a_gateway_already_at_the_sixteen_domain_limit_gets_a_real_e2big_and_the_right_answer() {
    // REAL: sixteen stacked domains exist in the child; the seventeenth restrict_self returns E2BIG.
    if host_abi() == 0 {
        return;
    }
    let out = reported(&rerun("child_entry", &[("LADDER_CASE", "nested16")]));
    eprintln!("REAL nested16: {out:?}");
    assert!(
        out["probe"].starts_with("Available"),
        "the version probe cannot see this: {}",
        out["probe"]
    );
    assert_eq!(out["state"], "unavailable");
    assert_eq!(out["code"], "landlock_restrict_failed");
    assert!(out["detail"].contains("E2BIG"), "{}", out["detail"]);
    assert_eq!(
        out["etc_passwd"], "ALLOWED",
        "unconfined by Landlock, and said so"
    );
    assert_eq!(out["refused_code"], "landlock_restrict_failed");
}

fn child_confined_parent() {
    use landlock::{
        path_beneath_rules, Access, AccessFs, Ruleset, RulesetAttr, RulesetCreatedAttr, ABI,
    };
    // The outer domain (this "gateway" confined by its operator): read/exec the system, read the
    // loader/font/X files, read-write /tmp and /dev/null - and NOT /etc/localtime, which the
    // Computer's own policy would allow its workload to read.
    let abi = ABI::V6;
    let rw = AccessFs::from_all(abi);
    let rx = AccessFs::from_read(abi);
    let ro = AccessFs::ReadFile | AccessFs::ReadDir;
    Ruleset::default()
        .handle_access(AccessFs::from_all(abi))
        .unwrap()
        .create()
        .unwrap()
        .add_rules(path_beneath_rules(
            ["/usr", "/bin", "/sbin", "/lib", "/lib64"],
            rx,
        ))
        .unwrap()
        .add_rules(path_beneath_rules(
            [
                "/etc/ld.so.cache",
                "/etc/ld.so.conf",
                "/etc/fonts",
                "/etc/X11",
                "/etc/locale.alias",
            ],
            ro,
        ))
        .unwrap()
        .add_rules(path_beneath_rules(
            ["/tmp", "/var/tmp", "/var/lib/xkb", "/dev", "/proc"],
            rw,
        ))
        .unwrap()
        .restrict_self()
        .unwrap();
    let r = rig();
    let c = r
        .mgr
        .create(
            &tenant(),
            &spec(only_landlock(LandlockMode::Required)),
            Some(&sh(PROBE)),
        )
        .unwrap();
    let st = c.status();
    emit("state", st.enforcement.landlock.state.as_str());
    let res = results(&session_dir(&r));
    emit("etc_passwd", &res["etc_passwd"]);
    emit("etc_ldconf_d", &res["etc_ldconf_d"]);
    emit("home_write", &res["home_write"]);
    emit("exec_written", &res["exec_written"]);
}

#[test]
fn a_gateway_that_is_itself_confined_gets_the_intersection_of_both_domains() {
    // REAL: the child confines itself first; the Computer's domain stacks on top.
    if host_abi() < 6 {
        eprintln!("SKIPPED: needs ABI >= 6");
        return;
    }
    let out = reported(&rerun("child_entry", &[("LADDER_CASE", "confined_parent")]));
    eprintln!("REAL confined parent: {out:?}");
    assert_eq!(out["state"], "enforced");
    assert_eq!(out["etc_passwd"], "DENIED");
    assert_eq!(
        out["etc_ldconf_d"], "DENIED",
        "the Computer's policy allows it, the outer domain does not"
    );
    assert_eq!(out["home_write"], "ALLOWED");
    assert_eq!(out["exec_written"], "DENIED");
    // Control: unconfined parent, same policy: the workload may read /etc/localtime.
    let r = rig();
    let c = r
        .mgr
        .create(
            &tenant(),
            &spec(only_landlock(LandlockMode::Required)),
            Some(&sh(PROBE)),
        )
        .unwrap();
    let res = results(&session_dir(&r));
    if std::path::Path::new("/etc/ld.so.conf.d").exists() {
        assert_eq!(
            res["etc_ldconf_d"], "ALLOWED",
            "teeth: only the outer domain denies it"
        );
    }
    drop(c);
    clean_probe_files();
}

fn child_seccomp_denied() {
    // A parent that may not install seccomp filters (as under some container profiles).
    apply_filter(&[libc::SYS_seccomp], libc::EPERM);
    let r = rig();
    let mut h = only_landlock(LandlockMode::BestEffort);
    h.seccomp = SeccompPolicy {
        mode: EnforceMode::BestEffort,
        profile: SeccompProfile::Desktop,
    };
    let c = r.mgr.create(&tenant(), &spec(h.clone()), None).unwrap();
    let e = c.status().enforcement;
    emit("seccomp_state", e.seccomp.state.as_str());
    emit("seccomp_code", first_gap_code(&e.seccomp));
    emit("seccomp_detail", &e.seccomp.gaps[0].detail);
    emit("landlock_state", e.landlock.state.as_str());
    emit("degraded", e.degraded());
    let pid = c.status().pids[0];
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
    // Xvfb inherits the parent's filter (1) but gets none of ours.
    // The `Seccomp_filters` field is Linux 5.9+; on an older kernel (found on 5.4 in the kernel lab)
    // the count cannot be read and the check below is skipped for that reason.
    let filters = status
        .lines()
        .find(|l| l.starts_with("Seccomp_filters:"))
        .unwrap_or("Seccomp_filters: n/a")
        .to_string();
    emit("xvfb_filters", filters.split_whitespace().nth(1).unwrap());
    h.seccomp.mode = EnforceMode::Required;
    let before = footprint(&r);
    let e = r.mgr.create(&tenant(), &spec(h), None).err().unwrap();
    let ManagerError::HardeningRefused(refusal) = e else {
        panic!("{e}")
    };
    emit("refused_code", refusal.gaps[0].code.as_str());
    assert_eq!(
        refusal.gaps.len(),
        1,
        "landlock is fine here and is not listed"
    );
    assert_eq!(footprint(&r), before);
}

#[test]
fn a_gateway_that_may_not_install_seccomp_filters_is_reported_and_required_refuses() {
    // REAL: the child's seccomp(2) calls return EPERM, so the real trial install fails.
    let out = reported(&rerun("child_entry", &[("LADDER_CASE", "seccomp_denied")]));
    eprintln!("REAL seccomp denied: {out:?}");
    assert_eq!(out["seccomp_state"], "unavailable");
    assert_eq!(out["seccomp_code"], "seccomp_unavailable");
    assert!(
        out["seccomp_detail"].contains("seccomp"),
        "{}",
        out["seccomp_detail"]
    );
    // Landlock is whole only on an ABI-6+ kernel (the policy's ABI); below it, it is partial. Either
    // way a failing seccomp does not take it down.
    let want = if host_abi() >= 6 {
        "enforced"
    } else {
        "partial"
    };
    assert_eq!(
        out["landlock_state"], want,
        "one control failing does not take the others down"
    );
    assert_eq!(out["degraded"], "true");
    if out["xvfb_filters"] != "n/a" {
        assert_eq!(
            out["xvfb_filters"], "1",
            "only the inherited filter, none of ours"
        );
    }
    assert_eq!(out["refused_code"], "seccomp_unavailable");
}

// ---- the boot-time LSM list ---------------------------------------------------------------------

#[test]
#[ignore = "re-executed inside a private mount namespace with securityfs mounted"]
fn lsm_child() {
    let Ok(dir) = std::env::var("LSM_DIR") else {
        return;
    };
    let p = SystemProbe::default().with_lsm_file(format!("{dir}/lsm"));
    let lsm = p.lsm();
    emit("lsm", format!("{lsm:?}"));
    emit("has_landlock", format!("{:?}", lsm.has_landlock()));
    emit("syscall", format!("{:?}", p.landlock()));
}

#[test]
fn the_real_securityfs_list_agrees_with_the_landlock_syscall() {
    // REAL: this host has no securityfs at /sys/kernel/security, but root can mount one in a
    // private mount namespace. The list the kernel prints is parsed by the real probe.
    if !have("unshare") {
        eprintln!("SKIPPED: no unshare");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let exe = std::env::current_exe().unwrap();
    let out = std::process::Command::new("unshare")
        .args(["--mount", "--propagation", "private", "sh", "-c"])
        .arg(format!(
            "mount -t securityfs securityfs \"$LSM_DIR\" && exec \"{}\" --exact lsm_child --ignored --nocapture",
            exe.display()
        ))
        .env("LSM_DIR", dir.path())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        eprintln!(
            "SKIPPED: cannot mount securityfs here: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        return;
    }
    let r = reported(&stdout);
    eprintln!("REAL securityfs: {r:?}");
    assert!(r["lsm"].starts_with("Listed("), "{}", r["lsm"]);
    let landlock_in_list = r["has_landlock"] == "Some(true)";
    let syscall_ok = r["syscall"].starts_with("Available");
    assert_eq!(
        landlock_in_list, syscall_ok,
        "the LSM list and the syscall must agree on a healthy kernel: {r:?}"
    );
}
