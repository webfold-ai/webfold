//! Run an external CLI (maw, ssm) with wall time and the child's peak RSS (wait4 rusage), so a Node/Bun tool
//! and an in-process Rust backend are measured on the same terms.
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::Instant;

pub struct Run {
    pub status: i32,
    pub stdout: String,
    pub stderr: String,
    pub wall_ms: f64,
    pub max_rss_kb: u64,
}

pub fn run(cmd: &mut Command) -> Result<Run, String> {
    let t0 = Instant::now();
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn: {e}"))?;
    let pid = child.id() as libc::pid_t;
    let mut so = child.stdout.take().unwrap();
    let mut se = child.stderr.take().unwrap();
    let h1 = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = so.read_to_end(&mut b);
        b
    });
    let h2 = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = se.read_to_end(&mut b);
        b
    });
    let mut status: libc::c_int = 0;
    let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
    let r = unsafe { libc::wait4(pid, &mut status, 0, &mut ru) };
    let wall_ms = t0.elapsed().as_secs_f64() * 1000.0;
    if r < 0 {
        return Err("wait4 failed".into());
    }
    let code = if libc::WIFEXITED(status) { libc::WEXITSTATUS(status) } else { -1 };
    Ok(Run {
        status: code,
        stdout: String::from_utf8_lossy(&h1.join().unwrap_or_default()).into_owned(),
        stderr: String::from_utf8_lossy(&h2.join().unwrap_or_default()).into_owned(),
        wall_ms,
        max_rss_kb: ru.ru_maxrss as u64,
    })
}

/// Peak resident set of THIS process so far (VmHWM), in kB.
pub fn self_peak_rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find(|l| l.starts_with("VmHWM:")).map(|l| l.to_string()))
        .and_then(|l| l.split_whitespace().nth(1).and_then(|n| n.parse().ok()))
        .unwrap_or(0)
}
