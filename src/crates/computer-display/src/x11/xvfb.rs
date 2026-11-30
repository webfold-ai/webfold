//! Starting and stopping a private Xvfb.
//!
//! * `-nolisten tcp`: the display is reachable only through its unix socket.
//! * `-auth <dir>/Xauthority` with a fresh 128-bit cookie: nobody without the cookie can connect,
//!   including other local users who can see `/tmp/.X11-unix`. (Xvfb hard-codes that socket
//!   directory, so the socket itself is not in the private directory; the cookie file is.)
//! * Its own process group, so the whole tree (Xvfb and `xkbcomp`) can be signalled together.
//! * Killed and its socket removed on drop.

use crate::x11::connect::{write_xauthority, Cookie, DisplayAddr, X11Error};
use crate::x11::randr::{DisplayError, X11Display};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// A hook applied to the Xvfb command on every start attempt.
pub type ConfigureFn = std::sync::Arc<dyn Fn(&mut Command) + Send + Sync>;

/// How to start the server.
pub struct XvfbOptions {
    /// Screen width.
    pub width: u16,
    /// Screen height.
    pub height: u16,
    /// Largest screen the display may ever be resized to: width and height separately. RandR
    /// cannot grow Xvfb's screen beyond what it was started with, so the server is started at
    /// `max(width, max_width)` x `max(height, max_height)` (the framebuffer memory is allocated
    /// once, for that) and shrunk to `width` x `height` before [`XvfbServer::start`] returns.
    /// `None`: the start size is the maximum.
    pub max_size: Option<(u16, u16)>,
    /// Refresh rate of the screen's mode, in hertz.
    pub refresh_hz: u32,
    /// Resolution that sets the screen's physical size, in dots per inch.
    pub dpi: u32,
    /// Private directory (mode 0700, must already exist) for the Xauthority file.
    pub dir: PathBuf,
    /// Directory X puts its unix sockets in.
    pub socket_dir: PathBuf,
    /// Xvfb binary.
    pub xvfb: PathBuf,
    /// Display numbers to draw from. Keep the upper bound at or below 59535: client libraries such
    /// as x11rb compute the TCP port `6000 + display` in 16 bits and overflow above that.
    pub display_range: std::ops::RangeInclusive<u32>,
    /// How long to wait for the server to accept connections.
    pub start_timeout: Duration,
    /// Last chance to adjust the command (resource limits, environment) before it starts.
    pub configure: Option<ConfigureFn>,
    /// Extra arguments for the server, after ours. The default turns the GLX extension off: its
    /// start-up loads and initialises a software GL stack, which on the machine this was measured
    /// on was more than half of the time Xvfb needs to start (see `docs/desktop/computers/latency-create.md`).
    /// Clients that need GL fall back to their own software rendering; pass an empty list to get
    /// GLX back.
    pub extra_args: Vec<String>,
    /// The uid and gid the server runs as (set by `configure`). The Xauthority file is handed to
    /// that user, and the unix socket, which X creates world-accessible in a directory shared by
    /// every display, is restricted to it, so only that user can `connect` to it.
    pub owner: Option<(u32, u32)>,
}

/// The default [`XvfbOptions::extra_args`].
pub fn default_extra_args() -> Vec<String> {
    vec!["-extension".into(), "GLX".into()]
}

impl XvfbOptions {
    /// Defaults for a 1280x800 screen in `dir`.
    pub fn new(dir: PathBuf) -> Self {
        Self {
            width: 1280,
            height: 800,
            max_size: None,
            refresh_hz: 60,
            dpi: 96,
            dir,
            socket_dir: PathBuf::from("/tmp/.X11-unix"),
            xvfb: PathBuf::from("Xvfb"),
            display_range: 1000..=59000,
            start_timeout: Duration::from_secs(15),
            configure: None,
            extra_args: default_extra_args(),
            owner: None,
        }
    }
}

/// A running Xvfb. Dropping it stops it.
pub struct XvfbServer {
    child: Option<Child>,
    addr: DisplayAddr,
    auth_path: PathBuf,
    width: u16,
    height: u16,
    max_size: (u16, u16),
}

impl std::fmt::Debug for XvfbServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("XvfbServer")
            .field("display", &self.addr.number)
            .field("pid", &self.child.as_ref().map(Child::id))
            .finish()
    }
}

