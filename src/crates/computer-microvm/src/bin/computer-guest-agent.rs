//! The in-guest agent binary.
//!
//! * `--init`: run as PID 1 of the micro-VM (mounts, reads the boot block, serves on vsock).
//! * `--exec-shim LIMITS -- PROGRAM ARGS`: apply limits and `no_new_privs`, then exec (internal).
//! * `--serve-vsock`: container mode for Kata (config from the environment).
//! * `--serve-unix SOCKET --config FILE [...]`: development and test mode over a unix socket.

use computer_microvm::guest::{self, Agent, AgentOptions, GuestConfig};
use computer_microvm::stream::UnixListenerAdapter;
use std::path::PathBuf;
use std::process::ExitCode;

fn usage() -> ExitCode {
    eprintln!(
        "usage: computer-guest-agent --init | --exec-shim CPU AS NOFILE NPROC FSIZE -- PROGRAM [ARGS...]\n       \
         computer-guest-agent --serve-unix SOCKET --config FILE --run-dir DIR --socket-dir DIR \\\n         \
         --home DIR --tmp DIR [--xvfb PATH] [--drop UID:GID] [--net-dir DIR] [--die-with-parent PID] [--no-reap]"
    );
    ExitCode::from(2)
}

fn dev_mode(args: &[String]) -> ExitCode {
    let mut it = args.iter();
    let mut sock = None;
    let mut config = None;
    let mut run_dir = None;
    let mut socket_dir = None;
    let mut home = None;
    let mut tmp = None;
    // The same override computer-display honours: a server outside /usr/bin (nix, a container, a
    // pinned toolchain) is named once, and every launcher agrees on it.
    let mut xvfb = std::env::var_os("WEBFOLD_XVFB")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("Xvfb"));
    let mut drop_to = None;
    let mut net_dir = PathBuf::from("/sys/class/net");
    let mut die_with_parent: Option<u32> = None;
    let mut parked = false;
    while let Some(a) = it.next() {
        let mut val = || it.next().cloned();
        match a.as_str() {
            "--serve-unix" => sock = val(),
            "--config" => config = val(),
            "--run-dir" => run_dir = val(),
            "--socket-dir" => socket_dir = val(),
            "--home" => home = val(),
            "--tmp" => tmp = val(),
            "--xvfb" => {
                if let Some(v) = val() {
                    xvfb = PathBuf::from(v);
                }
            }
            "--drop" => {
                drop_to = val().and_then(|v| {
                    let (u, g) = v.split_once(':')?;
                    Some((u.parse().ok()?, g.parse().ok()?))
                })
            }
            "--net-dir" => {
                if let Some(v) = val() {
                    net_dir = PathBuf::from(v);
                }
            }
            "--die-with-parent" => die_with_parent = val().and_then(|v| v.parse().ok()),
            "--no-reap" => {}
            // Stand-in for restored memory: the guest starts parked (fake VMM only).
            "--parked" => parked = true,
            _ => return usage(),
        }
    }
    let (Some(sock), Some(config), Some(run_dir), Some(socket_dir), Some(home), Some(tmp)) =
        (sock, config, run_dir, socket_dir, home, tmp)
    else {
        return usage();
    };
    let cfg = match GuestConfig::read(std::path::Path::new(&config)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("cannot find myself: {e}");
            return ExitCode::from(1);
        }
    };
    let opts = AgentOptions {
        run_dir: PathBuf::from(run_dir),
        socket_dir: PathBuf::from(socket_dir),
        xvfb,
        home: PathBuf::from(home),
        tmp: PathBuf::from(tmp),
        drop_to,
        require_host_cid: false,
        net_dir,
        shim_exe: exe,
        reap_orphans: false,
        can_power_off: true,
        max_conns: 32,
        display_range: 1000..=59000,
        start_parked: parked,
    };
    let listener = match UnixListenerAdapter::bind(std::path::Path::new(&sock)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("cannot listen on {sock}: {e}");
            return ExitCode::from(1);
        }
    };
    let agent = match Agent::start(cfg, opts) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    if let Some(parent) = die_with_parent {
        // Stands in for "the machine vanished": when the process that started this agent (the fake
        // VMM) is gone, stop the display and the workloads too, as powering off a VM would.
        let a = agent.clone();
        let _ = std::thread::Builder::new()
            .name("parent-watch".into())
            .spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_millis(50));
                let alive =
                    std::fs::read_to_string(format!("/proc/{parent}/stat")).is_ok_and(|s| {
                        s.rsplit_once(')')
                            .is_some_and(|(_, r)| !r.trim_start().starts_with('Z'))
                    });
                if !alive {
                    a.terminate();
                    std::process::exit(0);
                }
            });
    }
    // The harness waits for this line.
    {
        use std::io::Write;
        // A harness that is already gone must not make this panic and orphan the display.
        let _ = writeln!(std::io::stdout(), "READY");
        let _ = std::io::stdout().flush();
    }
    agent.serve(&listener);
    let _ = std::fs::remove_file(&sock);
    ExitCode::SUCCESS
}

/// Container mode (Kata): the agent is the container's process inside the Kata guest, unprivileged,
/// configured through `COMPUTER_GUEST_CONFIG`, listening on AF_VSOCK for the host only.
fn vsock_mode() -> ExitCode {
    let Ok(text) = std::env::var("COMPUTER_GUEST_CONFIG") else {
        eprintln!("COMPUTER_GUEST_CONFIG is not set");
        return ExitCode::from(2);
    };
    let cfg = match GuestConfig::from_block(text.as_bytes()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("cannot find myself: {e}");
            return ExitCode::from(1);
        }
    };
    let mut opts = AgentOptions::guest(&cfg);
    // Already unprivileged inside the container: nothing to drop, and the scratch areas are the
    // container's tmpfs mounts.
    opts.drop_to = None;
    opts.run_dir = PathBuf::from("/tmp/computer-run");
    opts.home = PathBuf::from("/scratch");
    opts.reap_orphans = false;
    opts.can_power_off = false;
    opts.shim_exe = exe;
    let listener = match computer_microvm::stream::VsockListener::bind(cfg.port) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("vsock listen on {}: {e}", cfg.port);
            return ExitCode::from(1);
        }
    };
    match Agent::start(cfg, opts) {
        Ok(agent) => {
            agent.serve(&listener);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--exec-shim") => {
            let msg = guest::exec::run_shim(&args[1..]);
            eprintln!("{msg}");
            ExitCode::from(127)
        }
        Some("--init") => guest::init::run(),
        None if std::process::id() == 1 => guest::init::run(),
        Some("--serve-unix") => dev_mode(&args),
        Some("--serve-vsock") => vsock_mode(),
        _ => usage(),
    }
}
