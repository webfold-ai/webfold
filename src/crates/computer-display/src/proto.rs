//! Client-to-server message parsing: incremental, sans-I/O, and bounded.
//!
//! [`ClientParser`] is fed whatever bytes arrive and yields whole messages. It never buffers more
//! than one incomplete message (at most [`MAX_MESSAGE_LEN`] bytes); the text of a `ClientCutText`
//! is skipped as it streams past and is never stored. Every length field is checked before any
//! allocation depends on it.

use crate::ext::{
    parse_pointer, parse_view_request, TouchEvent, EXT_POINTER, EXT_POINTER_LEN, EXT_VIEW_REQUEST,
    EXT_VIEW_REQUEST_LEN, MSG_EXT,
};
use crate::pixel::PixelFormat;
use crate::types::{Rect, RfbError};
use crate::view::ViewSpec;

/// Client message type numbers (RFC 6143 section 7.5).
pub const MSG_SET_PIXEL_FORMAT: u8 = 0;
/// SetEncodings.
pub const MSG_SET_ENCODINGS: u8 = 2;
/// FramebufferUpdateRequest.
pub const MSG_UPDATE_REQUEST: u8 = 3;
/// KeyEvent.
pub const MSG_KEY_EVENT: u8 = 4;
/// PointerEvent.
pub const MSG_POINTER_EVENT: u8 = 5;
/// ClientCutText.
pub const MSG_CLIENT_CUT_TEXT: u8 = 6;
/// EnableContinuousUpdates.
pub const MSG_ENABLE_CONTINUOUS_UPDATES: u8 = 150;
/// SetDesktopSize.
pub const MSG_SET_DESKTOP_SIZE: u8 = 251;

/// Most screens a SetDesktopSize may list. Only one is ever accepted; the bound keeps the parser's
/// buffer small.
pub const MAX_SCREENS: usize = 8;

/// One screen of a SetDesktopSize layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenSpec {
    /// The screen's id.
    pub id: u32,
    /// Left edge.
    pub x: u16,
    /// Top edge.
    pub y: u16,
    /// Width.
    pub w: u16,
    /// Height.
    pub h: u16,
    /// Flags (ignored).
    pub flags: u32,
}

/// Most encodings a client may list.
pub const MAX_ENCODINGS: usize = 128;

/// The longest complete message the parser ever holds: SetEncodings with [`MAX_ENCODINGS`] entries.
pub const MAX_MESSAGE_LEN: usize = 4 + 4 * MAX_ENCODINGS;

/// A parsed client message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientMsg {
    /// SetPixelFormat, already validated.
    SetPixelFormat(PixelFormat),
    /// SetEncodings, in the client's order of preference.
    SetEncodings(Vec<i32>),
    /// FramebufferUpdateRequest.
    UpdateRequest {
        /// Only send what changed.
        incremental: bool,
        /// The area of interest.
        rect: Rect,
    },
    /// KeyEvent.
    Key {
        /// Pressed (true) or released.
        down: bool,
        /// X11 keysym.
        keysym: u32,
    },
    /// PointerEvent.
    Pointer {
        /// Button mask.
        buttons: u8,
        /// X.
        x: u16,
        /// Y.
        y: u16,
    },
    /// ClientCutText. The text was skipped, not stored; `len` is its declared length.
    CutText {
        /// Declared length in bytes.
        len: u32,
    },
    /// SetDesktopSize: the client asks for the desktop to be this size.
    SetDesktopSize {
        /// Requested width.
        width: u16,
        /// Requested height.
        height: u16,
        /// The layout (at most [`MAX_SCREENS`] entries).
        screens: Vec<ScreenSpec>,
    },
    /// EnableContinuousUpdates: send updates for `rect` without waiting for requests.
    EnableContinuousUpdates {
        /// Turn it on or off.
        enable: bool,
        /// The area of interest.
        rect: Rect,
    },
    /// Extension: the viewer sets its own view.
    ViewRequest(ViewSpec),
    /// Extension: a pointer, touch or pen event.
    Touch(TouchEvent),
}

/// Incremental parser for the client message stream.
#[derive(Debug)]
pub struct ClientParser {
    buf: Vec<u8>,
    /// Bytes of cut text still to discard.
    skip: u64,
    max_cut_text: u32,
}