fn random_display(range: &std::ops::RangeInclusive<u32>) -> Result<u32, X11Error> {
    let mut b = [0u8; 4];
    getrandom::fill(&mut b).map_err(|e| X11Error::Setup(format!("no randomness: {e}")))?;
    let span = u64::from(*range.end()) - u64::from(*range.start()) + 1;
    Ok(*range.start() + (u64::from(u32::from_le_bytes(b)) % span) as u32)
}

impl XvfbServer {
    /// Starts a server and waits until it accepts an authenticated connection.
    pub fn start(opts: XvfbOptions) -> Result<XvfbServer, X11Error> {
        let mode = std::fs::metadata(&opts.dir)
            .map_err(|e| X11Error::Setup(format!("session dir: {e}")))?
            .permissions()
            .mode();
        if mode & 0o077 != 0 {
            return Err(X11Error::Setup(format!(
                "session dir {} must not be accessible to group or others (mode {:o})",
                opts.dir.display(),
                mode & 0o777
            )));
        }
        if *opts.display_range.end() > 59_535 {
            return Err(X11Error::Setup(
                "display numbers above 59535 break client libraries (6000 + display overflows u16)"
                    .into(),
            ));
        }
        let (box_w, box_h) = match opts.max_size {
            Some((mw, mh)) => (mw.max(opts.width), mh.max(opts.height)),
            None => (opts.width, opts.height),
        };
        let cookie = Cookie::random()?;
        let auth_path = opts.dir.join("Xauthority");
        let configure = opts.configure.clone();
        let mut last_err = X11Error::Setup("no display number was free".into());
        for _attempt in 0..40 {
            let number = random_display(&opts.display_range)?;
            let sock = opts.socket_dir.join(format!("X{number}"));
            let lock = PathBuf::from(format!("/tmp/.X{number}-lock"));
            if sock.exists() || lock.exists() {
                continue;
            }
            // A fresh auth file for every attempt: the entry names the display number.
            let _ = std::fs::remove_file(&auth_path);
            write_xauthority(&auth_path, number, &cookie)?;
            if let Some((uid, gid)) = opts.owner {
                rustix::fs::chown(
                    &auth_path,
                    Some(rustix::fs::Uid::from_raw(uid)),
                    Some(rustix::fs::Gid::from_raw(gid)),
                )
                .map_err(|e| X11Error::Setup(format!("Xauthority owner: {e}")))?;
            }
            // The child gets a cleared environment and a fixed PATH, so a server installed outside
            // /usr/bin (nix, a container image, a builder with a pinned xorg-server) is unreachable
            // unless the caller can name it. WEBFOLD_XVFB does that; the child environment is still
            // cleared below, so only the path is configurable and nothing else is inherited.
            let xvfb_bin = std::env::var_os("WEBFOLD_XVFB")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| opts.xvfb.clone());
            let mut cmd = Command::new(&xvfb_bin);
            cmd.arg(format!(":{number}"))
                .args(["-screen", "0"])
                .arg(format!("{box_w}x{box_h}x24"))
                // No tcp, and no abstract socket either (`local`): an abstract socket has no
                // file permissions, so any process in the network namespace could connect to it.
                // Clients fall back to the socket file.
                .args([
                    "-nolisten",
                    "tcp",
                    "-nolisten",
                    "local",
                    "-noreset",
                    "-auth",
                ])
                .arg(&auth_path)
                .args(&opts.extra_args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .env_clear()
                .env("PATH", "/usr/local/bin:/usr/bin:/bin")
                .process_group(0);
            if let Some(f) = &configure {
                f(&mut cmd);
            }
            let mut child = cmd.spawn().map_err(|e| {
                X11Error::Setup(format!("cannot start {}: {e}", opts.xvfb.display()))
            })?;
            let addr = DisplayAddr {
                number,
                socket_dir: opts.socket_dir.clone(),
                cookie: cookie.clone(),
            };
            // Event-driven readiness: no sleep-and-retry loop (see `wait_serving`).
            let pidfd = crate::x11::ready::pidfd_of(child.id());
            let waited = {
                let mut alive = || matches!(child.try_wait(), Ok(None));
                crate::x11::ready::wait_serving(
                    &addr,
                    crate::x11::ready::Liveness {
                        pidfd: pidfd.as_ref().map(std::os::fd::AsFd::as_fd),
                        alive: &mut alive,
                    },
                    opts.start_timeout,
                )
            };
            match waited {
                Ok(()) => {
                    if let Some((uid, gid)) = opts.owner {
                        // X made the socket 0777; only its owner may connect from now on. The
                        // cookie still guards the window before this runs.
                        restrict_socket(&sock, uid, gid)?;
                    }
                    let server = XvfbServer {
                        child: Some(child),
                        addr,
                        auth_path: auth_path.clone(),
                        width: opts.width,
                        height: opts.height,
                        max_size: (box_w, box_h),
                    };
                    if (box_w, box_h) != (opts.width, opts.height) {
                        // Started large so it can grow later; shrink to what was asked for. On
                        // failure `server` is dropped, which stops Xvfb and removes its files.
                        let shrunk = X11Display::connect(&server.addr).and_then(|mut d| {
                            d.set_geometry(opts.width, opts.height, opts.refresh_hz, opts.dpi)
                        });
                        if let Err(e) = shrunk {
                            return Err(X11Error::Setup(format!(
                                "cannot set the initial screen size: {e}"
                            )));
                        }
                    }
                    return Ok(server);
                }
                Err(e) => match child.try_wait() {
                    Ok(Some(status)) => {
                        last_err = X11Error::Setup(format!("Xvfb exited early: {status}"));
                        // likely a display collision: pick another number
                    }
                    _ => {
                        stop_child(&mut child, &sock, number, false);
                        return Err(e);
                    }
                },
            }
        }
        Err(last_err)
    }

