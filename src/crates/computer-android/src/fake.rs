//! A simulated Android phone.
//!
//! It is not an emulator and claims nothing about Android: it is a deterministic stand-in that
//! lets every layer above the device (the fence, the audit, the gateway, the gestures, the tree
//! tools, the RFB stream) be tested end to end without KVM or an SDK. What it does faithfully is
//! **check the protocol it is spoken to in**: a `Move` or `Up` for a finger that is not down, a
//! second `Down` for the same finger, or a position outside the live display is recorded as a
//! violation, so a test can assert that a takeover mid-swipe leaves the device with a `Cancel` and
//! nothing stuck. Everything the device saw is in [`FakeDevice::events`].
//!
//! The screen is a small two-screen app (a login form, then a signed-in page) drawn into a BGRX
//! framebuffer, with a UI tree produced as `uiautomator` XML and read back through the real
//! `computer-mobile::perception` parser.

use crate::driver::{DeviceDriver, DeviceHandle, DriverError, Isolation};
use computer_display::{Damage, FrameSource, Rect, SourceError};
use computer_mobile::keys::NavKey;
use computer_mobile::{
    ApkDigest, DeviceCtl, DeviceError, DeviceOp, DeviceReceipt, DisplayInfo, NetworkState, Profile,
    Rotation, TreeError, TreeOrigin, UiTree, UiTreeSource,
};
use computer_session::ComputerId;
use computer_takeover::input::{InputOutcome, KeyEvent, Phase, SinkError, TouchFrame, TouchSink};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

/// How the fake device answers a network read-back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Readback {
    /// Reports what was set.
    Honest,
    /// Reports the opposite (the toggle did not take).
    Wrong,
    /// Cannot be read.
    Unavailable,
}

/// How the fake behaves.
#[derive(Clone, Debug)]
pub struct FakeConfig {
    /// Overrides the profile's width (tests use a small screen; a real driver never does).
    pub width: Option<u16>,
    /// Overrides the profile's height.
    pub height: Option<u16>,
    /// Booted at creation.
    pub start_booted: bool,
    /// What a network read-back says.
    pub readback: Readback,
}

impl Default for FakeConfig {
    fn default() -> Self {
        Self {
            width: Some(216),
            height: Some(480),
            start_booted: true,
            readback: Readback::Honest,
        }
    }
}

/// One thing the device saw.
#[derive(Clone, Debug, PartialEq)]
pub enum DeviceEvent {
    /// A touch action at a pixel position on a display of this size.
    Touch {
        /// The action.
        phase: Phase,
        /// Pointer id.
        id: u8,
        /// Horizontal pixel.
        x: i32,
        /// Vertical pixel.
        y: i32,
        /// Display size at that moment.
        display: (u16, u16),
    },
    /// A key code.
    Key {
        /// Android key code.
        code: i32,
        /// Down or up.
        down: bool,
    },
    /// A character of text.
    Text(char),
    /// A widget was clicked (down and up on it, not cancelled).
    Click(String),
    /// A press that would have been a click was cancelled.
    ClickCancelled,
    /// The display was rotated to this many quarter turns.
    Rotated(u8),
    /// An APK was installed.
    Installed(ApkDigest),
    /// A URL was opened (the whole URL: what the device received).
    UrlOpened(String),
    /// An app's data was cleared.
    Cleared(String),
    /// The network was set.
    Network(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
    Login,
    Home,
}

struct Widget {
    id: &'static str,
    class: &'static str,
    /// Fractions: x, y, w, h.
    frame: (f32, f32, f32, f32),
    clickable: bool,
    enabled: bool,
    color: [u8; 3],
}

const EMAIL: &str = "com.example.app:id/email";
const REMEMBER: &str = "com.example.app:id/remember";
const LOGIN: &str = "com.example.app:id/login";
const LOGOUT: &str = "com.example.app:id/logout";

fn widgets(screen: Screen) -> Vec<Widget> {
    match screen {
        Screen::Login => vec![
            Widget {
                id: "com.example.app:id/title",
                class: "android.widget.TextView",
                frame: (0.05, 0.06, 0.9, 0.05),
                clickable: false,
                enabled: true,
                color: [0xe0, 0xe0, 0xe0],
            },
            Widget {
                id: EMAIL,
                class: "android.widget.EditText",
                frame: (0.05, 0.16, 0.9, 0.06),
                clickable: true,
                enabled: true,
                color: [0xff, 0xff, 0xff],
            },
            Widget {
                id: REMEMBER,
                class: "android.widget.CheckBox",
                frame: (0.05, 0.26, 0.6, 0.05),
                clickable: true,
                enabled: true,
                color: [0xa0, 0xc0, 0xa0],
            },
            Widget {
                id: LOGIN,
                class: "android.widget.Button",
                frame: (0.25, 0.5, 0.5, 0.0625),
                clickable: true,
                enabled: true,
                color: [0x30, 0x90, 0xf0],
            },
            Widget {
                id: "com.example.app:id/delete",
                class: "android.widget.Button",
                frame: (0.25, 0.6, 0.5, 0.0625),
                clickable: true,
                enabled: false,
                color: [0x80, 0x80, 0x80],
            },
        ],
        Screen::Home => vec![
            Widget {
                id: "com.example.app:id/title",
                class: "android.widget.TextView",
                frame: (0.05, 0.06, 0.9, 0.05),
                clickable: false,
                enabled: true,
                color: [0xe0, 0xe0, 0xe0],
            },
            Widget {
                id: LOGOUT,
                class: "android.widget.Button",
                frame: (0.25, 0.5, 0.5, 0.0625),
                clickable: true,
                enabled: true,
                color: [0xf0, 0x60, 0x40],
            },
        ],
    }
}

struct Inner {
    display: DisplayInfo,
    natural: (u16, u16),
    alive: bool,
    booted: bool,
    screen: Screen,
    events: Vec<DeviceEvent>,
    violations: Vec<String>,
    down: BTreeMap<u8, (i32, i32)>,
    held_keys: BTreeSet<i32>,
    pressed: Option<&'static str>,
    focus_email: bool,
    email: String,
    remember: bool,
    offline: bool,
    readback: Readback,
    generation: u64,
    apks: HashSet<ApkDigest>,
}

impl Inner {
    fn log(&mut self, e: DeviceEvent) {
        if self.events.len() < 100_000 {
            self.events.push(e);
        }
        self.generation += 1;
    }

