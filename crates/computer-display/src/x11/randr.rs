//! Changing the size, refresh rate and physical size of a running display with RandR.
//!
//! Xvfb answers RandR 1.6 with one CRTC and one output, but with two limits that shape this module:
//!
//! * the largest screen RandR will accept is the size Xvfb was **started** with (both sides
//!   separately), so [`crate::x11::XvfbServer`] starts the server at the configured maximum and
//!   [`X11Display::set_geometry`] immediately shrinks it to the requested size (the framebuffer
//!   memory is allocated once, for the maximum, and reused for every size after);
//! * the CRTC only does `ROTATE0` (no rotation, no reflection), so [`X11Display::rotations`] says
//!   what the server can do and rotation of the *screen* is left to the caller (swap width and
//!   height); nothing here pretends the pixels were rotated.
//!
//! Changing the size is the same dance `xrandr --fb` does: switch the CRTC off, set the screen
//! size, switch the CRTC on with a mode of the new size. Modes are created on demand (`WxH` at the
//! requested refresh rate, with plausible CVT-like blanking so that applications that read the
//! timing see a sane number) and cached; at most [`MAX_MODES`] are kept, the least recently used
//! are destroyed, so a client that cycles through sizes cannot make the server's mode list grow.

use crate::x11::connect::{DisplayAddr, X11Error};
use x11rb::connection::Connection;
use x11rb::protocol::randr::{self, ConnectionExt as _, ModeInfo, NotifyMask, Rotation};
use x11rb::protocol::xproto::{self, ConnectionExt as _, Window};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// Most RandR modes this controller keeps alive besides the one in use.
pub const MAX_MODES: usize = 8;

/// Slowest and fastest refresh rate that can be requested.
pub const REFRESH_RANGE: std::ops::RangeInclusive<u32> = 10..=240;

/// Resolution range that can be requested for the physical-size calculation (dots per inch).
pub const DPI_RANGE: std::ops::RangeInclusive<u32> = 48..=480;

/// What the display looks like now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayState {
    /// Screen width in pixels.
    pub width: u16,
    /// Screen height in pixels.
    pub height: u16,
    /// Physical width in millimetres (0 when the server does not say).
    pub width_mm: u32,
    /// Physical height in millimetres.
    pub height_mm: u32,
    /// Refresh rate of the active mode in millihertz (0 when the mode has no timing).
    pub refresh_mhz: u32,
    /// Smallest screen RandR accepts: (width, height).
    pub min_size: (u16, u16),
    /// Largest screen RandR accepts: (width, height).
    pub max_size: (u16, u16),
}

/// A RandR failure, with enough structure for a caller to tell "no" from "broken".
#[derive(Debug)]
pub enum DisplayError {
    /// The server lacks RandR 1.2 or has no usable output/CRTC.
    Unsupported(String),
    /// The requested size, refresh or resolution is outside what the server accepts.
    OutOfRange(String),
    /// The server refused or the connection failed.
    Failed(String),
}

impl std::fmt::Display for DisplayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DisplayError::Unsupported(m) => write!(f, "display control unsupported: {m}"),
            DisplayError::OutOfRange(m) => write!(f, "out of range: {m}"),
            DisplayError::Failed(m) => write!(f, "display control failed: {m}"),
        }
    }
}

impl std::error::Error for DisplayError {}

impl From<X11Error> for DisplayError {
    fn from(e: X11Error) -> Self {
        DisplayError::Failed(e.to_string())
    }
}

fn failed(what: &'static str) -> impl Fn(x11rb::errors::ReplyError) -> DisplayError {
    move |e| DisplayError::Failed(format!("{what}: {e}"))
}

fn failed_conn(what: &'static str) -> impl Fn(x11rb::errors::ConnectionError) -> DisplayError {
    move |e| DisplayError::Failed(format!("{what}: {e}"))
}

/// Millimetres for `px` pixels at `dpi` (rounded, at least 1).
pub fn mm_for(px: u32, dpi: u32) -> u32 {
    let dpi = u64::from(dpi.clamp(*DPI_RANGE.start(), *DPI_RANGE.end()));
    u32::try_from((u64::from(px) * 254 + dpi * 5) / (dpi * 10))
        .unwrap_or(u32::MAX)
        .max(1)
}

