//! `FrameSource` over X11: `GetImage` for pixels and the DAMAGE extension for change hints.

use crate::connect::{DisplayAddr, X11Error};
use computer_rfb::{Damage, FrameSource, Rect, SourceError};
use std::os::fd::OwnedFd;
use x11rb::connection::Connection;
use x11rb::protocol::damage::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat, ImageOrder, Window};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

/// Most damage events folded into one `damage()` answer before falling back to "everything".
const MAX_EVENTS_PER_POLL: usize = 50_000;

/// Frame source for one X display (one X connection).
pub struct X11Frames {
    conn: RustConnection,
    root: Window,
    damage: Option<damage::Damage>,
    /// A duplicate of the connection's socket, for [`FrameSource::wake_fd`].
    wake: OwnedFd,
}

fn src_err(what: &str, e: impl std::fmt::Display) -> SourceError {
    SourceError(format!("{what}: {e}"))
}

impl X11Frames {
    /// Connects, checks that the root window is 32 bits per pixel little-endian (what `GetImage`
    /// then returns as `B, G, R, X`), and starts damage tracking when `use_damage` is set and the
    /// server has the extension.
    pub fn connect(addr: &DisplayAddr, use_damage: bool) -> Result<Self, X11Error> {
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
        Ok(Self {
            conn,
            root,
            damage,
            wake,
        })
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
            return Ok(Damage::Unknown);
        };
        let mut rects = Vec::new();
        let mut seen = 0usize;
        loop {
            match self
                .conn
                .poll_for_event()
                .map_err(|e| src_err("events", e))?
            {
                Some(Event::DamageNotify(ev)) => {
                    seen += 1;
                    if seen > MAX_EVENTS_PER_POLL {
                        // Drop the rest of the backlog on the floor and say "everything changed".
                        while self
                            .conn
                            .poll_for_event()
                            .map_err(|e| src_err("events", e))?
                            .is_some()
                        {}
                        let _ = self.conn.damage_subtract(id, x11rb::NONE, x11rb::NONE);
                        let _ = self.conn.flush();
                        return Ok(Damage::Unknown);
                    }
                    let a = ev.area;
                    if a.x >= 0 && a.y >= 0 {
                        rects.push(Rect {
                            x: a.x as u16,
                            y: a.y as u16,
                            w: a.width,
                            h: a.height,
                        });
                    } else {
                        // Negative origin: clip to the screen by moving it to zero.
                        let w = (i32::from(a.width) + i32::from(a.x.min(0))).max(0) as u16;
                        let h = (i32::from(a.height) + i32::from(a.y.min(0))).max(0) as u16;
                        rects.push(Rect { x: 0, y: 0, w, h });
                    }
                }
                Some(_) => {}
                None => break,
            }
        }
        if rects.is_empty() {
            return Ok(Damage::None);
        }
        // Re-arm: everything reported so far is accounted for. Damage that happens after this
        // request produces events that the next call reads.
        self.conn
            .damage_subtract(id, x11rb::NONE, x11rb::NONE)
            .map_err(|e| src_err("damage subtract", e))?;
        self.conn.flush().map_err(|e| src_err("flush", e))?;
        Ok(Damage::Rects(rects))
    }
}
