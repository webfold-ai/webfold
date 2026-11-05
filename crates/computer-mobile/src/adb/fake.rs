//! A strict fake adb server.
//!
//! It speaks the adb smart-socket protocol on a loopback port and **validates every request**: a
//! request outside the typed vocabulary ([`crate::adb::AdbCmd`]) is answered `FAIL`, never executed, and
//! recorded in [`Log::rejected`]. Tests assert that log stays empty for everything the platform
//! sends, and that hostile input never produces an accepted request that differs from what was
//! intended.
//!
//! [`SimpleAndroid`] is a small device behind it: a display that rotates, a boot flag, network
//! switches, and a record of what was installed, pushed and opened.

use crate::adb::b64;
use crate::adb::cmd::{AdbCmd, PushTarget, Stdin, SvcTarget};
use crate::Rotation;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// The device behind the fake server.
pub trait FakeAndroid: Send + Sync + 'static {
    /// The serial `host:transport:` must name.
    fn serial(&self) -> String;

    /// Runs a command from the vocabulary. `stdin` is the URL line or the streamed bytes. The
    /// reply is what the command prints; an `Err` is printed as a shell error would be.
    fn run(&self, cmd: &AdbCmd, stdin: &[u8]) -> Result<Vec<u8>, String>;

    /// Whether the device has the abstract socket `name` (without `localabstract:`).
    fn has_abstract_socket(&self, _name: &str) -> bool {
        false
    }

    /// Takes over a connection to the device's abstract socket `name` (without `localabstract:`).
    /// Returns false when there is none.
    fn abstract_socket(&self, _name: &str, _stream: TcpStream) -> bool {
        false
    }
}

/// What the server saw.
#[derive(Debug, Default)]
pub struct Log {
    /// Service strings accepted and run.
    pub accepted: Vec<String>,
    /// Requests refused, with the reason. Must stay empty for anything the platform sends.
    pub rejected: Vec<(String, String)>,
}

/// A running fake adb server.
pub struct FakeAdbServer {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    log: Arc<Mutex<Log>>,
    thread: Option<JoinHandle<()>>,
}

const MAX_REQUEST: usize = 4096;
const MAX_STREAM: u64 = 64 * 1024 * 1024;

fn hex_len(s: &mut TcpStream) -> Option<usize> {
    let mut b = [0u8; 4];
    s.read_exact(&mut b).ok()?;
    let t = std::str::from_utf8(&b).ok()?;
    if !t
        .bytes()
        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    {
        return None;
    }
    usize::from_str_radix(t, 16).ok()
}

fn read_request(s: &mut TcpStream) -> Result<String, String> {
    let n = hex_len(s).ok_or("bad length prefix")?;
    if n == 0 || n > MAX_REQUEST {
        return Err("request length out of range".into());
    }
    let mut p = vec![0u8; n];
    s.read_exact(&mut p).map_err(|e| e.to_string())?;
    String::from_utf8(p).map_err(|_| "request is not utf-8".to_string())
}

fn okay(s: &mut TcpStream) {
    let _ = s.write_all(b"OKAY");
}

fn fail(s: &mut TcpStream, msg: &str) {
    let m = &msg[..msg.len().min(200)];
    let _ = s.write_all(format!("FAIL{:04x}{m}", m.len()).as_bytes());
}