    fn rect_px(&self, w: &Widget) -> (i32, i32, i32, i32) {
        let (dw, dh) = (
            f32::from(self.display.width),
            f32::from(self.display.height),
        );
        (
            (w.frame.0 * dw) as i32,
            (w.frame.1 * dh) as i32,
            ((w.frame.0 + w.frame.2) * dw) as i32,
            ((w.frame.1 + w.frame.3) * dh) as i32,
        )
    }

    fn hit(&self, x: i32, y: i32) -> Option<&'static str> {
        widgets(self.screen).into_iter().find_map(|w| {
            let (x1, y1, x2, y2) = self.rect_px(&w);
            (w.clickable && w.enabled && x >= x1 && x < x2 && y >= y1 && y < y2).then_some(w.id)
        })
    }

    fn touch(&mut self, phase: Phase, id: u8, x: i32, y: i32) {
        let display = (self.display.width, self.display.height);
        self.log(DeviceEvent::Touch {
            phase,
            id,
            x,
            y,
            display,
        });
        if x < 0 || y < 0 || x >= i32::from(display.0) || y >= i32::from(display.1) {
            self.violations
                .push(format!("touch at ({x},{y}) outside {display:?}"));
        }
        let known = self.down.contains_key(&id);
        match phase {
            Phase::Down => {
                if known {
                    self.violations
                        .push(format!("down for pointer {id} that is already down"));
                }
                self.down.insert(id, (x, y));
                if self.down.len() == 1 {
                    self.pressed = self.hit(x, y);
                }
            }
            Phase::Move => {
                if !known {
                    self.violations
                        .push(format!("move for pointer {id} that is not down"));
                    return;
                }
                self.down.insert(id, (x, y));
                if self.pressed.is_some() && self.hit(x, y) != self.pressed {
                    self.pressed = None;
                }
            }
            Phase::Up | Phase::Cancel => {
                if !known {
                    if phase == Phase::Up {
                        self.violations
                            .push(format!("up for pointer {id} that is not down"));
                    }
                    return;
                }
                self.down.remove(&id);
                let pressed = self.pressed.take();
                if phase == Phase::Cancel {
                    if pressed.is_some() {
                        self.log(DeviceEvent::ClickCancelled);
                    }
                } else if let (Some(w), true) = (pressed, self.hit(x, y) == pressed) {
                    self.click(w);
                }
            }
        }
    }

