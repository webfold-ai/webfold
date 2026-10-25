//! Synthesized keyboard and pointer input for a Wayland session, through the wlroots
//! virtual-keyboard and virtual-pointer protocols.
//!
//! This is the Wayland counterpart of `uinput-action`: it implements the same
//! [`atspi_perception::UinputActuator`] trait, so the faces can wire it in place of the
//! `/dev/uinput` bridge and the safety gates, freshness checks and audit trail stay where they
//! are. It needs a compositor that advertises `zwp_virtual_keyboard_manager_v1` and
//! `zwlr_virtual_pointer_manager_v1` (sway, labwc, hyprland). Compositors without them, GNOME and
//! KDE among them, are refused at connect time rather than silently given no input.
//!
//! Protocol notes that matter for correctness:
//! * A virtual device lives only as long as the client that created it. [`WaylandBridge`] holds
//!   its devices for as long as the bridge exists, so the seat keeps its keyboard and pointer
//!   capabilities between actions.
//! * The keymap is sent as XKB source text, which the compositor compiles with its own xkb
//!   data. Nothing here links libxkbcommon, so the crate builds as a static musl binary.

use std::time::Instant;

use atspi_perception::actuate::HidRequest;
use atspi_perception::agent::ActionKind;
use atspi_perception::UinputActuator;
use evdev::KeyCode;
use serde_json::Value;
use uinput_action::keyboard::key_for_name;
use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
use wayland_client::protocol::{wl_output, wl_pointer, wl_registry, wl_seat};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, QueueHandle};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
    zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

/// The keyboard layout the virtual keyboard advertises: the compositor's own evdev keycodes
/// and the US layout. `include` lines are resolved by the compositor's xkb data.
pub const KEYMAP_SOURCE: &str = "xkb_keymap {\n\
    \txkb_keycodes { include \"evdev+aliases(qwerty)\" };\n\
    \txkb_types { include \"complete\" };\n\
    \txkb_compat { include \"complete\" };\n\
    \txkb_symbols { include \"pc+us+inet(evdev)\" };\n\
    \txkb_geometry { include \"pc(pc105)\" };\n\
};\n";

/// `zwp_virtual_keyboard_v1.key` takes its state as a plain uint: 1 pressed, 0 released.
const KEY_PRESSED: u32 = 1;
const KEY_RELEASED: u32 = 0;

/// `zwp_virtual_keyboard_v1.keymap` format for XKB text (`wl_keyboard.keymap_format.xkb_v1`).
const KEYMAP_FORMAT_XKB_V1: u32 = 1;

/// One wheel notch in the discrete-axis units the protocol uses.
const NOTCH: i32 = 1;

/// Scroll distance reported alongside each discrete notch, in surface units.
const NOTCH_SURFACE_UNITS: f64 = 15.0;

/// Pixels per motion step while dragging. Matches the uinput bridge, so a drag looks the same
/// whichever actuator carries it out.
const DRAG_STEP_PX: u32 = 8;

const BTN_LEFT: u32 = 0x110;

/// `wl_keyboard` modifier mask bits for the standard modifier map in [`KEYMAP_SOURCE`].
const MOD_SHIFT: u32 = 1 << 0;
const MOD_CTRL: u32 = 1 << 2;
const MOD_ALT: u32 = 1 << 3;
const MOD_SUPER: u32 = 1 << 6;

/// The modifier bit a key contributes while it is held, or 0 for an ordinary key.
pub fn modifier_bit(code: KeyCode) -> u32 {
    match code {
        KeyCode::KEY_LEFTSHIFT | KeyCode::KEY_RIGHTSHIFT => MOD_SHIFT,
        KeyCode::KEY_LEFTCTRL | KeyCode::KEY_RIGHTCTRL => MOD_CTRL,
        KeyCode::KEY_LEFTALT | KeyCode::KEY_RIGHTALT => MOD_ALT,
        KeyCode::KEY_LEFTMETA | KeyCode::KEY_RIGHTMETA => MOD_SUPER,
        _ => 0,
    }
}

/// How many discrete steps a drag from `from` to `to` takes, at least one.
pub fn drag_steps(from: (i32, i32), to: (i32, i32)) -> u32 {
    let dx = (to.0 - from.0).unsigned_abs();
    let dy = (to.1 - from.1).unsigned_abs();
    (dx.max(dy) / DRAG_STEP_PX).max(1)
}

/// The compositor-side state the event callbacks write into. Only the output geometry is
/// needed: absolute pointer motion is expressed against the output's size.
#[derive(Default)]
struct State {
    output_size: Option<(u32, u32)>,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_output::WlOutput, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Mode {
            flags,
            width,
            height,
            ..
        } = event
        {
            let current = flags
                .into_result()
                .map(|f| f.contains(wl_output::Mode::Current))
                .unwrap_or(false);
            if current {
                state.output_size = Some((width as u32, height as u32));
            }
        }
    }
}

delegate_noop!(State: ignore wl_seat::WlSeat);
delegate_noop!(State: ignore ZwpVirtualKeyboardManagerV1);
delegate_noop!(State: ignore ZwpVirtualKeyboardV1);
delegate_noop!(State: ignore ZwlrVirtualPointerManagerV1);
delegate_noop!(State: ignore ZwlrVirtualPointerV1);

