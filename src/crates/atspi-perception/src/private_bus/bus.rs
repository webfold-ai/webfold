//! The per-Computer accessibility bus.
//!
//! Layout, all inside one directory created 0700 and owned by the gateway user:
//!
//! ```text
//! <root>/.a11y/<name>/          0700
//!     session.conf              0600   the session bus configuration (EXTERNAL auth only)
//!     s                         0600   the session bus socket        (unix:path=…/s)
//!     run/                      0700   XDG_RUNTIME_DIR of the helpers
//!         at-spi/bus            0600   the accessibility bus socket  (made by at-spi-bus-launcher)
//!     home/                     0700   HOME of the helpers
//!     log                       0600   stderr of the helpers
//!     pids                      0600   owner + helper pids with start times, for stale reaping
//! ```
//!
//! Three kinds of process serve one Computer: a private session `dbus-daemon`, the
//! `at-spi-bus-launcher` (which starts the accessibility `dbus-daemon` on a unix path inside
//! `run/`, never the default `unix:dir=/tmp`) and `at-spi2-registryd` (activated on the
//! accessibility bus). None listens on TCP; every bus accepts EXTERNAL authentication only, which
//! on a unix socket means "the connecting uid is the daemon's uid".

use crate::private_bus::proc;
use std::fmt;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Longest path a unix socket address can carry on Linux is 107 bytes; keep a margin.
const MAX_SOCKET_PATH: usize = 104;
/// The longest name accepted for a bus directory.
const MAX_NAME_LEN: usize = 64;
/// The directory under `root` that holds every bus directory.
const SUBDIR: &str = ".a11y";
/// How long a helper gets to disappear after SIGKILL.
const REAP_WAIT: Duration = Duration::from_secs(3);

/// A hook applied to every helper command before it starts (resource limits, sandboxing).
pub type ConfigureFn = Arc<dyn Fn(&mut Command) + Send + Sync>;

/// Why a bus could not be started or used.
#[derive(Debug)]
pub enum A11yError {
    /// The request was invalid (name, path length).
    Invalid(String),
    /// A required program is not installed.
    Missing(String),
    /// A helper did not come up.
    Start(String),
    /// A filesystem operation failed.
    Io(String),
}

impl fmt::Display for A11yError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            A11yError::Invalid(m) => write!(f, "invalid: {m}"),
            A11yError::Missing(m) => write!(f, "missing: {m}"),
            A11yError::Start(m) => write!(f, "start failed: {m}"),
            A11yError::Io(m) => write!(f, "i/o: {m}"),
        }
    }
}

impl std::error::Error for A11yError {}

/// Where the bus helpers live and how long they get to start.
#[derive(Clone)]
pub struct A11yConfig {
    /// Parent of the `.a11y` directory (typically the backend's session base directory, which
    /// must be owned by the gateway user and not accessible to others).
    pub root: PathBuf,
    /// `dbus-daemon`.
    pub dbus_daemon: PathBuf,
    /// `at-spi-bus-launcher`.
    pub bus_launcher: PathBuf,
    /// `dbus-send`, used once to activate the registry and check it answers.
    pub dbus_send: PathBuf,
    /// How long all helpers together may take to come up.
    pub start_timeout: Duration,
    /// Last chance to adjust each helper command (for example `setrlimit` in `pre_exec`).
    pub configure: Option<ConfigureFn>,
    /// The uid and gid the helpers run as (the caller's `configure` switches to it). The bus
    /// directory and what is written into it are handed to that user, and the shared `.a11y`
    /// directory is made passable (`--x`) so it can reach its own.
    pub owner: Option<(u32, u32)>,
    /// `libnss_wrapper.so`. The D-Bus daemon refuses to start under a uid that has no passwd entry
    /// ("Could not get password database information for UID of current process"), and a Computer's
    /// private uid has none. The helpers (not the workloads) are started with this library and a
    /// two-line passwd and group file of the Computer's own, so the lookup succeeds without touching
    /// the host's `/etc/passwd`. Needed only when `owner` is set.
    pub nss_wrapper: Option<PathBuf>,
}

