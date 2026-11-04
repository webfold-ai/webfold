//! Small, safe `/proc` and signal helpers.

use rustix::process::{kill_process, kill_process_group, Pid, Signal};
use std::fs;

/// Start time (clock ticks since boot) of a process, from `/proc/<pid>/stat`. Together with the
/// pid it identifies one process for its whole life, so a recycled pid is never mistaken for it.
pub(crate) fn start_time(pid: u32) -> Option<u64> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after_comm = stat.rsplit_once(')')?.1;
    after_comm.split_whitespace().nth(19)?.parse().ok()
}

/// True while `pid` exists and is not a zombie.
pub(crate) fn running(pid: u32) -> bool {
    let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    stat.rsplit_once(')')
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .is_some_and(|state| state != "Z" && state != "X")
}

fn pid_of(pid: u32) -> Option<Pid> {
    i32::try_from(pid).ok().and_then(Pid::from_raw)
}

/// SIGKILLs the process group led by `pid`.
pub(crate) fn kill_group(pid: u32) {
    if let Some(p) = pid_of(pid) {
        let _ = kill_process_group(p, Signal::KILL);
    }
}

/// SIGKILLs one process.
pub(crate) fn kill_one(pid: u32) {
    if let Some(p) = pid_of(pid) {
        let _ = kill_process(p, Signal::KILL);
    }
}

/// Every running process (other than this one) whose environment contains exactly `entry`
/// (`NAME=value`). Only processes this user may inspect are visible, which is exactly the set it
/// may signal. This is how bus helpers that left the process group (services the bus daemon
/// activated) are still found and removed.
pub(crate) fn with_env_entry(entry: &str) -> Vec<u32> {
    let me = std::process::id();
    let Ok(dir) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    let want = entry.as_bytes();
    let mut out = Vec::new();
    for e in dir.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        if pid == me {
            continue;
        }
        let Ok(env) = fs::read(e.path().join("environ")) else {
            continue;
        };
        if env.split(|b| *b == 0).any(|kv| kv == want) && running(pid) {
            out.push(pid);
        }
    }
    out
}
