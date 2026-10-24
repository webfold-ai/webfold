//! Synthesized keyboard and pointer input for an X11 display, through the XTEST extension.
//!
//! XTEST is the same input stack a real device feeds: the X server delivers these events to the
//! focused window exactly as it would deliver hardware events. That makes it a real HID-level
//! actuator that does not need `/dev/uinput`, which a container without the kernel module cannot
//! create. It implements the same [`atspi_perception::UinputActuator`] trait as the other two
//! bridges, so the faces, the safety gates and the audit trail are shared.
//!
//! Keycodes are taken as evdev code + 8, the mapping the default `evdev` xkb rules use. The bridge
//! checks that mapping against the server's keyboard table when it connects, and refuses to start
//! on a server whose layout does not match, rather than typing the wrong characters.

use atspi_perception::actuate::HidRequest;
use atspi_perception::agent::ActionKind;
use atspi_perception::UinputActuator;
use serde_json::Value;
use uinput_action::keyboard::key_for_name;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, Window};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

/// XTEST event types (X11 core event numbers).
const KEY_PRESS: u8 = 2;
const KEY_RELEASE: u8 = 3;
const BUTTON_PRESS: u8 = 4;
const BUTTON_RELEASE: u8 = 5;
const MOTION_NOTIFY: u8 = 6;

/// Core button numbers: 1 left, 4 and 5 vertical wheel, 6 and 7 horizontal wheel.
const BUTTON_LEFT: u8 = 1;
const WHEEL_UP: u8 = 4;
const WHEEL_DOWN: u8 = 5;
const WHEEL_LEFT: u8 = 6;
const WHEEL_RIGHT: u8 = 7;

/// Pixels per motion step while dragging, matching the other bridges.
const DRAG_STEP_PX: u32 = 8;

/// The offset between evdev key codes and X keycodes under the default xkb rules.
pub const EVDEV_TO_X_OFFSET: u8 = 8;

/// The keysym the X server must report for a letter key with no modifiers. `a` is 0x61.
const KEYSYM_A: u32 = 0x61;

/// Evdev code of `KEY_A`, used to check the keymap offset.
const EVDEV_KEY_A: u16 = 30;

/// Maps a key name to its X keycode, without a server connection, for the names the chord table
/// knows. `None` for an unknown name.
pub fn keycode_for_name(name: &str) -> Option<u8> {
    let code = key_for_name(name)?.code();
    u8::try_from(code).ok()?.checked_add(EVDEV_TO_X_OFFSET)
}

/// The number of notches one wheel event represents.
fn wheel_clicks(delta: i32) -> (u8, u32) {
    (
        if delta > 0 { WHEEL_UP } else { WHEEL_DOWN },
        delta.unsigned_abs(),
    )
}

/// How many discrete steps a drag from `from` to `to` takes, at least one.
pub fn drag_steps(from: (i32, i32), to: (i32, i32)) -> u32 {
    let dx = (to.0 - from.0).unsigned_abs();
    let dy = (to.1 - from.1).unsigned_abs();
    (dx.max(dy) / DRAG_STEP_PX).max(1)
}

/// Decides whether the bridge may inject input right now, and runs the injection under that
/// decision. The Computer takeover arbiter (`computer-session`) implements this so an agent action
/// is refused while a human holds the desktop. `inject` must be called at most once, and only if
/// the gate permits; whatever it returns is handed back.
pub trait InputGate: Send + Sync {
    /// Runs `inject` if permitted, otherwise returns the refusal reason.
    fn permit_and_run(
        &self,
        inject: &mut dyn FnMut() -> Result<String, String>,
    ) -> Result<String, String>;
}

/// A connected XTEST bridge on one display.
pub struct X11Bridge {
    conn: RustConnection,
    root: Window,
    width: u16,
    height: u16,
    gate: Option<std::sync::Arc<dyn InputGate>>,
}