/// Where the distribution puts `libnss_wrapper.so` (package `libnss-wrapper`), if installed.
pub fn find_nss_wrapper() -> Option<PathBuf> {
    [
        "/usr/lib/x86_64-linux-gnu/libnss_wrapper.so",
        "/usr/lib/aarch64-linux-gnu/libnss_wrapper.so",
        "/usr/lib64/libnss_wrapper.so",
        "/usr/lib/libnss_wrapper.so",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|p| p.is_file())
}

impl fmt::Debug for A11yConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("A11yConfig")
            .field("root", &self.root)
            .field("start_timeout", &self.start_timeout)
            .finish_non_exhaustive()
    }
}

impl A11yConfig {
    /// Distribution default locations, with `root` as the parent of the bus directories.
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            dbus_daemon: PathBuf::from("/usr/bin/dbus-daemon"),
            bus_launcher: PathBuf::from("/usr/libexec/at-spi-bus-launcher"),
            dbus_send: PathBuf::from("/usr/bin/dbus-send"),
            start_timeout: Duration::from_secs(15),
            configure: None,
            owner: None,
            nss_wrapper: find_nss_wrapper(),
        }
    }

    /// `Ok` when every program the bus needs exists; otherwise says which is missing. Tests use
    /// this to skip, with a printed reason, on a host without the accessibility stack.
    pub fn check_installed(&self) -> Result<(), A11yError> {
        for (what, path) in [
            ("dbus-daemon", &self.dbus_daemon),
            (
                "at-spi-bus-launcher (package at-spi2-core)",
                &self.bus_launcher,
            ),
            ("dbus-send (package dbus-bin)", &self.dbus_send),
        ] {
            if !path.is_file() {
                return Err(A11yError::Missing(format!(
                    "{what} not found at {}",
                    path.display()
                )));
            }
        }
        // The registry is started by bus activation from this service file.
        let svc =
            Path::new("/usr/share/dbus-1/accessibility-services/org.a11y.atspi.Registry.service");
        if !svc.is_file() {
            return Err(A11yError::Missing(format!(
                "at-spi2-registryd activation file {} not found",
                svc.display()
            )));
        }
        Ok(())
    }
}

type Leaders = Arc<Mutex<Vec<(u32, Option<u64>)>>>;

fn lock_leaders(l: &Leaders) -> std::sync::MutexGuard<'_, Vec<(u32, Option<u64>)>> {
    l.lock().unwrap_or_else(|p| p.into_inner())
}

/// What a teardown found and did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Teardown {
    /// Processes that were not in a helper's process group but carried the bus's environment (for
    /// example the registry daemon the bus activated) and had to be killed individually.
    pub strays_killed: usize,
    /// Processes that were still running after the wait (should be zero).
    pub survivors: Vec<u32>,
    /// The bus directory (and with it every socket) no longer exists.
    pub dir_removed: bool,
}

impl Teardown {
    /// True when nothing is left behind.
    pub fn is_clean(&self) -> bool {
        self.survivors.is_empty() && self.dir_removed
    }
}

/// One Computer's private accessibility bus. Dropping it tears it down.
pub struct A11yBus {
    dir: PathBuf,
    session_address: String,
    a11y_address: String,
    marker: String,
    leaders: Leaders,
    children: Vec<Child>,
    down: bool,
}

impl fmt::Debug for A11yBus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("A11yBus")
            .field("dir", &self.dir)
            .field("down", &self.down)
            .finish()
    }
}

