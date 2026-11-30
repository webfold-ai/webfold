#![allow(dead_code)]
//! Helpers shared by the hardening tests (real Xvfb, real kernel).

use computer_session::*;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct Rig {
    pub mgr: ComputerManager,
    pub backend: Arc<LocalXvfbBackend>,
    pub base: tempfile::TempDir,
}

pub fn rig_with(configure: impl FnOnce(&mut LocalConfig)) -> Rig {
    let base = tempfile::tempdir().unwrap();
    let mut cfg = LocalConfig::new(base.path().join("sessions"));
    configure(&mut cfg);
    let backend = Arc::new(LocalXvfbBackend::new(cfg).unwrap());
    Rig {
        mgr: ComputerManager::new(backend.clone(), ManagerLimits::default()),
        backend,
        base,
    }
}

pub fn rig() -> Rig {
    rig_with(|_| {})
}

pub fn rig_probe(probe: FixedProbe) -> Rig {
    rig_with(|c| c.probe = Arc::new(probe))
}

pub fn tenant() -> TenantId {
    TenantId::new("acme").unwrap()
}

/// Only Landlock on (the other controls off), so a test isolates one control. The private uid is
/// off too: these tests ask what Landlock refuses, and a different uid would refuse by DAC first.
pub fn only_landlock(mode: LandlockMode) -> Hardening {
    Hardening {
        landlock: mode,
        private_uid: computer_session::PrivateUid::Off,
        seccomp: SeccompPolicy {
            mode: EnforceMode::Off,
            ..SeccompPolicy::default()
        },
        cgroup: CgroupPolicy {
            mode: EnforceMode::Off,
            ..CgroupPolicy::default()
        },
        ..Hardening::default()
    }
}

/// Everything off: the control group for a test.
pub fn nothing() -> Hardening {
    Hardening {
        landlock: LandlockMode::Off,
        ..only_landlock(LandlockMode::Off)
    }
}

pub fn spec(h: Hardening) -> ComputerSpec {
    ComputerSpec {
        width: 640,
        height: 480,
        hardening: h,
        ..ComputerSpec::default()
    }
}

pub fn sh(script: &str) -> WorkloadSpec {
    let mut w = WorkloadSpec::new("/bin/sh", &["-c", script]);
    // The probe reads one file from the checkout to show whether a session can reach the host tree.
    // That must not be a path from whoever wrote the test: the runner's checkout lives wherever the
    // runner put it, so the path travels in the workload's environment.
    w.env = vec![(
        "REPO_SOURCE".to_string(),
        concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml").to_string(),
    )];
    w
}

pub fn session_dir(r: &Rig) -> PathBuf {
    let mut dirs: Vec<_> = std::fs::read_dir(r.base.path().join("sessions"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    dirs.sort();
    assert_eq!(dirs.len(), 1, "{dirs:?}");
    dirs.remove(0)
}

pub fn session_dirs(r: &Rig) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(r.base.path().join("sessions"))
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// Multiplier for every wait in these tests: `COMPUTERS_TEST_TIME_FACTOR=5` on a machine that is
/// five times slower than the one the limits were chosen on (the kernel lab runs them under software
/// emulation). Default 1.
pub fn time_factor() -> f64 {
    std::env::var("COMPUTERS_TEST_TIME_FACTOR")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|f| f.is_finite() && *f >= 1.0)
        .unwrap_or(1.0)
}

pub fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs_f64(20.0 * time_factor());
    while Instant::now() < end {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("timed out waiting for {what}");
}

/// Waits for the workload to write `done` as the last line of home/out.txt; returns key=value.
pub fn results(dir: &Path) -> HashMap<String, String> {
    let out = dir.join("home/out.txt");
    wait_for("the workload to finish", || {
        std::fs::read_to_string(&out).is_ok_and(|s| s.lines().any(|l| l == "done"))
    });
    std::fs::read_to_string(&out)
        .unwrap()
        .lines()
        .filter_map(|l| {
            l.split_once('=')
                .map(|(k, v)| (k.to_string(), v.to_string()))
        })
        .collect()
}

pub fn gone(pid: u32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Err(_) => true,
        Ok(s) => s
            .rsplit_once(')')
            .is_some_and(|(_, r)| r.trim_start().starts_with('Z')),
    }
}

