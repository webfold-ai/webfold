#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Root-cause harness for Qt 5 on Wayland not registering on the accessibility bus.
//!
//! One test, configured by environment variables (it is ignored by default):
//!
//!   RCA_N        starts to measure (default 20)
//!   RCA_LOAD     1 to keep every CPU busy while measuring
//!   RCA_EXPORT   shell `export`s put before the application, `@BUS@` is replaced by this Computer's
//!                accessibility bus address, e.g. `AT_SPI_BUS_ADDRESS=@BUS@`
//!   RCA_TRACE    1 to run the application under strace (`$HOME/st.txt` in the Computer) and to attach
//!                strace to the Computer's own bus daemons for the whole start
//!   RCA_OUT      directory for the per-start results and traces
//!   RCA_TIMEOUT  seconds a start may take to register (default 15)
//!
//! Each start is a fresh Computer on Sway, the same Qt 5 fixture the toolkit scenario uses, and it
//! counts as registered only when a real registry query lists the application `tkapp`.
//!
//!     flock /home/user/target-computers.lock env RCA_N=20 cargo test -p computer-a11y \
//!         --test qt5_rca -- --ignored --nocapture

mod common;
use common::toolkit::Toolkit;
use common::*;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn env_or(name: &str, dflt: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| dflt.to_string())
}

struct Load(Vec<Child>);

impl Load {
    fn start() -> Load {
        let n = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2);
        Load(
            (0..n)
                .filter_map(|_| {
                    Command::new("/bin/sh")
                        .args(["-c", "while :; do :; done"])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                        .ok()
                })
                .collect(),
        )
    }
}

impl Drop for Load {
    fn drop(&mut self) {
        for k in &mut self.0 {
            let _ = k.kill();
            let _ = k.wait();
        }
    }
}

/// The processes of one Computer's accessibility bus: everything whose environment names this
/// Computer's runtime directory (the launcher, the accessibility daemon, the registry, the session
/// bus). Matched by the Computer's own id, so nothing else on the host is selected.
fn bus_pids(run_dir_marker: &str) -> Vec<u32> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir("/proc") else {
        return out;
    };
    for e in rd.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        let Ok(env) = std::fs::read(format!("/proc/{pid}/environ")) else {
            continue;
        };
        if env.split(|b| *b == 0).any(|kv| {
            kv.starts_with(b"XDG_RUNTIME_DIR=") && kv.ends_with(run_dir_marker.as_bytes())
        }) {
            out.push(pid);
        }
    }
    out
}

/// Starts `strace` attached to `pids`, writing to `out`. Returns the child.
fn attach(pids: &[u32], out: &Path) -> Option<Child> {
    if pids.is_empty() {
        return None;
    }
    let mut cmd = Command::new("strace");
    cmd.args([
        "-f",
        "-tt",
        "-s",
        "60",
        "-e",
        "trace=accept4,accept,connect,recvmsg,sendmsg,shutdown,close,read,write",
        "-o",
    ])
    .arg(out);
    for p in pids {
        cmd.arg("-p").arg(p.to_string());
    }
    cmd.stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()
}

fn qt5_program(
    stack: &Stack,
    c: &computer_session::Computer,
    exports: &str,
    trace: bool,
) -> computer_session::WorkloadSpec {
    let sd = stack.session_dir(c);
    let home = sd.join("home");
    let script = home.join("qt_fixture.py");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixture/qt_fixture.py"),
        &script,
    )
    .unwrap();
    let state = sd.join("tmp").join("tkapp.json");
    // The application is not traced from inside: the workload's seccomp profile forbids ptrace.
    // The harness attaches strace from outside instead (see `attach_app`).
    let _ = trace;
    let strace = "";
    let bus = c.a11y_address().unwrap();
    let exports = exports.replace("@BUS@", &bus);
    let name_arg = if env_or("RCA_NONAME", "0") == "1" {
        String::new()
    } else {
        " --name tkapp".to_string()
    };
    let extra = env_or("RCA_ARGS", "");
    let inner = format!(
        "exec 2>$HOME/err.txt; {exports} {strace}exec {PYTHON} {} --qt 5{name_arg} --state {} {extra}",
        script.display(),
        state.display()
    );
    let mut w = computer_session::WorkloadSpec::new("/bin/sh", &["-c", &inner]);
    w.env = vec![
        (
            "XDG_RUNTIME_DIR".into(),
            computer_session::wm::wayland_runtime_dir(&stack.root, c.id())
                .to_string_lossy()
                .into_owned(),
        ),
        (
            "WAYLAND_DISPLAY".into(),
            computer_session::wm::WAYLAND_SOCKET.into(),
        ),
        ("QT_QPA_PLATFORM".into(), "wayland".into()),
        ("QT_LOGGING_RULES".into(), "qt.accessibility*=true".into()),
    ];
    w
}

/// The pid of the application (the process whose environment has this Computer's Wayland runtime dir).
fn app_pid(marker: &str) -> Option<u32> {
    bus_pids(marker).into_iter().find(|pid| {
        std::fs::read(format!("/proc/{pid}/cmdline"))
            .map(|c| c.windows(12).any(|w| w == b"qt_fixture.p"))
            .unwrap_or(false)
    })
}

