#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The toolkits the Computer accessibility tests run real applications in, and how to start each
//! one inside a Computer's hardening.

use super::*;
use computer_session::{ComputerSpec, Hardening};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toolkit {
    Gtk3,
    Gtk4,
    Qt5,
    Qt6,
    Chromium,
    Electron,
}

pub const ALL: [Toolkit; 6] = [
    Toolkit::Gtk3,
    Toolkit::Gtk4,
    Toolkit::Qt5,
    Toolkit::Qt6,
    Toolkit::Chromium,
    Toolkit::Electron,
];

/// Role names the accessibility tree uses for the fixture's widgets in this toolkit.
pub struct Roles {
    pub button: &'static str,
    pub entry: &'static str,
    pub check: &'static str,
    pub slider: &'static str,
}

fn module_ok(py: &str) -> bool {
    std::process::Command::new(PYTHON)
        .args(["-c", py])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// The Chromium that Playwright installed, if any.
pub fn chromium_binary() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("CHROMIUM_BIN") {
        return Some(PathBuf::from(p)).filter(|p| p.is_file());
    }
    let root = Path::new("/opt/pw-browsers");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("chromium-"))
        })
        .collect();
    dirs.sort();
    dirs.pop()
        .map(|d| d.join("chrome-linux/chrome"))
        .filter(|p| p.is_file())
}

/// An Electron binary (`ELECTRON_BIN`, or the one installed under /home/user/electron-lab).
pub fn electron_binary() -> Option<PathBuf> {
    let p = std::env::var("ELECTRON_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from("/home/user/electron-lab/node_modules/electron/dist/electron")
        });
    p.is_file().then_some(p)
}

impl Toolkit {
    pub fn name(self) -> &'static str {
        match self {
            Toolkit::Gtk3 => "GTK 3",
            Toolkit::Gtk4 => "GTK 4",
            Toolkit::Qt5 => "Qt 5",
            Toolkit::Qt6 => "Qt 6",
            Toolkit::Chromium => "Chromium",
            Toolkit::Electron => "Electron",
        }
    }

    pub fn roles(self) -> Roles {
        match self {
            Toolkit::Gtk3 | Toolkit::Gtk4 | Toolkit::Qt5 | Toolkit::Qt6 => Roles {
                button: "button",
                entry: "text",
                check: "check box",
                slider: "slider",
            },
            Toolkit::Chromium | Toolkit::Electron => Roles {
                button: "button",
                entry: "entry",
                check: "check box",
                slider: "slider",
            },
        }
    }

    /// `Ok` when this host can run the toolkit, otherwise why not.
    pub fn available(self) -> Result<(), String> {
        prerequisites()?;
        let missing = |what: &str| Err(format!("{} is not installed ({what})", self.name()));
        match self {
            Toolkit::Gtk3 => Ok(()),
            Toolkit::Gtk4 => {
                if module_ok(
                    "import gi; gi.require_version('Gtk','4.0'); from gi.repository import Gtk",
                ) {
                    Ok(())
                } else {
                    missing("python3-gi, gir1.2-gtk-4.0")
                }
            }
            Toolkit::Qt5 => {
                if module_ok("import PyQt5.QtWidgets") {
                    Ok(())
                } else {
                    missing("python3-pyqt5")
                }
            }
            Toolkit::Qt6 => {
                if module_ok("import PyQt6.QtWidgets") {
                    Ok(())
                } else {
                    missing("python3-pyqt6")
                }
            }
            Toolkit::Chromium => chromium_binary().map(|_| ()).ok_or_else(|| {
                "Chromium is not installed (/opt/pw-browsers or CHROMIUM_BIN)".into()
            }),
            Toolkit::Electron => electron_binary()
                .map(|_| ())
                .ok_or_else(|| "Electron is not installed (ELECTRON_BIN)".into()),
        }
    }

    /// The Computer spec this toolkit needs: what its hardened workload must be allowed beyond the
    /// default (see docs/computers/a11y.md, "Toolkits").
    pub fn adjust_spec(self, spec: &mut ComputerSpec) {
        let h: &mut Hardening = &mut spec.hardening;
        match self {
            Toolkit::Chromium | Toolkit::Electron => {
                let bin = match self {
                    Toolkit::Chromium => chromium_binary(),
                    _ => electron_binary(),
                };
                if let Some(dir) = bin.as_ref().and_then(|b| b.parent()) {
                    h.extra_exec_paths.push(dir.to_path_buf());
                }
                // Chromium reads /proc/self (crashpad lists /proc/self/fd, base::SysInfo reads
                // /proc/meminfo and /proc/cpuinfo) and /sys/devices/system/cpu.
                h.extra_read_paths.push(PathBuf::from("/proc"));
                h.extra_read_paths.push(PathBuf::from("/sys"));
            }
            _ => {}
        }
    }

    /// Per-workload limits: a browser reserves terabytes of address space (V8's pointer cage) and
    /// runs hundreds of threads.
    pub fn adjust_workload(self, w: &mut WorkloadSpec) {
        if matches!(self, Toolkit::Chromium | Toolkit::Electron) {
            w.limits.address_space_bytes = u64::MAX;
            w.limits.processes = 4096;
            w.limits.open_files = 4096;
        }
    }
}