/// A connected virtual keyboard and pointer on one seat of one Wayland display.
pub struct WaylandBridge {
    conn: Connection,
    queue: EventQueue<State>,
    state: State,
    keyboard: ZwpVirtualKeyboardV1,
    pointer: ZwlrVirtualPointerV1,
    started: Instant,
}

impl WaylandBridge {
    /// Connects to `$WAYLAND_DISPLAY` and creates the virtual devices. Fails with a reason when
    /// the display is missing, or when the compositor does not offer the virtual-input protocols.
    pub fn connect() -> Result<Self, String> {
        let conn = Connection::connect_to_env()
            .map_err(|e| format!("no Wayland display to connect to: {e}"))?;
        let dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map(std::path::PathBuf::from)
            .ok_or_else(|| "XDG_RUNTIME_DIR is not set; cannot place the keymap".to_string())?;
        Self::over(conn, &dir)
    }

    /// Connects to the compositor listening on the socket at `socket` (for example one Computer's
    /// `<runtime dir>/wayland-1`), without reading or changing this process's environment. The
    /// keymap file is made in the socket's directory.
    pub fn connect_socket(socket: &std::path::Path) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket)
            .map_err(|e| format!("cannot connect to {}: {e}", socket.display()))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("wayland: {e}"))?;
        let dir = socket
            .parent()
            .ok_or_else(|| "the socket path has no directory".to_string())?;
        Self::over(conn, dir)
    }

    fn over(conn: Connection, keymap_dir: &std::path::Path) -> Result<Self, String> {
        let (globals, mut queue): (GlobalList, EventQueue<State>) =
            registry_queue_init(&conn).map_err(|e| format!("registry: {e}"))?;
        let qh = queue.handle();

        let seat: wl_seat::WlSeat = globals
            .bind(&qh, 1..=8, ())
            .map_err(|e| format!("compositor exposes no wl_seat: {e}"))?;
        let kbd_mgr: ZwpVirtualKeyboardManagerV1 = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("compositor lacks zwp_virtual_keyboard_manager_v1: {e}"))?;
        let ptr_mgr: ZwlrVirtualPointerManagerV1 = globals
            .bind(&qh, 1..=2, ())
            .map_err(|e| format!("compositor lacks zwlr_virtual_pointer_manager_v1: {e}"))?;
        let output: wl_output::WlOutput = globals
            .bind(&qh, 1..=4, ())
            .map_err(|e| format!("compositor exposes no wl_output: {e}"))?;

        let mut state = State::default();
        queue
            .roundtrip(&mut state)
            .map_err(|e| format!("roundtrip: {e}"))?;
        let (w, h) = state
            .output_size
            .ok_or_else(|| "compositor reported no current output mode".to_string())?;
        let _ = output;

        let keyboard = kbd_mgr.create_virtual_keyboard(&seat, &qh, ());
        upload_keymap(&keyboard, keymap_dir)?;
        let pointer = ptr_mgr.create_virtual_pointer_with_output(Some(&seat), None, &qh, ());
        queue
            .roundtrip(&mut state)
            .map_err(|e| format!("roundtrip: {e}"))?;
        state.output_size = Some((w, h));

        Ok(Self {
            conn,
            queue,
            state,
            keyboard,
            pointer,
            started: Instant::now(),
        })
    }

    fn time(&self) -> u32 {
        self.started.elapsed().as_millis() as u32
    }

    fn sync(&mut self) -> Result<(), String> {
        self.conn.flush().map_err(|e| format!("flush: {e}"))?;
        self.queue
            .roundtrip(&mut self.state)
            .map(|_| ())
            .map_err(|e| format!("roundtrip: {e}"))
    }

    fn key_chord(&mut self, data: Option<&Value>) -> Result<String, String> {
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
            .map(|name| key_for_name(name).ok_or_else(|| format!("unknown key name {name:?}")))
            .collect::<Result<Vec<_>, _>>()?;

        let t = self.time();
        let mut held = 0u32;
        for code in &codes {
            held |= modifier_bit(*code);
            self.keyboard.modifiers(held, 0, 0, 0);
            self.keyboard.key(t, code.code() as u32, KEY_PRESSED);
        }
        for code in codes.iter().rev() {
            self.keyboard.key(t, code.code() as u32, KEY_RELEASED);
            held &= !modifier_bit(*code);
            self.keyboard.modifiers(held, 0, 0, 0);
        }
        self.sync()?;
        Ok(format!("wayland:key-chord({})", names.join("+")))
    }

    fn move_to(&mut self, x: i32, y: i32) -> Result<(), String> {
        let (w, h) = self
            .state
            .output_size
            .ok_or_else(|| "no output size known".to_string())?;
        let t = self.time();
        self.pointer.motion_absolute(
            t,
            x.clamp(0, w as i32 - 1) as u32,
            y.clamp(0, h as i32 - 1) as u32,
            w,
            h,
        );
        self.pointer.frame();
        self.sync()
    }

    /// Focus by a left click on the middle of the element, for a toolkit that will not grant
    /// `grab_focus`.
    fn click_center(&mut self, request: &HidRequest) -> Result<String, String> {
        let (x, y) = request
            .from
            .ok_or_else(|| "focus target has no on-screen bounds".to_string())?
            .center();
        self.move_to(x, y)?;
        let t = self.time();
        self.pointer
            .button(t, BTN_LEFT, wl_pointer::ButtonState::Pressed);
        self.pointer.frame();
        self.pointer
            .button(t, BTN_LEFT, wl_pointer::ButtonState::Released);
        self.pointer.frame();
        self.sync()?;
        Ok(format!("wayland:click({x},{y}) to focus"))
    }

    fn wheel(&mut self, request: &HidRequest) -> Result<String, String> {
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
        let t = self.time();
        if dy != 0 {
            self.pointer.axis_discrete(
                t,
                wl_pointer::Axis::VerticalScroll,
                dy as f64 * NOTCH_SURFACE_UNITS,
                dy * NOTCH,
            );
        }
        if dx != 0 {
            self.pointer.axis_discrete(
                t,
                wl_pointer::Axis::HorizontalScroll,
                dx as f64 * NOTCH_SURFACE_UNITS,
                dx * NOTCH,
            );
        }
        self.pointer.frame();
        self.sync()?;
        Ok(format!(
            "wayland:wheel(at={x},{y} delta_y={dy} delta_x={dx})"
        ))
    }

    fn drag(&mut self, request: &HidRequest) -> Result<String, String> {
        let from = request
            .from
            .ok_or_else(|| "drag source has no on-screen bounds".to_string())?
            .center();
        let to = request
            .to
            .ok_or_else(|| "drag destination has no on-screen bounds".to_string())?
            .center();
        self.move_to(from.0, from.1)?;
        let t = self.time();
        self.pointer
            .button(t, BTN_LEFT, wl_pointer::ButtonState::Pressed);
        self.pointer.frame();
        self.sync()?;

        let steps = drag_steps(from, to);
        for i in 1..=steps {
            let x = from.0 + (to.0 - from.0) * i as i32 / steps as i32;
            let y = from.1 + (to.1 - from.1) * i as i32 / steps as i32;
            self.move_to(x, y)?;
        }

        let t = self.time();
        self.pointer
            .button(t, BTN_LEFT, wl_pointer::ButtonState::Released);
        self.pointer.frame();
        self.sync()?;
        Ok(format!(
            "wayland:drag(({},{})->({},{}))",
            from.0, from.1, to.0, to.1
        ))
    }
}