    /// Address and cookie for connecting.
    pub fn addr(&self) -> &DisplayAddr {
        &self.addr
    }

    /// `":N"`.
    pub fn display_string(&self) -> String {
        self.addr.display_string()
    }

    /// Path of the Xauthority file for clients (mode 0600).
    pub fn xauthority(&self) -> &PathBuf {
        &self.auth_path
    }

    /// The screen size the server was started with (before any later resize).
    pub fn size(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    /// The largest screen it can be resized to.
    pub fn max_size(&self) -> (u16, u16) {
        self.max_size
    }

    /// A new display controller (RandR) connection.
    pub fn display_control(&self) -> Result<X11Display, DisplayError> {
        X11Display::connect(&self.addr)
    }

    /// Xvfb's process id (also its process-group id).
    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }

    /// True while the process is alive.
    pub fn is_running(&mut self) -> bool {
        matches!(self.child.as_mut().map(Child::try_wait), Some(Ok(None)))
    }

    /// Stops the server (SIGTERM, a short grace period, then SIGKILL) and removes its socket and
    /// lock file. Idempotent.
    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            stop_child(&mut child, &self.addr.socket_path(), self.addr.number, true);
        }
        let _ = std::fs::remove_file(&self.auth_path);
    }

    /// Kills the server immediately (SIGKILL to its process group) and removes its socket and lock
    /// file. For tearing a session down while holding a lock others wait on. Idempotent.
    pub fn kill(&mut self) {
        if let Some(mut child) = self.child.take() {
            stop_child(
                &mut child,
                &self.addr.socket_path(),
                self.addr.number,
                false,
            );
        }
        let _ = std::fs::remove_file(&self.auth_path);
    }
}

impl Drop for XvfbServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn restrict_socket(sock: &std::path::Path, uid: u32, gid: u32) -> Result<(), X11Error> {
    let fail = |e: &dyn std::fmt::Display| X11Error::Setup(format!("display socket: {e}"));
    rustix::fs::chown(
        sock,
        Some(rustix::fs::Uid::from_raw(uid)),
        Some(rustix::fs::Gid::from_raw(gid)),
    )
    .map_err(|e| fail(&e))?;
    std::fs::set_permissions(sock, std::fs::Permissions::from_mode(0o700)).map_err(|e| fail(&e))
}

/// SIGTERM the group, wait briefly, SIGKILL the group, reap, remove leftovers.
fn stop_child(child: &mut Child, sock: &std::path::Path, number: u32, graceful: bool) {
    use rustix::process::{kill_process_group, Pid, Signal};
    let pid = i32::try_from(child.id()).ok().and_then(Pid::from_raw);
    if let (Some(pid), true) = (pid, graceful) {
        let _ = kill_process_group(pid, Signal::TERM);
    }
    let deadline = Instant::now()
        + if graceful {
            Duration::from_secs(2)
        } else {
            Duration::ZERO
        };
    while Instant::now() < deadline {
        if matches!(child.try_wait(), Ok(Some(_))) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    if let Some(pid) = pid {
        let _ = kill_process_group(pid, Signal::KILL);
    }
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_file(sock);
    let _ = std::fs::remove_file(format!("/tmp/.X{number}-lock"));
}
