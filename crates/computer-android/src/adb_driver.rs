//! A driver for any Android device or emulator that adb can reach.
//!
//! Everything it sends is a variant of `computer_mobile::adb::AdbCmd`, so no text from a caller reaches the
//! device's shell. Frames come from `screencap` (phase P1; the H.264 path through scrcpy's video
//! socket is a later phase), input goes over scrcpy's control socket, the control plane is a few
//! typed commands with read-backs, and the UI tree comes from the `uiautomator`/`TreeDump` dumpers
//! behind `computer-mobile::perception`'s per-device serialised source.
//!
//! **Never run against a real device or emulator.** It is exercised against `computer-mobile::adb`'s strict
//! fake server and `computer-mobile::scrcpy`'s fake server; the gated real-device test is listed in
//! `docs/desktop/computers/mobile.md` and has not been run.

use crate::driver::{DeviceDriver, DeviceHandle, DriverError, Isolation};
use computer_display::{Damage, FrameSource, Rect, SourceError};
use computer_mobile::adb::{
    parse, AdbClient, AdbCmd, AdbError, AppClass, ClientConfig, PushTarget, SafeArg, SvcTarget,
    DUMP_FILE,
};
use computer_mobile::perception::{DumpMode, DumpRunner, DumpSource};
use computer_mobile::scrcpy::launch::{Scid, ServerOptions};
use computer_mobile::scrcpy::session;
use computer_mobile::scrcpy::sink::ScrcpyTouchSink;
use computer_mobile::{
    ApkDigest, DeviceCtl, DeviceError, DeviceOp, DeviceReceipt, DisplayInfo, NetworkState, Profile,
    Rotation, TreeError, UiTreeSource,
};
use computer_session::ComputerId;
use computer_takeover::input::TouchSink;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Cursor;
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Where the platform's APKs live, by digest. An install names a digest, never a path.
pub trait ApkStore: Send + Sync {
    /// The APK with this SHA-256, if the store has it.
    fn get(&self, digest: &ApkDigest) -> Option<Vec<u8>>;
}

/// An in-memory store (tests, and small deployments).
#[derive(Default)]
pub struct MemoryApkStore(Mutex<HashMap<ApkDigest, Vec<u8>>>);

impl MemoryApkStore {
    /// Stores `bytes` and returns their digest.
    pub fn add(&self, bytes: Vec<u8>) -> ApkDigest {
        let d = ApkDigest(Sha256::digest(&bytes).into());
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(d, bytes);
        d
    }
}

impl ApkStore for MemoryApkStore {
    fn get(&self, d: &ApkDigest) -> Option<Vec<u8>> {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(d)
            .cloned()
    }
}

/// What the driver needs to reach and set up a device.
pub struct AdbConfig {
    /// The adb server (started separately with a pinned adb binary).
    pub server: SocketAddr,
    /// The device's serial.
    pub serial: String,
    /// The scrcpy 3.3 server jar, as fetched and digest-pinned by the platform. Pushed at boot.
    pub scrcpy_jar: Vec<u8>,
    /// The `TreeDump` helper jar, when the platform built one (`computer-mobile::perception`'s script).
    pub uidump_jar: Option<Vec<u8>>,
    /// The APK store.
    pub apks: Arc<dyn ApkStore>,
    /// What isolation this device sits in, reported verbatim.
    pub isolation: Isolation,
    /// How long to wait for `sys.boot_completed`.
    pub boot_wait: Duration,
    /// How long to wait for the scrcpy server's socket.
    pub scrcpy_wait: Duration,
    /// A cached frame is reused for this long.
    pub frame_min_interval: Duration,
}

/// Boots (attaches to) devices over adb.
pub struct AdbDeviceDriver {
    cfg: AdbConfig,
}

impl AdbDeviceDriver {
    /// A driver for the device `cfg` names.
    pub fn new(cfg: AdbConfig) -> Self {
        Self { cfg }
    }
}

/// The display as it is, shared by the frame source (which sees the real frame size), the control
/// plane (which sets the rotation) and the touch sink (which converts every frame with it).
#[derive(Clone)]
struct LiveDisplay(Arc<Mutex<DisplayInfo>>);

impl LiveDisplay {
    fn get(&self) -> DisplayInfo {
        *self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn set_size(&self, w: u16, h: u16) {
        let mut d = self.0.lock().unwrap_or_else(|p| p.into_inner());
        d.width = w;
        d.height = h;
    }
    fn set(&self, d: DisplayInfo) {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) = d;
    }
}