/// Dots per inch for `px` pixels over `mm` millimetres (0 when `mm` is 0).
pub fn dpi_for(px: u32, mm: u32) -> u32 {
    if mm == 0 {
        return 0;
    }
    u32::try_from((u64::from(px) * 254 + u64::from(mm) * 5) / (u64::from(mm) * 10))
        .unwrap_or(u32::MAX)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Made {
    id: u32,
    width: u16,
    height: u16,
    refresh_hz: u32,
}

/// A connection that changes the display's geometry. One per Computer; methods take `&mut self`
/// because a resize is a sequence of requests that must not interleave with another.
pub struct X11Display {
    conn: RustConnection,
    root: Window,
    crtc: randr::Crtc,
    output: randr::Output,
    /// Modes created through this controller, least recently used first.
    made: Vec<Made>,
    /// The physical size last set (the connection's setup data is a snapshot from connect time).
    mm: (u32, u32),
}

impl X11Display {
    /// Connects and finds the CRTC and output. Needs RandR 1.2 or newer.
    pub fn connect(addr: &DisplayAddr) -> Result<Self, DisplayError> {
        let (conn, screen) = addr.connect()?;
        let root = conn
            .setup()
            .roots
            .get(screen)
            .ok_or_else(|| DisplayError::Unsupported("no such screen".into()))?
            .root;
        let v = conn
            .randr_query_version(1, 6)
            .map_err(failed_conn("RandR"))?
            .reply()
            .map_err(|e| DisplayError::Unsupported(format!("the X server has no RandR: {e}")))?;
        if (v.major_version, v.minor_version) < (1, 2) {
            return Err(DisplayError::Unsupported(format!(
                "RandR {}.{} is older than 1.2",
                v.major_version, v.minor_version
            )));
        }
        let res = conn
            .randr_get_screen_resources_current(root)
            .map_err(failed_conn("resources"))?
            .reply()
            .map_err(failed("resources"))?;
        let (Some(&crtc), Some(&output)) = (res.crtcs.first(), res.outputs.first()) else {
            return Err(DisplayError::Unsupported("no CRTC or output".into()));
        };
        // Modes with timing were made by a controller (this one's predecessor, in a Computer
        // that was resized before); adopt them so they are reused and counted against the cap.
        let made = res
            .modes
            .iter()
            .filter(|m| m.dot_clock != 0)
            .map(|m| Made {
                id: m.id,
                width: m.width,
                height: m.height,
                refresh_hz: (mode_refresh_mhz(m) + 500) / 1000,
            })
            .collect();
        let mm = conn.setup().roots.get(screen).map_or((0, 0), |s| {
            (
                u32::from(s.width_in_millimeters),
                u32::from(s.height_in_millimeters),
            )
        });
        Ok(Self {
            conn,
            root,
            crtc,
            output,
            made,
            mm,
        })
    }

    /// Rotations the CRTC supports, as degrees (`0` is always there when anything is).
    pub fn rotations(&self) -> Result<Vec<u16>, DisplayError> {
        let res = self.resources()?;
        let info = self
            .conn
            .randr_get_crtc_info(self.crtc, res.config_timestamp)
            .map_err(failed_conn("crtc"))?
            .reply()
            .map_err(failed("crtc"))?;
        let mut out = Vec::new();
        for (flag, deg) in [
            (Rotation::ROTATE0, 0),
            (Rotation::ROTATE90, 90),
            (Rotation::ROTATE180, 180),
            (Rotation::ROTATE270, 270),
        ] {
            if info.rotations.contains(flag) {
                out.push(deg);
            }
        }
        Ok(out)
    }

    fn resources(&self) -> Result<randr::GetScreenResourcesCurrentReply, DisplayError> {
        self.conn
            .randr_get_screen_resources_current(self.root)
            .map_err(failed_conn("resources"))?
            .reply()
            .map_err(failed("resources"))
    }

    /// The display as it is now.
    pub fn state(&self) -> Result<DisplayState, DisplayError> {
        let geo = self
            .conn
            .get_geometry(self.root)
            .map_err(failed_conn("geometry"))?
            .reply()
            .map_err(failed("geometry"))?;
        let range = self
            .conn
            .randr_get_screen_size_range(self.root)
            .map_err(failed_conn("size range"))?
            .reply()
            .map_err(failed("size range"))?;
        let res = self.resources()?;
        let info = self
            .conn
            .randr_get_crtc_info(self.crtc, res.config_timestamp)
            .map_err(failed_conn("crtc"))?
            .reply()
            .map_err(failed("crtc"))?;
        let refresh_mhz = res
            .modes
            .iter()
            .find(|m| m.id == info.mode)
            .map_or(0, mode_refresh_mhz);
        Ok(DisplayState {
            width: geo.width,
            height: geo.height,
            width_mm: self.mm.0,
            height_mm: self.mm.1,
            refresh_mhz,
            min_size: (range.min_width, range.min_height),
            max_size: (range.max_width, range.max_height),
        })
    }

    /// Sets the screen to `width` x `height` at `refresh_hz`, with the physical size that
    /// `dpi` implies. The screen size range is checked first, so an impossible request fails
    /// before anything changes.
    pub fn set_geometry(
        &mut self,
        width: u16,
        height: u16,
        refresh_hz: u32,
        dpi: u32,
    ) -> Result<DisplayState, DisplayError> {
        if !REFRESH_RANGE.contains(&refresh_hz) {
            return Err(DisplayError::OutOfRange(format!(
                "refresh {refresh_hz} Hz is outside {}..={}",
                REFRESH_RANGE.start(),
                REFRESH_RANGE.end()
            )));
        }
        if !DPI_RANGE.contains(&dpi) {
            return Err(DisplayError::OutOfRange(format!(
                "{dpi} dpi is outside {}..={}",
                DPI_RANGE.start(),
                DPI_RANGE.end()
            )));
        }
        let range = self
            .conn
            .randr_get_screen_size_range(self.root)
            .map_err(failed_conn("size range"))?
            .reply()
            .map_err(failed("size range"))?;
        if width < range.min_width
            || height < range.min_height
            || width > range.max_width
            || height > range.max_height
        {
            return Err(DisplayError::OutOfRange(format!(
                "{width}x{height} is outside {}x{}..={}x{}",
                range.min_width, range.min_height, range.max_width, range.max_height
            )));
        }
        let mode = self.mode_for(width, height, refresh_hz)?;
        let res = self.resources()?;
        // 1. CRTC off, so the screen may shrink below the mode that was in use.
        self.conn
            .randr_set_crtc_config(
                self.crtc,
                x11rb::CURRENT_TIME,
                res.config_timestamp,
                0,
                0,
                x11rb::NONE,
                Rotation::ROTATE0,
                &[],
            )
            .map_err(failed_conn("crtc off"))?
            .reply()
            .map_err(failed("crtc off"))?;
        // 2. The screen itself.
        let mm = (
            mm_for(u32::from(width), dpi),
            mm_for(u32::from(height), dpi),
        );
        self.conn
            .randr_set_screen_size(self.root, width, height, mm.0, mm.1)
            .map_err(failed_conn("screen size"))?
            .check()
            .map_err(failed("screen size"))?;
        // 3. CRTC on again with the new mode.
        let res = self.resources()?;
        let set = self
            .conn
            .randr_set_crtc_config(
                self.crtc,
                x11rb::CURRENT_TIME,
                res.config_timestamp,
                0,
                0,
                mode,
                Rotation::ROTATE0,
                &[self.output],
            )
            .map_err(failed_conn("crtc on"))?
            .reply()
            .map_err(failed("crtc on"))?;
        if set.status != randr::SetConfig::SUCCESS {
            return Err(DisplayError::Failed(format!(
                "the CRTC refused the new mode: {:?}",
                set.status
            )));
        }
        self.conn.flush().map_err(failed_conn("flush"))?;
        self.mm = mm;
        self.trim_modes(mode);
        self.state()
    }

    /// Changes only the physical size (so the dots per inch RandR reports) at the current pixel
    /// size.
    pub fn set_dpi(&mut self, dpi: u32) -> Result<DisplayState, DisplayError> {
        if !DPI_RANGE.contains(&dpi) {
            return Err(DisplayError::OutOfRange(format!(
                "{dpi} dpi is outside {}..={}",
                DPI_RANGE.start(),
                DPI_RANGE.end()
            )));
        }
        let s = self.state()?;
        let hz = if s.refresh_mhz == 0 {
            60
        } else {
            (s.refresh_mhz + 500) / 1000
        };
        self.set_geometry(s.width, s.height, hz.clamp(10, 240), dpi)
    }

    /// Writes `Xft.dpi` into the `RESOURCE_MANAGER` property of the root window, keeping every
    /// other line. Applications read it when they start; most do not look again.
    pub fn set_xft_dpi(&mut self, dpi: u32) -> Result<(), DisplayError> {
        if !DPI_RANGE.contains(&dpi) {
            return Err(DisplayError::OutOfRange(format!("{dpi} dpi")));
        }
        let atom = self
            .conn
            .intern_atom(false, b"RESOURCE_MANAGER")
            .map_err(failed_conn("atom"))?
            .reply()
            .map_err(failed("atom"))?
            .atom;
        let old = self
            .conn
            .get_property(
                false,
                self.root,
                atom,
                xproto::AtomEnum::STRING,
                0,
                16 * 1024,
            )
            .map_err(failed_conn("property"))?
            .reply()
            .map_err(failed("property"))?;
        let text = String::from_utf8_lossy(&old.value).into_owned();
        let merged = merge_xft_dpi(&text, dpi);
        self.conn
            .change_property8(
                xproto::PropMode::REPLACE,
                self.root,
                atom,
                xproto::AtomEnum::STRING,
                merged.as_bytes(),
            )
            .map_err(failed_conn("property"))?
            .check()
            .map_err(failed("property"))?;
        Ok(())
    }

    /// The value of `Xft.dpi` in the root window's `RESOURCE_MANAGER`, if set.
    pub fn xft_dpi(&self) -> Result<Option<u32>, DisplayError> {
        let atom = self
            .conn
            .intern_atom(true, b"RESOURCE_MANAGER")
            .map_err(failed_conn("atom"))?
            .reply()
            .map_err(failed("atom"))?
            .atom;
        if atom == 0 {
            return Ok(None);
        }
        let p = self
            .conn
            .get_property(
                false,
                self.root,
                atom,
                xproto::AtomEnum::STRING,
                0,
                16 * 1024,
            )
            .map_err(failed_conn("property"))?
            .reply()
            .map_err(failed("property"))?;
        Ok(String::from_utf8_lossy(&p.value)
            .lines()
            .find_map(|l| l.strip_prefix("Xft.dpi:"))
            .and_then(|v| v.trim().parse().ok()))
    }

    /// Finds or creates a mode of this size and refresh rate and makes the output offer it.
    fn mode_for(&mut self, w: u16, h: u16, hz: u32) -> Result<randr::Mode, DisplayError> {
        let key = Made {
            id: 0,
            width: w,
            height: h,
            refresh_hz: hz,
        };
        if let Some(pos) = self.made.iter().position(|m| {
            (m.width, m.height, m.refresh_hz) == (key.width, key.height, key.refresh_hz)
        }) {
            let m = self.made.remove(pos);
            self.made.push(m);
            return Ok(m.id);
        }
        // The mode the server started with has exactly this size and no timing: use it as is.
        let res = self.resources()?;
        if let Some(m) = res
            .modes
            .iter()
            .find(|m| m.width == w && m.height == h && m.dot_clock == 0 && hz == 60)
        {
            return Ok(m.id);
        }
        let name = format!("{w}x{h}_{hz}");
        let mut info = timing(w, h, hz);
        info.name_len = u16::try_from(name.len()).unwrap_or(0);
        let made = self
            .conn
            .randr_create_mode(self.root, info, name.as_bytes())
            .map_err(failed_conn("create mode"))?
            .reply()
            .map_err(failed("create mode"))?
            .mode;
        self.conn
            .randr_add_output_mode(self.output, made)
            .map_err(failed_conn("add mode"))?
            .check()
            .map_err(failed("add mode"))?;
        self.made.push(Made { id: made, ..key });
        Ok(made)
    }

    /// Destroys the least recently used modes beyond [`MAX_MODES`] (never `keep`).
    fn trim_modes(&mut self, keep: randr::Mode) {
        while self.made.len() > MAX_MODES {
            let Some(pos) = self.made.iter().position(|m| m.id != keep) else {
                break;
            };
            let old = self.made.remove(pos);
            let _ = self.conn.randr_delete_output_mode(self.output, old.id);
            let _ = self.conn.randr_destroy_mode(old.id);
        }
        let _ = self.conn.flush();
    }

    /// Asks the server to send this connection `RRScreenChangeNotify` events (for tests).
    pub fn select_screen_changes(&self) -> Result<(), DisplayError> {
        self.conn
            .randr_select_input(self.root, NotifyMask::SCREEN_CHANGE)
            .map_err(failed_conn("select input"))?
            .check()
            .map_err(failed("select input"))
    }
}

/// `Xft.dpi` merged into the lines of a `RESOURCE_MANAGER` value.
pub(crate) fn merge_xft_dpi(existing: &str, dpi: u32) -> String {
    let mut out: Vec<String> = existing
        .lines()
        .filter(|l| !l.trim_start().starts_with("Xft.dpi:"))
        .map(str::to_string)
        .collect();
    out.push(format!("Xft.dpi:\t{dpi}"));
    let mut s = out.join("\n");
    s.push('\n');
    s
}

/// Refresh rate of a mode in millihertz.
fn mode_refresh_mhz(m: &ModeInfo) -> u32 {
    let total = u64::from(m.htotal) * u64::from(m.vtotal);
    if total == 0 || m.dot_clock == 0 {
        return 0;
    }
    u32::try_from(u64::from(m.dot_clock) * 1000 / total).unwrap_or(0)
}

/// A mode with CVT-like reduced-blanking timing for `hz`.
fn timing(w: u16, h: u16, hz: u32) -> ModeInfo {
    let (w32, h32) = (u32::from(w), u32::from(h));
    let hsync_start = w32 + 48;
    let hsync_end = hsync_start + 32;
    let htotal = hsync_end + 80;
    let vsync_start = h32 + 3;
    let vsync_end = vsync_start + 5;
    let vtotal = vsync_end + 6;
    let dot_clock =
        u32::try_from(u64::from(htotal) * u64::from(vtotal) * u64::from(hz)).unwrap_or(u32::MAX);
    ModeInfo {
        id: 0,
        width: w,
        height: h,
        dot_clock,
        hsync_start: u16::try_from(hsync_start).unwrap_or(u16::MAX),
        hsync_end: u16::try_from(hsync_end).unwrap_or(u16::MAX),
        htotal: u16::try_from(htotal).unwrap_or(u16::MAX),
        hskew: 0,
        vsync_start: u16::try_from(vsync_start).unwrap_or(u16::MAX),
        vsync_end: u16::try_from(vsync_end).unwrap_or(u16::MAX),
        vtotal: u16::try_from(vtotal).unwrap_or(u16::MAX),
        name_len: 0,
        mode_flags: randr::ModeFlag::from(0u8),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn millimetres_and_dpi_round_trip_within_rounding() {
        for dpi in [48u32, 72, 96, 120, 144, 192, 288, 384, 480] {
            for px in [200u32, 390, 844, 1280, 1920, 2560, 4096] {
                let mm = mm_for(px, dpi);
                assert!(mm >= 1);
                let back = dpi_for(px, mm);
                // One millimetre of rounding is at most dpi/25.4 / (px/dpi) relative.
                let tol = (u64::from(dpi) * u64::from(dpi)).div_ceil(u64::from(px) * 25) as u32 + 1;
                assert!(
                    back.abs_diff(dpi) <= tol,
                    "{px}px at {dpi}dpi -> {mm}mm -> {back}dpi (tol {tol})"
                );
            }
        }
        assert_eq!(dpi_for(100, 0), 0);
        assert_eq!(mm_for(0, 96), 1);
    }

    #[test]
    fn xft_dpi_replaces_its_own_line_and_keeps_the_rest() {
        assert_eq!(merge_xft_dpi("", 144), "Xft.dpi:\t144\n");
        assert_eq!(
            merge_xft_dpi("Xft.hinting:\t1\nXft.dpi:\t96\nURxvt.font:\tx\n", 192),
            "Xft.hinting:\t1\nURxvt.font:\tx\nXft.dpi:\t192\n"
        );
    }

    #[test]
    fn timing_gives_the_refresh_that_was_asked_for() {
        for (w, h, hz) in [(1280u16, 800u16, 60u32), (390, 844, 30), (4096, 2304, 144)] {
            let m = timing(w, h, hz);
            let mhz = mode_refresh_mhz(&m);
            assert!(mhz.abs_diff(hz * 1000) <= 1, "{w}x{h}@{hz}: {mhz} mHz");
            assert!(m.htotal > m.hsync_end && m.hsync_end > m.hsync_start && m.hsync_start >= w);
            assert!(m.vtotal > m.vsync_end && m.vsync_end > m.vsync_start && m.vsync_start >= h);
        }
    }
}
