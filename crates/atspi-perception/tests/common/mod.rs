#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Shared test support: skip logic, a real Computer stack (Xvfb + private accessibility bus) and the
//! GTK fixture application.

use atspi_perception::private_bus::A11yConfig;
use atspi_perception::{DesktopSession, Perception};
use computer_session::a11y::A11yBackend;
use computer_session::{
    Computer, ComputerManager, ComputerSpec, LocalConfig, LocalXvfbBackend, ManagerLimits,
    TenantId, WorkloadSpec,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

pub mod toolkit;

pub const PYTHON: &str = "/usr/bin/python3.12";

pub fn fixture_script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/private_bus_fixture/a11y_fixture.py")
}

/// `Ok` when this host can run the live accessibility tests; otherwise why not.
pub fn prerequisites() -> Result<(), String> {
    static CHECK: OnceLock<Result<(), String>> = OnceLock::new();
    CHECK
        .get_or_init(|| {
            A11yConfig::new(PathBuf::from("/tmp"))
                .check_installed()
                .map_err(|e| e.to_string())?;
            if !Path::new("/usr/bin/Xvfb").is_file() {
                return Err("Xvfb is not installed".into());
            }
            let ok = std::process::Command::new(PYTHON)
                .args([
                    "-c",
                    "import gi; gi.require_version('Gtk','3.0'); from gi.repository import Gtk",
                ])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            if !ok {
                return Err(format!(
                    "{PYTHON} cannot import GTK 3 (packages python3-gi, gir1.2-gtk-3.0)"
                ));
            }
            Ok(())
        })
        .clone()
}

/// Skips the calling test, with a printed reason, when the stack is missing.
#[macro_export]
macro_rules! require_stack {
    () => {
        if let Err(why) = $crate::common::prerequisites() {
            eprintln!("SKIPPED: {why}");
            return;
        }
    };
}

pub fn tenant(s: &str) -> TenantId {
    TenantId::new(s).unwrap()
}

/// A manager over `A11yBackend<LocalXvfbBackend>` in a private temporary directory.
pub struct Stack {
    pub dir: tempfile::TempDir,
    pub root: PathBuf,
    pub mgr: ComputerManager,
    pub wm: computer_session::WindowManager,
}

impl Stack {
    pub fn new() -> Stack {
        Self::build(computer_session::WindowManager::None)
    }

    /// A stack whose Computers run a headless Sway (a native Wayland session).
    pub fn with_sway() -> Stack {
        Self::build(computer_session::WindowManager::Sway)
    }

    /// A stack whose Computers run Openbox.
    pub fn with_wm() -> Stack {
        Self::build(computer_session::WindowManager::Openbox)
    }

    fn build(wm: computer_session::WindowManager) -> Stack {
        let dir = tempfile::Builder::new().prefix("a11y").tempdir().unwrap();
        let root = dir.path().join("s");
        let local = LocalXvfbBackend::new(LocalConfig::new(root.clone())).unwrap();
        let managed = computer_session::wm::WmBackend::new(local, root.join(".wm"))
            .with_session_root(root.clone());
        let backend = A11yBackend::new(managed, root.clone());
        let mgr = ComputerManager::new(Arc::new(backend), ManagerLimits::default());
        Stack { dir, root, mgr, wm }
    }

    pub fn spec(&self, a11y: bool) -> ComputerSpec {
        let mut hardening = computer_session::Hardening::default();
        if std::env::var("A11Y_TEST_LANDLOCK").is_ok_and(|v| v == "off") {
            hardening.landlock = computer_session::LandlockMode::Off;
        }
        ComputerSpec {
            width: 800,
            height: 600,
            a11y,
            hardening,
            window_manager: self.wm,
            ..ComputerSpec::default()
        }
    }

    pub fn computer(&self, tenant_name: &str) -> Computer {
        self.mgr
            .create(&tenant(tenant_name), &self.spec(true), None)
            .unwrap()
    }

    /// The Computer's session directory (`<root>/<id>`), which the workload sees as its own.
    pub fn session_dir(&self, c: &Computer) -> PathBuf {
        self.root.join(c.id().as_str())
    }

