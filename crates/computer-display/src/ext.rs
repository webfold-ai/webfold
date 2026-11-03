//! The pieces of the server that a caller can steer while a connection is open, and the private
//! protocol extension that carries a viewer's own view and touch input.
//!
//! # The extension
//!
//! A client opts in by listing the pseudo-encoding [`ENC_EXT`] in `SetEncodings`. Until it does,
//! a message of type [`MSG_EXT`] ends the connection (the parser accepts it; the server refuses
//! it). Messages are fixed-length, big-endian, and start `[MSG_EXT, subtype, ...]`:
//!
//! ```text
//! subtype 1  ViewRequest   18 bytes
//!   u8 flags      bit 0: a crop follows, bit 1: a fit box follows
//!   u8 rotation   0, 1, 2, 3 = 0, 90, 180, 270 degrees clockwise
//!   u16 scale_percent        10..=100
//!   u16 crop_x, crop_y, crop_w, crop_h   (screen pixels; ignored unless flag 0)
//!   u16 fit_w, fit_h                     (ignored unless flag 1)
//!
//! subtype 2  Pointer       14 bytes
//!   u8 kind       0 mouse, 1 touch, 2 pen
//!   u8 phase      0 down, 1 move, 2 up, 3 cancel
//!   u16 contact   which finger/pen/pointer (any value; 0 for a mouse)
//!   u16 x, y      in the viewer's own framebuffer
//!   u16 pressure  0..=65535 (0: unknown)
//!   u8 buttons    RFB button mask (mouse and pen)
//!   u8 reserved   0
//! ```
//!
//! The server maps `x, y` through the viewer's view to a screen pixel before it reaches the input
//! sink, exactly as it does for an ordinary RFB pointer event.

use crate::types::Rect;
use crate::view::{Rotation, ViewSpec};

/// Pseudo-encoding a client lists to say it speaks the extension ("TWN" 0x01).
pub const ENC_EXT: i32 = 0x5457_4E01;
/// Client message type of the extension.
pub const MSG_EXT: u8 = 245;
/// Extension subtype: the viewer sets its own view.
pub const EXT_VIEW_REQUEST: u8 = 1;
/// Extension subtype: a pointer, touch or pen event.
pub const EXT_POINTER: u8 = 2;

/// Length of a ViewRequest message, type byte included.
pub const EXT_VIEW_REQUEST_LEN: usize = 18;
/// Length of a Pointer message, type byte included.
pub const EXT_POINTER_LEN: usize = 14;

/// Where a pointer event comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerKind {
    /// A mouse (what RFB's own PointerEvent is).
    Mouse,
    /// A finger.
    Touch,
    /// A pen.
    Pen,
}

/// How far a pointer event has got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchPhase {
    /// The contact began.
    Down,
    /// The contact moved.
    Move,
    /// The contact ended.
    Up,
    /// The contact was taken away (palm rejection, system gesture).
    Cancel,
}

/// One pointer, touch or pen event, in whatever coordinates its holder uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TouchEvent {
    /// Where it comes from.
    pub kind: PointerKind,
    /// Which phase.
    pub phase: TouchPhase,
    /// Which contact.
    pub contact: u16,
    /// X.
    pub x: u16,
    /// Y.
    pub y: u16,
    /// Pressure, 0 when unknown.
    pub pressure: u16,
    /// RFB button mask (mouse and pen).
    pub buttons: u8,
}

/// The default translation of touch to the one pointer a desktop has, for sinks that cannot do
/// multi-touch (XTEST can not):
///
/// * the **first** contact that goes down becomes the pointer: its `Down` presses button 1 at its
///   position, its `Move`s drag, its `Up` releases;
/// * any other contact while that one is down is ignored (`translate` returns `None`), and so is
///   every event of a contact that never went down;
/// * `Cancel` of the pointer contact releases the button where the contact last was;
/// * a mouse event passes through with its own button mask; a pen is a mouse whose button 1 is
///   held while it presses (`pressure > 0` or a `Down`/`Move` with `buttons` set).
///
/// A sink with real touch support overrides [`crate::InputSink::touch`] and does not use this.
#[derive(Clone, Debug, Default)]
pub struct TouchToPointer {
    active: Option<u16>,
    last: (u16, u16),
}

impl TouchToPointer {
    /// A translator with no contact down.
    pub fn new() -> Self {
        Self::default()
    }