impl X11Bridge {
    /// Connects to `$DISPLAY`, confirms the XTEST extension, and confirms the keymap offset.
    pub fn connect() -> Result<Self, String> {
        let (conn, screen_num) =
            x11rb::connect(None).map_err(|e| format!("cannot connect to the X display: {e}"))?;
        Self::from_connection(conn, screen_num)
    }

    /// Uses an already-open connection (for example one made with an explicit cookie) and applies
    /// the same XTEST and keymap checks as [`X11Bridge::connect`].
    pub fn from_connection(conn: RustConnection, screen_num: usize) -> Result<Self, String> {
        let (root, width, height) = {
            let screen = &conn.setup().roots[screen_num];
            (screen.root, screen.width_in_pixels, screen.height_in_pixels)
        };
        conn.xtest_get_version(2, 2)
            .map_err(|e| format!("XTEST: {e}"))?
            .reply()
            .map_err(|e| format!("the X server has no XTEST extension: {e}"))?;

        let bridge = Self {
            conn,
            root,
            width,
            height,
            gate: None,
        };
        bridge.check_keymap_offset()?;
        Ok(bridge)
    }

    /// Puts every action behind `gate`: an action the gate refuses is not sent.
    pub fn with_gate(mut self, gate: std::sync::Arc<dyn InputGate>) -> Self {
        self.gate = Some(gate);
        self
    }

    /// Verifies that keycode `evdev(KEY_A) + 8` reports the keysym for `a`.
    fn check_keymap_offset(&self) -> Result<(), String> {
        let keycode = EVDEV_KEY_A as u8 + EVDEV_TO_X_OFFSET;
        let mapping = self
            .conn
            .get_keyboard_mapping(keycode, 1)
            .map_err(|e| format!("keyboard mapping: {e}"))?
            .reply()
            .map_err(|e| format!("keyboard mapping: {e}"))?;
        match mapping.keysyms.first() {
            Some(&sym) if sym == KEYSYM_A => Ok(()),
            other => Err(format!(
                "the X keymap is not the evdev layout: keycode {keycode} reports keysym {other:?}, \
                 expected {KEYSYM_A:#x}"
            )),
        }
    }

    fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) -> Result<(), String> {
        self.conn
            .xtest_fake_input(kind, detail, 0, self.root, x, y, 0)
            .map_err(|e| format!("XTEST fake input: {e}"))?;
        Ok(())
    }

    fn sync(&self) -> Result<(), String> {
        self.conn.flush().map_err(|e| format!("flush: {e}"))?;
        self.conn
            .get_input_focus()
            .map_err(|e| format!("sync: {e}"))?
            .reply()
            .map_err(|e| format!("sync: {e}"))?;
        Ok(())
    }

    fn move_to(&self, x: i32, y: i32) -> Result<(), String> {
        let x = x.clamp(0, self.width as i32 - 1) as i16;
        let y = y.clamp(0, self.height as i32 - 1) as i16;
        self.fake(MOTION_NOTIFY, 0, x, y)
    }

    fn key_chord(&self, data: Option<&Value>) -> Result<String, String> {
        let names = data
            .and_then(|d| d.get("keys"))
            .and_then(Value::as_array)
            .ok_or_else(|| "key needs data.keys (a non-empty array of key names)".to_string())?
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| "data.keys entries must be strings".to_string())
            })
            .collect::<Result<Vec<String>, String>>()?;
        let codes = names
            .iter()
            .map(|name| keycode_for_name(name).ok_or_else(|| format!("unknown key name {name:?}")))
            .collect::<Result<Vec<_>, _>>()?;
        for code in &codes {
            self.fake(KEY_PRESS, *code, 0, 0)?;
        }
        for code in codes.iter().rev() {
            self.fake(KEY_RELEASE, *code, 0, 0)?;
        }
        self.sync()?;
        Ok(format!("xtest:key-chord({})", names.join("+")))
    }

    /// Focus by a left click on the middle of the element: what a person does when the toolkit
    /// will not grant `grab_focus`.
    fn click_center(&self, request: &HidRequest) -> Result<String, String> {
        let (x, y) = request
            .from
            .ok_or_else(|| "focus target has no on-screen bounds".to_string())?
            .center();
        self.move_to(x, y)?;
        self.fake(BUTTON_PRESS, BUTTON_LEFT, 0, 0)?;
        self.fake(BUTTON_RELEASE, BUTTON_LEFT, 0, 0)?;
        Ok(format!("xtest click at ({x}, {y}) to focus"))
    }

    fn wheel(&self, request: &HidRequest) -> Result<String, String> {
        let (x, y) = request
            .from
            .ok_or_else(|| "scroll target has no on-screen bounds".to_string())?
            .center();
        let value = |key: &str| {
            request
                .data
                .as_ref()
                .and_then(|d| d.get(key))
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32
        };
        let (dy, dx) = (value("delta_y"), value("delta_x"));
        self.move_to(x, y)?;
        if dy != 0 {
            let (button, clicks) = wheel_clicks(dy);
            for _ in 0..clicks {
                self.fake(BUTTON_PRESS, button, 0, 0)?;
                self.fake(BUTTON_RELEASE, button, 0, 0)?;
            }
        }
        if dx != 0 {
            let (button, clicks) = wheel_clicks(dx);
            let button = if button == WHEEL_UP {
                WHEEL_RIGHT
            } else {
                WHEEL_LEFT
            };
            for _ in 0..clicks {
                self.fake(BUTTON_PRESS, button, 0, 0)?;
                self.fake(BUTTON_RELEASE, button, 0, 0)?;
            }
        }
        self.sync()?;
        Ok(format!("xtest:wheel(at={x},{y} delta_y={dy} delta_x={dx})"))
    }

    fn drag(&self, request: &HidRequest) -> Result<String, String> {
        let from = request
            .from
            .ok_or_else(|| "drag source has no on-screen bounds".to_string())?
            .center();
        let to = request
            .to
            .ok_or_else(|| "drag destination has no on-screen bounds".to_string())?
            .center();
        self.move_to(from.0, from.1)?;
        self.fake(BUTTON_PRESS, BUTTON_LEFT, 0, 0)?;
        let steps = drag_steps(from, to);
        for i in 1..=steps {
            let x = from.0 + (to.0 - from.0) * i as i32 / steps as i32;
            let y = from.1 + (to.1 - from.1) * i as i32 / steps as i32;
            self.move_to(x, y)?;
        }
        self.fake(BUTTON_RELEASE, BUTTON_LEFT, 0, 0)?;
        self.sync()?;
        Ok(format!(
            "xtest:drag(({},{})->({},{}))",
            from.0, from.1, to.0, to.1
        ))
    }
}

impl UinputActuator for X11Bridge {
    fn act(&mut self, request: &HidRequest) -> Result<String, String> {
        match self.gate.clone() {
            Some(gate) => gate.permit_and_run(&mut || self.act_ungated(request)),
            None => self.act_ungated(request),
        }
    }
}

impl X11Bridge {
    fn act_ungated(&mut self, request: &HidRequest) -> Result<String, String> {
        match request.kind {
            ActionKind::Key => self.key_chord(request.data.as_ref()),
            ActionKind::Scroll => self.wheel(request),
            ActionKind::Drag => self.drag(request),
            ActionKind::Focus => self.click_center(request),
            other => Err(format!(
                "{} is not an action this bridge synthesizes",
                other.as_str()
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keycodes_are_evdev_plus_the_standard_offset() {
        assert_eq!(keycode_for_name("a"), Some(38));
        assert_eq!(keycode_for_name("enter"), Some(28 + 8));
        assert_eq!(keycode_for_name("no-such-key"), None);
    }

    #[test]
    fn wheel_direction_follows_the_sign_and_counts_notches() {
        assert_eq!(wheel_clicks(3), (WHEEL_UP, 3));
        assert_eq!(wheel_clicks(-2), (WHEEL_DOWN, 2));
    }

    #[test]
    fn drag_takes_at_least_one_step() {
        assert_eq!(drag_steps((5, 5), (5, 5)), 1);
        assert_eq!(drag_steps((0, 0), (80, 20)), 10);
    }
}