    fn click(&mut self, id: &'static str) {
        self.log(DeviceEvent::Click(id.to_string()));
        self.focus_email = id == EMAIL;
        match id {
            LOGIN => self.screen = Screen::Home,
            LOGOUT => self.screen = Screen::Login,
            REMEMBER => self.remember = !self.remember,
            _ => {}
        }
    }

    fn key(&mut self, code: i32, down: bool) {
        self.log(DeviceEvent::Key { code, down });
        if down {
            self.held_keys.insert(code);
            if code == NavKey::Back.keycode() && self.screen == Screen::Home {
                self.screen = Screen::Login;
            }
            if code == 67 && self.focus_email {
                self.email.pop();
            }
        } else {
            self.held_keys.remove(&code);
        }
    }

    fn release_all(&mut self) {
        let ids: Vec<u8> = self.down.keys().copied().collect();
        for id in ids {
            let (x, y) = self.down[&id];
            self.touch(Phase::Cancel, id, x, y);
        }
        let keys: Vec<i32> = self.held_keys.iter().copied().collect();
        for k in keys {
            self.key(k, false);
        }
    }

    fn label(&self, w: &Widget) -> String {
        match (self.screen, w.id) {
            (_, "com.example.app:id/title") => match self.screen {
                Screen::Login => "Welcome back".into(),
                Screen::Home => "Signed in".into(),
            },
            (_, EMAIL) => self.email.clone(),
            (_, REMEMBER) => "Remember me".into(),
            (_, LOGIN) => "Log in".into(),
            (_, LOGOUT) => "Log out".into(),
            (_, "com.example.app:id/delete") => "Delete account".into(),
            _ => String::new(),
        }
    }

    fn xml(&self) -> String {
        fn esc(s: &str) -> String {
            s.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;")
        }
        let (dw, dh) = (self.display.width, self.display.height);
        let mut out = format!(
            "<?xml version='1.0' encoding='UTF-8' standalone='yes' ?>\n<hierarchy rotation=\"{}\">\n<node index=\"0\" text=\"\" resource-id=\"\" class=\"android.widget.FrameLayout\" package=\"com.example.app\" content-desc=\"\" checkable=\"false\" checked=\"false\" clickable=\"false\" enabled=\"true\" focusable=\"false\" focused=\"false\" long-clickable=\"false\" password=\"false\" scrollable=\"false\" selected=\"false\" bounds=\"[0,0][{dw},{dh}]\">\n",
            self.display.rotation.quarter_turns()
        );
        for w in widgets(self.screen) {
            let (x1, y1, x2, y2) = self.rect_px(&w);
            let checked = w.id == REMEMBER && self.remember;
            let focused = w.id == EMAIL && self.focus_email;
            out.push_str(&format!(
                "<node index=\"0\" text=\"{}\" resource-id=\"{}\" class=\"{}\" package=\"com.example.app\" content-desc=\"\" checkable=\"{}\" checked=\"{checked}\" clickable=\"{}\" enabled=\"{}\" focusable=\"{}\" focused=\"{focused}\" long-clickable=\"false\" password=\"false\" scrollable=\"false\" selected=\"false\" bounds=\"[{x1},{y1}][{x2},{y2}]\" />\n",
                esc(&self.label(&w)),
                w.id,
                w.class,
                w.id == REMEMBER,
                w.clickable,
                w.enabled,
                w.clickable,
            ));
        }
        out.push_str("</node>\n</hierarchy>\n");
        out
    }