    /// The pointer event `(buttons, x, y)` this event stands for, or `None` to ignore it.
    pub fn translate(&mut self, ev: TouchEvent) -> Option<(u8, u16, u16)> {
        match ev.kind {
            PointerKind::Mouse => Some((ev.buttons, ev.x, ev.y)),
            PointerKind::Pen => {
                let down = matches!(ev.phase, TouchPhase::Down | TouchPhase::Move)
                    && (ev.pressure > 0 || ev.buttons != 0);
                let buttons = if down { ev.buttons | 1 } else { 0 };
                Some((buttons, ev.x, ev.y))
            }
            PointerKind::Touch => match (ev.phase, self.active) {
                (TouchPhase::Down, None) => {
                    self.active = Some(ev.contact);
                    self.last = (ev.x, ev.y);
                    Some((1, ev.x, ev.y))
                }
                (TouchPhase::Move, Some(a)) if a == ev.contact => {
                    self.last = (ev.x, ev.y);
                    Some((1, ev.x, ev.y))
                }
                (TouchPhase::Up, Some(a)) if a == ev.contact => {
                    self.active = None;
                    Some((0, ev.x, ev.y))
                }
                (TouchPhase::Cancel, Some(a)) if a == ev.contact => {
                    self.active = None;
                    Some((0, self.last.0, self.last.1))
                }
                _ => None,
            },
        }
    }

    /// True while a contact is held down.
    pub fn is_down(&self) -> bool {
        self.active.is_some()
    }
}

/// The reason a resize request was refused, in RFB's own terms (the status of
/// ExtendedDesktopSize).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeDenied {
    /// Resizing is administratively prohibited (status 1).
    Prohibited,
    /// Out of resources: too fast, too big (status 2).
    OutOfResources,
    /// The layout asked for is not possible (status 3).
    InvalidLayout,
}

impl ResizeDenied {
    /// The RFB status code.
    pub fn status(self) -> u16 {
        match self {
            ResizeDenied::Prohibited => 1,
            ResizeDenied::OutOfResources => 2,
            ResizeDenied::InvalidLayout => 3,
        }
    }
}

/// What a connection may do to the desktop beyond watching it. Implemented by whoever owns the
/// display and knows who is asking.
pub trait DesktopControl: Send + Sync + 'static {
    /// Resizes the desktop to `width` x `height` on behalf of viewer `viewer`. May block (it talks
    /// to the display and may write the audit); the server calls it on a blocking thread.
    fn resize(&self, viewer: u64, width: u16, height: u16) -> Result<(), ResizeDenied>;

    /// A counter that grows with every resize, and who asked for the latest one (`None`: nobody
    /// in particular, for example an API call). Used to tell a viewer whether the change it just
    /// saw was its own (reason 1), another viewer's (reason 2) or the server's (reason 0).
    fn last_resize(&self) -> (u64, Option<u64>);
}

/// Settings of a connection that can change while it is open (they arrive on a watch channel).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamTuning {
    /// Sustained updates per second.
    pub max_fps: u32,
    /// Updates that may go out back to back after a quiet moment.
    pub burst: u32,
    /// ZRLE may be used when the client offers it.
    pub allow_zrle: bool,
    /// Large incompressible rectangles may go Raw on a fast link instead of ZRLE.
    pub adaptive_raw: bool,
    /// The viewer may change its own view with ViewRequest (on top of
    /// [`ServeOptions::allow_view_requests`]).
    pub allow_view_requests: bool,
}

impl Default for StreamTuning {
    fn default() -> Self {
        Self {
            max_fps: 30,
            burst: 3,
            allow_zrle: true,
            adaptive_raw: true,
            allow_view_requests: true,
        }
    }
}

/// Everything beyond the basics that [`crate::serve_with`] takes.
pub struct ServeOptions {
    /// Identifies this connection to [`DesktopControl`] (unique among the Computer's viewers).
    pub viewer: u64,
    /// What this connection may do to the desktop (resize). `None`: nothing; resize requests are
    /// answered "prohibited".
    pub control: Option<std::sync::Arc<dyn DesktopControl>>,
    /// Live settings; `None`: the [`crate::RfbConfig`] values for the whole connection.
    pub tuning: Option<tokio::sync::watch::Receiver<StreamTuning>>,
    /// The view this connection starts with.
    pub view: ViewSpec,
    /// Views pushed to this connection from outside (the API); `None`: none.
    pub view_updates: Option<tokio::sync::watch::Receiver<ViewSpec>>,
    /// Whether the viewer may change its own view with ViewRequest.
    pub allow_view_requests: bool,
    /// Called with every view the viewer set itself (so the owner can keep track of it).
    pub on_view: Option<std::sync::Arc<dyn Fn(ViewSpec) + Send + Sync>>,
}