fn serve(mut s: TcpStream, dev: Arc<dyn FakeAndroid>, log: Arc<Mutex<Log>>) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(10)));
    let reject = |s: &mut TcpStream, req: &str, why: &str| {
        log.lock()
            .unwrap_or_else(|p| p.into_inner())
            .rejected
            .push((req.to_string(), why.to_string()));
        fail(s, "not in the command vocabulary");
    };
    let first = match read_request(&mut s) {
        Ok(r) => r,
        Err(e) => {
            log.lock()
                .unwrap_or_else(|p| p.into_inner())
                .rejected
                .push((String::new(), e));
            return;
        }
    };
    if first == "host:version" {
        okay(&mut s);
        let _ = s.write_all(b"00040029");
        return;
    }
    let Some(serial) = first.strip_prefix("host:transport:") else {
        return reject(
            &mut s,
            &first,
            "only host:version and host:transport are served",
        );
    };
    if serial != dev.serial() {
        return fail(&mut s, "device not found");
    }
    okay(&mut s);
    let service = match read_request(&mut s) {
        Ok(r) => r,
        Err(e) => {
            log.lock()
                .unwrap_or_else(|p| p.into_inner())
                .rejected
                .push((String::new(), e));
            return;
        }
    };
    if let Some(name) = service.strip_prefix("localabstract:") {
        if !dev.has_abstract_socket(name) {
            return reject(&mut s, &service, "no such abstract socket");
        }
        okay(&mut s);
        let Ok(clone) = s.try_clone() else { return };
        if dev.abstract_socket(name, clone) {
            log.lock()
                .unwrap_or_else(|p| p.into_inner())
                .accepted
                .push(service.clone());
        }
        return;
    }
    // The URL script's stdin is part of the command; read it before parsing.
    let url_script = service == crate::adb::cmd::URL_SERVICE;
    let mut stdin: Vec<u8> = Vec::new();
    let parsed = if url_script {
        okay(&mut s);
        let mut b = [0u8; 1];
        while stdin.len() < 8192 {
            if s.read_exact(&mut b).is_err() {
                break;
            }
            stdin.push(b[0]);
            if b[0] == b'\n' {
                break;
            }
        }
        AdbCmd::parse_service(&service, &stdin)
    } else {
        AdbCmd::parse_service(&service, b"")
    };
    let cmd = match parsed {
        Ok(c) => c,
        Err(e) => {
            if url_script {
                let _ = s.shutdown(Shutdown::Both);
                log.lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .rejected
                    .push((service, e.0.to_string()));
            } else {
                reject(&mut s, &service, e.0);
            }
            return;
        }
    };
    if !url_script {
        okay(&mut s);
    }
    if let Stdin::Stream(n) = cmd.request().stdin {
        if n > MAX_STREAM {
            return reject(&mut s, &service, "stream too large");
        }
        let mut buf = vec![0u8; n as usize];
        if s.read_exact(&mut buf).is_err() {
            return;
        }
        stdin = buf;
    }
    log.lock()
        .unwrap_or_else(|p| p.into_inner())
        .accepted
        .push(service);
    let out = match dev.run(&cmd, &stdin) {
        Ok(o) => o,
        Err(m) => format!("{m}\n").into_bytes(),
    };
    let _ = s.write_all(&out);
    let _ = s.shutdown(Shutdown::Both);
}

impl FakeAdbServer {
    /// Starts a server for `dev` on a loopback port.
    pub fn start(dev: Arc<dyn FakeAndroid>) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let log = Arc::new(Mutex::new(Log::default()));
        let (stop2, log2) = (stop.clone(), log.clone());
        let thread = std::thread::Builder::new()
            .name("fake-adb".into())
            .spawn(move || {
                for conn in listener.incoming() {
                    if stop2.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(conn) = conn else { continue };
                    let (dev, log) = (dev.clone(), log2.clone());
                    let _ = std::thread::Builder::new()
                        .name("fake-adb-conn".into())
                        .spawn(move || serve(conn, dev, log));
                }
            })?;
        Ok(Self {
            addr,
            stop,
            log,
            thread: Some(thread),
        })
    }

    /// Where it listens.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Service strings accepted so far.
    pub fn accepted(&self) -> Vec<String> {
        self.log
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .accepted
            .clone()
    }

    /// Requests refused so far, with the reason.
    pub fn rejected(&self) -> Vec<(String, String)> {
        self.log
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .rejected
            .clone()
    }
}

