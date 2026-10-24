//! `InputSink` over X11 XTEST.
//!
//! RFB sends X11 *keysyms*; XTEST wants *keycodes*. The keycode table is fetched from the server
//! (never assumed), and these cases are handled the way a VNC server must:
//!
//! * a character that needs Shift while the client has not pressed it gets a temporary Shift, and
//!   one that must not be shifted while Shift is held gets Shift released for the stroke; both are
//!   undone when the key is released. Function keys, arrows and modifiers never disturb modifiers
//!   (so Shift+Tab stays Shift+Tab);
//! * a keysym absent from the layout (for example `é` on a US layout) is bound to a spare keycode
//!   for the stroke;
//! * everything that is held down is released by [`InputSink::release_all`].

use crate::connect::{DisplayAddr, X11Error};
use computer_rfb::{InputSink, SinkError, TouchEvent, TouchToPointer};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::randr::{ConnectionExt as _, NotifyMask};
use x11rb::protocol::xproto::{ConnectionExt as _, Window};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

const KEY_PRESS: u8 = 2;
const KEY_RELEASE: u8 = 3;
const BUTTON_PRESS: u8 = 4;
const BUTTON_RELEASE: u8 = 5;
const MOTION_NOTIFY: u8 = 6;

const XK_SHIFT_L: u32 = 0xffe1;
const XK_SHIFT_R: u32 = 0xffe2;

/// Most keys that may be held down at once; further presses are refused.
const MAX_HELD: usize = 64;

/// How often the pointer path looks (without blocking) for a screen resize. The X server clamps
/// pointer motion to the screen itself, so a stale size here only makes the clamp in this file
/// stricter or looser for a few milliseconds; it never lets an event outside the screen through.
const SIZE_CHECK_EVERY: Duration = Duration::from_millis(25);

#[derive(Clone, Copy, Debug)]
struct Slot {
    keycode: u8,
    /// 0 = unshifted, 1 = shifted.
    level: u8,
}

struct Held {
    keycode: u8,
    /// Modifier changes to undo when the key goes up: (keycode, press?).
    restore: Vec<(u8, bool)>,
    scratch: bool,
}

/// XTEST input injector for one X display (one X connection).
pub struct X11Input {
    conn: RustConnection,
    root: Window,
    size: (u16, u16),
    table: HashMap<u32, Slot>,
    shift_codes: Vec<u8>,
    scratch_keycode: Option<u8>,
    per: u8,
    held: HashMap<u32, Held>,
    pressed: Vec<u8>,
    buttons: u8,
    pos: Option<(u16, u16)>,
    size_checked: Instant,
    touch: TouchToPointer,
}

/// Keysyms that produce text and so need the right Shift state. Function keys, keypad keys,
/// modifiers and the like (0xfe00 and up) do not.
fn is_character(keysym: u32) -> bool {
    matches!(keysym, 0x20..=0x7e | 0xa0..=0xfe00 | 0x0100_0000..=0x0110_ffff)
}

/// Maps the Unicode keysym range onto Latin-1 keysyms where they coincide.
fn normalize(keysym: u32) -> u32 {
    match keysym {
        0x0100_00a0..=0x0100_00ff => keysym - 0x0100_0000,
        k => k,
    }
}

fn io(what: &'static str) -> impl Fn(x11rb::errors::ConnectionError) -> SinkError {
    move |e| SinkError::Fatal(format!("{what}: {e}"))
}