impl Default for ServeOptions {
    fn default() -> Self {
        Self {
            viewer: 0,
            control: None,
            tuning: None,
            view: ViewSpec::IDENTITY,
            view_updates: None,
            allow_view_requests: true,
            on_view: None,
        }
    }
}

/// Decodes the payload of a ViewRequest (the bytes after `[MSG_EXT, EXT_VIEW_REQUEST]`).
pub(crate) fn parse_view_request(b: &[u8]) -> Option<ViewSpec> {
    let flags = *b.first()?;
    let turns = *b.get(1)?;
    if flags & !3 != 0 || turns > 3 {
        return None;
    }
    let rotation = Rotation::from_degrees(u32::from(turns) * 90)?;
    let u = |i: usize| -> Option<u16> { Some(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?])) };
    let scale_percent = u(2)?;
    let crop = if flags & 1 != 0 {
        Some(Rect {
            x: u(4)?,
            y: u(6)?,
            w: u(8)?,
            h: u(10)?,
        })
    } else {
        None
    };
    let fit = if flags & 2 != 0 {
        Some((u(12)?, u(14)?))
    } else {
        None
    };
    Some(ViewSpec {
        crop,
        scale_percent,
        rotation,
        fit,
    })
}

/// Encodes a ViewRequest message (for clients and tests).
pub fn encode_view_request(v: &ViewSpec) -> Vec<u8> {
    let mut m = vec![MSG_EXT, EXT_VIEW_REQUEST];
    let mut flags = 0u8;
    if v.crop.is_some() {
        flags |= 1;
    }
    if v.fit.is_some() {
        flags |= 2;
    }
    m.push(flags);
    m.push((v.rotation.degrees() / 90) as u8);
    m.extend(v.scale_percent.to_be_bytes());
    let c = v.crop.unwrap_or_default();
    for n in [c.x, c.y, c.w, c.h] {
        m.extend(n.to_be_bytes());
    }
    let (fw, fh) = v.fit.unwrap_or((0, 0));
    m.extend(fw.to_be_bytes());
    m.extend(fh.to_be_bytes());
    m
}

/// Decodes the payload of a Pointer message (the bytes after `[MSG_EXT, EXT_POINTER]`).
pub(crate) fn parse_pointer(b: &[u8]) -> Option<TouchEvent> {
    let kind = match *b.first()? {
        0 => PointerKind::Mouse,
        1 => PointerKind::Touch,
        2 => PointerKind::Pen,
        _ => return None,
    };
    let phase = match *b.get(1)? {
        0 => TouchPhase::Down,
        1 => TouchPhase::Move,
        2 => TouchPhase::Up,
        3 => TouchPhase::Cancel,
        _ => return None,
    };
    let u = |i: usize| -> Option<u16> { Some(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?])) };
    Some(TouchEvent {
        kind,
        phase,
        contact: u(2)?,
        x: u(4)?,
        y: u(6)?,
        pressure: u(8)?,
        buttons: *b.get(10)?,
    })
}