fn adb_err(e: AdbError) -> DeviceError {
    match e {
        AdbError::Io(_) | AdbError::Timeout => DeviceError::Unavailable(e.to_string()),
        other => DeviceError::Failed(other.to_string()),
    }
}

fn reply_err(e: parse::BadReply) -> DeviceError {
    DeviceError::Failed(e.to_string())
}

// ---- frames -----------------------------------------------------------------------------------

struct ScreencapSource {
    client: AdbClient,
    serial: String,
    live: LiveDisplay,
    min_interval: Duration,
    cache: Option<(Instant, parse::Frame)>,
    alive: Arc<AtomicBool>,
}

impl ScreencapSource {
    fn refresh(&mut self) -> Result<(), SourceError> {
        if let Some((at, _)) = &self.cache {
            if at.elapsed() < self.min_interval {
                return Ok(());
            }
        }
        let out = self
            .client
            .run(&self.serial, &AdbCmd::Screencap)
            .map_err(|e| {
                self.alive.store(false, Ordering::SeqCst);
                SourceError(e.to_string())
            })?;
        let frame = parse::screencap(&out).map_err(|e| SourceError(e.to_string()))?;
        // The frame is the truth about the display's size: a rotation the platform did not make
        // (an app forcing landscape) shows up here, and the touch sink converts with it.
        self.live.set_size(frame.width, frame.height);
        self.cache = Some((Instant::now(), frame));
        Ok(())
    }
}

impl FrameSource for ScreencapSource {
    fn size(&mut self) -> Result<(u16, u16), SourceError> {
        self.refresh()?;
        self.cache
            .as_ref()
            .map(|(_, f)| (f.width, f.height))
            .ok_or_else(|| SourceError("no frame".into()))
    }

    /// Serves from the frame `size()` captured: the server asks for the size first, so the two
    /// agree, and a rect that no longer fits (a frame replaced in between) is an error, not a
    /// stretched picture.
    fn grab(&mut self, rect: Rect) -> Result<Vec<u8>, SourceError> {
        let (_, f) = self
            .cache
            .as_ref()
            .ok_or_else(|| SourceError("no frame".into()))?;
        if rect.right() > u32::from(f.width) || rect.bottom() > u32::from(f.height) {
            return Err(SourceError("grab outside the frame".into()));
        }
        let stride = usize::from(f.width) * 4;
        let mut out = Vec::with_capacity(rect.area() * 4);
        for row in 0..usize::from(rect.h) {
            let start = (usize::from(rect.y) + row) * stride + usize::from(rect.x) * 4;
            out.extend_from_slice(&f.bgrx[start..start + usize::from(rect.w) * 4]);
        }
        Ok(out)
    }

    fn damage(&mut self) -> Result<Damage, SourceError> {
        // `screencap` cannot say what changed: the server diffs.
        Ok(Damage::Unknown)
    }
}

// ---- control plane ------------------------------------------------------------------------------

struct AdbCtl {
    client: AdbClient,
    serial: String,
    live: LiveDisplay,
    natural: (u16, u16),
    apks: Arc<dyn ApkStore>,
}

impl AdbCtl {
    fn run(&self, c: &AdbCmd) -> Result<Vec<u8>, DeviceError> {
        self.client.run(&self.serial, c).map_err(adb_err)
    }

    fn frame_size(&self) -> Result<(u16, u16), DeviceError> {
        let out = self.run(&AdbCmd::Screencap)?;
        let f = parse::screencap(&out).map_err(reply_err)?;
        Ok((f.width, f.height))
    }

    fn expected(&self, r: Rotation) -> (u16, u16) {
        if r.is_landscape_turn() {
            (self.natural.1, self.natural.0)
        } else {
            self.natural
        }
    }
}

impl DeviceCtl for AdbCtl {
    fn display(&self) -> Result<DisplayInfo, DeviceError> {
        Ok(self.live.get())
    }

