//! Control messages, client to server, scrcpy 3.3. All integers big-endian.
//!
//! ```text
//! INJECT_KEYCODE     (14) type=0 | action u8 | keycode i32 | repeat i32 | metastate i32
//! INJECT_TEXT      (5+n) type=1 | length u32 | utf-8 bytes (n <= 300)
//! INJECT_TOUCH_EVENT (32) type=2 | action u8 | pointer_id i64 | x i32 | y i32 | screen_w u16 |
//!                         screen_h u16 | pressure u16 (0xffff = 1.0) | action_button i32 | buttons i32
//! RESET_VIDEO         (1) type=17
//! ```
//! The decoder is strict and exists for the fake server and for tests: an unknown type, a bad
//! length, or text that is not UTF-8 is an error, never skipped.

use std::fmt;

/// Message type: inject a key code.
pub const TYPE_INJECT_KEYCODE: u8 = 0;
/// Message type: inject text.
pub const TYPE_INJECT_TEXT: u8 = 1;
/// Message type: inject a touch event.
pub const TYPE_INJECT_TOUCH_EVENT: u8 = 2;
/// Message type: reset the video encoder.
pub const TYPE_RESET_VIDEO: u8 = 17;

/// Most text bytes in one message (the server's limit).
pub const MAX_TEXT_BYTES: usize = 300;
/// Size of a key-code message.
pub const KEYCODE_LEN: usize = 14;
/// Size of a touch message.
pub const TOUCH_LEN: usize = 32;

/// Android `KeyEvent.ACTION_*` for key messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAction {
    /// Key down.
    Down = 0,
    /// Key up.
    Up = 1,
}

/// Android `MotionEvent.ACTION_*` for touch messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchAction {
    /// Finger down.
    Down = 0,
    /// Finger up.
    Up = 1,
    /// Finger moved.
    Move = 2,
    /// The gesture was taken away.
    Cancel = 3,
}

/// A decoded control message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// A key.
    Keycode {
        /// Down or up.
        action: KeyAction,
        /// Android key code.
        keycode: i32,
        /// Repeat count.
        repeat: i32,
        /// Meta state.
        metastate: i32,
    },
    /// Text.
    Text(String),
    /// A touch.
    Touch {
        /// The action.
        action: TouchAction,
        /// Pointer id.
        pointer_id: i64,
        /// Horizontal pixel.
        x: i32,
        /// Vertical pixel.
        y: i32,
        /// Screen width the position is relative to.
        screen_w: u16,
        /// Screen height the position is relative to.
        screen_h: u16,
        /// Pressure, `0xffff` = 1.0.
        pressure: u16,
        /// Action button.
        action_button: i32,
        /// Buttons.
        buttons: i32,
    },
    /// Reset the video encoder.
    ResetVideo,
}

/// A message could not be encoded or decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Malformed(pub &'static str);

impl fmt::Display for Malformed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "malformed scrcpy control message: {}", self.0)
    }
}

impl std::error::Error for Malformed {}

/// Pressure as the protocol's 16-bit fixed point.
pub fn pressure_u16(p: f32) -> u16 {
    (p.clamp(0.0, 1.0) * 65535.0).round() as u16
}

impl Message {
    /// Encodes the message.
    pub fn encode(&self) -> Result<Vec<u8>, Malformed> {
        let mut b = Vec::new();
        match self {
            Message::Keycode {
                action,
                keycode,
                repeat,
                metastate,
            } => {
                b.push(TYPE_INJECT_KEYCODE);
                b.push(*action as u8);
                b.extend_from_slice(&keycode.to_be_bytes());
                b.extend_from_slice(&repeat.to_be_bytes());
                b.extend_from_slice(&metastate.to_be_bytes());
            }
            Message::Text(t) => {
                if t.len() > MAX_TEXT_BYTES {
                    return Err(Malformed("text longer than 300 bytes"));
                }
                b.push(TYPE_INJECT_TEXT);
                b.extend_from_slice(&(t.len() as u32).to_be_bytes());
                b.extend_from_slice(t.as_bytes());
            }
            Message::Touch {
                action,
                pointer_id,
                x,
                y,
                screen_w,
                screen_h,
                pressure,
                action_button,
                buttons,
            } => {
                b.push(TYPE_INJECT_TOUCH_EVENT);
                b.push(*action as u8);
                b.extend_from_slice(&pointer_id.to_be_bytes());
                b.extend_from_slice(&x.to_be_bytes());
                b.extend_from_slice(&y.to_be_bytes());
                b.extend_from_slice(&screen_w.to_be_bytes());
                b.extend_from_slice(&screen_h.to_be_bytes());
                b.extend_from_slice(&pressure.to_be_bytes());
                b.extend_from_slice(&action_button.to_be_bytes());
                b.extend_from_slice(&buttons.to_be_bytes());
            }
            Message::ResetVideo => b.push(TYPE_RESET_VIDEO),
        }
        Ok(b)
    }