impl Drop for FakeAdbServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn socket_matches(pattern: &str, name: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => name.starts_with(prefix),
        None => pattern == name,
    }
}

type SocketHandler = Arc<dyn Fn(TcpStream) + Send + Sync>;

/// A small simulated device for the fake server.
pub struct SimpleAndroid {
    state: Mutex<SimpleState>,
    sockets: Mutex<Vec<(String, SocketHandler)>>,
}

/// What [`SimpleAndroid`] holds.
#[derive(Debug)]
pub struct SimpleState {
    /// Natural (rotation 0) size, which `wm size` changes.
    pub natural: (u16, u16),
    /// The size `wm size reset` returns to.
    pub physical: (u16, u16),
    /// Density.
    pub dpi: u16,
    /// `sys.boot_completed`.
    pub booted: bool,
    /// Current rotation.
    pub rotation: Rotation,
    /// Wi-Fi on.
    pub wifi: bool,
    /// Mobile data on.
    pub data: bool,
    /// Every command run, in order.
    pub ran: Vec<AdbCmd>,
    /// URLs opened (decoded from the script's stdin).
    pub urls: Vec<String>,
    /// APK byte counts installed.
    pub installs: Vec<usize>,
    /// Files pushed: target and bytes.
    pub pushed: Vec<(PushTarget, Vec<u8>)>,
    /// The hierarchy `uiautomator dump` writes to the dump file.
    pub dump_output: String,
    /// What `uiautomator dump` prints on its terminal instead of writing (for example
    /// "ERROR: could not get idle state."); the dump file is then left as it was.
    pub dump_message: Option<String>,
    /// The hierarchy `TreeDump` writes, when it differs from `dump_output`.
    pub tree_dump_output: Option<String>,
    /// What `TreeDump` prints (`TAPFLOW_UIDUMP_UNSUPPORTED ...`, `ERROR ...`) instead of writing.
    pub tree_dump_message: Option<String>,
    /// The dump file's content.
    pub dump_file: String,
    /// A wrong answer for the Wi-Fi read-back.
    pub wifi_readback_lies: bool,
}

impl SimpleAndroid {
    /// A booted 1080x2400 device.
    pub fn new(natural: (u16, u16)) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(SimpleState {
                natural,
                physical: natural,
                dpi: 420,
                booted: true,
                rotation: Rotation::default(),
                wifi: true,
                data: true,
                ran: Vec::new(),
                urls: Vec::new(),
                installs: Vec::new(),
                pushed: Vec::new(),
                dump_output: String::new(),
                dump_message: None,
                tree_dump_output: None,
                tree_dump_message: None,
                dump_file: String::new(),
                wifi_readback_lies: false,
            }),
            sockets: Mutex::new(Vec::new()),
        })
    }

    /// Edits the state.
    pub fn with<R>(&self, f: impl FnOnce(&mut SimpleState) -> R) -> R {
        f(&mut self.state.lock().unwrap_or_else(|p| p.into_inner()))
    }

    /// Registers a handler for an abstract socket.
    pub fn on_socket(&self, name: &str, h: impl Fn(TcpStream) + Send + Sync + 'static) {
        self.sockets
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push((name.to_string(), Arc::new(h)));
    }

    fn size(s: &SimpleState) -> (u16, u16) {
        if s.rotation.is_landscape_turn() {
            (s.natural.1, s.natural.0)
        } else {
            s.natural
        }
    }
}

impl FakeAndroid for SimpleAndroid {
    fn serial(&self) -> String {
        "emulator-5554".into()
    }