    fn apply(&self, op: &DeviceOp) -> Result<DeviceReceipt, DeviceError> {
        match op {
            DeviceOp::Rotate(r) => {
                self.run(&AdbCmd::UserRotationLock(*r))?;
                let got = parse::user_rotation(&self.run(&AdbCmd::UserRotationGet)?)
                    .map_err(reply_err)?;
                if got != *r {
                    return Err(DeviceError::Unconfirmed);
                }
                // The window manager applies it a moment later: wait for the frame to say so.
                let want = self.expected(*r);
                let deadline = Instant::now() + Duration::from_secs(3);
                loop {
                    if self.frame_size()? == want {
                        break;
                    }
                    if Instant::now() > deadline {
                        return Err(DeviceError::Unconfirmed);
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                let mut d = self.live.get();
                d.width = want.0;
                d.height = want.1;
                d.rotation = *r;
                self.live.set(d);
                Ok(DeviceReceipt::Display(d))
            }
            DeviceOp::Install(digest) => {
                let apk = self.apks.get(digest).ok_or(DeviceError::UnknownApk)?;
                // The store is trusted to be content-addressed; check anyway, because the digest is
                // what the audit records.
                if Sha256::digest(&apk).as_slice() != digest.0 {
                    return Err(DeviceError::UnknownApk);
                }
                let out = self
                    .client
                    .run_with(
                        &self.serial,
                        &AdbCmd::InstallStream {
                            size: apk.len() as u64,
                        },
                        Some(&mut Cursor::new(apk)),
                    )
                    .map_err(adb_err)?;
                if String::from_utf8_lossy(&out).contains("Success") {
                    Ok(DeviceReceipt::Installed)
                } else {
                    Err(DeviceError::Failed(first_line(&out)))
                }
            }
            DeviceOp::OpenUrl(u) => {
                let out = self.run(&AdbCmd::OpenUrl(u.clone()))?;
                if String::from_utf8_lossy(&out).contains("Error") {
                    return Err(DeviceError::Failed(first_line(&out)));
                }
                Ok(DeviceReceipt::UrlOpened)
            }
            DeviceOp::ClearState(p) => {
                let out = self.run(&AdbCmd::PmClear(p.clone()))?;
                if String::from_utf8_lossy(&out).contains("Success") {
                    Ok(DeviceReceipt::StateCleared)
                } else {
                    Err(DeviceError::Failed(first_line(&out)))
                }
            }
            DeviceOp::SetNetwork { offline } => {
                for target in [SvcTarget::Wifi, SvcTarget::Data] {
                    self.run(&AdbCmd::Svc {
                        target,
                        enable: !*offline,
                    })?;
                }
                // Read both back. A toggle the device does not confirm is not a success.
                let wifi = parse::wifi_enabled(&self.run(&AdbCmd::WifiStatus)?);
                let data = parse::mobile_data_enabled(&self.run(&AdbCmd::MobileDataGet)?);
                match (wifi, data) {
                    (Ok(w), Ok(d)) if w == !*offline && d == !*offline => {
                        Ok(DeviceReceipt::Network(NetworkState { offline: *offline }))
                    }
                    _ => Err(DeviceError::Unconfirmed),
                }
            }
        }
    }
}

fn first_line(out: &[u8]) -> String {
    String::from_utf8_lossy(out)
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .collect()
}

// ---- the UI tree ----------------------------------------------------------------------------------

struct AdbDump {
    client: AdbClient,
    serial: String,
    helper: bool,
}

impl DumpRunner for AdbDump {
    fn run(&self, mode: DumpMode) -> Result<String, TreeError> {
        let unavailable = |e: AdbError| TreeError::Unavailable(e.to_string());
        let printed = match mode {
            DumpMode::TreeDump => {
                let args = [DUMP_FILE, "1000"]
                    .iter()
                    .filter_map(|a| SafeArg::new(a))
                    .collect();
                self.client
                    .run(
                        &self.serial,
                        &AdbCmd::AppProcess {
                            class: AppClass::TreeDump,
                            args,
                        },
                    )
                    .map_err(unavailable)?
            }
            DumpMode::Uiautomator => self
                .client
                .run(&self.serial, &AdbCmd::UiautomatorDump)
                .map_err(unavailable)?,
        };
        let printed = String::from_utf8_lossy(&printed).into_owned();
        // A dumper that failed says so on its output and writes no file; do not read a stale one.
        if printed.contains("TAPFLOW_UIDUMP_UNSUPPORTED")
            || printed.trim_start().starts_with("ERROR")
        {
            return Ok(printed);
        }
        let xml = self
            .client
            .run(&self.serial, &AdbCmd::CatDump)
            .map_err(unavailable)?;
        Ok(String::from_utf8_lossy(&xml).into_owned())
    }

    fn has_tree_dump(&self) -> bool {
        self.helper
    }
}

// ---- the handle -------------------------------------------------------------------------------------

struct AdbHandle {
    client: AdbClient,
    serial: String,
    live: LiveDisplay,
    session: Option<session::Session>,
    ctl: Arc<AdbCtl>,
    tree: Arc<dyn UiTreeSource>,
    alive: Arc<AtomicBool>,
    isolation: Isolation,
    frame_min_interval: Duration,
    last_probe: Mutex<Option<Instant>>,
}

impl DeviceHandle for AdbHandle {
    fn display(&self) -> DisplayInfo {
        self.live.get()
    }

    fn frame_source(&self) -> Result<Box<dyn FrameSource>, DriverError> {
        Ok(Box::new(ScreencapSource {
            client: self.client.clone(),
            serial: self.serial.clone(),
            live: self.live.clone(),
            min_interval: self.frame_min_interval,
            cache: None,
            alive: self.alive.clone(),
        }))
    }

    fn touch_sink(&self) -> Result<Box<dyn TouchSink>, DriverError> {
        let s = self
            .session
            .as_ref()
            .ok_or_else(|| DriverError::Failed("the scrcpy session is closed".into()))?;
        let ctl = s
            .control
            .try_clone()
            .map_err(|e| DriverError::Failed(e.to_string()))?;
        // Bounded: a wedged adbd must cost one write timeout, not a hung Computer.
        let _ = ctl.set_write_timeout(Some(Duration::from_millis(500)));
        let live = self.live.clone();
        Ok(Box::new(ScrcpyTouchSink::new(
            ctl,
            Box::new(move || Some(live.get())),
        )))
    }

    fn device_ctl(&self) -> Arc<dyn DeviceCtl> {
        self.ctl.clone()
    }

    fn tree_source(&self) -> Arc<dyn UiTreeSource> {
        self.tree.clone()
    }

    fn is_alive(&mut self) -> bool {
        if !self.alive.load(Ordering::SeqCst) {
            return false;
        }
        let due = {
            let mut last = self.last_probe.lock().unwrap_or_else(|p| p.into_inner());
            let due = last.is_none_or(|t| t.elapsed() > Duration::from_secs(2));
            if due {
                *last = Some(Instant::now());
            }
            due
        };
        if due
            && self
                .client
                .run(&self.serial, &AdbCmd::BootCompleted)
                .is_err()
        {
            self.alive.store(false, Ordering::SeqCst);
        }
        self.alive.load(Ordering::SeqCst)
    }

    fn terminator(&self) -> Arc<dyn Fn() + Send + Sync> {
        let streams: Vec<TcpStream> = self
            .session
            .as_ref()
            .map(|s| {
                [s.server.try_clone(), s.control.try_clone()]
                    .into_iter()
                    .flatten()
                    .collect()
            })
            .unwrap_or_default();
        let alive = self.alive.clone();
        let streams = Mutex::new(streams);
        Arc::new(move || {
            alive.store(false, Ordering::SeqCst);
            for s in streams.lock().unwrap_or_else(|p| p.into_inner()).iter() {
                let _ = s.shutdown(Shutdown::Both);
            }
        })
    }

    fn isolation(&self) -> Isolation {
        self.isolation
    }

    fn destroy(&mut self) {
        self.alive.store(false, Ordering::SeqCst);
        if let Some(s) = self.session.take() {
            let _ = s.control.shutdown(Shutdown::Both);
            let _ = s.server.shutdown(Shutdown::Both);
        }
        // Best-effort hygiene for a device that outlives the Computer: put the screen and the
        // network back. A physical device is wiped by the host agent, which this does not replace.
        for c in [
            AdbCmd::WmSizeReset,
            AdbCmd::WmDensityReset,
            AdbCmd::Svc {
                target: SvcTarget::Wifi,
                enable: true,
            },
            AdbCmd::Svc {
                target: SvcTarget::Data,
                enable: true,
            },
        ] {
            let _ = self.client.run(&self.serial, &c);
        }
    }
}

impl DeviceDriver for AdbDeviceDriver {
    fn name(&self) -> &'static str {
        "adb"
    }

    fn boot(
        &self,
        id: &ComputerId,
        profile: &Profile,
    ) -> Result<Box<dyn DeviceHandle>, DriverError> {
        let cfg = &self.cfg;
        let fail =
            |what: &str, e: &dyn std::fmt::Display| DriverError::Failed(format!("{what}: {e}"));
        let client = AdbClient::new(ClientConfig::local(cfg.server));
        let serial = cfg.serial.clone();

        // 1. Booted.
        let deadline = Instant::now() + cfg.boot_wait;
        loop {
            let out = client.run(&serial, &AdbCmd::BootCompleted);
            if matches!(out.as_ref().map(|o| parse::boot_completed(o)), Ok(Ok(true))) {
                break;
            }
            if Instant::now() > deadline {
                return Err(DriverError::Failed(
                    "the device did not finish booting".into(),
                ));
            }
            std::thread::sleep(Duration::from_millis(250));
        }

        // 2. The profile's screen, locked to its orientation.
        let size = parse::wm_size(
            &client
                .run(&serial, &AdbCmd::WmSizeGet)
                .map_err(|e| fail("wm size", &e))?,
        )
        .map_err(|e| fail("wm size", &e))?;
        if size != (profile.width, profile.height) {
            client
                .run(
                    &serial,
                    &AdbCmd::WmSizeSet {
                        w: profile.width,
                        h: profile.height,
                    },
                )
                .map_err(|e| fail("wm size", &e))?;
        }
        let dpi = parse::wm_density(
            &client
                .run(&serial, &AdbCmd::WmDensityGet)
                .map_err(|e| fail("wm density", &e))?,
        )
        .map_err(|e| fail("wm density", &e))?;
        if dpi != profile.dpi {
            client
                .run(&serial, &AdbCmd::WmDensitySet { dpi: profile.dpi })
                .map_err(|e| fail("wm density", &e))?;
        }
        client
            .run(&serial, &AdbCmd::UserRotationLock(profile.rotation_lock))
            .map_err(|e| fail("rotation", &e))?;

        // 3. The helpers, then scrcpy.
        let push = |target: PushTarget, bytes: &[u8]| {
            client
                .run_with(
                    &serial,
                    &AdbCmd::Push {
                        target,
                        size: bytes.len() as u64,
                    },
                    Some(&mut Cursor::new(bytes.to_vec())),
                )
                .map(|_| ())
                .map_err(|e| fail("push", &e))
        };
        push(PushTarget::ScrcpyServer, &cfg.scrcpy_jar)?;
        if let Some(jar) = &cfg.uidump_jar {
            push(PushTarget::UiDump, jar)?;
        }
        let digest = Sha256::digest(id.as_str().as_bytes());
        let scid = Scid::new(
            u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]) & 0x7fff_ffff,
        )
        .ok_or_else(|| DriverError::Failed("scid".into()))?;
        let session = session::connect(
            &client,
            &serial,
            &ServerOptions::control_only(scid),
            cfg.scrcpy_wait,
        )
        .map_err(|e| fail("scrcpy", &e))?;