    /// Starts the fixture application inside `c`. Returns once its state file exists.
    pub fn start_app(&self, c: &Computer, name: &str, rows: usize) -> App {
        self.start_app_with(c, name, rows, &[])
    }

    /// As [`Stack::start_app`] with extra fixture arguments (for example `--no-a11y`).
    pub fn start_app_with(&self, c: &Computer, name: &str, rows: usize, extra: &[&str]) -> App {
        let sd = self.session_dir(c);
        let script = sd.join("home").join("a11y_fixture.py");
        std::fs::copy(fixture_script(), &script).unwrap();
        let state = sd.join("tmp").join(format!("{name}.json"));
        let mut args = vec![
            script.to_str().unwrap().to_string(),
            "--name".into(),
            name.into(),
            "--state".into(),
            state.to_str().unwrap().to_string(),
        ];
        if rows > 0 {
            args.push("--rows".into());
            args.push(rows.to_string());
        }
        args.extend(extra.iter().map(|e| (*e).to_string()));
        let argv: Vec<&str> = args.iter().map(String::as_str).collect();
        let id = c.exec(&WorkloadSpec::new(PYTHON, &argv)).unwrap();
        let app = App {
            name: name.to_string(),
            state,
            workload: id.0,
            beacon: None,
        };
        let end = Instant::now() + Duration::from_secs(20);
        while !app.state.exists() {
            assert!(
                Instant::now() < end,
                "the fixture did not start (state file {} never appeared)",
                app.state.display()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        app
    }
}

pub struct App {
    pub name: String,
    pub state: PathBuf,
    pub workload: u32,
    /// Set for web fixtures, which report their state to a local listener instead of a file.
    pub beacon: Option<toolkit::Beacon>,
}

impl App {
    pub fn state(&self) -> serde_json::Value {
        if let Some(b) = &self.beacon {
            return b.state.lock().unwrap().clone();
        }
        let text = std::fs::read_to_string(&self.state).unwrap_or_default();
        serde_json::from_str(&text).unwrap_or(serde_json::Value::Null)
    }

    pub fn pid(&self) -> u32 {
        self.state()["pid"].as_u64().unwrap() as u32
    }

    /// Waits until `pred(state)` holds, up to `within`.
    pub fn wait_state(&self, within: Duration, pred: impl Fn(&serde_json::Value) -> bool) -> bool {
        let end = Instant::now() + within;
        loop {
            if pred(&self.state()) {
                return true;
            }
            if Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

pub const METHOD_TIMEOUT: Duration = Duration::from_secs(3);

/// Copies the Qt fixture to `dst`, importing only the PyQt binding for `qt` (5 or 6). The binding is
/// written into the copy, so a copy names exactly one Qt major.
pub fn copy_qt_fixture(dst: &Path, qt: u8) {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/private_bus_fixture/qt_fixture.py");
    let text = std::fs::read_to_string(src)
        .unwrap()
        .replace("@QT@", &qt.to_string());
    std::fs::write(dst, text).unwrap();
}

/// Polls the Computer's accessibility bus with a fresh connection until an application called `name` is
/// listed by the registry. `None` when it never is within `within`.
pub async fn registry_listing(c: &Computer, name: &str, within: Duration) -> Option<Duration> {
    let addr = c.a11y_address()?;
    let t = Instant::now();
    loop {
        if let Ok(p) = Perception::connect_address(&addr, Duration::from_secs(2)).await {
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
}

/// A perception session on `c`'s accessibility bus, scoped to applications named like `app`.
pub async fn session_for(c: &Computer, app: &str) -> DesktopSession {
    session_with(c, app, false).await
}

/// As [`session_for`], reporting synthesized input (keys, wheel, drag) as available.
pub async fn session_with(c: &Computer, app: &str, hid: bool) -> DesktopSession {
    session_opts(c, app, hid, METHOD_TIMEOUT).await
}

/// As [`session_with`] with an explicit bound on every D-Bus call.
pub async fn session_opts(c: &Computer, app: &str, hid: bool, timeout: Duration) -> DesktopSession {
    session_depth(c, app, hid, timeout, 8).await
}

/// As [`session_opts`] with the depth an observation walks to. A Chromium page sits 14 levels
/// below the application root, so a web toolkit needs a deeper walk than the default of 8.
pub async fn session_depth(
    c: &Computer,
    app: &str,
    hid: bool,
    timeout: Duration,
    depth: usize,
) -> DesktopSession {
    DesktopSession::connect_address(
        &c.a11y_address()
            .expect("the Computer has an accessibility bus"),
        timeout,
        vec![app.to_string()],
        depth,
        hid,
    )
    .await
    .unwrap()
}

/// Observes until `app` shows up with at least one actionable element, up to `within`.
pub async fn observe_until_app(
    session: &mut DesktopSession,
    within: Duration,
) -> atspi_perception::Observation {
    observe_until(session, within, "").await
}

/// Observes until the flattened text contains `needle` (the application has finished building its
/// window), up to `within`.
pub async fn observe_until(
    session: &mut DesktopSession,
    within: Duration,
    needle: &str,
) -> atspi_perception::Observation {
    let end = Instant::now() + within;
    loop {
        let obs = session.observe().await.unwrap();
        if !obs.actions.is_empty() && obs.text.contains(needle) {
            return obs;
        }
        assert!(
            Instant::now() < end,
            "the application never appeared on the accessibility bus; last text: {:?}",
            obs.text
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// The offer of `kind` on the element with this role and label.
pub fn offer<'a>(
    obs: &'a atspi_perception::Observation,
    kind: atspi_perception::ActionKind,
    role: &str,
    label: &str,
) -> &'a atspi_perception::ActionOffer {
    obs.actions
        .iter()
        .find(|a| a.kind == kind && a.role == role && a.label == label)
        .unwrap_or_else(|| {
            panic!(
                "no {kind:?} offer on {role} {label:?}; offers: {:#?}",
                obs.actions
                    .iter()
                    .map(|a| (&a.kind, &a.role, &a.label))
                    .collect::<Vec<_>>()
            )
        })
}

/// An act request for an offer of the observation.
pub fn request(
    obs: &atspi_perception::Observation,
    kind: atspi_perception::ActionKind,
    role: &str,
    label: &str,
    data: Option<serde_json::Value>,
) -> atspi_perception::ActRequest {
    let o = offer(obs, kind, role, label);
    atspi_perception::ActRequest {
        session_id: obs.session_id.clone(),
        revision: obs.revision,
        handle: o.handle.clone(),
        action: atspi_perception::Action {
            kind,
            data,
            verify: atspi_perception::Verify::Final,
        },
    }
}

// ---------------------------------------------------------------------------------------------
// Process and socket inspection (Linux /proc), used by the isolation and leak tests.
// ---------------------------------------------------------------------------------------------

/// Processes whose environment contains `entry` (`NAME=value`).
pub fn procs_with_env(entry: &str) -> Vec<u32> {
    let mut out = Vec::new();
    for e in std::fs::read_dir("/proc").unwrap().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        if pid == std::process::id() {
            continue;
        }
        let Ok(env) = std::fs::read(e.path().join("environ")) else {
            continue;
        };
        if env.split(|b| *b == 0).any(|kv| kv == entry.as_bytes()) && pid_running(pid) {
            out.push(pid);
        }
    }
    out
}

pub fn pid_running(pid: u32) -> bool {
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    stat.rsplit_once(')')
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .is_some_and(|st| st != "Z" && st != "X")
}

/// Socket inodes held open by `pid`.
pub fn socket_inodes(pid: u32) -> Vec<u64> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
        return out;
    };
    for fd in rd.flatten() {
        if let Ok(target) = std::fs::read_link(fd.path()) {
            let t = target.to_string_lossy();
            if let Some(n) = t.strip_prefix("socket:[").and_then(|s| s.strip_suffix(']')) {
                if let Ok(n) = n.parse() {
                    out.push(n);
                }
            }
        }
    }
    out
}

/// Inodes of every inet (TCP/UDP/raw, v4/v6) socket on the host.
pub fn inet_inodes() -> std::collections::HashSet<u64> {
    let mut set = std::collections::HashSet::new();
    for f in ["tcp", "tcp6", "udp", "udp6", "raw", "raw6"] {
        let Ok(text) = std::fs::read_to_string(format!("/proc/net/{f}")) else {
            continue;
        };
        for line in text.lines().skip(1) {
            if let Some(n) = line.split_whitespace().nth(9).and_then(|s| s.parse().ok()) {
                set.insert(n);
            }
        }
    }
    set
}

/// `(inode, listening, path)` for every unix socket on the host.
pub fn unix_sockets() -> Vec<(u64, bool, String)> {
    let text = std::fs::read_to_string("/proc/net/unix").unwrap_or_default();
    text.lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 7 {
                return None;
            }
            let flags = u32::from_str_radix(f[3], 16).ok()?;
            Some((
                f[6].parse().ok()?,
                flags & 0x10000 != 0,
                f.get(7).copied().unwrap_or("").to_string(),
            ))
        })
        .collect()
}

pub fn signal(pid: u32, sig: rustix::process::Signal) {
    let p = rustix::process::Pid::from_raw(i32::try_from(pid).unwrap()).unwrap();
    rustix::process::kill_process(p, sig).unwrap();
}

/// The private directory of `c`'s accessibility bus, from its address.
pub fn bus_dir(c: &Computer) -> PathBuf {
    let addr = c.a11y_address().unwrap();
    let sock = PathBuf::from(addr.strip_prefix("unix:path=").unwrap());
    // <dir>/run/at-spi/bus
    sock.parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

/// The environment entry that marks every process of `c`'s bus.
pub fn bus_marker(c: &Computer) -> String {
    format!("XDG_RUNTIME_DIR={}", bus_dir(c).join("run").display())
}

/// The pid of the accessibility bus `dbus-daemon` of `c`.
pub fn a11y_daemon_pid(c: &Computer) -> u32 {
    procs_with_env(&bus_marker(c))
        .into_iter()
        .find(|p| {
            std::fs::read(format!("/proc/{p}/cmdline"))
                .map(|b| String::from_utf8_lossy(&b).contains("accessibility.conf"))
                .unwrap_or(false)
        })
        .expect("the accessibility bus daemon")
}

/// Every running process whose command line or environment mentions `needle` (a path unique to a
/// test). After a teardown there must be none.
pub fn procs_mentioning(needle: &str) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir("/proc").unwrap().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        if pid == std::process::id() || !pid_running(pid) {
            continue;
        }
        for file in ["cmdline", "environ"] {
            if let Ok(bytes) = std::fs::read(e.path().join(file)) {
                if String::from_utf8_lossy(&bytes).contains(needle) {
                    let cmd = std::fs::read(e.path().join("cmdline")).unwrap_or_default();
                    out.push((pid, String::from_utf8_lossy(&cmd).replace('\0', " ")));
                    break;
                }
            }
        }
    }
    out
}

impl Stack {
    /// Starts the fixture with extra environment entries on the workload spec.
    pub fn start_app_env(&self, c: &Computer, name: &str, env: &[(&str, &str)]) -> App {
        let sd = self.session_dir(c);
        let script = sd.join("home").join("a11y_fixture.py");
        std::fs::copy(fixture_script(), &script).unwrap();
        let state = sd.join("tmp").join(format!("{name}.json"));
        let mut spec = WorkloadSpec::new(
            PYTHON,
            &[
                script.to_str().unwrap(),
                "--name",
                name,
                "--state",
                state.to_str().unwrap(),
            ],
        );
        spec.env = env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let id = c.exec(&spec).unwrap();
        let app = App {
            name: name.to_string(),
            state,
            workload: id.0,
            beacon: None,
        };
        let end = Instant::now() + Duration::from_secs(20);
        while !app.state.exists() {
            assert!(Instant::now() < end, "the fixture did not start");
            std::thread::sleep(Duration::from_millis(50));
        }
        app
    }
}