impl X11Input {
    /// Connects, checks XTEST, and loads the keyboard table.
    pub fn connect(addr: &DisplayAddr) -> Result<Self, X11Error> {
        let (conn, screen_num) = addr.connect()?;
        let (root, size, min, max) = {
            let setup = conn.setup();
            let s = setup
                .roots
                .get(screen_num)
                .ok_or_else(|| X11Error::Setup("no such screen".into()))?;
            (
                s.root,
                (s.width_in_pixels, s.height_in_pixels),
                setup.min_keycode,
                setup.max_keycode,
            )
        };
        conn.xtest_get_version(2, 2)
            .map_err(|e| X11Error::Protocol(format!("XTEST: {e}")))?
            .reply()
            .map_err(|e| X11Error::Protocol(format!("the X server has no XTEST: {e}")))?;
        if let Ok(c) = conn.randr_select_input(root, NotifyMask::SCREEN_CHANGE) {
            let _ = c.check();
        }
        let count = max - min + 1;
        let map = conn
            .get_keyboard_mapping(min, count)
            .map_err(|e| X11Error::Protocol(format!("keyboard mapping: {e}")))?
            .reply()
            .map_err(|e| X11Error::Protocol(format!("keyboard mapping: {e}")))?;
        let per = map.keysyms_per_keycode;
        if per == 0 {
            return Err(X11Error::Setup("empty keyboard mapping".into()));
        }
        let mut table = HashMap::new();
        let mut scratch = None;
        // Level 0 first so an unshifted way to type a keysym always wins over a shifted one.
        for level in 0..2u8 {
            for (i, row) in map.keysyms.chunks(usize::from(per)).enumerate() {
                let keycode = min.saturating_add(u8::try_from(i).unwrap_or(u8::MAX));
                if level == 0 && row.iter().all(|k| *k == 0) && scratch.is_none() {
                    scratch = Some(keycode);
                }
                if let Some(&ks) = row.get(usize::from(level)) {
                    if ks != 0 {
                        table.entry(ks).or_insert(Slot { keycode, level });
                    }
                }
            }
        }
        let shift_codes = [XK_SHIFT_L, XK_SHIFT_R]
            .iter()
            .filter_map(|k| table.get(k).map(|s| s.keycode))
            .collect();
        Ok(Self {
            conn,
            root,
            size,
            table,
            shift_codes,
            scratch_keycode: scratch,
            per,
            held: HashMap::new(),
            pressed: Vec::new(),
            buttons: 0,
            pos: None,
            size_checked: Instant::now(),
            touch: TouchToPointer::new(),
        })
    }

    /// The screen size this injector clamps pointer events to.
    pub fn screen_size(&self) -> (u16, u16) {
        self.size
    }

    /// Picks up a screen resize that has been announced, without blocking.
    fn refresh_size(&mut self) {
        if self.size_checked.elapsed() < SIZE_CHECK_EVERY {
            return;
        }
        self.size_checked = Instant::now();
        while let Ok(Some(ev)) = self.conn.poll_for_event() {
            if let x11rb::protocol::Event::RandrScreenChangeNotify(n) = ev {
                if n.width > 0 && n.height > 0 {
                    self.size = (n.width, n.height);
                }
            }
        }
    }

    fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) -> Result<(), SinkError> {
        self.conn
            .xtest_fake_input(kind, detail, 0, self.root, x, y, 0)
            .map_err(io("XTEST"))?;
        Ok(())
    }

    fn flush(&self) -> Result<(), SinkError> {
        self.conn.flush().map_err(io("flush"))
    }

    fn press(&mut self, keycode: u8) -> Result<(), SinkError> {
        self.fake(KEY_PRESS, keycode, 0, 0)?;
        if !self.pressed.contains(&keycode) {
            self.pressed.push(keycode);
        }
        Ok(())
    }

    fn release(&mut self, keycode: u8) -> Result<(), SinkError> {
        self.fake(KEY_RELEASE, keycode, 0, 0)?;
        self.pressed.retain(|k| *k != keycode);
        Ok(())
    }

    fn shift_active(&self) -> bool {
        self.shift_codes.iter().any(|c| self.pressed.contains(c))
    }

    /// Binds `keysym` to the spare keycode and returns it.
    fn bind_scratch(&mut self, keysym: u32) -> Result<u8, SinkError> {
        let keycode = self.scratch_keycode.ok_or(SinkError::Refused)?;
        if self.held.values().any(|h| h.scratch) {
            return Err(SinkError::Refused); // the spare keycode is in use by a held key
        }
        let syms = vec![keysym; usize::from(self.per)];
        self.conn
            .change_keyboard_mapping(1, keycode, self.per, &syms)
            .map_err(io("keyboard mapping"))?;
        // Make sure the server has applied it before the key event that depends on it.
        self.conn
            .get_input_focus()
            .map_err(io("sync"))?
            .reply()
            .map_err(|e| SinkError::Fatal(format!("sync: {e}")))?;
        Ok(keycode)
    }
}