/// Sends [`KEYMAP_SOURCE`] to the virtual keyboard through an unlinked file.
///
/// The file is created in the runtime directory and removed at once, so only the open descriptor
/// remains. The compositor maps it; nothing is left behind on disk.
fn upload_keymap(keyboard: &ZwpVirtualKeyboardV1, dir: &std::path::Path) -> Result<(), String> {
    use std::io::Write;
    use std::os::fd::AsFd;

    let path = dir.join(format!("cua-keymap-{}", std::process::id()));
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| format!("creating keymap file: {e}"))?;
    std::fs::remove_file(&path).map_err(|e| format!("unlinking keymap file: {e}"))?;
    let mut bytes = KEYMAP_SOURCE.as_bytes().to_vec();
    bytes.push(0);
    file.write_all(&bytes)
        .map_err(|e| format!("writing keymap: {e}"))?;
    keyboard.keymap(KEYMAP_FORMAT_XKB_V1, file.as_fd(), bytes.len() as u32);
    Ok(())
}

impl UinputActuator for WaylandBridge {
    fn act(&mut self, request: &HidRequest) -> Result<String, String> {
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
    fn modifiers_map_to_their_keymap_bits() {
        assert_eq!(modifier_bit(KeyCode::KEY_LEFTSHIFT), MOD_SHIFT);
        assert_eq!(modifier_bit(KeyCode::KEY_RIGHTCTRL), MOD_CTRL);
        assert_eq!(modifier_bit(KeyCode::KEY_LEFTALT), MOD_ALT);
        assert_eq!(modifier_bit(KeyCode::KEY_LEFTMETA), MOD_SUPER);
        assert_eq!(modifier_bit(KeyCode::KEY_A), 0);
    }

    #[test]
    fn drag_takes_at_least_one_step_and_scales_with_distance() {
        assert_eq!(drag_steps((10, 10), (10, 10)), 1);
        assert_eq!(drag_steps((0, 0), (80, 20)), 10);
        assert_eq!(drag_steps((100, 0), (0, 0)), 12);
    }

    #[test]
    fn keymap_source_is_a_complete_xkb_keymap() {
        for section in [
            "xkb_keycodes",
            "xkb_types",
            "xkb_compat",
            "xkb_symbols",
            "xkb_geometry",
        ] {
            assert!(KEYMAP_SOURCE.contains(section), "missing {section}");
        }
        assert!(KEYMAP_SOURCE.trim_end().ends_with("};"));
    }
}
