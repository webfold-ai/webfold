//! A touch sink over scrcpy's control socket.

use crate::control::{pressure_u16, KeyAction, Message, TouchAction};
use computer_mobile_core::DisplayInfo;
use computer_takeover::input::{InputOutcome, KeyEvent, Phase, SinkError, TouchFrame, TouchSink};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;

/// Reads the live display. `None` means the device is not up (not booted, or the size is not yet
/// known): touches then answer `NotBooted`.
///
/// The closure is called **for every frame**. It may be cheap (a shared value the rotation path and
/// the frame source keep current) but it must never be a copy taken before a rotation: scrcpy's
/// server ignores a touch whose screen size does not match the device's.
pub type DisplayFn = Box<dyn Fn() -> Option<DisplayInfo> + Send>;

/// Sends touch and key input as scrcpy control messages.
pub struct ScrcpyTouchSink<W: Write + Send> {
    ctl: W,
    display: DisplayFn,
    down: BTreeMap<u8, (i32, i32)>,
    held: BTreeSet<i32>,
    dead: bool,
}

impl<W: Write + Send> ScrcpyTouchSink<W> {
    /// A sink writing to the control socket `ctl`.
    pub fn new(ctl: W, display: DisplayFn) -> Self {
        Self {
            ctl,
            display,
            down: BTreeMap::new(),
            held: BTreeSet::new(),
            dead: false,
        }
    }

    fn send(&mut self, msgs: &[Message]) -> InputOutcome {
        let mut buf = Vec::new();
        for m in msgs {
            match m.encode() {
                Ok(b) => buf.extend(b),
                Err(_) => return InputOutcome::Failed,
            }
        }
        // `Delivered` means "handed to the operating system", never "the app received it".
        match self.ctl.write_all(&buf).and_then(|()| self.ctl.flush()) {
            Ok(()) => InputOutcome::Delivered,
            Err(_) => {
                self.dead = true;
                InputOutcome::ChannelDown
            }
        }
    }

    fn touch_msg(
        action: TouchAction,
        id: u8,
        pos: (i32, i32),
        d: &DisplayInfo,
        pressure: f32,
    ) -> Message {
        Message::Touch {
            action,
            pointer_id: i64::from(id),
            x: pos.0,
            y: pos.1,
            screen_w: d.width,
            screen_h: d.height,
            pressure: pressure_u16(pressure),
            // A finger presses no mouse button.
            action_button: 0,
            buttons: 0,
        }
    }
}

impl<W: Write + Send> TouchSink for ScrcpyTouchSink<W> {
    fn touch(&mut self, f: &TouchFrame) -> Result<InputOutcome, SinkError> {
        f.validate()?;
        if self.dead {
            return Ok(InputOutcome::ChannelDown);
        }
        let Some(d) = (self.display)() else {
            return Ok(InputOutcome::NotBooted);
        };
        let mut msgs = Vec::with_capacity(f.pointers.len());
        for p in &f.pointers {
            let pos = d.to_px(p.x, p.y);
            let (action, pressure) = match p.phase {
                Phase::Down => (TouchAction::Down, p.pressure),
                Phase::Move => (TouchAction::Move, p.pressure),
                Phase::Up => (TouchAction::Up, 0.0),
                Phase::Cancel => (TouchAction::Cancel, 0.0),
            };
            msgs.push(Self::touch_msg(action, p.id, pos, &d, pressure));
        }
        let outcome = self.send(&msgs);
        if outcome == InputOutcome::Delivered {
            for (p, m) in f.pointers.iter().zip(&msgs) {
                if let Message::Touch { x, y, .. } = m {
                    match p.phase {
                        Phase::Down | Phase::Move => {
                            self.down.insert(p.id, (*x, *y));
                        }
                        Phase::Up | Phase::Cancel => {
                            self.down.remove(&p.id);
                        }
                    }
                }
            }
        }
        Ok(outcome)
    }

    fn key(&mut self, k: &KeyEvent) -> Result<InputOutcome, SinkError> {
        if self.dead {
            return Ok(InputOutcome::ChannelDown);
        }
        if (self.display)().is_none() {
            return Ok(InputOutcome::NotBooted);
        }
        let msg = match *k {
            KeyEvent::Keycode { code, down } => Message::Keycode {
                action: if down { KeyAction::Down } else { KeyAction::Up },
                keycode: code,
                repeat: 0,
                metastate: 0,
            },
            KeyEvent::Text(c) => Message::Text(c.to_string()),
        };
        let outcome = self.send(&[msg]);
        if outcome == InputOutcome::Delivered {
            if let KeyEvent::Keycode { code, down } = *k {
                if down {
                    self.held.insert(code);
                } else {
                    self.held.remove(&code);
                }
            }
        }
        Ok(outcome)
    }

