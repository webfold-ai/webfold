//! `FrameSource` over X11: pixels from `GetImage` or, when the server allows it, from the MIT-SHM
//! extension, and change hints from the DAMAGE extension.
//!
//! # Shared-memory capture
//!
//! With MIT-SHM the server writes a captured rectangle into a memory segment instead of sending it
//! down the socket, which saves a copy and, for big rectangles, many socket round trips. The segment
//! is a `memfd` (anonymous memory, not a `/dev/shm` file and not a SysV segment) that is passed to
//! the server over the X unix socket with MIT-SHM 1.2's `ShmAttachFd`, so it works wherever the
//! socket does: across IPC namespaces, in a container with a private `/dev/shm`, and with no
//! shared filesystem. The segment is read back with `pread`, which keeps this crate free of
//! `unsafe` (a mapping would need it); that is one copy out of the segment, still cheaper than the
//! socket path. Which path is used is an explicit choice ([`ShmPolicy`]) and the result is visible
//! ([`X11Frames::capture_mode`]); a server without MIT-SHM 1.2 (or one that refuses the segment)
//! gets plain `GetImage` under [`ShmPolicy::Auto`] and an error under [`ShmPolicy::Required`].

use crate::connect::{DisplayAddr, X11Error};
use computer_rfb::{Damage, FrameSource, Rect, SourceError};
use rustix::fs::{ftruncate, memfd_create, MemfdFlags};
use std::fs::File;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt as _;
use x11rb::connection::Connection;
use x11rb::protocol::damage::{self, ConnectionExt as _};
use x11rb::protocol::randr::{ConnectionExt as _, NotifyMask};
use x11rb::protocol::shm::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat, ImageOrder, Window};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

/// Most damage events folded into one `damage()` answer before falling back to "everything".
const MAX_EVENTS_PER_POLL: usize = 50_000;

/// Largest shared segment that will be created (a screen of 8192 x 4320 pixels is 141 MB).
const MAX_SHM_BYTES: usize = 256 * 1024 * 1024;

/// How captured pixels reach this process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureMode {
    /// `GetImage` over the X socket.
    GetImage,
    /// MIT-SHM into a `memfd` shared with the server.
    Shm,
}

/// Whether to capture through shared memory.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShmPolicy {
    /// Use it when the server supports it, otherwise `GetImage`.
    #[default]
    Auto,
    /// Never use it.
    Off,
    /// Use it or fail to connect.
    Required,
}

/// Options for [`X11Frames::connect_with`].
#[derive(Clone, Copy, Debug)]
pub struct FrameOptions {
    /// Track changes with the DAMAGE extension when the server has it.
    pub damage: bool,
    /// Shared-memory capture policy.
    pub shm: ShmPolicy,
}

impl Default for FrameOptions {
    fn default() -> Self {
        Self {
            damage: true,
            shm: ShmPolicy::Auto,
        }
    }
}

/// A shared segment the server captures into.
struct Shm {
    seg: shm::Seg,
    file: File,
    len: usize,
}

/// Frame source for one X display (one X connection).
pub struct X11Frames {
    conn: RustConnection,
    root: Window,
    damage: Option<damage::Damage>,
    /// A duplicate of the connection's socket, for [`FrameSource::wake_fd`].
    wake: OwnedFd,
    shm: Option<Shm>,
    policy: ShmPolicy,
    /// Damage read off the connection and not yet handed out.
    pending: Vec<Rect>,
    /// More damage events arrived than are worth folding: the next answer is "everything".
    overflowed: bool,
    /// Counts `RRScreenChangeNotify` events: the screen geometry changed.
    epoch: u64,
}

fn src_err(what: &str, e: impl std::fmt::Display) -> SourceError {
    SourceError(format!("{what}: {e}"))
}

impl X11Frames {
    /// Connects, checks that the root window is 32 bits per pixel little-endian (what `GetImage`
    /// then returns as `B, G, R, X`), and starts damage tracking when `use_damage` is set and the
    /// server has the extension.
    pub fn connect(addr: &DisplayAddr, use_damage: bool) -> Result<Self, X11Error> {
        Self::connect_with(
            addr,
            FrameOptions {
                damage: use_damage,
                ..FrameOptions::default()
            },
        )
    }