fn io(what: &str, e: impl fmt::Display) -> A11yError {
    A11yError::Io(format!("{what}: {e}"))
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME_LEN
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Hands `path` to the bus's owner, when the Computer has its own uid.
fn give(cfg: &A11yConfig, path: &Path) -> Result<(), A11yError> {
    if let Some((uid, gid)) = cfg.owner {
        rustix::fs::chown(
            path,
            Some(rustix::fs::Uid::from_raw(uid)),
            Some(rustix::fs::Gid::from_raw(gid)),
        )
        .map_err(|e| A11yError::Io(format!("chown {}: {e}", path.display())))?;
    }
    Ok(())
}

fn mkdir_private(path: &Path, recursive: bool) -> Result<(), A11yError> {
    fs::DirBuilder::new()
        .recursive(recursive)
        .mode(0o700)
        .create(path)
        .map_err(|e| io(&format!("create {}", path.display()), e))
}

fn write_private(path: &Path, contents: &str) -> Result<(), A11yError> {
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| io(&format!("create {}", path.display()), e))?;
    f.write_all(contents.as_bytes())
        .map_err(|e| io(&format!("write {}", path.display()), e))
}

fn session_conf(socket: &Path) -> String {
    // EXTERNAL only (the connecting uid must equal the daemon's), unix socket only, no service
    // directories (nothing can be activated on the session bus), and limits far below the
    // defaults so a runaway client cannot make the daemon hold hundreds of megabytes.
    format!(
        r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <auth>EXTERNAL</auth>
  <listen>unix:path={}</listen>
  <policy context="default">
    <allow user="root"/>
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
  <limit name="max_incoming_bytes">33554432</limit>
  <limit name="max_outgoing_bytes">33554432</limit>
  <limit name="max_message_size">16777216</limit>
  <limit name="auth_timeout">10000</limit>
  <limit name="max_completed_connections">64</limit>
  <limit name="max_incomplete_connections">16</limit>
  <limit name="max_connections_per_user">64</limit>
  <limit name="max_names_per_connection">256</limit>
  <limit name="max_match_rules_per_connection">1024</limit>
  <limit name="reply_timeout">30000</limit>
</busconfig>
"#,
        socket.display()
    )
}

impl A11yBus {
    /// Starts the bus for the Computer called `name` (letters, digits, `_`, `-`). Fails if a bus
    /// directory of that name already exists. On any failure everything started so far is killed
    /// and the directory removed.
    pub fn start(cfg: &A11yConfig, name: &str) -> Result<A11yBus, A11yError> {
        if !valid_name(name) {
            return Err(A11yError::Invalid(
                "bus name must be 1 to 64 characters of [A-Za-z0-9_-]".into(),
            ));
        }
        cfg.check_installed()?;
        let dir = cfg.root.join(SUBDIR).join(name);
        let session_sock = dir.join("s");
        let a11y_sock = dir.join("run").join("at-spi").join("bus");
        for p in [&session_sock, &a11y_sock] {
            if p.as_os_str().len() > MAX_SOCKET_PATH {
                return Err(A11yError::Invalid(format!(
                    "socket path {} is longer than {MAX_SOCKET_PATH} bytes; use a shorter root",
                    p.display()
                )));
            }
        }
        mkdir_private(&cfg.root.join(SUBDIR), true)?;
        if cfg.owner.is_some() {
            // Names are unguessable and nothing in here can be listed, but the Computer's own uid
            // must be able to walk through to its directory.
            fs::set_permissions(cfg.root.join(SUBDIR), fs::Permissions::from_mode(0o711))
                .map_err(|e| io("chmod .a11y", e))?;
        }
        mkdir_private(&dir, false)?;
        give(cfg, &dir)?;
        let marker = format!("XDG_RUNTIME_DIR={}", dir.join("run").display());
        let mut bus = A11yBus {
            dir: dir.clone(),
            session_address: format!("unix:path={}", session_sock.display()),
            a11y_address: format!("unix:path={}", a11y_sock.display()),
            marker,
            leaders: Arc::default(),
            children: Vec::new(),
            down: false,
        };
        // From here on, `bus` owns the directory: an early return drops it, which cleans up.
        bus.bring_up(cfg, &session_sock, &a11y_sock)?;
        Ok(bus)
    }