    /// BGRX pixels of one rectangle.
    fn render(&self, r: Rect) -> Vec<u8> {
        let (dw, dh) = (
            i32::from(self.display.width),
            i32::from(self.display.height),
        );
        let bg: [u8; 3] = match self.screen {
            Screen::Login => [0x20, 0x30, 0x50],
            Screen::Home => [0x20, 0x50, 0x30],
        };
        let (rw, rh) = (usize::from(r.w), usize::from(r.h));
        let mut buf = vec![0u8; rw * rh * 4];
        let put = |buf: &mut [u8], px: usize, rgb: [u8; 3]| {
            let o = px * 4;
            buf[o] = rgb[2];
            buf[o + 1] = rgb[1];
            buf[o + 2] = rgb[0];
        };
        for px in 0..rw * rh {
            put(&mut buf, px, bg);
        }
        let paint = |buf: &mut [u8], x1: i32, y1: i32, x2: i32, y2: i32, rgb: [u8; 3]| {
            for y in y1.max(i32::from(r.y)).min(dh)..y2.min(i32::from(r.y) + rh as i32).min(dh) {
                for x in x1.max(i32::from(r.x)).min(dw)..x2.min(i32::from(r.x) + rw as i32).min(dw)
                {
                    let px = (y - i32::from(r.y)) as usize * rw + (x - i32::from(r.x)) as usize;
                    put(buf, px, rgb);
                }
            }
        };
        for w in widgets(self.screen) {
            let (x1, y1, x2, y2) = self.rect_px(&w);
            let mut rgb = w.color;
            if self.pressed == Some(w.id) {
                rgb = [rgb[0] / 2, rgb[1] / 2, rgb[2] / 2];
            }
            if w.id == REMEMBER && self.remember {
                rgb = [0x20, 0xe0, 0x20];
            }
            paint(&mut buf, x1, y1, x2, y2, rgb);
        }
        // A white square under every finger.
        for (x, y) in self.down.values() {
            paint(&mut buf, x - 6, y - 6, x + 6, y + 6, [0xff, 0xff, 0xff]);
        }
        buf
    }
}

/// A simulated phone. Cheap to clone; clones are the same device.
#[derive(Clone)]
pub struct FakeDevice {
    inner: Arc<Mutex<Inner>>,
}