    /// Like [`X11Frames::connect`] with the shared-memory policy spelled out.
    pub fn connect_with(addr: &DisplayAddr, opts: FrameOptions) -> Result<Self, X11Error> {
        let use_damage = opts.damage;
        let (conn, screen_num, wake) = addr.connect_with_fd()?;
        let (root, depth) = {
            let setup = conn.setup();
            let screen = setup
                .roots
                .get(screen_num)
                .ok_or_else(|| X11Error::Setup("no such screen".into()))?;
            if setup.image_byte_order != ImageOrder::LSB_FIRST {
                return Err(X11Error::Setup("X server is not little-endian".into()));
            }
            let fmt = setup
                .pixmap_formats
                .iter()
                .find(|f| f.depth == screen.root_depth)
                .ok_or_else(|| X11Error::Setup("no pixmap format for the root depth".into()))?;
            if fmt.bits_per_pixel != 32 {
                return Err(X11Error::Setup(format!(
                    "root depth {} uses {} bits per pixel; only 32 is supported",
                    screen.root_depth, fmt.bits_per_pixel
                )));
            }
            (screen.root, screen.root_depth)
        };
        if depth != 24 && depth != 32 {
            return Err(X11Error::Setup(format!("unsupported root depth {depth}")));
        }
        let damage = if use_damage {
            Self::start_damage(&conn, root).ok()
        } else {
            None
        };
        let mut me = Self {
            conn,
            root,
            damage,
            wake,
            shm: None,
            policy: opts.shm,
            pending: Vec::new(),
            overflowed: false,
            epoch: 0,
        };
        // Geometry changes (best effort: a server without RandR has fixed geometry).
        if let Ok(c) = me
            .conn
            .randr_select_input(me.root, NotifyMask::SCREEN_CHANGE)
        {
            let _ = c.check();
        }
        if opts.shm != ShmPolicy::Off {
            let (w, h) = {
                let g = me
                    .conn
                    .get_geometry(me.root)
                    .map_err(|e| X11Error::Protocol(format!("geometry: {e}")))?
                    .reply()
                    .map_err(|e| X11Error::Protocol(format!("geometry: {e}")))?;
                (usize::from(g.width), usize::from(g.height))
            };
            match me.attach_shm((w * h * 4).max(4096)) {
                Ok(s) => me.shm = Some(s),
                Err(why) if opts.shm == ShmPolicy::Required => {
                    return Err(X11Error::Setup(format!("MIT-SHM is required: {why}")));
                }
                Err(_) => {}
            }
        }
        Ok(me)
    }

    /// Which path pixels take now.
    pub fn capture_mode(&self) -> CaptureMode {
        if self.shm.is_some() {
            CaptureMode::Shm
        } else {
            CaptureMode::GetImage
        }
    }