/// Encodes a Pointer message (for clients and tests).
pub fn encode_pointer(ev: &TouchEvent) -> Vec<u8> {
    let mut m = vec![MSG_EXT, EXT_POINTER];
    m.push(match ev.kind {
        PointerKind::Mouse => 0,
        PointerKind::Touch => 1,
        PointerKind::Pen => 2,
    });
    m.push(match ev.phase {
        TouchPhase::Down => 0,
        TouchPhase::Move => 1,
        TouchPhase::Up => 2,
        TouchPhase::Cancel => 3,
    });
    m.extend(ev.contact.to_be_bytes());
    m.extend(ev.x.to_be_bytes());
    m.extend(ev.y.to_be_bytes());
    m.extend(ev.pressure.to_be_bytes());
    m.push(ev.buttons);
    m.push(0);
    m
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn t(kind: PointerKind, phase: TouchPhase, contact: u16, x: u16, y: u16) -> TouchEvent {
        TouchEvent {
            kind,
            phase,
            contact,
            x,
            y,
            pressure: 0,
            buttons: 0,
        }
    }

    #[test]
    fn the_first_finger_is_the_pointer_and_others_are_ignored() {
        let mut tr = TouchToPointer::new();
        use PointerKind::Touch as T;
        use TouchPhase::*;
        assert_eq!(
            tr.translate(t(T, Move, 1, 5, 5)),
            None,
            "a move before a down"
        );
        assert_eq!(tr.translate(t(T, Down, 1, 10, 20)), Some((1, 10, 20)));
        assert!(tr.is_down());
        assert_eq!(tr.translate(t(T, Down, 2, 50, 60)), None, "a second finger");
        assert_eq!(tr.translate(t(T, Move, 2, 51, 61)), None);
        assert_eq!(tr.translate(t(T, Move, 1, 11, 21)), Some((1, 11, 21)));
        assert_eq!(
            tr.translate(t(T, Up, 2, 50, 60)),
            None,
            "the second finger lifts"
        );
        assert!(tr.is_down());
        assert_eq!(tr.translate(t(T, Up, 1, 12, 22)), Some((0, 12, 22)));
        assert!(!tr.is_down());
        // The next finger can start a new gesture.
        assert_eq!(tr.translate(t(T, Down, 2, 1, 2)), Some((1, 1, 2)));
        // A cancel releases where the finger last was, not where the cancel says.
        assert_eq!(tr.translate(t(T, Move, 2, 3, 4)), Some((1, 3, 4)));
        assert_eq!(tr.translate(t(T, Cancel, 2, 999, 999)), Some((0, 3, 4)));
        assert!(!tr.is_down());
    }

    #[test]
    fn mouse_and_pen_pass_through_with_their_buttons() {
        let mut tr = TouchToPointer::new();
        let mut m = t(PointerKind::Mouse, TouchPhase::Move, 0, 7, 8);
        m.buttons = 0b101;
        assert_eq!(tr.translate(m), Some((0b101, 7, 8)));
        let mut p = t(PointerKind::Pen, TouchPhase::Move, 0, 1, 2);
        assert_eq!(tr.translate(p), Some((0, 1, 2)), "hovering");
        p.pressure = 3000;
        assert_eq!(tr.translate(p), Some((1, 1, 2)), "pressing");
        p.phase = TouchPhase::Up;
        assert_eq!(tr.translate(p), Some((0, 1, 2)), "lifted");
        // A pen does not disturb a finger that is down.
        tr.translate(t(PointerKind::Touch, TouchPhase::Down, 9, 4, 4));
        assert!(tr.is_down());
        tr.translate(p);
        assert!(tr.is_down());
    }

    #[test]
    fn extension_messages_round_trip() {
        let v = ViewSpec {
            crop: Some(Rect {
                x: 1,
                y: 2,
                w: 300,
                h: 400,
            }),
            scale_percent: 55,
            rotation: Rotation::R270,
            fit: Some((390, 844)),
        };
        let m = encode_view_request(&v);
        assert_eq!(m.len(), EXT_VIEW_REQUEST_LEN);
        assert_eq!(parse_view_request(&m[2..]), Some(v));
        let id = encode_view_request(&ViewSpec::IDENTITY);
        assert_eq!(parse_view_request(&id[2..]), Some(ViewSpec::IDENTITY));
        for kind in [PointerKind::Mouse, PointerKind::Touch, PointerKind::Pen] {
            for phase in [
                TouchPhase::Down,
                TouchPhase::Move,
                TouchPhase::Up,
                TouchPhase::Cancel,
            ] {
                let ev = TouchEvent {
                    kind,
                    phase,
                    contact: 513,
                    x: 65535,
                    y: 1,
                    pressure: 4242,
                    buttons: 7,
                };
                let m = encode_pointer(&ev);
                assert_eq!(m.len(), EXT_POINTER_LEN);
                assert_eq!(parse_pointer(&m[2..]), Some(ev));
            }
        }
        // Reserved values are refused.
        let mut bad = encode_view_request(&v);
        bad[3] = 4; // rotation 4
        assert_eq!(parse_view_request(&bad[2..]), None);
        let mut bad = encode_view_request(&v);
        bad[2] = 0x80; // unknown flag
        assert_eq!(parse_view_request(&bad[2..]), None);
        let mut bad = encode_pointer(&TouchEvent {
            kind: PointerKind::Touch,
            phase: TouchPhase::Down,
            contact: 0,
            x: 0,
            y: 0,
            pressure: 0,
            buttons: 0,
        });
        bad[2] = 3;
        assert_eq!(parse_pointer(&bad[2..]), None);
        bad[2] = 1;
        bad[3] = 4;
        assert_eq!(parse_pointer(&bad[2..]), None);
    }
}
