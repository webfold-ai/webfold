use crate::error::Result;
use evdev::uinput::{VirtualDevice, VirtualDeviceBuilder};
use evdev::{AttributeSet, EventType, InputEvent, KeyCode, RelativeAxisCode};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Button {
    Left,
    Right,
    Middle,
}

impl Button {
    fn key_code(self) -> KeyCode {
        match self {
            Button::Left => KeyCode::BTN_LEFT,
            Button::Right => KeyCode::BTN_RIGHT,
            Button::Middle => KeyCode::BTN_MIDDLE,
        }
    }
}

pub struct Pointer {
    device: VirtualDevice,
    /// The compositor sees relative motion (`REL_X`/`REL_Y`) — there is no absolute-position
    /// virtual mouse API here, so `move_to`'s target is reached by emitting the *delta* from
    /// wherever the real cursor currently is. Since this process never reads the cursor's
    /// actual position back (no absolute pointer query exists over `/dev/uinput`), the only
    /// honest thing to track is where *this struct* last told the device to move — which
    /// only matches the real cursor if every movement went through this `Pointer` and nothing
    /// else (another input source, a compositor-side warp) moved it in between. Documented
    /// here because it's exactly the kind of assumption that silently breaks in a real desktop
    /// session, not a hidden implementation detail.
    last_known: (i32, i32),
}

impl Pointer {
    pub fn open() -> Result<Self> {
        let mut buttons = AttributeSet::<KeyCode>::new();
        buttons.insert(KeyCode::BTN_LEFT);
        buttons.insert(KeyCode::BTN_RIGHT);
        buttons.insert(KeyCode::BTN_MIDDLE);

        let mut axes = AttributeSet::<RelativeAxisCode>::new();
        axes.insert(RelativeAxisCode::REL_X);
        axes.insert(RelativeAxisCode::REL_Y);

        let device = VirtualDeviceBuilder::new()?
            .name("AT-SPI2-cua virtual pointer")
            .with_keys(&buttons)?
            .with_relative_axes(&axes)?
            .build()?;

        Ok(Self {
            device,
            last_known: (0, 0),
        })
    }

    /// Emits a relative move from `last_known` to `(x, y)`, then a `SYN_REPORT` — evdev
    /// consumers (compositors, `libinput`) expect one sync event closing each input "frame";
    /// omitting it is a real, easy-to-miss bug (events sit unflushed until the next
    /// unrelated sync happens to fire).
    pub fn move_to(&mut self, x: i32, y: i32) -> Result<()> {
        let (dx, dy) = (x - self.last_known.0, y - self.last_known.1);
        let events = [
            InputEvent::new(EventType::RELATIVE.0, RelativeAxisCode::REL_X.0, dx),
            InputEvent::new(EventType::RELATIVE.0, RelativeAxisCode::REL_Y.0, dy),
            InputEvent::new(EventType::SYNCHRONIZATION.0, 0, 0),
        ];
        self.device.emit(&events)?;
        self.last_known = (x, y);
        Ok(())
    }

    /// Press-then-release at the pointer's current (`last_known`) position — callers wanting
    /// a click at a specific point should use [`click_at`](Self::click_at), which moves first.
    pub fn click(&mut self, button: Button) -> Result<()> {
        let code = button.key_code().0;
        self.device.emit(&[
            InputEvent::new(EventType::KEY.0, code, 1), // 1 = pressed
            InputEvent::new(EventType::SYNCHRONIZATION.0, 0, 0),
        ])?;
        self.device.emit(&[
            InputEvent::new(EventType::KEY.0, code, 0), // 0 = released
            InputEvent::new(EventType::SYNCHRONIZATION.0, 0, 0),
        ])?;
        Ok(())
    }

    pub fn click_at(&mut self, x: i32, y: i32, button: Button) -> Result<()> {
        self.move_to(x, y)?;
        self.click(button)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_maps_to_the_correct_linux_scancode() {
        // Real Linux input-event-codes.h values, not invented — BTN_LEFT/RIGHT/MIDDLE are
        // 0x110/0x111/0x112 per the kernel headers (evdev::KeyCode mirrors them exactly).
        assert_eq!(Button::Left.key_code(), KeyCode::BTN_LEFT);
        assert_eq!(Button::Right.key_code(), KeyCode::BTN_RIGHT);
        assert_eq!(Button::Middle.key_code(), KeyCode::BTN_MIDDLE);
    }
}