    /// Creates a `memfd` of `len` bytes, gives the server a descriptor for it, and proves with one
    /// capture that the server really writes into it.
    fn attach_shm(&self, len: usize) -> Result<Shm, String> {
        if len > MAX_SHM_BYTES {
            return Err("the screen is too large for a shared segment".into());
        }
        let v = self
            .conn
            .shm_query_version()
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| format!("the server has no MIT-SHM: {e}"))?;
        if (v.major_version, v.minor_version) < (1, 2) {
            return Err(format!(
                "MIT-SHM {}.{} cannot take a file descriptor (1.2 is needed)",
                v.major_version, v.minor_version
            ));
        }
        let fd = memfd_create("computer-x11-capture", MemfdFlags::CLOEXEC)
            .map_err(|e| format!("memfd_create: {e}"))?;
        ftruncate(&fd, len as u64).map_err(|e| format!("ftruncate: {e}"))?;
        let file = File::from(fd);
        let for_server = file.try_clone().map_err(|e| format!("dup: {e}"))?;
        let seg = self.conn.generate_id().map_err(|e| e.to_string())?;
        self.conn
            .shm_attach_fd(seg, OwnedFd::from(for_server), false)
            .map_err(|e| e.to_string())?
            .check()
            .map_err(|e| format!("the server refused the segment: {e}"))?;
        let me = Shm { seg, file, len };
        // One real capture: a server that accepts the descriptor but cannot use it fails here.
        let mut probe = Vec::new();
        self.grab_shm(
            &me,
            &[Rect {
                x: 0,
                y: 0,
                w: 1,
                h: 1,
            }],
            &mut probe,
        )
        .map_err(|e| e.0)?;
        Ok(me)
    }

    /// Captures `rects` into `shm` (back to back, requests sent before any reply is read) and
    /// reads them out into `out`.
    fn grab_shm(&self, shm: &Shm, rects: &[Rect], out: &mut Vec<u8>) -> Result<(), SourceError> {
        let total: usize = rects.iter().map(|r| r.area() * 4).sum();
        if total > shm.len {
            return Err(SourceError("capture larger than the shared segment".into()));
        }
        let mut cookies = Vec::with_capacity(rects.len());
        let mut offset = 0usize;
        for rect in rects.iter().filter(|r| !r.is_empty()) {
            let x = i16::try_from(rect.x).map_err(|_| SourceError("x out of range".into()))?;
            let y = i16::try_from(rect.y).map_err(|_| SourceError("y out of range".into()))?;
            let at = u32::try_from(offset).map_err(|_| SourceError("offset".into()))?;
            let cookie = self
                .conn
                .shm_get_image(
                    self.root,
                    x,
                    y,
                    rect.w,
                    rect.h,
                    !0,
                    ImageFormat::Z_PIXMAP.into(),
                    shm.seg,
                    at,
                )
                .map_err(|e| src_err("ShmGetImage", e))?;
            cookies.push((rect.area() * 4, cookie));
            offset += rect.area() * 4;
        }
        for (want, cookie) in cookies {
            let reply = cookie.reply().map_err(|e| src_err("ShmGetImage", e))?;
            if usize::try_from(reply.size).ok() != Some(want) {
                return Err(SourceError(format!(
                    "ShmGetImage wrote {} bytes for {want}",
                    reply.size
                )));
            }
        }
        // Grow with zeros only when needed; the read overwrites everything up to `total`.
        out.resize(total, 0);
        shm.file
            .read_exact_at(out, 0)
            .map_err(|e| src_err("reading the shared segment", e))
    }

    /// Makes sure the segment can hold `bytes`, replacing it with a bigger one if the screen grew.
    fn ensure_shm(&mut self, bytes: usize) {
        let Some(old) = self.shm.as_ref() else {
            return;
        };
        if bytes <= old.len {
            return;
        }
        let bigger = self.attach_shm(bytes.next_power_of_two().max(bytes));
        match bigger {
            Ok(new) => {
                if let Some(old) = self.shm.replace(new) {
                    let _ = self.conn.shm_detach(old.seg);
                }
            }
            Err(_) => {
                // Fall back to the socket for what the segment cannot hold.
                if let Some(old) = self.shm.take() {
                    let _ = self.conn.shm_detach(old.seg);
                }
            }
        }
    }

    fn start_damage(conn: &RustConnection, root: Window) -> Result<damage::Damage, X11Error> {
        conn.damage_query_version(1, 1)
            .map_err(|e| X11Error::Protocol(format!("damage: {e}")))?
            .reply()
            .map_err(|e| X11Error::Protocol(format!("damage: {e}")))?;
        let id = conn
            .generate_id()
            .map_err(|e| X11Error::Protocol(format!("damage id: {e}")))?;
        conn.damage_create(id, root, damage::ReportLevel::DELTA_RECTANGLES)
            .map_err(|e| X11Error::Protocol(format!("damage: {e}")))?
            .check()
            .map_err(|e| X11Error::Protocol(format!("damage: {e}")))?;
        Ok(id)
    }

    /// True when DAMAGE hints are in use (otherwise the server polls and diffs).
    pub fn has_damage(&self) -> bool {
        self.damage.is_some()
    }
}

impl FrameSource for X11Frames {
    fn size(&mut self) -> Result<(u16, u16), SourceError> {
        let g = self
            .conn
            .get_geometry(self.root)
            .map_err(|e| src_err("geometry", e))?
            .reply()
            .map_err(|e| src_err("geometry", e))?;
        Ok((g.width, g.height))
    }

    fn grab(&mut self, rect: Rect) -> Result<Vec<u8>, SourceError> {
        let mut out = Vec::new();
        self.grab_regions(&[rect], &mut out)?;
        Ok(out)
    }