impl ClientParser {
    /// A parser that refuses cut text longer than `max_cut_text` bytes.
    pub fn new(max_cut_text: u32) -> Self {
        Self {
            buf: Vec::new(),
            skip: 0,
            max_cut_text,
        }
    }

    /// Bytes currently held (always at most [`MAX_MESSAGE_LEN`] plus one read chunk).
    pub fn buffered(&self) -> usize {
        self.buf.len()
    }

    /// Adds received bytes. Skipped cut text is dropped here, before it is stored.
    pub fn push(&mut self, mut data: &[u8]) -> Result<(), RfbError> {
        if self.skip > 0 {
            let n = usize::try_from(self.skip)
                .unwrap_or(usize::MAX)
                .min(data.len());
            data = data.get(n..).unwrap_or(&[]);
            self.skip -= n as u64;
        }
        // The caller drains with `next` after every push, so only a partial message remains.
        if self.buf.len().saturating_add(data.len()) > MAX_MESSAGE_LEN + 64 * 1024 {
            return Err(RfbError::Protocol("input buffer overrun".into()));
        }
        self.buf.extend_from_slice(data);
        Ok(())
    }

    fn take(&mut self, n: usize) -> Vec<u8> {
        self.buf.drain(..n).collect()
    }

    /// The next complete message, `Ok(None)` when more bytes are needed.
    pub fn next_message(&mut self) -> Result<Option<ClientMsg>, RfbError> {
        let Some(&kind) = self.buf.first() else {
            return Ok(None);
        };
        match kind {
            MSG_SET_PIXEL_FORMAT => {
                if self.buf.len() < 20 {
                    return Ok(None);
                }
                let m = self.take(20);
                let raw: [u8; 16] = m
                    .get(4..20)
                    .and_then(|s| s.try_into().ok())
                    .ok_or_else(|| RfbError::Protocol("short SetPixelFormat".into()))?;
                let pf = PixelFormat::from_bytes(&raw);
                pf.validate()?;
                Ok(Some(ClientMsg::SetPixelFormat(pf)))
            }
            MSG_SET_ENCODINGS => {
                if self.buf.len() < 4 {
                    return Ok(None);
                }
                let n = usize::from(u16::from_be_bytes([self.buf[2], self.buf[3]]));
                if n > MAX_ENCODINGS {
                    return Err(RfbError::Protocol(format!(
                        "SetEncodings lists {n} encodings (limit {MAX_ENCODINGS})"
                    )));
                }
                let total = 4 + 4 * n;
                if self.buf.len() < total {
                    return Ok(None);
                }
                let m = self.take(total);
                let encs = m[4..]
                    .chunks_exact(4)
                    .map(|c| i32::from_be_bytes([c[0], c[1], c[2], c[3]]))
                    .collect();
                Ok(Some(ClientMsg::SetEncodings(encs)))
            }
            MSG_UPDATE_REQUEST => {
                if self.buf.len() < 10 {
                    return Ok(None);
                }
                let m = self.take(10);
                Ok(Some(ClientMsg::UpdateRequest {
                    incremental: m[1] != 0,
                    rect: Rect {
                        x: u16::from_be_bytes([m[2], m[3]]),
                        y: u16::from_be_bytes([m[4], m[5]]),
                        w: u16::from_be_bytes([m[6], m[7]]),
                        h: u16::from_be_bytes([m[8], m[9]]),
                    },
                }))
            }
            MSG_KEY_EVENT => {
                if self.buf.len() < 8 {
                    return Ok(None);
                }
                let m = self.take(8);
                Ok(Some(ClientMsg::Key {
                    down: m[1] != 0,
                    keysym: u32::from_be_bytes([m[4], m[5], m[6], m[7]]),
                }))
            }
            MSG_POINTER_EVENT => {
                if self.buf.len() < 6 {
                    return Ok(None);
                }
                let m = self.take(6);
                Ok(Some(ClientMsg::Pointer {
                    buttons: m[1],
                    x: u16::from_be_bytes([m[2], m[3]]),
                    y: u16::from_be_bytes([m[4], m[5]]),
                }))
            }
            MSG_CLIENT_CUT_TEXT => {
                if self.buf.len() < 8 {
                    return Ok(None);
                }
                let m = self.take(8);
                let len = u32::from_be_bytes([m[4], m[5], m[6], m[7]]);
                if len > self.max_cut_text || len & 0x8000_0000 != 0 {
                    // Includes the "extended clipboard" form, whose length has the top bit set.
                    return Err(RfbError::Protocol(format!(
                        "ClientCutText of {len} bytes exceeds the limit of {}",
                        self.max_cut_text
                    )));
                }
                let have = self.buf.len().min(len as usize);
                self.buf.drain(..have);
                self.skip = u64::from(len) - have as u64;
                Ok(Some(ClientMsg::CutText { len }))
            }
            MSG_ENABLE_CONTINUOUS_UPDATES => {
                if self.buf.len() < 10 {
                    return Ok(None);
                }
                let m = self.take(10);
                Ok(Some(ClientMsg::EnableContinuousUpdates {
                    enable: m[1] != 0,
                    rect: Rect {
                        x: u16::from_be_bytes([m[2], m[3]]),
                        y: u16::from_be_bytes([m[4], m[5]]),
                        w: u16::from_be_bytes([m[6], m[7]]),
                        h: u16::from_be_bytes([m[8], m[9]]),
                    },
                }))
            }
            MSG_SET_DESKTOP_SIZE => {
                if self.buf.len() < 8 {
                    return Ok(None);
                }
                let n = usize::from(self.buf[6]);
                if n > MAX_SCREENS {
                    return Err(RfbError::Protocol(format!(
                        "SetDesktopSize lists {n} screens (limit {MAX_SCREENS})"
                    )));
                }
                let total = 8 + 16 * n;
                if self.buf.len() < total {
                    return Ok(None);
                }
                let m = self.take(total);
                let u16_at = |o: usize| u16::from_be_bytes([m[o], m[o + 1]]);
                let u32_at = |o: usize| u32::from_be_bytes([m[o], m[o + 1], m[o + 2], m[o + 3]]);
                let screens = (0..n)
                    .map(|i| {
                        let o = 8 + 16 * i;
                        ScreenSpec {
                            id: u32_at(o),
                            x: u16_at(o + 4),
                            y: u16_at(o + 6),
                            w: u16_at(o + 8),
                            h: u16_at(o + 10),
                            flags: u32_at(o + 12),
                        }
                    })
                    .collect();
                Ok(Some(ClientMsg::SetDesktopSize {
                    width: u16_at(2),
                    height: u16_at(4),
                    screens,
                }))
            }
            MSG_EXT => {
                if self.buf.len() < 2 {
                    return Ok(None);
                }
                let (want, kind) = match self.buf[1] {
                    EXT_VIEW_REQUEST => (EXT_VIEW_REQUEST_LEN, EXT_VIEW_REQUEST),
                    EXT_POINTER => (EXT_POINTER_LEN, EXT_POINTER),
                    other => {
                        return Err(RfbError::Protocol(format!(
                            "unknown extension message {other}"
                        )))
                    }
                };
                if self.buf.len() < want {
                    return Ok(None);
                }
                let m = self.take(want);
                let bad = || RfbError::Protocol("malformed extension message".into());
                if kind == EXT_VIEW_REQUEST {
                    Ok(Some(ClientMsg::ViewRequest(
                        parse_view_request(&m[2..]).ok_or_else(bad)?,
                    )))
                } else {
                    Ok(Some(ClientMsg::Touch(
                        parse_pointer(&m[2..]).ok_or_else(bad)?,
                    )))
                }
            }
            other => Err(RfbError::Protocol(format!(
                "unknown client message type {other}"
            ))),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn drain(p: &mut ClientParser) -> Result<Vec<ClientMsg>, RfbError> {
        let mut out = Vec::new();
        while let Some(m) = p.next_message()? {
            out.push(m);
        }
        Ok(out)
    }

    #[test]
    fn parses_every_message_type_even_one_byte_at_a_time() {
        let mut wire = Vec::new();
        wire.extend([0, 0, 0, 0]);
        wire.extend(PixelFormat::NATIVE.to_bytes());
        wire.extend([2, 0, 0, 3, 0, 0, 0, 16, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0x21]);
        wire.extend([3, 1, 0, 1, 0, 2, 0, 3, 0, 4]);
        wire.extend([4, 1, 0, 0, 0, 0, 0xff, 0xe1]);
        wire.extend([5, 0b101, 1, 0, 2, 0]);
        wire.extend([6, 0, 0, 0, 0, 0, 0, 5, b'h', b'e', b'l', b'l', b'o']);
        wire.extend([4, 0, 0, 0, 0, 0, 0, 0x61]);
        let mut p = ClientParser::new(1024);
        let mut got = Vec::new();
        for b in &wire {
            p.push(&[*b]).unwrap();
            got.extend(drain(&mut p).unwrap());
        }
        assert_eq!(
            got,
            vec![
                ClientMsg::SetPixelFormat(PixelFormat::NATIVE),
                ClientMsg::SetEncodings(vec![16, 0, -223]),
                ClientMsg::UpdateRequest {
                    incremental: true,
                    rect: Rect {
                        x: 1,
                        y: 2,
                        w: 3,
                        h: 4
                    }
                },
                ClientMsg::Key {
                    down: true,
                    keysym: 0xffe1
                },
                ClientMsg::Pointer {
                    buttons: 5,
                    x: 256,
                    y: 512
                },
                ClientMsg::CutText { len: 5 },
                ClientMsg::Key {
                    down: false,
                    keysym: 0x61
                },
            ]
        );
        assert_eq!(p.buffered(), 0);
    }

    #[test]
    fn messages_split_across_pushes_equal_the_whole() {
        let wire = [3u8, 0, 0, 0, 0, 0, 0, 10, 0, 10, 4, 1, 0, 0, 0, 0, 0, 65];
        for cut in 0..wire.len() {
            let mut p = ClientParser::new(16);
            p.push(&wire[..cut]).unwrap();
            let mut got = drain(&mut p).unwrap();
            p.push(&wire[cut..]).unwrap();
            got.extend(drain(&mut p).unwrap());
            assert_eq!(got.len(), 2, "cut at {cut}");
        }
    }

    #[test]
    fn cut_text_is_skipped_never_stored() {
        let mut p = ClientParser::new(1 << 20);
        p.push(&[6, 0, 0, 0, 0, 0x10, 0, 0]).unwrap(); // 1 MiB declared
        assert_eq!(
            drain(&mut p).unwrap(),
            vec![ClientMsg::CutText { len: 0x10_0000 }]
        );
        for _ in 0..256 {
            p.push(&[0xAA; 4096]).unwrap();
            assert!(drain(&mut p).unwrap().is_empty());
            assert_eq!(p.buffered(), 0, "cut text must not accumulate");
        }
        // The stream resumes at the next message.
        p.push(&[4, 1, 0, 0, 0, 0, 0, 7]).unwrap();
        assert_eq!(
            drain(&mut p).unwrap(),
            vec![ClientMsg::Key {
                down: true,
                keysym: 7
            }]
        );
    }

    #[test]
    fn oversized_and_extended_cut_text_is_refused() {
        let mut p = ClientParser::new(100);
        p.push(&[6, 0, 0, 0, 0, 0, 0, 101]).unwrap();
        assert!(drain(&mut p).is_err());
        let mut p = ClientParser::new(u32::MAX);
        p.push(&[6, 0, 0, 0, 0xff, 0xff, 0xff, 0xfb]).unwrap(); // extended clipboard: -5
        assert!(
            drain(&mut p).is_err(),
            "negative (extended) length is never accepted"
        );
    }

    #[test]
    fn too_many_encodings_and_unknown_types_are_refused() {
        let mut p = ClientParser::new(16);
        p.push(&[2, 0, 0xff, 0xff]).unwrap();
        assert!(matches!(drain(&mut p), Err(RfbError::Protocol(_))));
        for t in [1u8, 7, 8, 149, 151, 248, 255] {
            let mut p = ClientParser::new(16);
            p.push(&[t, 0, 0, 0]).unwrap();
            assert!(drain(&mut p).is_err(), "type {t}");
        }
    }

    #[test]
    fn desktop_size_continuous_updates_and_extension_messages_parse() {
        let mut p = ClientParser::new(16);
        // SetDesktopSize with one screen, fed a byte at a time.
        let mut wire = vec![251, 0, 0x05, 0x00, 0x03, 0x20, 1, 0];
        wire.extend(7u32.to_be_bytes());
        wire.extend([0, 0, 0, 0, 0x05, 0x00, 0x03, 0x20]);
        wire.extend(0u32.to_be_bytes());
        wire.extend([150, 1, 0, 0, 0, 0, 0x05, 0, 0x03, 0x20]);
        wire.extend(crate::ext::encode_view_request(&ViewSpec::IDENTITY));
        wire.extend(crate::ext::encode_pointer(&TouchEvent {
            kind: crate::ext::PointerKind::Touch,
            phase: crate::ext::TouchPhase::Down,
            contact: 2,
            x: 9,
            y: 10,
            pressure: 11,
            buttons: 0,
        }));
        let mut got = Vec::new();
        for b in &wire {
            p.push(&[*b]).unwrap();
            got.extend(drain(&mut p).unwrap());
        }
        assert_eq!(got.len(), 4);
        assert_eq!(
            got[0],
            ClientMsg::SetDesktopSize {
                width: 1280,
                height: 800,
                screens: vec![ScreenSpec {
                    id: 7,
                    x: 0,
                    y: 0,
                    w: 1280,
                    h: 800,
                    flags: 0
                }]
            }
        );
        assert_eq!(
            got[1],
            ClientMsg::EnableContinuousUpdates {
                enable: true,
                rect: Rect {
                    x: 0,
                    y: 0,
                    w: 1280,
                    h: 800
                }
            }
        );
        assert_eq!(got[2], ClientMsg::ViewRequest(ViewSpec::IDENTITY));
        assert!(matches!(got[3], ClientMsg::Touch(t) if t.x == 9 && t.contact == 2));
        assert_eq!(p.buffered(), 0);
    }

    #[test]
    fn hostile_desktop_size_and_extension_messages_are_refused_without_allocating() {
        // More screens than the bound.
        let mut p = ClientParser::new(16);
        p.push(&[251, 0, 0, 1, 0, 1, 200, 0]).unwrap();
        assert!(drain(&mut p).is_err());
        // The largest legal SetDesktopSize fits the parser's bound.
        let mut p = ClientParser::new(16);
        let mut m = vec![251, 0, 0, 1, 0, 1, MAX_SCREENS as u8, 0];
        m.extend(vec![0u8; 16 * MAX_SCREENS]);
        p.push(&m).unwrap();
        assert_eq!(drain(&mut p).unwrap().len(), 1);
        const { assert!(8 + 16 * MAX_SCREENS <= MAX_MESSAGE_LEN) };
        // An unknown extension subtype, and a malformed body.
        let mut p = ClientParser::new(16);
        p.push(&[MSG_EXT, 99]).unwrap();
        assert!(drain(&mut p).is_err());
        let mut p = ClientParser::new(16);
        let mut bad = crate::ext::encode_view_request(&ViewSpec::IDENTITY);
        bad[3] = 9;
        p.push(&bad).unwrap();
        assert!(drain(&mut p).is_err());
    }

    #[test]
    fn an_unsupported_pixel_format_ends_the_stream() {
        let mut f = PixelFormat::NATIVE;
        f.bits_per_pixel = 16;
        let mut wire = vec![0, 0, 0, 0];
        wire.extend(f.to_bytes());
        let mut p = ClientParser::new(16);
        p.push(&wire).unwrap();
        assert!(matches!(drain(&mut p), Err(RfbError::Unsupported(_))));
    }

    #[test]
    fn the_buffer_is_bounded_when_the_caller_does_not_drain() {
        let mut p = ClientParser::new(16);
        let chunk = [3u8; 4096];
        let mut failed = false;
        for _ in 0..100 {
            if p.push(&chunk).is_err() {
                failed = true;
                break;
            }
        }
        assert!(failed);
        assert!(p.buffered() <= MAX_MESSAGE_LEN + 64 * 1024);
    }

    #[test]
    fn random_bytes_never_panic_and_never_buffer_unboundedly() {
        let mut state = 0x1234_5678_9abc_def0u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..4_000 {
            let mut p = ClientParser::new(4096);
            let n = (next() % 600) as usize;
            let bytes: Vec<u8> = (0..n).map(|_| next() as u8).collect();
            for chunk in bytes.chunks(1 + (next() % 40) as usize) {
                if p.push(chunk).is_err() {
                    break;
                }
                if drain(&mut p).is_err() {
                    break;
                }
                assert!(p.buffered() <= MAX_MESSAGE_LEN);
            }
        }
    }
}
