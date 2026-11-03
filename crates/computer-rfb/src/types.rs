//! Rectangles, the two traits that keep this crate free of any display dependency, and errors.

use std::fmt;

/// An axis-aligned rectangle in framebuffer pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    /// Left edge.
    pub x: u16,
    /// Top edge.
    pub y: u16,
    /// Width.
    pub w: u16,
    /// Height.
    pub h: u16,
}

impl Rect {
    /// The rectangle covering a whole `w` x `h` framebuffer.
    pub fn full(w: u16, h: u16) -> Rect {
        Rect { x: 0, y: 0, w, h }
    }

    /// True when it covers no pixel.
    pub fn is_empty(&self) -> bool {
        self.w == 0 || self.h == 0
    }

    /// Exclusive right edge.
    pub fn right(&self) -> u32 {
        u32::from(self.x) + u32::from(self.w)
    }

    /// Exclusive bottom edge.
    pub fn bottom(&self) -> u32 {
        u32::from(self.y) + u32::from(self.h)
    }

    /// The overlap of two rectangles (empty when they do not overlap).
    pub fn intersect(&self, other: &Rect) -> Rect {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let r = self.right().min(other.right());
        let b = self.bottom().min(other.bottom());
        if r <= u32::from(x) || b <= u32::from(y) {
            return Rect::default();
        }
        Rect {
            x,
            y,
            w: u16::try_from(r - u32::from(x)).unwrap_or(u16::MAX),
            h: u16::try_from(b - u32::from(y)).unwrap_or(u16::MAX),
        }
    }

    /// The smallest rectangle containing both. An empty operand is ignored.
    pub fn union(&self, other: &Rect) -> Rect {
        if self.is_empty() {
            return *other;
        }
        if other.is_empty() {
            return *self;
        }
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        let r = self.right().max(other.right());
        let b = self.bottom().max(other.bottom());
        Rect {
            x,
            y,
            w: u16::try_from(r - u32::from(x)).unwrap_or(u16::MAX),
            h: u16::try_from(b - u32::from(y)).unwrap_or(u16::MAX),
        }
    }

    /// Number of pixels.
    pub fn area(&self) -> usize {
        usize::from(self.w) * usize::from(self.h)
    }
}

/// What the framebuffer source knows about changes since the last call to
/// [`FrameSource::damage`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Damage {
    /// The source cannot tell; the server grabs and diffs.
    Unknown,
    /// Nothing changed.
    None,
    /// These regions may have changed.
    Rects(Vec<Rect>),
}

/// A failure of the framebuffer source or input sink.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceError(pub String);

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SourceError {}

/// Where pixels come from. Implementations own their display connection. The server calls these on
/// a blocking thread, so they may block on I/O.
pub trait FrameSource: Send + 'static {
    /// Current framebuffer size.
    fn size(&mut self) -> Result<(u16, u16), SourceError>;

    /// Grabs `rect` as rows of 4-byte pixels in the order B, G, R, unused (little-endian
    /// `0x00RRGGBB`), `rect.w * rect.h * 4` bytes in total. `rect` is inside [`FrameSource::size`].
    fn grab(&mut self, rect: Rect) -> Result<Vec<u8>, SourceError>;

    /// Grabs every rectangle of `rects` (each inside [`FrameSource::size`]) and leaves their
    /// pixels, one after the other in the order given, in `out` (replacing its contents). The
    /// default asks for them one at a time; a source that can ask for all of them before waiting
    /// for any reply, or that can fill `out` without a copy, overrides it.
    fn grab_regions(&mut self, rects: &[Rect], out: &mut Vec<u8>) -> Result<(), SourceError> {
        out.clear();
        for r in rects {
            let px = self.grab(*r)?;
            if px.len() != r.area() * 4 {
                return Err(SourceError(
                    "frame source returned a wrong-sized grab".into(),
                ));
            }
            out.extend_from_slice(&px);
        }
        Ok(())
    }

    /// Regions that may have changed since the previous call. Must not block.
    fn damage(&mut self) -> Result<Damage, SourceError> {
        Ok(Damage::Unknown)
    }

    /// A counter that changes whenever the source's geometry changed since the previous call
    /// (a resize). Must not block. A step that sees it change between its start and its end
    /// discards what it captured: the pixels may belong to either geometry. Sources that never
    /// resize leave the default.
    fn epoch(&mut self) -> u64 {
        0
    }

    /// A descriptor that becomes readable when [`FrameSource::damage`] may have something new, or
    /// `None` for a source that has to be polled.
    ///
    /// A source that returns one promises that `damage` really never blocks (it only reads what is
    /// already there), because the server then calls it on the async executor, straight after the
    /// descriptor wakes it, instead of on a blocking thread on a timer. The descriptor may also
    /// become readable for other reasons (a reply to a `grab` on the same connection); the server
    /// treats every wake-up as a hint and asks `damage`.
    #[cfg(unix)]
    fn wake_fd(&self) -> Option<std::os::fd::OwnedFd> {
        None
    }
}