    /// Decodes one message from the front of `buf`, returning it and how many bytes it used.
    /// `Ok(None)` means more bytes are needed.
    pub fn decode(buf: &[u8]) -> Result<Option<(Message, usize)>, Malformed> {
        let Some(&ty) = buf.first() else {
            return Ok(None);
        };
        let i32_at = |o: usize| i32::from_be_bytes([buf[o], buf[o + 1], buf[o + 2], buf[o + 3]]);
        match ty {
            TYPE_INJECT_KEYCODE => {
                if buf.len() < KEYCODE_LEN {
                    return Ok(None);
                }
                let action = match buf[1] {
                    0 => KeyAction::Down,
                    1 => KeyAction::Up,
                    _ => return Err(Malformed("key action")),
                };
                Ok(Some((
                    Message::Keycode {
                        action,
                        keycode: i32_at(2),
                        repeat: i32_at(6),
                        metastate: i32_at(10),
                    },
                    KEYCODE_LEN,
                )))
            }
            TYPE_INJECT_TEXT => {
                if buf.len() < 5 {
                    return Ok(None);
                }
                let n = u32::from_be_bytes([buf[1], buf[2], buf[3], buf[4]]) as usize;
                if n > MAX_TEXT_BYTES {
                    return Err(Malformed("text length"));
                }
                if buf.len() < 5 + n {
                    return Ok(None);
                }
                let t = std::str::from_utf8(&buf[5..5 + n])
                    .map_err(|_| Malformed("text is not utf-8"))?;
                Ok(Some((Message::Text(t.to_string()), 5 + n)))
            }
            TYPE_INJECT_TOUCH_EVENT => {
                if buf.len() < TOUCH_LEN {
                    return Ok(None);
                }
                let action = match buf[1] {
                    0 => TouchAction::Down,
                    1 => TouchAction::Up,
                    2 => TouchAction::Move,
                    3 => TouchAction::Cancel,
                    _ => return Err(Malformed("touch action")),
                };
                let mut id = [0u8; 8];
                id.copy_from_slice(&buf[2..10]);
                Ok(Some((
                    Message::Touch {
                        action,
                        pointer_id: i64::from_be_bytes(id),
                        x: i32_at(10),
                        y: i32_at(14),
                        screen_w: u16::from_be_bytes([buf[18], buf[19]]),
                        screen_h: u16::from_be_bytes([buf[20], buf[21]]),
                        pressure: u16::from_be_bytes([buf[22], buf[23]]),
                        action_button: i32_at(24),
                        buttons: i32_at(28),
                    },
                    TOUCH_LEN,
                )))
            }
            TYPE_RESET_VIDEO => Ok(Some((Message::ResetVideo, 1))),
            _ => Err(Malformed("unknown message type")),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn touch(action: TouchAction) -> Message {
        Message::Touch {
            action,
            pointer_id: 1,
            x: 540,
            y: -3,
            screen_w: 1080,
            screen_h: 2400,
            pressure: 0xffff,
            action_button: 0,
            buttons: 0,
        }
    }

    #[test]
    fn keycode_is_14_bytes_at_the_documented_offsets() {
        let b = Message::Keycode {
            action: KeyAction::Up,
            keycode: 4,
            repeat: 0,
            metastate: 0x1,
        }
        .encode()
        .unwrap();
        assert_eq!(b.len(), 14);
        assert_eq!(b, [0, 1, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 1]);
    }

    #[test]
    fn touch_is_32_bytes_at_the_documented_offsets() {
        let b = touch(TouchAction::Move).encode().unwrap();
        assert_eq!(b.len(), 32);
        assert_eq!(b[0], 2);
        assert_eq!(b[1], 2);
        assert_eq!(&b[2..10], &1i64.to_be_bytes());
        assert_eq!(&b[10..14], &540i32.to_be_bytes());
        assert_eq!(&b[14..18], &(-3i32).to_be_bytes());
        assert_eq!(&b[18..20], &1080u16.to_be_bytes());
        assert_eq!(&b[20..22], &2400u16.to_be_bytes());
        assert_eq!(&b[22..24], &[0xff, 0xff]);
        assert_eq!(&b[24..32], &[0; 8]);
    }

    #[test]
    fn text_and_reset_video() {
        assert_eq!(
            Message::Text("hi".into()).encode().unwrap(),
            [1, 0, 0, 0, 2, b'h', b'i']
        );
        assert_eq!(Message::ResetVideo.encode().unwrap(), [17]);
        assert!(Message::Text("x".repeat(301)).encode().is_err());
        // Shell metacharacters are bytes.
        let hostile = "$(reboot); `id` | cat\n";
        let b = Message::Text(hostile.into()).encode().unwrap();
        assert_eq!(&b[5..], hostile.as_bytes());
    }

    #[test]
    fn every_message_round_trips_and_partial_input_asks_for_more() {
        let msgs = [
            Message::Keycode {
                action: KeyAction::Down,
                keycode: 187,
                repeat: 0,
                metastate: 0,
            },
            Message::Text("héllo 日本".into()),
            touch(TouchAction::Down),
            touch(TouchAction::Up),
            touch(TouchAction::Cancel),
            Message::ResetVideo,
        ];
        let mut stream = Vec::new();
        for m in &msgs {
            let e = m.encode().unwrap();
            for cut in 0..e.len() {
                assert_eq!(
                    Message::decode(&e[..cut]).unwrap(),
                    None,
                    "{m:?} cut at {cut}"
                );
            }
            stream.extend(e);
        }
        let mut rest = &stream[..];
        for m in &msgs {
            let (got, n) = Message::decode(rest).unwrap().unwrap();
            assert_eq!(&got, m);
            rest = &rest[n..];
        }
        assert!(rest.is_empty());
    }

    #[test]
    fn the_decoder_is_strict() {
        for bad in [
            vec![99u8],
            vec![0, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            vec![1, 0, 0, 1, 45],
            vec![1, 0, 0, 0, 2, 0xff, 0xfe],
            {
                let mut v = touch(TouchAction::Down).encode().unwrap();
                v[1] = 7;
                v
            },
        ] {
            assert!(Message::decode(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn pressure_is_16_bit_fixed_point() {
        assert_eq!(pressure_u16(1.0), 0xffff);
        assert_eq!(pressure_u16(0.0), 0);
        assert_eq!(pressure_u16(2.0), 0xffff);
        assert_eq!(pressure_u16(-1.0), 0);
        assert_eq!(pressure_u16(0.5), 32768);
    }
}