fn lock(m: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl FakeDevice {
    fn new(profile: &Profile, cfg: &FakeConfig, apks: HashSet<ApkDigest>) -> Self {
        let (w, h) = (
            cfg.width.unwrap_or(profile.width),
            cfg.height.unwrap_or(profile.height),
        );
        let display = DisplayInfo {
            width: w,
            height: h,
            rotation: profile.rotation_lock,
            dpi: profile.dpi,
        };
        Self {
            inner: Arc::new(Mutex::new(Inner {
                display,
                natural: (w, h),
                alive: true,
                booted: cfg.start_booted,
                screen: Screen::Login,
                events: Vec::new(),
                violations: Vec::new(),
                down: BTreeMap::new(),
                held_keys: BTreeSet::new(),
                pressed: None,
                focus_email: false,
                email: String::new(),
                remember: false,
                offline: false,
                readback: cfg.readback,
                generation: 1,
                apks,
            })),
        }
    }

    /// Everything the device saw, oldest first.
    pub fn events(&self) -> Vec<DeviceEvent> {
        lock(&self.inner).events.clone()
    }

    /// Protocol violations the device noticed (must stay empty).
    pub fn violations(&self) -> Vec<String> {
        lock(&self.inner).violations.clone()
    }

    /// Pointer ids currently down on the device.
    pub fn down_ids(&self) -> Vec<u8> {
        lock(&self.inner).down.keys().copied().collect()
    }

    /// Key codes currently held.
    pub fn held_keys(&self) -> Vec<i32> {
        lock(&self.inner).held_keys.iter().copied().collect()
    }

    /// Ids of the widgets clicked so far.
    pub fn clicks(&self) -> Vec<String> {
        lock(&self.inner)
            .events
            .iter()
            .filter_map(|e| match e {
                DeviceEvent::Click(id) => Some(id.clone()),
                _ => None,
            })
            .collect()
    }

    /// Text typed into the email field.
    pub fn typed(&self) -> String {
        lock(&self.inner).email.clone()
    }

    /// The current display.
    pub fn current_display(&self) -> DisplayInfo {
        lock(&self.inner).display
    }

    /// True on the signed-in screen.
    pub fn signed_in(&self) -> bool {
        lock(&self.inner).screen == Screen::Home
    }

    /// Whether the network is off.
    pub fn offline(&self) -> bool {
        lock(&self.inner).offline
    }

    /// Makes the device boot (or not).
    pub fn set_booted(&self, booted: bool) {
        lock(&self.inner).booted = booted;
    }

    /// The pixel at `(x, y)` as `(r, g, b)`.
    pub fn pixel(&self, x: u16, y: u16) -> (u8, u8, u8) {
        let p = lock(&self.inner).render(Rect { x, y, w: 1, h: 1 });
        (p[2], p[1], p[0])
    }

    /// The whole framebuffer's top-level generation counter (changes whenever the screen could).
    pub fn generation(&self) -> u64 {
        lock(&self.inner).generation
    }

    /// Stops the device (as a crash would).
    pub fn kill(&self) {
        lock(&self.inner).alive = false;
    }

    /// True until killed or destroyed.
    pub fn alive(&self) -> bool {
        lock(&self.inner).alive
    }
}

struct FakeFrames {
    dev: Arc<Mutex<Inner>>,
    seen: u64,
}

impl FrameSource for FakeFrames {
    fn size(&mut self) -> Result<(u16, u16), SourceError> {
        let d = lock(&self.dev);
        if !d.alive {
            return Err(SourceError("the device is gone".into()));
        }
        Ok((d.display.width, d.display.height))
    }

    fn grab(&mut self, rect: Rect) -> Result<Vec<u8>, SourceError> {
        let d = lock(&self.dev);
        if !d.alive {
            return Err(SourceError("the device is gone".into()));
        }
        if rect.right() > u32::from(d.display.width) || rect.bottom() > u32::from(d.display.height)
        {
            return Err(SourceError("grab outside the display".into()));
        }
        Ok(d.render(rect))
    }

    fn damage(&mut self) -> Result<Damage, SourceError> {
        let d = lock(&self.dev);
        if d.generation == self.seen {
            return Ok(Damage::None);
        }
        self.seen = d.generation;
        Ok(Damage::Rects(vec![Rect::full(
            d.display.width,
            d.display.height,
        )]))
    }
}

struct FakeTouch {
    dev: Arc<Mutex<Inner>>,
}

impl TouchSink for FakeTouch {
    fn touch(&mut self, f: &TouchFrame) -> Result<InputOutcome, SinkError> {
        f.validate()?;
        let mut d = lock(&self.dev);
        if !d.alive {
            return Ok(InputOutcome::ChannelDown);
        }
        if !d.booted {
            return Ok(InputOutcome::NotBooted);
        }
        // The live display, read now: never a size cached across a rotation.
        let display = d.display;
        for p in &f.pointers {
            let (x, y) = display.to_px(p.x, p.y);
            d.touch(p.phase, p.id, x, y);
        }
        Ok(InputOutcome::Delivered)
    }

    fn key(&mut self, k: &KeyEvent) -> Result<InputOutcome, SinkError> {
        let mut d = lock(&self.dev);
        if !d.alive {
            return Ok(InputOutcome::ChannelDown);
        }
        if !d.booted {
            return Ok(InputOutcome::NotBooted);
        }
        match *k {
            KeyEvent::Keycode { code, down } => d.key(code, down),
            KeyEvent::Text(c) => {
                d.log(DeviceEvent::Text(c));
                if d.focus_email && d.email.chars().count() < 256 {
                    d.email.push(c);
                }
            }
        }
        Ok(InputOutcome::Delivered)
    }

    fn release_all(&mut self) {
        lock(&self.dev).release_all();
    }
}

struct FakeCtl {
    dev: Arc<Mutex<Inner>>,
}

impl DeviceCtl for FakeCtl {
    fn display(&self) -> Result<DisplayInfo, DeviceError> {
        let d = lock(&self.dev);
        if !d.alive {
            return Err(DeviceError::Unavailable("the device is gone".into()));
        }
        Ok(d.display)
    }

    fn apply(&self, op: &DeviceOp) -> Result<DeviceReceipt, DeviceError> {
        let mut d = lock(&self.dev);
        if !d.alive {
            return Err(DeviceError::Unavailable("the device is gone".into()));
        }
        if !d.booted {
            return Err(DeviceError::NotBooted);
        }
        match op {
            DeviceOp::Rotate(r) => {
                let (nw, nh) = d.natural;
                let (w, h) = if r.is_landscape_turn() {
                    (nh, nw)
                } else {
                    (nw, nh)
                };
                d.display.width = w;
                d.display.height = h;
                d.display.rotation = *r;
                d.log(DeviceEvent::Rotated(r.quarter_turns()));
                Ok(DeviceReceipt::Display(d.display))
            }
            DeviceOp::Install(digest) => {
                if !d.apks.contains(digest) {
                    return Err(DeviceError::UnknownApk);
                }
                d.log(DeviceEvent::Installed(*digest));
                Ok(DeviceReceipt::Installed)
            }
            DeviceOp::OpenUrl(u) => {
                d.log(DeviceEvent::UrlOpened(u.as_str().to_string()));
                Ok(DeviceReceipt::UrlOpened)
            }
            DeviceOp::ClearState(p) => {
                d.log(DeviceEvent::Cleared(p.as_str().to_string()));
                d.email.clear();
                d.remember = false;
                d.screen = Screen::Login;
                Ok(DeviceReceipt::StateCleared)
            }
            DeviceOp::SetNetwork { offline } => {
                d.offline = *offline;
                d.log(DeviceEvent::Network(*offline));
                match d.readback {
                    Readback::Honest => {
                        Ok(DeviceReceipt::Network(NetworkState { offline: *offline }))
                    }
                    Readback::Wrong => {
                        Ok(DeviceReceipt::Network(NetworkState { offline: !*offline }))
                    }
                    Readback::Unavailable => Err(DeviceError::Unconfirmed),
                }
            }
        }
    }
}

struct FakeTree {
    dev: Arc<Mutex<Inner>>,
}

impl UiTreeSource for FakeTree {
    fn dump(&self) -> Result<UiTree, TreeError> {
        let (xml, dpi) = {
            let d = lock(&self.dev);
            if !d.alive {
                return Err(TreeError::Unavailable("the device is gone".into()));
            }
            if !d.booted {
                return Err(TreeError::NotBooted);
            }
            (d.xml(), d.display.dpi)
        };
        computer_mobile::perception::parse_uiautomator(&xml, dpi, TreeOrigin::Fake)
    }
}

struct FakeHandle {
    dev: FakeDevice,
}

impl DeviceHandle for FakeHandle {
    fn display(&self) -> DisplayInfo {
        lock(&self.dev.inner).display
    }

    fn frame_source(&self) -> Result<Box<dyn FrameSource>, DriverError> {
        Ok(Box::new(FakeFrames {
            dev: self.dev.inner.clone(),
            seen: 0,
        }))
    }

    fn touch_sink(&self) -> Result<Box<dyn TouchSink>, DriverError> {
        Ok(Box::new(FakeTouch {
            dev: self.dev.inner.clone(),
        }))
    }

    fn device_ctl(&self) -> Arc<dyn DeviceCtl> {
        Arc::new(FakeCtl {
            dev: self.dev.inner.clone(),
        })
    }

    fn tree_source(&self) -> Arc<dyn UiTreeSource> {
        Arc::new(FakeTree {
            dev: self.dev.inner.clone(),
        })
    }

    fn is_alive(&mut self) -> bool {
        self.dev.alive()
    }

    fn terminator(&self) -> Arc<dyn Fn() + Send + Sync> {
        let d = self.dev.clone();
        Arc::new(move || d.kill())
    }

    fn isolation(&self) -> Isolation {
        Isolation {
            tier: "fake-device",
            shared_kernel: true,
            vm_guest: false,
            network_isolated: true,
        }
    }

    fn destroy(&mut self) {
        self.dev.kill();
    }
}

/// Boots [`FakeDevice`]s and keeps them for inspection.
#[derive(Clone)]
pub struct FakeDriver {
    inner: Arc<DriverInner>,
}

struct DriverInner {
    cfg: FakeConfig,
    devices: Mutex<Vec<FakeDevice>>,
    apks: Mutex<HashSet<ApkDigest>>,
}

impl FakeDriver {
    /// A driver booting devices configured by `cfg`.
    pub fn new(cfg: FakeConfig) -> Self {
        Self {
            inner: Arc::new(DriverInner {
                cfg,
                devices: Mutex::new(Vec::new()),
                apks: Mutex::new(HashSet::new()),
            }),
        }
    }

    /// Makes an APK digest installable (the platform's APK store holds it).
    pub fn add_apk(&self, digest: ApkDigest) {
        self.inner
            .apks
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(digest);
    }

    /// Every device booted so far, oldest first.
    pub fn devices(&self) -> Vec<FakeDevice> {
        self.inner
            .devices
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// The newest device.
    pub fn last(&self) -> Option<FakeDevice> {
        self.devices().pop()
    }
}

impl Default for FakeDriver {
    fn default() -> Self {
        Self::new(FakeConfig::default())
    }
}

impl DeviceDriver for FakeDriver {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn boot(
        &self,
        _id: &ComputerId,
        profile: &Profile,
    ) -> Result<Box<dyn DeviceHandle>, DriverError> {
        let apks = self
            .inner
            .apks
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let dev = FakeDevice::new(profile, &self.inner.cfg, apks);
        self.inner
            .devices
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(dev.clone());
        Ok(Box::new(FakeHandle { dev }))
    }
}

/// A rotation value that is always valid (for tests that rotate).
pub fn rotation(quarter_turns: u8) -> Rotation {
    Rotation::new(quarter_turns).unwrap_or_default()
}
