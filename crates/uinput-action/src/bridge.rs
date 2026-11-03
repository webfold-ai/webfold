//! The HID half of a desktop session: one `/dev/uinput` pointer and keyboard that answer the
//! `key`, `scroll` and `drag` actions the accessibility bus cannot carry.
//!
//! This is the one implementation of [`atspi_perception::UinputActuator`] that every face shares —
//! the MCP server, `cua-adapter` and `atspi-ego-lite` all wire it the same way, so a chord or a
//! wheel notch means the same thing whichever door the agent came through.

use atspi_perception::actuate::HidRequest;
use atspi_perception::agent::ActionKind;
use atspi_perception::UinputActuator;
use serde_json::Value;

use crate::keyboard::key_for_name;
use crate::{Button, Keyboard, Pointer, ScrollAxis};

/// One wheel notch in the high-resolution units `/dev/uinput` takes (input-event-codes.h).
const WHEEL_UNITS_PER_NOTCH: i32 = 120;

/// Pixels per motion step while dragging. Below the consumer-side threshold for libinput, so the
/// receiving widget sees a continuous drag rather than a teleport.
const DRAG_STEP_PX: i32 = 8;

pub struct UinputBridge {
    pub pointer: Pointer,
    pub keyboard: Keyboard,
}

impl UinputBridge {
    /// Opens both virtual devices. Fails when `/dev/uinput` is not writable by this process, which
    /// is the caller's cue to run without HID actions rather than to pretend they exist.
    pub fn open() -> crate::Result<Self> {
        Ok(Self {
            pointer: Pointer::open()?,
            keyboard: Keyboard::open()?,
        })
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
        self.keyboard
            .key_chord(&codes)
            .map_err(|e| format!("key chord failed: {e}"))?;
        Ok(format!("uinput:key-chord({})", names.join("+")))
    }

    fn wheel(&mut self, request: &HidRequest) -> Result<String, String> {
        let (x, y) = request
            .from
            .ok_or_else(|| "scroll target has no on-screen bounds".to_string())?
            .center();
        let axis_value = |key: &str| {
            request
                .data
                .as_ref()
                .and_then(|d| d.get(key))
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32
        };
        let (dy, dx) = (axis_value("delta_y"), axis_value("delta_x"));
        // The wheel must be over the element it is meant for, so the pointer moves first.
        self.pointer
            .move_to_absolute(x, y)
            .map_err(|e| format!("moving the pointer failed: {e}"))?;
        if dy != 0 {
            self.pointer
                .scroll(dy * WHEEL_UNITS_PER_NOTCH, ScrollAxis::Vertical)
                .map_err(|e| format!("wheel failed: {e}"))?;
        }
        if dx != 0 {
            self.pointer
                .scroll(dx * WHEEL_UNITS_PER_NOTCH, ScrollAxis::Horizontal)
                .map_err(|e| format!("wheel failed: {e}"))?;
        }
        Ok(format!(
            "uinput:wheel(at={x},{y} delta_y={dy} delta_x={dx})"
        ))
    }

    fn drag(&mut self, request: &HidRequest) -> Result<String, String> {
        let (fx, fy) = request
            .from
            .ok_or_else(|| "drag source has no on-screen bounds".to_string())?
            .center();
        let (tx, ty) = request
            .to
            .ok_or_else(|| "drag destination has no on-screen bounds".to_string())?
            .center();
        self.pointer
            .drag(fx, fy, tx, ty, Button::Left, DRAG_STEP_PX)
            .map_err(|e| format!("drag failed: {e}"))?;
        Ok(format!("uinput:drag(({fx},{fy})->({tx},{ty}))"))
    }
}

impl UinputActuator for UinputBridge {
    fn act(&mut self, request: &HidRequest) -> Result<String, String> {
        match request.kind {
            ActionKind::Key => self.key_chord(request.data.as_ref()),
            ActionKind::Scroll => self.wheel(request),
            ActionKind::Drag => self.drag(request),
            other => Err(format!(
                "{} is not an action this bridge synthesizes",
                other.as_str()
            )),
        }
    }
}