/// A listener the web fixtures report their state to (`navigator.sendBeacon`), standing in for
/// the state file the other fixtures write.
pub struct Beacon {
    pub port: u16,
    pub state: Arc<Mutex<serde_json::Value>>,
    stop: Arc<AtomicBool>,
}

impl Beacon {
    pub fn start() -> Beacon {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new(Mutex::new(serde_json::Value::Null));
        let stop = Arc::new(AtomicBool::new(false));
        let (st, sp) = (state.clone(), stop.clone());
        std::thread::spawn(move || {
            while !sp.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut conn, _)) => {
                        conn.set_nonblocking(false).ok();
                        conn.set_read_timeout(Some(Duration::from_secs(2))).ok();
                        let mut buf = Vec::new();
                        let mut chunk = [0u8; 4096];
                        let body = loop {
                            let n = conn.read(&mut chunk).unwrap_or(0);
                            if n == 0 {
                                break None;
                            }
                            buf.extend_from_slice(&chunk[..n]);
                            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                let head = String::from_utf8_lossy(&buf[..pos]).to_lowercase();
                                let want: usize = head
                                    .lines()
                                    .find_map(|l| l.strip_prefix("content-length:"))
                                    .and_then(|v| v.trim().parse().ok())
                                    .unwrap_or(0);
                                if buf.len() >= pos + 4 + want {
                                    break Some(buf[pos + 4..pos + 4 + want].to_vec());
                                }
                            }
                        };
                        if let Some(b) = body {
                            if let Ok(v) = serde_json::from_slice(&b) {
                                *st.lock().unwrap() = v;
                            }
                        }
                        let _ =
                            conn.write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n");
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        });
        Beacon { port, state, stop }
    }
}

impl Drop for Beacon {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Stack {
    /// A Computer with an accessibility bus, set up for `tk` (and a window manager if asked).
    pub fn computer_for(&self, tk: Toolkit, tenant_name: &str) -> Computer {
        let mut spec = self.spec(true);
        tk.adjust_spec(&mut spec);
        self.mgr.create(&tenant(tenant_name), &spec, None).unwrap()
    }