/// Waits for the application to exist, then attaches strace to it.
fn attach_app(marker: &str, out: &Path) -> Option<Child> {
    let end = Instant::now() + Duration::from_secs(10);
    let pid = loop {
        if let Some(p) = app_pid(marker) {
            break p;
        }
        if Instant::now() >= end {
            for p in bus_pids(marker) {
                let c = std::fs::read(format!("/proc/{p}/cmdline")).unwrap_or_default();
                eprintln!(
                    "RCA debug pid {p}: {}",
                    String::from_utf8_lossy(&c).replace('\0', " ")
                );
            }
            eprintln!("RCA debug: no application process for marker {marker}");
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    attach(&[pid], out)
}

fn wait_listed(addr: &str, within: Duration) -> Option<Duration> {
    wait_listed_as(addr, within, "tkapp")
}

/// Polls with a fresh bus connection until an application called `name` is listed.
fn wait_listed_as(addr: &str, within: Duration, name: &'static str) -> Option<Duration> {
    let addr = addr.to_string();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?;
        rt.block_on(async {
            let t = Instant::now();
            loop {
                if let Ok(p) =
                    atspi_perception::Perception::connect_address(&addr, Duration::from_secs(2))
                        .await
                {
                    if let Ok(apps) = p.applications().await {
                        if apps.iter().any(|a| a.name == name) {
                            return Some(t.elapsed());
                        }
                    }
                }
                if t.elapsed() >= within {
                    return None;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
    })
    .join()
    .ok()
    .flatten()
}

#[test]
#[ignore = "root-cause measurement; configured by RCA_* variables"]
fn qt5_rca_run() {
    if let Err(why) = Toolkit::Qt5.available() {
        eprintln!("SKIPPED: {why}");
        return;
    }
    if !Path::new("/usr/bin/sway").is_file() {
        eprintln!("SKIPPED: sway is not installed");
        return;
    }
    let n: usize = env_or("RCA_N", "20").parse().unwrap();
    let load = env_or("RCA_LOAD", "0") == "1";
    let trace = env_or("RCA_TRACE", "0") == "1";
    let exports = env_or("RCA_EXPORT", "");
    let timeout = Duration::from_secs(env_or("RCA_TIMEOUT", "15").parse().unwrap());
    let out = PathBuf::from(env_or("RCA_OUT", "/tmp/claude-0/rca/run"));
    std::fs::create_dir_all(&out).unwrap();
    let _load = load.then(Load::start);
    let mut ok = 0usize;
    let mut lines = Vec::new();
    for i in 1..=n {
        let stack = Stack::with_sway();
        let c = if env_or("RCA_NOUID", "0") == "1" {
            let mut sp = stack.spec(true);
            sp.hardening.private_uid = computer_session::PrivateUid::Off;
            stack.mgr.create(&tenant("acme"), &sp, None).unwrap()
        } else {
            stack.computer_for(Toolkit::Qt5, "acme")
        };
        let bus = c.a11y_address().unwrap();
        let marker = format!("{}/run", c.id().as_str());
        // The Computer's bus is up before the application starts, so the daemons can be traced from
        // the first connection on.
        let pids = bus_pids(&marker);
        let daemon_trace = out.join(format!("{i:02}-daemons.strace"));
        let mut daemons = if trace {
            attach(&pids, &daemon_trace)
        } else {
            None
        };
        let spec = qt5_program(&stack, &c, &exports, trace);
        let id = c.exec(&spec).unwrap();
        let app_marker = format!("{}/home/rt", c.id().as_str());
        let mut app_trace = if trace {
            attach_app(&app_marker, &out.join(format!("{i:02}-app.strace")))
        } else {
            None
        };
        let t0 = Instant::now();
        let got = wait_listed(&bus.clone(), timeout);
        let got = if got.is_none() && env_or("RCA_NONAME", "0") == "1" {
            // Without --name the application is called qtfixture (the fixture's default).
            wait_listed_as(&bus.clone(), timeout, "qtfixture")
        } else {
            got
        };
        if let Some(mut a) = app_trace.take() {
            let _ = a.kill();
            let _ = a.wait();
        }
        let outcome = match got {
            Some(d) => {
                ok += 1;
                format!("REGISTERED after {} ms", d.as_millis())
            }
            None => format!(
                "MISSED (not listed within {} s, {} ms)",
                timeout.as_secs(),
                t0.elapsed().as_millis()
            ),
        };
        // Copy what the Computer's own strace wrote (it lives in the Computer's home).
        // Logs the experiment's own commands wrote into the Computer's home.
        if let Ok(rd) = std::fs::read_dir(stack.session_dir(&c).join("home")) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if n.ends_with(".log") {
                    let _ = std::fs::copy(e.path(), out.join(format!("{i:02}-{n}")));
                }
            }
        }
        let err = stack.session_dir(&c).join("home").join("err.txt");
        let _ = std::fs::copy(&err, out.join(format!("{i:02}-app.err")));
        let _ = std::fs::write(
            out.join(format!("{i:02}-home.ls")),
            std::process::Command::new("ls")
                .arg("-la")
                .arg(stack.session_dir(&c).join("home"))
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default(),
        );
        let qtlog = stack.session_dir(&c).join("tmp").join("qt.err");
        let _ = qtlog;
        if let Some(mut d) = daemons.take() {
            let _ = d.kill();
            let _ = d.wait();
        }
        let line = format!("start {i:02} {outcome}");
        println!("RCA {line}");
        lines.push(line);
        c.kill_workload(id);
        c.close("rca");
    }
    let summary = format!(
        "exports=[{exports}] load={load} trace={trace} nouid={}: {ok}/{n} registered on the first start",
        env_or("RCA_NOUID", "0")
    );
    println!("RCA SUMMARY {summary}");
    std::fs::write(
        out.join("summary.txt"),
        lines.join("\n") + "\n" + &summary + "\n",
    )
    .unwrap();
}