    /// Sends every `GetImage` before waiting for any reply, so several rectangles cost one round
    /// trip, and hands a single rectangle's reply over without copying it.
    fn grab_regions(&mut self, rects: &[Rect], out: &mut Vec<u8>) -> Result<(), SourceError> {
        let total: usize = rects.iter().map(|r| r.area() * 4).sum();
        self.ensure_shm(total);
        if self.policy == ShmPolicy::Required && self.shm.is_none() {
            return Err(SourceError("MIT-SHM is required and not available".into()));
        }
        if let Some(shm) = self.shm.as_ref() {
            match self.grab_shm(shm, rects, out) {
                Ok(()) => return Ok(()),
                Err(e) if self.policy == ShmPolicy::Required => return Err(e),
                // A segment that stops working is dropped; the socket path takes over.
                Err(_) => {
                    if let Some(old) = self.shm.take() {
                        let _ = self.conn.shm_detach(old.seg);
                    }
                }
            }
        }
        out.clear();
        let mut cookies = Vec::with_capacity(rects.len());
        for rect in rects.iter().filter(|r| !r.is_empty()) {
            let x = i16::try_from(rect.x).map_err(|_| SourceError("x out of range".into()))?;
            let y = i16::try_from(rect.y).map_err(|_| SourceError("y out of range".into()))?;
            let cookie = self
                .conn
                .get_image(ImageFormat::Z_PIXMAP, self.root, x, y, rect.w, rect.h, !0)
                .map_err(|e| src_err("GetImage", e))?;
            cookies.push((*rect, cookie));
        }
        let single = cookies.len() == 1;
        for (rect, cookie) in cookies {
            let reply = cookie.reply().map_err(|e| src_err("GetImage", e))?;
            if reply.data.len() != rect.area() * 4 {
                return Err(SourceError(format!(
                    "GetImage returned {} bytes for {} pixels",
                    reply.data.len(),
                    rect.area()
                )));
            }
            if single {
                *out = reply.data;
            } else {
                out.extend_from_slice(&reply.data);
            }
        }
        Ok(())
    }

    fn wake_fd(&self) -> Option<OwnedFd> {
        // Without DAMAGE there is nothing to be woken for: `damage` says "unknown" and the
        // server captures and diffs on its own schedule.
        self.damage?;
        self.wake.try_clone().ok()
    }

    /// Reads the pending DAMAGE events and empties the server-side damage region. DAMAGE only
    /// reports what is new relative to that region, so a change the server handles before the
    /// subtract below gets no event of its own. It is not lost: it is already visible to any
    /// `grab` issued after this call, which is how callers use the answer.
    fn damage(&mut self) -> Result<Damage, SourceError> {
        let Some(id) = self.damage else {
            // No hints, but a geometry change still has to be noticed.
            self.drain_events()?;
            return Ok(Damage::Unknown);
        };
        self.drain_events()?;
        if self.overflowed {
            // Too many events to be worth folding: say "everything changed" and start over.
            self.overflowed = false;
            self.pending.clear();
            let _ = self.conn.damage_subtract(id, x11rb::NONE, x11rb::NONE);
            let _ = self.conn.flush();
            return Ok(Damage::Unknown);
        }
        if self.pending.is_empty() {
            return Ok(Damage::None);
        }
        let rects = std::mem::take(&mut self.pending);
        // Re-arm: everything reported so far is accounted for. Damage that happens after this
        // request produces events that the next call reads.
        self.conn
            .damage_subtract(id, x11rb::NONE, x11rb::NONE)
            .map_err(|e| src_err("damage subtract", e))?;
        self.conn.flush().map_err(|e| src_err("flush", e))?;
        Ok(Damage::Rects(rects))
    }

    fn epoch(&mut self) -> u64 {
        // A geometry change that arrived while a grab waited for its reply is queued by the
        // connection; this finds it without blocking.
        let _ = self.drain_events();
        self.epoch
    }
}

impl X11Frames {
    /// Reads every event that is already waiting (never blocks) into `pending`/`epoch`.
    fn drain_events(&mut self) -> Result<(), SourceError> {
        let mut seen = 0usize;
        while let Some(ev) = self
            .conn
            .poll_for_event()
            .map_err(|e| src_err("events", e))?
        {
            match ev {
                Event::DamageNotify(ev) => {
                    seen += 1;
                    if seen > MAX_EVENTS_PER_POLL || self.overflowed {
                        // Drop the rest of the backlog on the floor.
                        self.overflowed = true;
                        continue;
                    }
                    let a = ev.area;
                    if a.x >= 0 && a.y >= 0 {
                        self.pending.push(Rect {
                            x: a.x as u16,
                            y: a.y as u16,
                            w: a.width,
                            h: a.height,
                        });
                    } else {
                        // Negative origin: clip to the screen by moving it to zero.
                        let w = (i32::from(a.width) + i32::from(a.x.min(0))).max(0) as u16;
                        let h = (i32::from(a.height) + i32::from(a.y.min(0))).max(0) as u16;
                        self.pending.push(Rect { x: 0, y: 0, w, h });
                    }
                }
                Event::RandrScreenChangeNotify(_) => {
                    self.epoch = self.epoch.wrapping_add(1);
                    // Whatever was pending belongs to the old geometry.
                    self.pending.clear();
                    self.overflowed = true;
                }
                _ => {}
            }
        }
        Ok(())
    }
}