    /// Starts the fixture application written with `tk` inside `c`. Returns once it reports state.
    pub fn start_toolkit(&self, c: &Computer, tk: Toolkit, name: &str, rows: usize) -> App {
        let sd = self.session_dir(c);
        let home = sd.join("home");
        let copy = |from: &Path, to: &str| -> PathBuf {
            let dst = home.join(to);
            std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
            std::fs::copy(from, &dst).unwrap();
            dst
        };
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixture");
        let state = sd.join("tmp").join(format!("{name}.json"));
        let mut beacon = None;
        let wayland = self.wm == computer_session::WindowManager::Sway;
        let ozone = |args: &mut Vec<String>| {
            if wayland {
                args.push("--ozone-platform=wayland".to_string());
            }
        };
        let mut w = match tk {
            Toolkit::Gtk3 => {
                let script = copy(&fixtures.join("a11y_fixture.py"), "a11y_fixture.py");
                let mut a = vec![
                    script.to_str().unwrap().to_string(),
                    "--name".into(),
                    name.into(),
                ];
                a.extend(["--state".into(), state.to_str().unwrap().into()]);
                if rows > 0 {
                    a.extend(["--rows".into(), rows.to_string()]);
                }
                let argv: Vec<&str> = a.iter().map(String::as_str).collect();
                WorkloadSpec::new(PYTHON, &argv)
            }
            Toolkit::Gtk4 => {
                let script = copy(&fixtures.join("gtk4_fixture.py"), "gtk4_fixture.py");
                let mut a = vec![
                    script.to_str().unwrap().to_string(),
                    "--name".into(),
                    name.into(),
                ];
                a.extend(["--state".into(), state.to_str().unwrap().into()]);
                if rows > 0 {
                    a.extend(["--rows".into(), rows.to_string()]);
                }
                let argv: Vec<&str> = a.iter().map(String::as_str).collect();
                WorkloadSpec::new(PYTHON, &argv)
            }
            Toolkit::Qt5 | Toolkit::Qt6 => {
                let script = copy(&fixtures.join("qt_fixture.py"), "qt_fixture.py");
                let q = if tk == Toolkit::Qt5 { "5" } else { "6" };
                let mut a = vec![
                    script.to_str().unwrap().to_string(),
                    "--qt".into(),
                    q.into(),
                    "--name".into(),
                    name.into(),
                    "--state".into(),
                    state.to_str().unwrap().into(),
                ];
                if rows > 0 {
                    a.extend(["--rows".into(), rows.to_string()]);
                }
                let argv: Vec<&str> = a.iter().map(String::as_str).collect();
                WorkloadSpec::new(PYTHON, &argv)
            }
            Toolkit::Chromium => {
                let page = copy(&fixtures.join("page.html"), "page.html");
                let b = Beacon::start();
                let url = format!("file://{}?port={}&rows={rows}", page.display(), b.port);
                beacon = Some(b);
                let profile = home.join("profile");
                let args = [
                    // Chromium's own sandbox needs user namespaces, which the Computer's seccomp
                    // forbids on purpose; the Computer's confinement wraps the whole browser.
                    "--no-sandbox".to_string(),
                    "--disable-dev-shm-usage".into(),
                    "--disable-gpu".into(),
                    "--disable-crash-reporter".into(),
                    "--force-renderer-accessibility".into(),
                    "--no-first-run".into(),
                    "--no-default-browser-check".into(),
                    format!("--user-data-dir={}", profile.display()),
                    format!("--app={url}"),
                ];
                let mut args = args.to_vec();
                ozone(&mut args);
                let argv: Vec<&str> = args.iter().map(String::as_str).collect();
                let bin = chromium_binary().unwrap();
                WorkloadSpec::new(bin.to_str().unwrap(), &argv)
            }
            Toolkit::Electron => {
                copy(&fixtures.join("page.html"), "app/page.html");
                copy(&fixtures.join("electron/main.js"), "app/main.js");
                copy(&fixtures.join("electron/package.json"), "app/package.json");
                let b = Beacon::start();
                let args = [
                    "--no-sandbox".to_string(),
                    "--disable-dev-shm-usage".into(),
                    "--disable-gpu".into(),
                    "--disable-crash-reporter".into(),
                    "--force-renderer-accessibility".into(),
                    format!("--user-data-dir={}", home.join("profile").display()),
                    home.join("app").to_str().unwrap().to_string(),
                    "--port".into(),
                    b.port.to_string(),
                    "--rows".into(),
                    rows.to_string(),
                    "--title".into(),
                    name.into(),
                ];
                let mut args = args.to_vec();
                ozone(&mut args);
                beacon = Some(b);
                let argv: Vec<&str> = args.iter().map(String::as_str).collect();
                let bin = electron_binary().unwrap();
                WorkloadSpec::new(bin.to_str().unwrap(), &argv)
            }
        };
        if wayland {
            let runtime = computer_session::wm::wayland_runtime_dir(&self.root, c.id());
            w.env.push((
                "XDG_RUNTIME_DIR".into(),
                runtime.to_string_lossy().into_owned(),
            ));
            w.env.push((
                "WAYLAND_DISPLAY".into(),
                computer_session::wm::WAYLAND_SOCKET.into(),
            ));
            match tk {
                Toolkit::Gtk3 | Toolkit::Gtk4 => {
                    w.env.push(("GDK_BACKEND".into(), "wayland".into()))
                }
                Toolkit::Qt5 | Toolkit::Qt6 => {
                    w.env.push(("QT_QPA_PLATFORM".into(), "wayland".into()))
                }
                _ => {}
            }
        }
        tk.adjust_workload(&mut w);
        // The GUI toolkits that register under the --name they were given are started through the
        // backend's registration check: an application that does not show on the bus is restarted
        // there (bounded, logged), not here.
        let id = if matches!(
            tk,
            Toolkit::Gtk3 | Toolkit::Gtk4 | Toolkit::Qt5 | Toolkit::Qt6
        ) {
            let (id, starts) = computer_session::a11y::exec_until_registered(
                c,
                &w,
                name,
                computer_session::a11y::RegistrationPolicy::default(),
            )
            .unwrap_or_else(|e| panic!("{}: {e}", tk.name()));
            if starts > 1 {
                eprintln!(
                    "{}: registered on start {starts} (the backend restarted it)",
                    tk.name()
                );
            }
            id
        } else {
            c.exec(&w).unwrap()
        };
        let app = App {
            name: name.to_string(),
            state,
            workload: id.0,
            beacon,
        };
        let end = Instant::now() + Duration::from_secs(60);
        while app.state().is_null() {
            assert!(
                Instant::now() < end,
                "{} did not start (no state reported); workloads: {:?}",
                tk.name(),
                c.status().workloads
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        app
    }
}
