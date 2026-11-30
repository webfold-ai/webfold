//! The fake VMM's "guest": the real guest agent as a child process on a unix socket, behind a vsock
//! multiplexer that speaks Firecracker's host-initiated protocol (`CONNECT <port>\n` → `OK <n>\n`).
//!
//! What this stands in for: everything below the agent (the kernel, the virtio devices, `init`). What
//! it does not stand in for is any of that; see `docs/desktop/computers/microvm.md`.

use crate::guest::GuestConfig;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Where the fake gets its pieces.
#[derive(Clone, Debug)]
pub struct FakeGuestOptions {
    /// The `computer-guest-agent` binary (started through `setsid`).
    pub agent: PathBuf,
    /// Working directory for the guest's files (run dir, home, tmp, agent socket).
    pub workdir: PathBuf,
    /// Run the agent's display and workloads as this user (needs root).
    pub drop_to: Option<(u32, u32)>,
    /// What the guest agent treats as `/sys/class/net`: a directory listing the guest's network
    /// devices. The default is an empty directory made under `workdir` (a guest with no NIC); a test
    /// can point it at a directory holding an `eth0` entry to check the agent refuses to start.
    pub net_dir: PathBuf,
    /// A directory whose files switch faults on at run time: `stall` (the vsock proxy stops
    /// forwarding: a hung guest), `die` (the fake VMM exits at once: a crashed VMM).
    pub fault_dir: Option<PathBuf>,
}

/// A booted fake guest.
pub struct FakeGuest {
    child: Child,
    /// The guest's configuration as the agent read it from the config drive.
    pub config: GuestConfig,
    stop: Arc<AtomicBool>,
}

impl FakeGuest {
    /// Boots: reads the config drive, starts the agent, waits for it to listen, and starts the proxy
    /// on `vsock` (the listener the VMM created for the vsock device).
    pub fn boot(
        cfg_drive: &Path,
        vsock: UnixListener,
        o: &FakeGuestOptions,
    ) -> Result<FakeGuest, String> {
        Self::boot_with(cfg_drive, vsock, o, false)
    }