    fn run(&self, cmd: &AdbCmd, stdin: &[u8]) -> Result<Vec<u8>, String> {
        let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
        s.ran.push(cmd.clone());
        let text = |t: String| Ok(t.into_bytes());
        match cmd {
            AdbCmd::BootCompleted => text(format!("{}\n", u8::from(s.booted))),
            AdbCmd::WmSizeGet => text(format!("Physical size: {}x{}\n", s.natural.0, s.natural.1)),
            AdbCmd::WmDensityGet => text(format!("Physical density: {}\n", s.dpi)),
            AdbCmd::WmSizeSet { .. }
            | AdbCmd::WmSizeReset
            | AdbCmd::WmDensitySet { .. }
            | AdbCmd::WmDensityReset => Ok(vec![]),
            AdbCmd::UserRotationLock(r) => {
                s.rotation = *r;
                Ok(vec![])
            }
            AdbCmd::UserRotationGet => text(format!("{}\n", s.rotation.quarter_turns())),
            AdbCmd::Screencap => {
                let (w, h) = Self::size(&s);
                let mut out = Vec::new();
                for n in [u32::from(w), u32::from(h), 1u32, 0u32] {
                    out.extend_from_slice(&n.to_le_bytes());
                }
                // A diagonal ramp, so a test can tell a frame from noise.
                for y in 0..usize::from(h) {
                    for x in 0..usize::from(w) {
                        out.extend_from_slice(&[
                            (x % 256) as u8,
                            (y % 256) as u8,
                            (s.rotation.quarter_turns() * 60),
                            255,
                        ]);
                    }
                }
                Ok(out)
            }
            AdbCmd::UiautomatorDump => match s.dump_message.clone() {
                Some(m) => text(format!("{m}\n")),
                None => {
                    s.dump_file = s.dump_output.clone();
                    text("UI hierchary dumped to: /data/local/tmp/tc-dump.xml\n".into())
                }
            },
            AdbCmd::CatDump => text(s.dump_file.clone()),
            AdbCmd::AppProcess { class, .. } => match class {
                crate::adb::cmd::AppClass::TreeDump => match s.tree_dump_message.clone() {
                    Some(m) => text(format!("{m}\n")),
                    None => {
                        s.dump_file = s
                            .tree_dump_output
                            .clone()
                            .unwrap_or_else(|| s.dump_output.clone());
                        Ok(vec![])
                    }
                },
                _ => Ok(vec![]),
            },
            AdbCmd::OpenUrl(u) => {
                // The script's stdin must decode to the URL the command carries.
                let line = std::str::from_utf8(stdin)
                    .map_err(|_| "bad stdin")?
                    .trim_end();
                let got = b64::decode(line).ok_or("bad base64")?;
                if got != u.as_str().as_bytes() {
                    return Err("url mismatch".into());
                }
                s.urls.push(u.as_str().to_string());
                Ok(vec![])
            }
            AdbCmd::InstallStream { .. } => {
                s.installs.push(stdin.len());
                text("Success\n".into())
            }
            AdbCmd::PmClear(_) => text("Success\n".into()),
            AdbCmd::Svc { target, enable } => {
                match target {
                    SvcTarget::Wifi => s.wifi = *enable,
                    SvcTarget::Data => s.data = *enable,
                }
                Ok(vec![])
            }
            AdbCmd::WifiStatus => {
                let on = s.wifi != s.wifi_readback_lies;
                text(format!(
                    "Wifi is {}\n",
                    if on { "enabled" } else { "disabled" }
                ))
            }
            AdbCmd::MobileDataGet => text(format!("{}\n", u8::from(s.data))),
            AdbCmd::Push { target, .. } => {
                s.pushed.push((*target, stdin.to_vec()));
                Ok(vec![])
            }
        }
    }

    fn has_abstract_socket(&self, name: &str) -> bool {
        self.sockets
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .any(|(n, _)| socket_matches(n, name))
    }

    fn abstract_socket(&self, name: &str, stream: TcpStream) -> bool {
        let h = self
            .sockets
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .find(|(n, _)| socket_matches(n, name))
            .map(|(_, h)| h.clone());
        match h {
            Some(h) => {
                let _ = std::thread::Builder::new()
                    .name("fake-abstract".into())
                    .spawn(move || h(stream));
                true
            }
            None => false,
        }
    }
}