/// Live (non-zombie) processes that are direct children of this process.
pub fn live_children() -> BTreeSet<u32> {
    let me = std::process::id();
    let mut out = BTreeSet::new();
    for e in std::fs::read_dir("/proc").unwrap().flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            continue;
        };
        let Some((_, rest)) = stat.rsplit_once(')') else {
            continue;
        };
        let mut f = rest.split_whitespace();
        let (state, ppid) = (f.next(), f.next().and_then(|p| p.parse::<u32>().ok()));
        if ppid == Some(me) && state != Some("Z") {
            out.insert(pid);
        }
    }
    out
}

pub fn x11_sockets() -> BTreeSet<String> {
    std::fs::read_dir("/tmp/.X11-unix")
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// Live processes whose command line mentions `needle` (a rig's base directory is in the
/// command line of its Xvfb), so leak checks are exact even while other tests run.
pub fn processes_mentioning(needle: &str) -> BTreeSet<u32> {
    let mut out = BTreeSet::new();
    for e in std::fs::read_dir("/proc").unwrap().flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        if pid == std::process::id() {
            continue;
        }
        let Ok(cmd) = std::fs::read(format!("/proc/{pid}/cmdline")) else {
            continue;
        };
        if String::from_utf8_lossy(&cmd).contains(needle) && !gone(pid) {
            out.insert(pid);
        }
    }
    out
}

/// What a refused Computer must not have left behind: no session directory, and no process that
/// belongs to this rig.
#[derive(Debug, PartialEq, Eq)]
pub struct Footprint {
    pub sessions: Vec<String>,
    pub procs: BTreeSet<u32>,
}

pub fn footprint(r: &Rig) -> Footprint {
    Footprint {
        sessions: session_dirs(r),
        procs: processes_mentioning(&r.base.path().display().to_string()),
    }
}

pub fn have(program: &str) -> bool {
    Command::new(program)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
}

pub fn have_python3() -> bool {
    Command::new("python3")
        .args(["-c", "pass"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Runs this test binary again with `--exact <test> --ignored`, with `env` set, and returns its
/// stdout. The child's assertions are the test: a non-zero exit fails the caller with stderr.
pub fn rerun(test: &str, env: &[(&str, &str)]) -> String {
    let exe = std::env::current_exe().unwrap();
    let out = Command::new(exe)
        .args([
            "--exact",
            test,
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .envs(env.iter().copied())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "child `{test}` {env:?} failed ({}):\n--- stdout\n{stdout}\n--- stderr\n{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    stdout
}

/// The `R:key=value` lines a child printed.
pub fn reported(stdout: &str) -> HashMap<String, String> {
    stdout
        .lines()
        .filter_map(|l| l.strip_prefix("R:"))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

pub fn emit(k: &str, v: impl std::fmt::Display) {
    // The leading newline keeps the line clear of the harness's "test name ... " prefix.
    println!("\nR:{k}={v}");
}

/// The probe every Landlock test runs as the workload: what can it see and do.
pub const PROBE: &str = r#"
    out=$HOME/out.txt
    t() { if "$@" >/dev/null 2>&1; then echo "$label=ALLOWED" >> $out; else echo "$label=DENIED" >> $out; fi; }
    label=etc_passwd t cat /etc/passwd
    label=etc_localtime t cat /etc/localtime
    label=etc_ldconf_d t ls /etc/ld.so.conf.d
    label=root_home t ls /root
    label=proc t cat /proc/self/status
    label=tmp_write t sh -c 'echo x > /tmp/computer_probe_$$'
    label=home_write t sh -c 'echo x > $HOME/w'
    label=tmpdir_write t sh -c 'echo x > $TMPDIR/w'
    label=exec_written t sh -c 'cp /usr/bin/true $HOME/t && $HOME/t'
    label=xauth_write t sh -c 'echo x >> $XAUTHORITY'
    label=session_dir t ls $HOME/..
    label=repo_source t cat "$REPO_SOURCE"
    echo done >> $out
"#;

/// Removes what an unconfined PROBE leaves in /tmp.
pub fn clean_probe_files() {
    if let Ok(rd) = std::fs::read_dir("/tmp") {
        for e in rd.flatten() {
            if e.file_name()
                .to_string_lossy()
                .starts_with("computer_probe_")
            {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}