    /// [`FakeGuest::boot`], optionally with an agent that starts parked: what the memory of a guest
    /// that was parked before its snapshot is when the snapshot is loaded.
    pub fn boot_with(
        cfg_drive: &Path,
        vsock: UnixListener,
        o: &FakeGuestOptions,
        parked: bool,
    ) -> Result<FakeGuest, String> {
        let config = GuestConfig::read(cfg_drive).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&o.workdir).map_err(|e| e.to_string())?;
        let sock = o.workdir.join("agent.sock");
        let _ = std::fs::remove_file(&sock);
        // `setsid` gives the agent its own session and process group, so neither a kill of the VMM's
        // group nor the kernel's rule for orphaned process groups (SIGHUP to stopped members) reaches
        // it before it has noticed its "machine" is gone and stopped the display.
        let mut cmd = Command::new("setsid");
        cmd.arg("--")
            .arg(&o.agent)
            .arg("--serve-unix")
            .arg(&sock)
            .arg("--config")
            .arg(cfg_drive)
            .arg("--run-dir")
            .arg(o.workdir.join("run"))
            .arg("--socket-dir")
            .arg("/tmp/.X11-unix")
            .arg("--home")
            .arg(o.workdir.join("home"))
            .arg("--tmp")
            .arg(o.workdir.join("tmp"))
            .arg("--net-dir")
            .arg(&o.net_dir)
            .arg("--die-with-parent")
            .arg(std::process::id().to_string())
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            // The agent's own account of why it did not start is the only thing that can explain a
            // missing READY line, so it is kept and quoted back in the error below.
            .stderr(Stdio::piped());
        // The agent inherits a cleared environment, so a server named by WEBFOLD_XVFB must be
        // forwarded explicitly or the guest's display cannot start at all.
        if let Some(xvfb) = std::env::var_os("WEBFOLD_XVFB") {
            cmd.env("WEBFOLD_XVFB", xvfb);
        }
        if let Some((u, g)) = o.drop_to {
            cmd.arg("--drop").arg(format!("{u}:{g}"));
        }
        if parked {
            cmd.arg("--parked");
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("cannot start the agent: {e}"))?;
        let stderr = child.stderr.take().map(|e| {
            let seen = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
            let sink = seen.clone();
            std::thread::Builder::new()
                .name("fake-guest-stderr".into())
                .spawn(move || {
                    for line in BufReader::new(e).lines().map_while(Result::ok) {
                        let mut seen = sink
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        if seen.len() == 20 {
                            seen.remove(0);
                        }
                        seen.push(line);
                    }
                })
                .ok();
            seen
        });
        let ready = child.stdout.take().map(BufReader::new).and_then(|mut r| {
            let mut line = String::new();
            r.read_line(&mut line).ok()?;
            Some(line)
        });
        if ready.as_deref().map(str::trim) != Some("READY") {
            let _ = child.kill();
            let _ = child.wait();
            let detail = stderr
                .and_then(|s| {
                    let seen = s.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    (!seen.is_empty()).then(|| seen.join("; "))
                })
                .unwrap_or_else(|| "no stderr from the agent".into());
            return Err(format!(
                "the guest agent did not become ready (first stdout line: {:?}; agent stderr: {detail})",
                ready.as_deref().map(str::trim)
            ));
        }
        let _ = std::fs::write(o.workdir.join("agent.pid"), child.id().to_string());
        let stop = Arc::new(AtomicBool::new(false));
        let (s2, port, fault_dir) = (stop.clone(), config.port, o.fault_dir.clone());
        vsock.set_nonblocking(true).map_err(|e| e.to_string())?;
        std::thread::Builder::new()
            .name("fake-vsock-proxy".into())
            .spawn(move || proxy(&vsock, &sock, port, &s2, fault_dir.as_deref()))
            .map_err(|e| e.to_string())?;
        Ok(FakeGuest {
            child,
            config,
            stop,
        })
    }

    /// True while the agent process runs (the machine is "on").
    pub fn is_on(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Powers off: stops the proxy and kills the agent (which stops Xvfb and workloads on Drop of
    /// its own shutdown path when asked first; here we just ensure nothing is left).
    pub fn power_off(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Pid of the agent (for fault injection in tests).
    pub fn agent_pid(&self) -> u32 {
        self.child.id()
    }
}

fn fault(dir: Option<&Path>, name: &str) -> bool {
    dir.is_some_and(|d| d.join(name).exists())
}

fn proxy(
    vsock: &UnixListener,
    agent_sock: &Path,
    port: u32,
    stop: &AtomicBool,
    fault_dir: Option<&Path>,
) {
    while !stop.load(Ordering::SeqCst) {
        match vsock.accept() {
            Ok((c, _)) => {
                let agent = agent_sock.to_path_buf();
                let fd = fault_dir.map(Path::to_path_buf);
                let _ = std::thread::Builder::new()
                    .name("fake-vsock-conn".into())
                    .spawn(move || {
                        let _ = connection(c, &agent, port, fd.as_deref());
                    });
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(5))
            }
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn connection(
    mut host: UnixStream,
    agent_sock: &Path,
    port: u32,
    fault_dir: Option<&Path>,
) -> std::io::Result<()> {
    host.set_nonblocking(false)?;
    host.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut line = Vec::new();
    loop {
        let mut b = [0u8; 1];
        if host.read(&mut b)? == 0 {
            return Ok(());
        }
        if b[0] == b'\n' {
            break;
        }
        line.push(b[0]);
        if line.len() > 32 {
            return Ok(());
        }
    }
    let text = String::from_utf8_lossy(&line).into_owned();
    let want = text
        .strip_prefix("CONNECT ")
        .and_then(|p| p.trim().parse::<u32>().ok());
    if want != Some(port) {
        // Nothing listens on that guest port: the proxy just closes, as the real one does.
        return Ok(());
    }
    if fault(fault_dir, "stall") {
        // A hung guest: accept the connection and never answer.
        std::thread::sleep(Duration::from_secs(120));
        return Ok(());
    }
    let guest = UnixStream::connect(agent_sock)?;
    host.set_read_timeout(None)?;
    host.write_all(b"OK 1073741824\n")?;
    let (mut h_r, mut h_w) = (host.try_clone()?, host);
    let (mut g_r, mut g_w) = (guest.try_clone()?, guest);
    let up = std::thread::spawn(move || {
        let _ = std::io::copy(&mut h_r, &mut g_w);
        let _ = g_w.shutdown(std::net::Shutdown::Both);
    });
    let _ = std::io::copy(&mut g_r, &mut h_w);
    let _ = h_w.shutdown(std::net::Shutdown::Both);
    let _ = up.join();
    Ok(())
}
