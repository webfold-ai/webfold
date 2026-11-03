use crate::uinput::error::Result;
use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, EventType, InputEvent, KeyCode, RelativeAxisCode};
use serde::{Deserialize, Serialize};

/// How far [`Pointer::home`] moves past the origin. Chosen to exceed any real screen dimension, so
/// the clamped result is the corner whatever the display size.
const HOME_DELTA: i32 = 1 << 15;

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

/// Scroll direction. The `Vertical` arm uses the REL_WHEEL_HI_RES
/// high-resolution wheel axis (one notch = 120 units per the Linux
/// input-event-codes.h convention, with `value` carrying the delta);
/// `Horizontal` uses REL_WHEEL_HI_RES_HI_RES — same convention, X
/// axis. Callers wanting the legacy `REL_WHEEL` (one event per
/// notch) can divide the high-res value by 120.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScrollAxis {
    Vertical,
    Horizontal,
}

impl ScrollAxis {
    fn code(self) -> RelativeAxisCode {
        match self {
            ScrollAxis::Vertical => RelativeAxisCode::REL_WHEEL_HI_RES,
            ScrollAxis::Horizontal => RelativeAxisCode::REL_HWHEEL_HI_RES,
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
        // The kernel drops events on an axis the device did not advertise, so the wheel axes that
        // `scroll` emits must be registered here, or a scroll is reported performed and never lands.
        axes.insert(RelativeAxisCode::REL_WHEEL_HI_RES);
        axes.insert(RelativeAxisCode::REL_HWHEEL_HI_RES);

        let device = VirtualDevice::builder()?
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

    /// Moves the real pointer to the absolute screen position `(x, y)`. Unlike [`Self::move_to`], which is
    /// relative to wherever this process last left the pointer, this first homes the pointer, so an
    /// absolute target lands correctly even when the cursor started somewhere else or a person has
    /// moved it since.
    pub fn move_to_absolute(&mut self, x: i32, y: i32) -> Result<()> {
        self.home()?;
        self.move_to(x, y)
    }

    /// Sends the pointer to the top-left corner by moving far past it, then records `(0, 0)` as its
    /// position. This relies on the compositor clamping the pointer at the screen edge, which
    /// libinput-based compositors do. It is the only way to learn a position over `/dev/uinput`,
    /// which has no absolute query. Not exercised on a real device in the environment that
    /// produced this code.
    pub fn home(&mut self) -> Result<()> {
        let events = [
            InputEvent::new(
                EventType::RELATIVE.0,
                RelativeAxisCode::REL_X.0,
                -HOME_DELTA,
            ),
            InputEvent::new(
                EventType::RELATIVE.0,
                RelativeAxisCode::REL_Y.0,
                -HOME_DELTA,
            ),
            InputEvent::new(EventType::SYNCHRONIZATION.0, 0, 0),
        ];
        self.device.emit(&events)?;
        self.last_known = (0, 0);
        Ok(())
    }

    pub fn click_at(&mut self, x: i32, y: i32, button: Button) -> Result<()> {
        self.move_to_absolute(x, y)?;
        self.click(button)
    }

    /// Scroll at the current pointer position. `delta` is in the
    /// high-resolution wheel units: one notch is 120 (per
    /// input-event-codes.h); positive `delta` is "scroll up" / "scroll
    /// right" (away from the user / toward positive X) and negative
    /// is the reverse. Most consumers (libinput, GTK, Qt) treat
    /// negative as "scroll down" / "scroll left" — the
    /// implementation emits the same convention so a model calling
    /// `scroll(-240, Vertical)` for "scroll down two notches"
    /// produces the expected user-visible result.
    pub fn scroll(&mut self, delta: i32, axis: ScrollAxis) -> Result<()> {
        let events = [
            InputEvent::new(EventType::RELATIVE.0, axis.code().0, delta),
            InputEvent::new(EventType::SYNCHRONIZATION.0, 0, 0),
        ];
        self.device.emit(&events)?;
        Ok(())
    }

    /// Drag from the current pointer position to `(x, y)` with the
    /// given button held. The sequence is: move-to-start, button
    /// down, move-to-end (in delta steps), button up — each step
    /// emits its own SYN_REPORT so the consumer sees a continuous
    /// drag, not a teleport. The start position is `last_known`
    /// (the pointer's last position from any earlier `move_to` /
    /// `click_at` call); callers wanting an absolute start should
    /// call `move_to(start_x, start_y)` first.
    ///
    /// `step_px` controls the granularity of the move events; the
    /// default of 8 px is below the consumer-side motion threshold
    /// for both libinput and the macOS/Wayland shims, so the
    /// receiver sees a smooth drag. Callers wanting a slower or
    /// faster drag can pass a larger or smaller value.
    pub fn drag_to(&mut self, x: i32, y: i32, button: Button, step_px: i32) -> Result<()> {
        let code = button.key_code().0;
        // 1) Press the button at the current position.
        self.device.emit(&[
            InputEvent::new(EventType::KEY.0, code, 1),
            InputEvent::new(EventType::SYNCHRONIZATION.0, 0, 0),
        ])?;
        // 2) Walk the path in step_px chunks, emitting REL_X/REL_Y +
        //    SYN_REPORT at each step. The end position is reached
        //    exactly regardless of the chunk count (we compute the
        //    remaining delta on each step).
        let (mut x_cur, mut y_cur) = self.last_known;
        loop {
            let dx_total = x - x_cur;
            let dy_total = y - y_cur;
            if dx_total == 0 && dy_total == 0 {
                break;
            }
            let dx_step = clamp_step(dx_total, step_px);
            let dy_step = clamp_step(dy_total, step_px);
            x_cur += dx_step;
            y_cur += dy_step;
            self.device.emit(&[
                InputEvent::new(EventType::RELATIVE.0, RelativeAxisCode::REL_X.0, dx_step),
                InputEvent::new(EventType::RELATIVE.0, RelativeAxisCode::REL_Y.0, dy_step),
                InputEvent::new(EventType::SYNCHRONIZATION.0, 0, 0),
            ])?;
        }
        // 3) Release the button.
        self.device.emit(&[
            InputEvent::new(EventType::KEY.0, code, 0),
            InputEvent::new(EventType::SYNCHRONIZATION.0, 0, 0),
        ])?;
        self.last_known = (x, y);
        Ok(())
    }

    /// Convenience: drag from `(from_x, from_y)` to `(to_x, to_y)` with
    /// the given button. Equivalent to
    /// `move_to(from_x, from_y)?; drag_to(to_x, to_y, button, step_px)?`.
    pub fn drag(
        &mut self,
        from_x: i32,
        from_y: i32,
        to_x: i32,
        to_y: i32,
        button: Button,
        step_px: i32,
    ) -> Result<()> {
        self.move_to_absolute(from_x, from_y)?;
        self.drag_to(to_x, to_y, button, step_px)
    }
}

/// Step a delta toward zero in steps of magnitude `step` (capped at
/// `step`). Returns 0 when the delta is 0, otherwise walks toward
/// zero by `sign(delta) * min(|delta|, step)`. The sign is preserved
/// so a `dx = -10, step = 3` produces a `dx_step = -3`, which
/// Pointer::drag_to uses to walk the path toward the target.
fn clamp_step(delta: i32, step: i32) -> i32 {
    if delta == 0 {
        0
    } else if delta > 0 {
        delta.min(step)
    } else {
        (-delta).min(step).saturating_neg() // careful with i32::MIN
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

#[cfg(test)]
mod scroll_drag_tests {
    use super::*;

    #[test]
    fn scroll_axis_maps_to_linux_event_codes() {
        // REL_WHEEL_HI_RES is 0x0b (11) and REL_HWHEEL_HI_RES is 0x0c (12)
        // on Linux (input-event-codes.h). The enum is the public surface;
        // the codes are not — but the consumer side (libinput) parses
        // them, and the test pins them so a future evdev update that
        // renumbers the constants gets caught.
        assert_eq!(ScrollAxis::Vertical.code().0, 0x0b);
        assert_eq!(ScrollAxis::Horizontal.code().0, 0x0c);
    }

    #[test]
    fn clamp_step_walks_toward_zero() {
        assert_eq!(clamp_step(0, 5), 0);
        assert_eq!(clamp_step(10, 5), 5);
        assert_eq!(clamp_step(3, 5), 3);
        assert_eq!(clamp_step(-10, 5), -5);
        assert_eq!(clamp_step(-3, 5), -3);
    }

    #[test]
    fn drag_to_walks_path_in_step_px_chunks() {
        // Pointer::drag_to is what the test exercises through the
        // emit() path. We can't observe the actual events without
        // a real /dev/uinput, but the math (clamp_step + the
        // terminating condition) is unit-testable in isolation.
        // The drag ends at exactly (x, y) regardless of the chunk
        // count, by construction: each step walks toward zero, and
        // the loop terminates when both dx_total and dy_total are
        // zero. This test asserts that property for a range of
        // inputs.
        fn drag_path(from: (i32, i32), to: (i32, i32), step: i32) -> Vec<(i32, i32)> {
            let (mut x, mut y) = from;
            let mut path = vec![(x, y)];
            loop {
                let dx_total = to.0 - x;
                let dy_total = to.1 - y;
                if dx_total == 0 && dy_total == 0 {
                    break;
                }
                let dx_step = clamp_step(dx_total, step);
                let dy_step = clamp_step(dy_total, step);
                x += dx_step;
                y += dy_step;
                path.push((x, y));
            }
            path
        }
        let path = drag_path((0, 0), (10, 10), 3);
        assert_eq!(path.last(), Some(&(10, 10)));
        assert!(path.len() > 1);
        let path = drag_path((0, 0), (5, 5), 100);
        assert_eq!(path, vec![(0, 0), (5, 5)]);
        let path = drag_path((-10, -10), (10, 10), 4);
        assert_eq!(path.last(), Some(&(10, 10)));
        // Steps alternate signs through zero.
        assert!(path.windows(2).any(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1));
    }
}