/// Why an input event was not injected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SinkError {
    /// This event was refused (policy). The connection continues.
    Refused,
    /// The sink is broken; the connection ends.
    Fatal(String),
}

/// Where input goes. Called from the connection task, so it must not block for long: a sink that
/// talks to a display should send and flush without waiting for a reply.
pub trait InputSink: Send + 'static {
    /// A key went down or up. `keysym` is an X11 keysym as RFB carries it.
    fn key(&mut self, down: bool, keysym: u32) -> Result<(), SinkError>;

    /// The pointer moved to `(x, y)` (already clamped to the framebuffer) with `buttons` held
    /// (bit 0 = left, 1 = middle, 2 = right, 3/4 = wheel up/down, 5/6 = wheel left/right).
    fn pointer(&mut self, buttons: u8, x: u16, y: u16) -> Result<(), SinkError>;

    /// A pointer, touch or pen event from a viewer that speaks the extension, with `x, y`
    /// already mapped to screen pixels (and clamped to the screen). The default refuses it: a sink
    /// that has real touch support overrides this; one that drives a desktop pointer uses
    /// [`crate::TouchToPointer`] to turn the event into [`InputSink::pointer`] calls.
    fn touch(&mut self, _ev: crate::TouchEvent) -> Result<(), SinkError> {
        Err(SinkError::Refused)
    }

    /// The connection ended: release every key and button this sink holds down.
    fn release_all(&mut self);
}

/// Everything that can end a connection abnormally.
#[derive(Debug)]
pub enum RfbError {
    /// The transport failed.
    Io(std::io::Error),
    /// The peer broke the protocol.
    Protocol(String),
    /// The peer asked for something this server refuses by design.
    Unsupported(String),
    /// A deadline passed (handshake, a stalled write).
    Timeout(&'static str),
    /// The framebuffer source failed.
    Source(SourceError),
    /// The input sink failed fatally.
    Sink(String),
}

impl fmt::Display for RfbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RfbError::Io(e) => write!(f, "transport error: {e}"),
            RfbError::Protocol(m) => write!(f, "protocol error: {m}"),
            RfbError::Unsupported(m) => write!(f, "unsupported: {m}"),
            RfbError::Timeout(what) => write!(f, "timeout: {what}"),
            RfbError::Source(e) => write!(f, "frame source: {e}"),
            RfbError::Sink(m) => write!(f, "input sink: {m}"),
        }
    }
}

impl std::error::Error for RfbError {}

impl From<std::io::Error> for RfbError {
    fn from(e: std::io::Error) -> Self {
        RfbError::Io(e)
    }
}

impl From<SourceError> for RfbError {
    fn from(e: SourceError) -> Self {
        RfbError::Source(e)
    }
}

impl FrameSource for Box<dyn FrameSource> {
    fn size(&mut self) -> Result<(u16, u16), SourceError> {
        (**self).size()
    }
    fn grab(&mut self, rect: Rect) -> Result<Vec<u8>, SourceError> {
        (**self).grab(rect)
    }
    fn grab_regions(&mut self, rects: &[Rect], out: &mut Vec<u8>) -> Result<(), SourceError> {
        (**self).grab_regions(rects, out)
    }
    fn damage(&mut self) -> Result<Damage, SourceError> {
        (**self).damage()
    }
    fn epoch(&mut self) -> u64 {
        (**self).epoch()
    }
    #[cfg(unix)]
    fn wake_fd(&self) -> Option<std::os::fd::OwnedFd> {
        (**self).wake_fd()
    }
}

impl InputSink for Box<dyn InputSink> {
    fn key(&mut self, down: bool, keysym: u32) -> Result<(), SinkError> {
        (**self).key(down, keysym)
    }
    fn pointer(&mut self, buttons: u8, x: u16, y: u16) -> Result<(), SinkError> {
        (**self).pointer(buttons, x, y)
    }
    fn touch(&mut self, ev: crate::TouchEvent) -> Result<(), SinkError> {
        (**self).touch(ev)
    }
    fn release_all(&mut self) {
        (**self).release_all()
    }
}
