#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The local Xvfb backend against a real Xvfb: lifecycle, process containment, hardening.

use computer_display::{FrameSource, Rect};
use computer_session::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Rig {
    mgr: ComputerManager,
    base: tempfile::TempDir,
}

fn rig_with(limits: ManagerLimits) -> Rig {
    let base = tempfile::tempdir().unwrap();
    let backend = LocalXvfbBackend::new(LocalConfig::new(base.path().join("sessions"))).unwrap();
    Rig {
        mgr: ComputerManager::new(Arc::new(backend), limits),
        base,
    }
}

fn rig() -> Rig {
    rig_with(ManagerLimits::default())
}

fn tenant() -> TenantId {
    TenantId::new("acme").unwrap()
}

fn spec(landlock: LandlockMode) -> ComputerSpec {
    ComputerSpec {
        width: 640,
        height: 480,
        hardening: Hardening {
            landlock,
            ..Hardening::default()
        },
        ..ComputerSpec::default()
    }
}

fn sh(script: &str) -> WorkloadSpec {
    WorkloadSpec::new("/bin/sh", &["-c", script])
}

fn session_dir(r: &Rig) -> PathBuf {
    let mut dirs: Vec<_> = std::fs::read_dir(r.base.path().join("sessions"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(dirs.len(), 1, "{dirs:?}");
    dirs.remove(0)
}

fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(15);
    while Instant::now() < end {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("timed out waiting for {what}");
}

/// Waits for the workload to write `done` as the last line of home/out.txt and returns key=value.
fn results(dir: &Path) -> HashMap<String, String> {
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

fn gone(pid: u32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Err(_) => true,
        Ok(s) => s
            .rsplit_once(')')
            .is_some_and(|(_, r)| r.trim_start().starts_with('Z')),
    }
}

#[test]
fn create_exposes_frames_and_close_leaves_nothing_behind() {
    let r = rig();
    let c = r
        .mgr
        .create(&tenant(), &spec(LandlockMode::Off), Some(&sh("sleep 300")))
        .unwrap();
    let st = c.status();
    assert_eq!(st.size, (640, 480));
    assert_eq!(st.workloads.len(), 1);
    assert!(st.workloads[0].running);
    let dir = session_dir(&r);
    use std::os::unix::fs::PermissionsExt;
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(&dir.join("Xauthority")), 0o600);
    assert_eq!(mode(&dir.join("home")), 0o700);
    assert_eq!(mode(&dir.join("tmp")), 0o700);
    let mut frames = c.frame_source().unwrap();
    assert_eq!(frames.size().unwrap(), (640, 480));
    assert_eq!(
        frames.grab(Rect::full(640, 480)).unwrap().len(),
        640 * 480 * 4
    );

    let pids = st.pids.clone();
    assert_eq!(pids.len(), 2, "Xvfb and the workload");
    let cmdline = std::fs::read(format!("/proc/{}/cmdline", st.pids[0])).unwrap();
    let args: Vec<String> = cmdline
        .split(|b| *b == 0)
        .map(|a| String::from_utf8_lossy(a).into_owned())
        .collect();
    let socket =
        PathBuf::from("/tmp/.X11-unix").join(format!("X{}", args[1].trim_start_matches(':')));
    assert!(socket.exists());
    r.mgr.destroy(&tenant(), c.id(), "test").unwrap();
    wait_for("processes to exit", || pids.iter().all(|p| gone(*p)));
    assert!(!dir.exists(), "the session directory must be removed");
    assert!(!socket.exists(), "the X socket must be removed");
    assert!(!PathBuf::from(format!("/tmp/.X{}-lock", args[1].trim_start_matches(':'))).exists());
}

#[test]
fn dropping_everything_kills_the_process_groups() {
    let r = rig();
    let c = r
        .mgr
        .create(
            &tenant(),
            &spec(LandlockMode::Off),
            Some(&sh(
                "sleep 300 & echo $! > $HOME/bg.pid; echo done > $HOME/out.txt; wait",
            )),
        )
        .unwrap();
    let dir = session_dir(&r);
    wait_for("the background sleep", || dir.join("home/out.txt").exists());
    let bg: u32 = std::fs::read_to_string(dir.join("home/bg.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let mut pids = c.status().pids;
    pids.push(bg);
    assert!(pids.iter().all(|p| !gone(*p)));
    drop(c);
    drop(r.mgr); // the gateway going away
    wait_for(
        "every process (including the background child) to die",
        || pids.iter().all(|p| gone(*p)),
    );
}

#[test]
fn stale_sessions_from_a_crashed_gateway_are_reaped() {
    let base = tempfile::tempdir().unwrap();
    let backend = LocalXvfbBackend::new(LocalConfig::new(base.path().join("sessions"))).unwrap();
    let mut inst = backend
        .create(&ComputerId::random().unwrap(), &spec(LandlockMode::Off))
        .unwrap();
    let id = inst.exec(&sh("sleep 300")).unwrap();
    let pids = inst.process_ids();
    assert!(inst.workloads().iter().any(|w| w.id == id && w.running));
    // Simulate the gateway dying without cleanup: the Drop never runs.
    std::mem::forget(inst);
    assert!(pids.iter().all(|p| !gone(*p)));
    assert_eq!(backend.reap_stale(), 1);
    wait_for("the orphans to die", || pids.iter().all(|p| gone(*p)));
    assert_eq!(
        std::fs::read_dir(base.path().join("sessions"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn a_recycled_pid_is_never_signalled() {
    let base = tempfile::tempdir().unwrap();
    let backend = LocalXvfbBackend::new(LocalConfig::new(base.path().join("sessions"))).unwrap();
    let victim = std::process::Command::new("sleep")
        .arg("300")
        .spawn()
        .unwrap();
    // A stale record that names a live pid but with the wrong start time.
    let dir = base.path().join("sessions/stale");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("pids"),
        format!("owner 999999 1\nworkload {} 1\n", victim.id()),
    )
    .unwrap();
    assert_eq!(backend.reap_stale(), 1);
    let mut victim = victim;
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        victim.try_wait().unwrap().is_none(),
        "an unrelated process with a recycled pid must survive"
    );
    victim.kill().unwrap();
    victim.wait().unwrap();
}

#[test]
fn the_workload_gets_a_scrubbed_environment_limits_and_its_own_process_group() {
    let r = rig();
    let mut w = sh(r#"
        read -r line < /proc/self/stat; set -- $line
        {
          echo nnp=$(grep NoNewPrivs /proc/self/status | cut -f2)
          echo nofile=$(ulimit -n)
          echo as_kb=$(ulimit -v)
          echo cpu=$(ulimit -t)
          echo fsize_blocks=$(ulimit -f)
          echo core=$(ulimit -c)
          sed 's/^/LIMIT:/' /proc/self/limits
          echo pgid_is_pid=$([ "$1" = "$5" ] && echo yes || echo no)
          echo fds=$(ls /proc/self/fd | tr '\n' ',')
          env | sed 's/^/ENV:/'
          echo done
        } > $HOME/out.txt"#);
    w.limits = Limits {
        cpu_seconds: 120,
        address_space_bytes: 2 << 30,
        open_files: 100,
        processes: 200,
        file_size_bytes: 10 << 20,
    };
    w.env = vec![("MY_SETTING".into(), "on".into())];
    // A descriptor the parent holds without close-on-exec must not reach the workload.
    // (Several, until one is well clear of the low numbers the workload itself uses.)
    let mut leaked = Vec::new();
    loop {
        let fd = rustix::io::dup(rustix::stdio::stdin()).unwrap();
        let n = std::os::fd::AsRawFd::as_raw_fd(&fd);
        leaked.push(fd);
        if n >= 10 {
            break;
        }
    }
    let leaked_fds: Vec<String> = leaked
        .iter()
        .map(|f| std::os::fd::AsRawFd::as_raw_fd(f).to_string())
        .filter(|n| n.parse::<u32>().unwrap() > 3)
        .collect();
    let c = r
        .mgr
        .create(&tenant(), &spec(LandlockMode::Off), Some(&w))
        .unwrap();
    let dir = session_dir(&r);
    let res = results(&dir);
    assert_eq!(res["nnp"], "1", "no_new_privs");
    assert_eq!(res["nofile"], "100");
    assert_eq!(res["as_kb"], (2u64 << 20).to_string());
    assert_eq!(res["cpu"], "120");
    assert_eq!(res["core"], "0");
    let text0 = std::fs::read_to_string(dir.join("home/out.txt")).unwrap();
    let limit = |name: &str| -> (String, String) {
        let l = text0
            .lines()
            .find(|l| l.starts_with(&format!("LIMIT:{name}")))
            .unwrap();
        let f: Vec<&str> = l[format!("LIMIT:{name}").len()..]
            .split_whitespace()
            .collect();
        (f[0].to_string(), f[1].to_string())
    };
    assert_eq!(
        limit("Max processes"),
        ("200".into(), "200".into()),
        "RLIMIT_NPROC soft and hard"
    );
    assert_eq!(
        limit("Max file size"),
        ((10u64 << 20).to_string(), (10u64 << 20).to_string())
    );
    assert_eq!(limit("Max cpu time"), ("120".into(), "120".into()));
    assert_eq!(
        limit("Max address space"),
        ((2u64 << 30).to_string(), (2u64 << 30).to_string())
    );
    assert_eq!(limit("Max core file size"), ("0".into(), "0".into()));
    assert_eq!(res["pgid_is_pid"], "yes");
    let fds: Vec<&str> = res["fds"].split(',').filter(|s| !s.is_empty()).collect();
    assert!(
        leaked_fds.iter().all(|n| !fds.contains(&n.as_str())),
        "descriptors {leaked_fds:?} leaked into the workload: {fds:?}"
    );
    assert!(
        fds.iter().all(|f| f.parse::<u32>().unwrap() <= 3),
        "{fds:?}"
    );
    // The environment is exactly the allow-list plus the caller's entry.
    let text = std::fs::read_to_string(dir.join("home/out.txt")).unwrap();
    let env: HashMap<String, String> = text
        .lines()
        .filter_map(|l| l.strip_prefix("ENV:"))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let mut keys: Vec<&str> = env
        .keys()
        .map(String::as_str)
        .filter(|k| *k != "PWD" && *k != "_" && *k != "OLDPWD" && *k != "SHLVL")
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        vec![
            "DISPLAY",
            "HOME",
            "LANG",
            "MY_SETTING",
            "PATH",
            "TMPDIR",
            "XAUTHORITY",
            "XDG_RUNTIME_DIR"
        ]
    );
    assert!(
        !text.contains("CARGO"),
        "the parent's environment must not leak"
    );
    assert_eq!(
        env["XAUTHORITY"],
        dir.join("Xauthority").display().to_string()
    );
    drop(leaked);
    drop(c);
}

const PROBE: &str = r#"
    out=$HOME/out.txt
    t() { if "$@" >/dev/null 2>&1; then echo "$label=ALLOWED" >> $out; else echo "$label=DENIED" >> $out; fi; }
    label=etc_passwd t cat /etc/passwd
    label=root_home t ls /root
    label=proc t cat /proc/self/status
    label=tmp_write t sh -c 'echo x > /tmp/computer_probe_$$'
    label=home_write t sh -c 'echo x > $HOME/w'
    label=tmpdir_write t sh -c 'echo x > $TMPDIR/w'
    label=exec_written t sh -c 'cp /usr/bin/true $HOME/t && $HOME/t'
    label=urandom t head -c 4 /dev/urandom
    label=devnull t sh -c 'echo > /dev/null'
    label=xauth_read t cat $XAUTHORITY
    label=xauth_write t sh -c 'echo x >> $XAUTHORITY'
    label=session_dir t ls $HOME/..
    label=repo_source t cat /home/user/at-spi2-cua/Cargo.toml
    echo done >> $out
"#;

#[test]
fn landlock_confines_the_workload_to_its_session_and_read_only_system_paths() {
    let r = rig();
    let c = r
        .mgr
        .create(&tenant(), &spec(LandlockMode::BestEffort), Some(&sh(PROBE)))
        .unwrap();
    let report = c.status().hardening;
    let dir = session_dir(&r);
    let res = results(&dir);
    match report.landlock {
        LandlockStatus::Enforced { abi, fully } => {
            assert!(abi >= 1, "abi {abi}");
            assert!(
                fully || abi < 6,
                "a partial downgrade is only acceptable on an older ABI"
            );
            let expect = [
                ("etc_passwd", "DENIED"),
                ("root_home", "DENIED"),
                ("proc", "DENIED"),
                ("tmp_write", "DENIED"),
                ("home_write", "ALLOWED"),
                ("tmpdir_write", "ALLOWED"),
                ("exec_written", "DENIED"),
                ("urandom", "ALLOWED"),
                ("devnull", "ALLOWED"),
                ("xauth_read", "ALLOWED"),
                ("xauth_write", "DENIED"),
                ("session_dir", "DENIED"),
                ("repo_source", "DENIED"),
            ];
            for (k, v) in expect {
                assert_eq!(res[k], v, "{k}: {res:?}");
            }
        }
        LandlockStatus::Unavailable(why) => {
            // Reported honestly, and nothing pretends to be confined: the probe sees everything.
            eprintln!("Landlock unavailable on this kernel ({why}); confinement is not in force");
            assert_eq!(res["etc_passwd"], "ALLOWED");
        }
        LandlockStatus::Off => panic!("BestEffort must not report Off"),
    }
}

#[test]
fn without_landlock_the_same_probe_sees_the_host_so_the_test_has_teeth() {
    let r = rig();
    let c = r
        .mgr
        .create(&tenant(), &spec(LandlockMode::Off), Some(&sh(PROBE)))
        .unwrap();
    assert_eq!(c.status().hardening.landlock, LandlockStatus::Off);
    let res = results(&session_dir(&r));
    for k in [
        "etc_passwd",
        "proc",
        "tmp_write",
        "exec_written",
        "session_dir",
    ] {
        assert_eq!(res[k], "ALLOWED", "{k}: {res:?}");
    }
    let _ = std::fs::remove_file("/tmp/computer_probe_1");
}

#[test]
fn required_landlock_starts_when_the_kernel_supports_it_and_fails_closed_otherwise() {
    let r = rig();
    let r1 = r.mgr.create(
        &tenant(),
        &spec(LandlockMode::Required),
        Some(&sh("echo done > $HOME/out.txt")),
    );
    match r1 {
        Ok(c) => {
            assert!(matches!(
                c.status().hardening.landlock,
                LandlockStatus::Enforced { .. }
            ));
            let res = results(&session_dir(&r));
            assert!(res.is_empty() || res.contains_key("done") || res.is_empty());
        }
        Err(e) => {
            // No Landlock: refusing to start is the contract.
            assert!(
                e.to_string().contains("Landlock") || e.to_string().contains("hardening"),
                "{e}"
            );
        }
    }
}

#[test]
fn cpu_limit_is_enforced_by_the_kernel() {
    let r = rig();
    let mut w = sh("while :; do :; done");
    w.limits.cpu_seconds = 1;
    let c = r
        .mgr
        .create(&tenant(), &spec(LandlockMode::Off), Some(&w))
        .unwrap();
    wait_for("the busy loop to be killed", || {
        c.status().workloads.iter().all(|w| !w.running)
    });
    let code = c.status().workloads[0].exit_code.unwrap();
    assert!(
        code == 128 + 24 || code == 128 + 9,
        "killed by SIGXCPU or SIGKILL, got {code}"
    );
}

#[test]
fn a_workload_that_cannot_be_hardened_is_not_started() {
    let r = rig();
    let c = r
        .mgr
        .create(&tenant(), &spec(LandlockMode::Off), None)
        .unwrap();
    // A missing program is a spawn error, not a silent success.
    let e = c
        .exec(&WorkloadSpec::new("/no/such/program", &[]))
        .unwrap_err();
    assert!(e.to_string().contains("cannot start"), "{e}");
    // Dangerous environment is refused before spawning.
    let mut w = sh("true");
    w.env = vec![("LD_PRELOAD".into(), "/tmp/x.so".into())];
    assert!(c.exec(&w).is_err());
    let mut many = sh("sleep 60");
    many.limits.processes = 1000;
    for _ in 0..MAX_WORKLOADS {
        c.exec(&many).unwrap();
    }
    assert!(c.exec(&many).is_err(), "the workload count is bounded");
}

#[test]
fn a_base_directory_open_to_others_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let base = tempfile::tempdir().unwrap();
    let p = base.path().join("s");
    std::fs::create_dir(&p).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(LocalXvfbBackend::new(LocalConfig::new(p)).is_err());
}

#[test]
fn a_dead_xvfb_closes_the_computer_on_the_next_tick() {
    let r = rig();
    let c = r
        .mgr
        .create(&tenant(), &spec(LandlockMode::Off), None)
        .unwrap();
    let xvfb = c.status().pids[0];
    let _ = std::process::Command::new("kill")
        .args(["-9", &xvfb.to_string()])
        .status();
    wait_for("the tick to notice", || c.tick());
    assert_eq!(c.status().closed.as_deref(), Some("desktop_died"));
}

#[test]
fn dropping_an_instance_without_destroy_still_kills_it() {
    let base = tempfile::tempdir().unwrap();
    let backend = LocalXvfbBackend::new(LocalConfig::new(base.path().join("sessions"))).unwrap();
    let mut inst = backend
        .create(&ComputerId::random().unwrap(), &spec(LandlockMode::Off))
        .unwrap();
    inst.exec(&sh("sleep 300")).unwrap();
    let pids = inst.process_ids();
    assert_eq!(pids.len(), 2);
    drop(inst);
    wait_for("the processes to die", || pids.iter().all(|p| gone(*p)));
    assert_eq!(
        std::fs::read_dir(base.path().join("sessions"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn a_really_stopped_xvfb_cannot_wedge_the_gateway() {
    // A workload sharing the uid can SIGSTOP Xvfb. Input then piles up in the socket until the
    // injector blocks inside a write while holding the Computer's lock. The tick must notice,
    // kill the display, and let everything go.
    let r = rig();
    let c = r
        .mgr
        .create(&tenant(), &spec(LandlockMode::Off), None)
        .unwrap();
    let t = c
        .mint_token(Scope::Control, Duration::from_secs(600))
        .unwrap();
    let ctl = c.authenticate(&t.token, &[Scope::Control]).unwrap();
    c.takeover(&ctl, "").unwrap();
    let xvfb = c.status().pids[0];
    assert!(std::process::Command::new("kill")
        .args(["-STOP", &xvfb.to_string()])
        .status()
        .unwrap()
        .success());
    let flooder = std::thread::spawn({
        let c = c.clone();
        let ctl = ctl.clone();
        move || {
            for i in 0..2_000_000u32 {
                // Large pointer moves and key pairs: each is a 36-byte XTEST request.
                let res = c.human_input(&ctl, |s| s.pointer(0, (i % 600) as u16, (i % 400) as u16));
                if res.is_err() {
                    break;
                }
            }
        }
    });
    let t0 = Instant::now();
    wait_for("the wedge to be detected and the Computer closed", || {
        c.tick()
    });
    assert_eq!(c.status().closed.as_deref(), Some("wedged_display"));
    flooder.join().unwrap();
    eprintln!(
        "MEASURE wedged display detected and recovered in {:?}",
        t0.elapsed()
    );
    assert!(t0.elapsed() < Duration::from_secs(12));
    wait_for("Xvfb to be gone", || gone(xvfb));
}