    fn bring_up(
        &mut self,
        cfg: &A11yConfig,
        session_sock: &Path,
        a11y_sock: &Path,
    ) -> Result<(), A11yError> {
        let dir = self.dir.clone();
        let deadline = Instant::now() + cfg.start_timeout;
        mkdir_private(&dir.join("run"), false)?;
        mkdir_private(&dir.join("home"), false)?;
        give(cfg, &dir.join("run"))?;
        give(cfg, &dir.join("home"))?;
        let conf = dir.join("session.conf");
        write_private(&conf, &session_conf(session_sock))?;
        give(cfg, &conf)?;
        // Under the Computer's own uid the helpers need a passwd entry for it (see `nss_wrapper`).
        let nss: Option<(PathBuf, PathBuf, PathBuf)> = match (cfg.owner, &cfg.nss_wrapper) {
            (Some((uid, gid)), Some(lib)) => {
                let (pw, gr) = (dir.join("passwd"), dir.join("group"));
                write_private(&pw, &format!("root:x:0:0:root:/nonexistent:/usr/sbin/nologin\ncomputer:x:{uid}:{gid}:Computer:{}:/usr/sbin/nologin\n", dir.join("home").display()))?;
                write_private(&gr, &format!("root:x:0:\ncomputer:x:{gid}:\n"))?;
                give(cfg, &pw)?;
                give(cfg, &gr)?;
                Some((lib.clone(), pw, gr))
            }
            (Some(_), None) => {
                return Err(A11yError::Missing(
                    "libnss_wrapper.so (package libnss-wrapper), needed to run the accessibility bus under the Computer's own uid".into(),
                ))
            }
            _ => None,
        };
        let log_path = dir.join("log");

        let helper_env = |cmd: &mut Command, session_address: Option<&str>| {
            cmd.env_clear()
                .env("PATH", "/usr/local/bin:/usr/bin:/bin")
                .env("HOME", dir.join("home"))
                .env("XDG_RUNTIME_DIR", dir.join("run"))
                .env("LANG", "C.UTF-8")
                .current_dir(&dir)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .process_group(0);
            if let Some(a) = session_address {
                cmd.env("DBUS_SESSION_BUS_ADDRESS", a);
            }
            if let Some((lib, pw, gr)) = &nss {
                cmd.env("LD_PRELOAD", lib)
                    .env("NSS_WRAPPER_PASSWD", pw)
                    .env("NSS_WRAPPER_GROUP", gr);
            }
        };
        let log_stdio = || -> Result<Stdio, A11yError> {
            let f = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(&log_path)
                .map_err(|e| io("open log", e))?;
            give(cfg, &log_path)?;
            Ok(Stdio::from(f))
        };

        // 1. The session bus.
        let mut cmd = Command::new(&cfg.dbus_daemon);
        cmd.arg(format!("--config-file={}", conf.display()))
            .arg("--nofork")
            .arg("--nopidfile")
            .stderr(log_stdio()?);
        helper_env(&mut cmd, None);
        if let Some(c) = &cfg.configure {
            c(&mut cmd);
        }
        let dbus = cmd
            .spawn()
            .map_err(|e| A11yError::Start(format!("dbus-daemon: {e}")))?;
        self.track(dbus);
        self.wait_socket(session_sock, deadline, 0, "the session bus")?;

        // 2. The launcher, which starts the accessibility bus on `run/at-spi/bus` and serves
        //    org.a11y.Bus / org.a11y.Status on the session bus.
        let mut cmd = Command::new(&cfg.bus_launcher);
        cmd.arg("--launch-immediately")
            .arg("--a11y=1")
            .stderr(log_stdio()?);
        helper_env(&mut cmd, Some(&self.session_address));
        if let Some(c) = &cfg.configure {
            c(&mut cmd);
        }
        let launcher = cmd
            .spawn()
            .map_err(|e| A11yError::Start(format!("at-spi-bus-launcher: {e}")))?;
        self.track(launcher);
        self.wait_socket(a11y_sock, deadline, 1, "the accessibility bus")?;

        // 3. Start and confirm the registry. Activation is the supported way to start it.
        self.activate_registry(cfg, deadline)?;

        // 4. The launcher owns org.a11y.Bus on the session bus only a moment after the accessibility
        //    bus socket exists. Toolkits that look the address up through the session bus ask once at
        //    start-up, so the Computer is not handed out before the name is owned. (This does not cure
        //    Qt 5 on Wayland, which still misses the bus about half of the time; see docs.)
        self.wait_session_name(cfg, "org.a11y.Bus", deadline)?;

        // Defence in depth: the directory is 0700 already.
        for s in [session_sock, a11y_sock] {
            let _ = fs::set_permissions(s, fs::Permissions::from_mode(0o600));
        }
        self.write_pids()?;
        Ok(())
    }

