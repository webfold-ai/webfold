//! PID 1 of a Computer container.
//!
//! `computer-init [--ctl DIR] -- PROGRAM ARGS...` runs PROGRAM (Xvfb), reaps every orphan that
//! gets reparented to it (a PID 1 that does not reap fills the pid limit with zombies), forwards
//! SIGTERM/SIGINT/SIGHUP to PROGRAM, and when PROGRAM ends records how in `DIR/exit`
//! (`exit N` or `signal N`) and exits the same way, which takes the whole container with it.
//!
//! PROGRAM's stderr is copied to ours but capped at 8 KiB, so a hostile or looping display server
//! cannot fill the host disk through the log file the runtime gave us as stderr.

#![allow(unsafe_code)] // signal handler + wait4: libc calls with no safe equivalent here.

use std::io::{Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicI32, Ordering};

static CHILD: AtomicI32 = AtomicI32::new(0);
const LOG_CAP: usize = 8 * 1024;

extern "C" fn forward(sig: libc::c_int) {
    let pid = CHILD.load(Ordering::SeqCst);
    if pid > 0 {
        // SAFETY: kill(2) is async-signal-safe and takes plain integers.
        unsafe {
            libc::kill(pid, libc::SIGTERM);
        }
    }
    let _ = sig;
}

fn install_handlers() {
    for sig in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        // SAFETY: a zeroed sigaction with a valid handler address and an empty mask is a valid
        // argument; the handler only calls async-signal-safe functions.
        unsafe {
            let mut sa: libc::sigaction = std::mem::zeroed();
            sa.sa_sigaction = forward as extern "C" fn(libc::c_int) as usize;
            libc::sigemptyset(&mut sa.sa_mask);
            libc::sigaction(sig, &sa, std::ptr::null_mut());
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1).peekable();
    let mut ctl: Option<String> = None;
    // `--stdio inherit`: PROGRAM's stdin, stdout and stderr are ours, untouched. The headless exec tier uses
    // this: its stdio are pipes the host reads, and the 8 KiB cap below (made for a display server's log)
    // would truncate real output. Without it (the Computer path) stdin and stdout are closed.
    let mut inherit = false;
    while let Some(a) = args.peek() {
        if a == "--ctl" {
            args.next();
            ctl = args.next();
        } else if a == "--stdio" {
            args.next();
            match args.next().as_deref() {
                Some("inherit") => inherit = true,
                _ => {
                    eprintln!("computer-init: --stdio takes `inherit`");
                    std::process::exit(64);
                }
            }
        } else {
            break;
        }
    }
    if args.next().as_deref() != Some("--") {
        eprintln!("usage: computer-init [--ctl DIR] [--stdio inherit] -- PROGRAM [ARGS...]");
        std::process::exit(64);
    }
    let Some(program) = args.next() else {
        eprintln!("computer-init: no program");
        std::process::exit(64);
    };
    install_handlers();
    let mut command = Command::new(&program);
    command.args(args);
    if inherit {
        command
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());
    } else {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
    }
    let mut child = match command.spawn() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("computer-init: cannot start {program}: {e}");
            report(ctl.as_deref(), "exit 127\n");
            std::process::exit(127);
        }
    };
    let pid = child.id() as i32;
    CHILD.store(pid, Ordering::SeqCst);
    if let Some(mut err) = child.stderr.take() {
        std::thread::spawn(move || {
            let mut sent = 0usize;
            let mut buf = [0u8; 1024];
            let mut stderr = std::io::stderr();
            loop {
                match err.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        // Keep draining so the child never blocks, but only the first 8 KiB is kept.
                        if sent < LOG_CAP {
                            let take = n.min(LOG_CAP - sent);
                            let _ = stderr.write_all(&buf[..take]);
                            sent += take;
                        }
                    }
                }
            }
        });
    }
    // Reap everything; the main child's status decides ours.
    let status = loop {
        let mut st: libc::c_int = 0;
        // SAFETY: wait4 with a valid status pointer and no rusage.
        let r = unsafe { libc::wait4(-1, &mut st, 0, std::ptr::null_mut()) };
        if r == pid {
            break std::process::ExitStatus::from_raw(st);
        }
        if r < 0 {
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() != Some(libc::EINTR) {
                report(ctl.as_deref(), "exit 126\n");
                std::process::exit(126);
            }
        }
    };
    match (status.code(), status.signal()) {
        (Some(c), _) => {
            report(ctl.as_deref(), &format!("exit {c}\n"));
            std::process::exit(c);
        }
        (None, Some(s)) => {
            report(ctl.as_deref(), &format!("signal {s}\n"));
            std::process::exit(128 + s);
        }
        _ => std::process::exit(1),
    }
}

fn report(ctl: Option<&str>, text: &str) {
    if let Some(dir) = ctl {
        let _ = std::fs::write(format!("{dir}/exit"), text);
    }
}