    fn release_all(&mut self) {
        if self.dead {
            self.down.clear();
            self.held.clear();
            return;
        }
        let mut msgs = Vec::new();
        if let Some(d) = (self.display)() {
            for (id, pos) in &self.down {
                msgs.push(Self::touch_msg(TouchAction::Cancel, *id, *pos, &d, 0.0));
            }
        }
        for code in &self.held {
            msgs.push(Message::Keycode {
                action: KeyAction::Up,
                keycode: *code,
                repeat: 0,
                metastate: 0,
            });
        }
        if !msgs.is_empty() {
            let _ = self.send(&msgs);
        }
        self.down.clear();
        self.held.clear();
    }
}

impl<W: Write + Send> Drop for ScrcpyTouchSink<W> {
    fn drop(&mut self) {
        self.release_all();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use computer_mobile_core::Rotation;
    use computer_takeover::input::Pointer;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Wire(Arc<Mutex<Vec<u8>>>, Arc<Mutex<bool>>);
    impl Write for Wire {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            if *self.1.lock().unwrap() {
                return Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "gone"));
            }
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Wire {
        fn messages(&self) -> Vec<Message> {
            let bytes = std::mem::take(&mut *self.0.lock().unwrap());
            let mut rest = &bytes[..];
            let mut out = vec![];
            while !rest.is_empty() {
                let (m, n) = Message::decode(rest).unwrap().unwrap();
                out.push(m);
                rest = &rest[n..];
            }
            out
        }
    }

    fn display(w: u16, h: u16, r: u8) -> DisplayInfo {
        DisplayInfo {
            width: w,
            height: h,
            rotation: Rotation::new(r).unwrap(),
            dpi: 420,
        }
    }

    fn frame(phase: Phase, id: u8, x: f32, y: f32) -> TouchFrame {
        TouchFrame::new(1, vec![Pointer::new(id, x, y, phase)])
    }

    #[test]
    fn positions_use_the_display_as_it_is_now() {
        let shared = Arc::new(Mutex::new(Some(display(1080, 2400, 0))));
        let s2 = shared.clone();
        let wire = Wire::default();
        let mut sink = ScrcpyTouchSink::new(wire.clone(), Box::new(move || *s2.lock().unwrap()));
        assert_eq!(
            sink.touch(&frame(Phase::Down, 0, 0.5, 0.5)).unwrap(),
            InputOutcome::Delivered
        );
        sink.touch(&frame(Phase::Up, 0, 0.5, 0.5)).unwrap();
        // The display rotates: the same fractions now mean different pixels and a different size.
        *shared.lock().unwrap() = Some(display(2400, 1080, 1));
        sink.touch(&frame(Phase::Down, 0, 0.5, 0.5)).unwrap();
        let m = wire.messages();
        let sizes: Vec<_> = m
            .iter()
            .filter_map(|m| match m {
                Message::Touch {
                    x,
                    y,
                    screen_w,
                    screen_h,
                    ..
                } => Some((*x, *y, *screen_w, *screen_h)),
                _ => None,
            })
            .collect();
        assert_eq!(
            sizes,
            vec![
                (540, 1200, 1080, 2400),
                (540, 1200, 1080, 2400),
                (1200, 540, 2400, 1080)
            ]
        );
    }

    #[test]
    fn phases_pressure_and_pointer_ids_map_to_the_protocol() {
        let wire = Wire::default();
        let mut sink = ScrcpyTouchSink::new(wire.clone(), Box::new(|| Some(display(100, 200, 0))));
        let two = |phase| {
            TouchFrame::new(
                1,
                vec![
                    Pointer::new(0, 0.1, 0.1, phase),
                    Pointer::new(3, 0.9, 0.9, phase),
                ],
            )
        };
        sink.touch(&two(Phase::Down)).unwrap();
        sink.touch(&two(Phase::Move)).unwrap();
        sink.touch(&two(Phase::Up)).unwrap();
        let m = wire.messages();
        assert_eq!(m.len(), 6);
        let acts: Vec<_> = m
            .iter()
            .map(|m| match m {
                Message::Touch {
                    action,
                    pointer_id,
                    pressure,
                    ..
                } => (*action, *pointer_id, *pressure),
                _ => panic!(),
            })
            .collect();
        assert_eq!(acts[0], (TouchAction::Down, 0, 0xffff));
        assert_eq!(acts[1], (TouchAction::Down, 3, 0xffff));
        assert_eq!(acts[2].0, TouchAction::Move);
        assert_eq!(acts[4], (TouchAction::Up, 0, 0));
        assert_eq!(acts[5], (TouchAction::Up, 3, 0));
    }