    fn track(&mut self, child: Child) {
        let pid = child.id();
        lock_leaders(&self.leaders).push((pid, proc::start_time(pid)));
        self.children.push(child);
    }

    fn wait_socket(
        &mut self,
        path: &Path,
        deadline: Instant,
        child_index: usize,
        what: &str,
    ) -> Result<(), A11yError> {
        loop {
            if UnixStream::connect(path).is_ok() {
                return Ok(());
            }
            if let Some(child) = self.children.get_mut(child_index) {
                if let Ok(Some(status)) = child.try_wait() {
                    return Err(A11yError::Start(format!(
                        "{what} exited early ({status}): {}",
                        self.log_tail()
                    )));
                }
            }
            if Instant::now() >= deadline {
                return Err(A11yError::Start(format!(
                    "{what} did not come up: {}",
                    self.log_tail()
                )));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn dbus_send(&self, cfg: &A11yConfig, args: &[&str]) -> Result<String, String> {
        let out = Command::new(&cfg.dbus_send)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .arg(format!("--bus={}", self.a11y_address))
            .arg("--print-reply")
            .arg("--dest=org.freedesktop.DBus")
            .arg("/org/freedesktop/DBus")
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }

    fn activate_registry(&mut self, cfg: &A11yConfig, deadline: Instant) -> Result<(), A11yError> {
        let mut last: String;
        loop {
            match self.dbus_send(
                cfg,
                &[
                    "org.freedesktop.DBus.StartServiceByName",
                    "string:org.a11y.atspi.Registry",
                    "uint32:0",
                ],
            ) {
                Ok(_) => {
                    match self.dbus_send(
                        cfg,
                        &[
                            "org.freedesktop.DBus.NameHasOwner",
                            "string:org.a11y.atspi.Registry",
                        ],
                    ) {
                        Ok(r) if r.contains("boolean true") => return Ok(()),
                        Ok(r) => last = r,
                        Err(e) => last = e,
                    }
                }
                Err(e) => last = e,
            }
            if Instant::now() >= deadline {
                return Err(A11yError::Start(format!(
                    "at-spi2-registryd did not start ({last}): {}",
                    self.log_tail()
                )));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn wait_session_name(
        &mut self,
        cfg: &A11yConfig,
        name: &str,
        deadline: Instant,
    ) -> Result<(), A11yError> {
        loop {
            let out = Command::new(&cfg.dbus_send)
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .arg(format!("--bus={}", self.session_address))
                .arg("--print-reply")
                .arg("--dest=org.freedesktop.DBus")
                .arg("/org/freedesktop/DBus")
                .arg("org.freedesktop.DBus.NameHasOwner")
                .arg(format!("string:{name}"))
                .stdin(Stdio::null())
                .output();
            let last = match out {
                Ok(o) if o.status.success() => {
                    let text = String::from_utf8_lossy(&o.stdout).into_owned();
                    if text.contains("boolean true") {
                        return Ok(());
                    }
                    text.trim().to_string()
                }
                Ok(o) => String::from_utf8_lossy(&o.stderr).trim().to_string(),
                Err(e) => e.to_string(),
            };
            if Instant::now() >= deadline {
                return Err(A11yError::Start(format!(
                    "{name} was not registered on the session bus ({last}): {}",
                    self.log_tail()
                )));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn log_tail(&self) -> String {
        let text = fs::read_to_string(self.dir.join("log")).unwrap_or_default();
        let text = text.trim();
        let start = text.len().saturating_sub(400);
        // Never slice inside a character.
        let start = (start..=text.len())
            .find(|i| text.is_char_boundary(*i))
            .unwrap_or(text.len());
        text[start..].replace('\n', " | ")
    }

    fn write_pids(&self) -> Result<(), A11yError> {
        let me = std::process::id();
        let mut text = format!("owner {me} {}\n", proc::start_time(me).unwrap_or(0));
        for (pid, start) in lock_leaders(&self.leaders).iter() {
            text.push_str(&format!("helper {pid} {}\n", start.unwrap_or(0)));
        }
        text.push_str(&format!("marker {}\n", self.marker));
        let path = self.dir.join("pids");
        let tmp = self.dir.join("pids.tmp");
        let _ = fs::remove_file(&tmp);
        write_private(&tmp, &text)?;
        fs::rename(&tmp, &path).map_err(|e| io("pids", e))
    }

    /// The private session bus address (`unix:path=…`), also the workload's
    /// `DBUS_SESSION_BUS_ADDRESS`.
    pub fn session_address(&self) -> &str {
        &self.session_address
    }

    /// The accessibility bus address (`unix:path=…`): what the host-side perception connects to,
    /// and what the embedder publishes as the display's `AT_SPI_BUS` root property.
    pub fn a11y_address(&self) -> &str {
        &self.a11y_address
    }

    /// The private directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The environment a workload needs to use this bus (and no other). `AT_SPI_BUS_ADDRESS` is
    /// deliberately absent: with it set, Qt 6 connects synchronously, skips the session bus and
    /// never registers with the registry (measured, Qt 6.4); toolkits find the bus through the
    /// session bus's `org.a11y.Bus` and the display's `AT_SPI_BUS` property instead. A caller that also has a
    /// way to set `DBUS_SESSION_BUS_ADDRESS` itself must drop its own values.
    pub fn workload_env(&self) -> Vec<(String, String)> {
        vec![
            (
                "DBUS_SESSION_BUS_ADDRESS".into(),
                self.session_address.clone(),
            ),
            ("GNOME_ACCESSIBILITY".into(), "1".into()),
            ("NO_AT_BRIDGE".into(), "0".into()),
            ("QT_ACCESSIBILITY".into(), "1".into()),
            ("ACCESSIBILITY_ENABLED".into(), "1".into()),
        ]
    }

    /// Names of the variables [`A11yBus::workload_env`] sets, which a caller must not let a
    /// workload spec override.
    pub fn env_names() -> &'static [&'static str] {
        &[
            "DBUS_SESSION_BUS_ADDRESS",
            "AT_SPI_BUS_ADDRESS",
            "GNOME_ACCESSIBILITY",
            "NO_AT_BRIDGE",
            "QT_ACCESSIBILITY",
            "ACCESSIBILITY_ENABLED",
        ]
    }

    /// Process ids of the helpers (session bus and launcher; the accessibility bus daemon and the
    /// registry are their descendants or strays found by environment).
    pub fn pids(&self) -> Vec<u32> {
        lock_leaders(&self.leaders)
            .iter()
            .map(|(p, _)| *p)
            .collect()
    }

    /// True while both started helpers are running.
    pub fn is_alive(&mut self) -> bool {
        !self.down
            && self
                .children
                .iter_mut()
                .all(|c| matches!(c.try_wait(), Ok(None)))
    }

    /// A handle that kills every helper without needing access to the bus (so it works from
    /// another thread while this one is busy). Only kills; `shutdown` still reaps and cleans up.
    pub fn terminator(&self) -> Arc<dyn Fn() + Send + Sync> {
        let leaders = self.leaders.clone();
        let marker = self.marker.clone();
        Arc::new(move || kill_all(&leaders, &marker))
    }

    /// Kills every helper (including strays), removes the directory and every socket. Idempotent.
    pub fn shutdown(&mut self) -> Teardown {
        if self.down {
            return Teardown {
                strays_killed: 0,
                survivors: Vec::new(),
                dir_removed: !self.dir.exists(),
            };
        }
        self.down = true;
        let leader_pids = self.pids();
        let mut known: Vec<u32> = proc::with_env_entry(&self.marker);
        let strays = known.iter().filter(|p| !leader_pids.contains(p)).count();
        known.extend(leader_pids);
        kill_all(&self.leaders, &self.marker);
        for c in &mut self.children {
            let _ = c.kill();
            let _ = c.wait();
        }
        lock_leaders(&self.leaders).clear();
        // A killed process is gone only once the kernel has finished with it, which is a moment
        // after the signal; wait for that, and kill anything new that carries the environment.
        let deadline = Instant::now() + REAP_WAIT;
        loop {
            for p in proc::with_env_entry(&self.marker) {
                proc::kill_one(p);
                known.push(p);
            }
            if !known.iter().any(|p| proc::running(*p)) || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let survivors: Vec<u32> = known.into_iter().filter(|p| proc::running(*p)).collect();
        let _ = fs::remove_dir_all(&self.dir);
        Teardown {
            strays_killed: strays,
            survivors,
            dir_removed: !self.dir.exists(),
        }
    }
}

impl Drop for A11yBus {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn kill_all(leaders: &Leaders, marker: &str) {
    for (pid, start) in lock_leaders(leaders).iter() {
        // Only a process that is still the one we started: a recycled pid is left alone.
        if proc::start_time(*pid) == *start {
            proc::kill_group(*pid);
        }
    }
    for p in proc::with_env_entry(marker) {
        proc::kill_one(p);
    }
}

/// Kills and removes buses left behind by a gateway that died without cleaning up. A bus is
/// reaped only when the pid and start time of the process that created it no longer match a
/// running process. Returns how many bus directories were removed.
pub fn reap_stale(root: &Path) -> usize {
    let Ok(entries) = fs::read_dir(root.join(SUBDIR)) else {
        return 0;
    };
    let mut removed = 0;
    for e in entries.flatten() {
        let dir = e.path();
        let Ok(pids) = fs::read_to_string(dir.join("pids")) else {
            // No record: the starting process died before writing one, or it is starting right
            // now. Leave it; its owner cleans up on failure.
            continue;
        };
        let mut owner_alive = false;
        let mut marker = None;
        let mut helpers = Vec::new();
        for line in pids.lines() {
            let mut it = line.splitn(2, ' ');
            let (Some(kind), Some(rest)) = (it.next(), it.next()) else {
                continue;
            };
            match kind {
                "marker" => marker = Some(rest.to_string()),
                "owner" | "helper" => {
                    let mut f = rest.split_whitespace();
                    let (Some(pid), Some(start)) = (
                        f.next().and_then(|s| s.parse::<u32>().ok()),
                        f.next().and_then(|s| s.parse::<u64>().ok()),
                    ) else {
                        continue;
                    };
                    let same = proc::start_time(pid) == Some(start);
                    if kind == "owner" {
                        owner_alive = same && pid != std::process::id();
                    } else if same {
                        helpers.push(pid);
                    }
                }
                _ => {}
            }
        }
        if owner_alive {
            continue;
        }
        for pid in helpers {
            proc::kill_group(pid);
        }
        if let Some(m) = marker {
            for p in proc::with_env_entry(&m) {
                proc::kill_one(p);
            }
        }
        if fs::remove_dir_all(&dir).is_ok() {
            removed += 1;
        }
    }
    removed
}