impl InputSink for X11Input {
    fn key(&mut self, down: bool, keysym: u32) -> Result<(), SinkError> {
        let keysym = normalize(keysym);
        if !down {
            let Some(h) = self.held.remove(&keysym) else {
                return Ok(()); // a release for a key this sink never pressed
            };
            self.release(h.keycode)?;
            for (code, press) in h.restore {
                if press {
                    self.press(code)?;
                } else {
                    self.release(code)?;
                }
            }
            return self.flush();
        }
        if self.held.contains_key(&keysym) {
            // Auto-repeat: another press of the same key.
            if let Some(h) = self.held.get(&keysym) {
                let code = h.keycode;
                self.fake(KEY_PRESS, code, 0, 0)?;
            }
            return self.flush();
        }
        if self.held.len() >= MAX_HELD {
            return Err(SinkError::Refused);
        }
        let mut restore = Vec::new();
        let (keycode, level, scratch) = match self.table.get(&keysym).copied() {
            Some(Slot { keycode, level }) => (keycode, Some(level), false),
            None => (self.bind_scratch(keysym)?, None, true),
        };
        if is_character(keysym) {
            let want_shift = level == Some(1);
            if want_shift && !self.shift_active() {
                if let Some(&sh) = self.shift_codes.first() {
                    self.press(sh)?;
                    restore.push((sh, false));
                }
            } else if !want_shift && self.shift_active() {
                let active: Vec<u8> = self
                    .shift_codes
                    .iter()
                    .copied()
                    .filter(|c| self.pressed.contains(c))
                    .collect();
                for c in active {
                    self.release(c)?;
                    restore.push((c, true));
                }
            }
        }
        self.press(keycode)?;
        self.held.insert(
            keysym,
            Held {
                keycode,
                restore,
                scratch,
            },
        );
        self.flush()
    }

    fn pointer(&mut self, buttons: u8, x: u16, y: u16) -> Result<(), SinkError> {
        self.refresh_size();
        let x = x.min(self.size.0.saturating_sub(1));
        let y = y.min(self.size.1.saturating_sub(1));
        if self.pos != Some((x, y)) {
            self.fake(MOTION_NOTIFY, 0, x as i16, y as i16)?;
            self.pos = Some((x, y));
        }
        let changed = buttons ^ self.buttons;
        for bit in 0..7u8 {
            if changed & (1 << bit) != 0 {
                let kind = if buttons & (1 << bit) != 0 {
                    BUTTON_PRESS
                } else {
                    BUTTON_RELEASE
                };
                self.fake(kind, bit + 1, 0, 0)?;
            }
        }
        // Bit 7 has no X button; remember it so a held bit does not retrigger.
        self.buttons = buttons & 0x7f;
        self.flush()
    }

    /// A desktop has one pointer: touch becomes that pointer (see [`TouchToPointer`]).
    fn touch(&mut self, ev: TouchEvent) -> Result<(), SinkError> {
        match self.touch.translate(ev) {
            Some((buttons, x, y)) => self.pointer(buttons, x, y),
            None => Err(SinkError::Refused),
        }
    }

    fn release_all(&mut self) {
        let keys: Vec<u8> = self.pressed.iter().rev().copied().collect();
        for k in keys {
            let _ = self.fake(KEY_RELEASE, k, 0, 0);
        }
        self.pressed.clear();
        self.held.clear();
        for bit in 0..7u8 {
            if self.buttons & (1 << bit) != 0 {
                let _ = self.fake(BUTTON_RELEASE, bit + 1, 0, 0);
            }
        }
        self.buttons = 0;
        if let Some(code) = self.scratch_keycode {
            // Leave the spare keycode empty again.
            let blank = vec![0u32; usize::from(self.per)];
            let _ = self.conn.change_keyboard_mapping(1, code, self.per, &blank);
        }
        let _ = self.conn.flush();
    }
}