    #[test]
    fn release_all_cancels_what_is_down_and_lifts_what_is_held() {
        let wire = Wire::default();
        let mut sink = ScrcpyTouchSink::new(wire.clone(), Box::new(|| Some(display(100, 200, 0))));
        sink.touch(&frame(Phase::Down, 2, 0.5, 0.25)).unwrap();
        sink.key(&KeyEvent::Keycode {
            code: 3,
            down: true,
        })
        .unwrap();
        wire.messages();
        sink.release_all();
        let m = wire.messages();
        assert_eq!(m.len(), 2);
        assert!(matches!(
            m[0],
            Message::Touch {
                action: TouchAction::Cancel,
                pointer_id: 2,
                x: 50,
                y: 50,
                pressure: 0,
                ..
            }
        ));
        assert!(matches!(
            m[1],
            Message::Keycode {
                action: KeyAction::Up,
                keycode: 3,
                ..
            }
        ));
        // Idempotent.
        sink.release_all();
        assert!(wire.messages().is_empty());
    }

    #[test]
    fn text_is_sent_as_bytes_and_keys_as_codes() {
        let wire = Wire::default();
        let mut sink = ScrcpyTouchSink::new(wire.clone(), Box::new(|| Some(display(100, 200, 0))));
        sink.key(&KeyEvent::Text('$')).unwrap();
        sink.key(&KeyEvent::Text(';')).unwrap();
        sink.key(&KeyEvent::Keycode {
            code: 4,
            down: true,
        })
        .unwrap();
        sink.key(&KeyEvent::Keycode {
            code: 4,
            down: false,
        })
        .unwrap();
        let m = wire.messages();
        assert_eq!(m[0], Message::Text("$".into()));
        assert_eq!(m[1], Message::Text(";".into()));
        assert!(matches!(
            m[2],
            Message::Keycode {
                action: KeyAction::Down,
                keycode: 4,
                ..
            }
        ));
    }

    #[test]
    fn a_dead_socket_is_channel_down_and_stays_that_way() {
        let wire = Wire::default();
        let mut sink = ScrcpyTouchSink::new(wire.clone(), Box::new(|| Some(display(100, 200, 0))));
        assert_eq!(
            sink.touch(&frame(Phase::Down, 0, 0.5, 0.5)).unwrap(),
            InputOutcome::Delivered
        );
        *wire.1.lock().unwrap() = true;
        assert_eq!(
            sink.touch(&frame(Phase::Move, 0, 0.6, 0.5)).unwrap(),
            InputOutcome::ChannelDown
        );
        *wire.1.lock().unwrap() = false;
        assert_eq!(
            sink.touch(&frame(Phase::Move, 0, 0.6, 0.5)).unwrap(),
            InputOutcome::ChannelDown
        );
        assert_eq!(
            sink.key(&KeyEvent::Text('a')).unwrap(),
            InputOutcome::ChannelDown
        );
        sink.release_all();
    }

    #[test]
    fn no_display_means_not_booted_and_nothing_is_sent() {
        let wire = Wire::default();
        let mut sink = ScrcpyTouchSink::new(wire.clone(), Box::new(|| None));
        assert_eq!(
            sink.touch(&frame(Phase::Down, 0, 0.5, 0.5)).unwrap(),
            InputOutcome::NotBooted
        );
        assert_eq!(
            sink.key(&KeyEvent::Text('a')).unwrap(),
            InputOutcome::NotBooted
        );
        assert!(wire.0.lock().unwrap().is_empty());
    }

    #[test]
    fn malformed_frames_never_reach_the_wire() {
        let wire = Wire::default();
        let mut sink = ScrcpyTouchSink::new(wire.clone(), Box::new(|| Some(display(100, 200, 0))));
        assert!(sink.touch(&frame(Phase::Down, 0, 1.5, 0.5)).is_err());
        assert!(wire.0.lock().unwrap().is_empty());
    }
}