        // 4. The display as the device reports it now.
        let frame = parse::screencap(
            &client
                .run(&serial, &AdbCmd::Screencap)
                .map_err(|e| fail("screencap", &e))?,
        )
        .map_err(|e| fail("screencap", &e))?;
        let rotation = parse::user_rotation(
            &client
                .run(&serial, &AdbCmd::UserRotationGet)
                .map_err(|e| fail("rotation", &e))?,
        )
        .map_err(|e| fail("rotation", &e))?;
        let live = LiveDisplay(Arc::new(Mutex::new(DisplayInfo {
            width: frame.width,
            height: frame.height,
            rotation,
            dpi: profile.dpi,
        })));
        let alive = Arc::new(AtomicBool::new(true));
        let ctl = Arc::new(AdbCtl {
            client: client.clone(),
            serial: serial.clone(),
            live: live.clone(),
            natural: (profile.width, profile.height),
            apks: cfg.apks.clone(),
        });
        let tree: Arc<dyn UiTreeSource> = Arc::new(DumpSource::new(
            AdbDump {
                client: client.clone(),
                serial: serial.clone(),
                helper: cfg.uidump_jar.is_some(),
            },
            profile.dpi,
        ));
        Ok(Box::new(AdbHandle {
            client,
            serial,
            live,
            session: Some(session),
            ctl,
            tree,
            alive,
            isolation: cfg.isolation,
            frame_min_interval: cfg.frame_min_interval,
            last_probe: Mutex::new(None),
        }))
    }
}
