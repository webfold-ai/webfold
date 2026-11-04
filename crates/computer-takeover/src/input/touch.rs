use std::fmt;

/// Most simultaneous pointers in one frame (and on the device).
pub const MAX_POINTERS: usize = 5;
/// Largest pointer id. Ids are small stable numbers chosen by the sender, not device handles.
pub const MAX_POINTER_ID: u8 = 9;

/// What a pointer is doing in this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// The finger touched down.
    Down,
    /// The finger moved while down.
    Move,
    /// The finger lifted.
    Up,
    /// The system took the gesture away: the device must not treat it as a tap.
    Cancel,
}

/// One finger.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    /// Stable id for the life of the finger (`0..=MAX_POINTER_ID`).
    pub id: u8,
    /// Horizontal position, `0.0..=1.0` of the logical display.
    pub x: f32,
    /// Vertical position, `0.0..=1.0` of the logical display.
    pub y: f32,
    /// Pressure, `0.0..=1.0`.
    pub pressure: f32,
    /// What the finger is doing.
    pub phase: Phase,
}

impl Pointer {
    /// A pointer with full pressure (or zero for `Up`/`Cancel`).
    pub fn new(id: u8, x: f32, y: f32, phase: Phase) -> Self {
        let pressure = if matches!(phase, Phase::Up | Phase::Cancel) {
            0.0
        } else {
            1.0
        };
        Self {
            id,
            x,
            y,
            pressure,
            phase,
        }
    }
}

/// A set of pointers that changed at one instant.
#[derive(Clone, Debug, PartialEq)]
pub struct TouchFrame {
    /// Sender's sequence number (for ordering and loss detection; the fence does not rely on it).
    pub seq: u32,
    /// The pointers that changed, at most [`MAX_POINTERS`].
    pub pointers: Vec<Pointer>,
}

impl TouchFrame {
    /// A frame of the given pointers.
    pub fn new(seq: u32, pointers: Vec<Pointer>) -> Self {
        Self { seq, pointers }
    }

    /// Checks the frame is well formed: 1..=5 pointers, unique ids in range, positions and
    /// pressure finite and inside `0..=1`. Every sink and the fence call this first.
    pub fn validate(&self) -> Result<(), SinkError> {
        if self.pointers.is_empty() {
            return Err(SinkError::Invalid("a frame has at least one pointer"));
        }
        if self.pointers.len() > MAX_POINTERS {
            return Err(SinkError::Invalid("too many pointers in one frame"));
        }
        for (i, p) in self.pointers.iter().enumerate() {
            if p.id > MAX_POINTER_ID {
                return Err(SinkError::Invalid("pointer id out of range"));
            }
            if self.pointers[..i].iter().any(|q| q.id == p.id) {
                return Err(SinkError::Invalid("duplicate pointer id in a frame"));
            }
            let unit = |v: f32| v.is_finite() && (0.0..=1.0).contains(&v);
            if !unit(p.x) || !unit(p.y) {
                return Err(SinkError::Invalid("pointer position outside 0..1"));
            }
            if !unit(p.pressure) {
                return Err(SinkError::Invalid("pressure outside 0..1"));
            }
        }
        Ok(())
    }
}

/// What happened to a frame. For anything that writes to a socket, `Delivered` means "handed to the
/// operating system", never "the app received it".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputOutcome {
    /// Handed on.
    Delivered,
    /// The attempt failed (the channel is up).
    Failed,
    /// This sink cannot do that (for example multi-touch on a single-touch path).
    Unsupported,
    /// There is no gesture to continue: a Move/Up with nothing down.
    NoGesture,
    /// The channel to the device is gone.
    ChannelDown,
    /// The device is not booted yet.
    NotBooted,
}

impl InputOutcome {
    /// Stable lower-case name for logs and APIs.
    pub fn as_str(self) -> &'static str {
        match self {
            InputOutcome::Delivered => "delivered",
            InputOutcome::Failed => "failed",
            InputOutcome::Unsupported => "unsupported",
            InputOutcome::NoGesture => "no_gesture",
            InputOutcome::ChannelDown => "channel_down",
            InputOutcome::NotBooted => "not_booted",
        }
    }
}

/// Why a frame was not injected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SinkError {
    /// Policy refused it (not the holder, stale epoch, view-only). The connection continues.
    Refused,
    /// The frame is malformed or inconsistent with the gesture state.
    Invalid(&'static str),
    /// The sink is broken; the connection ends.
    Fatal(String),
}

impl fmt::Display for SinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SinkError::Refused => f.write_str("refused"),
            SinkError::Invalid(why) => write!(f, "invalid touch frame: {why}"),
            SinkError::Fatal(why) => write!(f, "touch sink failed: {why}"),
        }
    }
}

impl std::error::Error for SinkError {}

/// A key event for a touch device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyEvent {
    /// A key code going down or up (Android `KEYCODE_*`).
    Keycode {
        /// The key code.
        code: i32,
        /// Down (true) or up (false).
        down: bool,
    },
    /// One character of text. Sent as bytes on the control channel and never interpreted by a
    /// shell or by an `input text` command.
    Text(char),
}

/// Where touch goes. Implementations convert `0..1` to device pixels **at the sink, with the live
/// display size and rotation**: never cache a size across a rotation.
pub trait TouchSink: Send {
    /// Injects one frame.
    fn touch(&mut self, f: &TouchFrame) -> Result<InputOutcome, SinkError>;

    /// Injects a key. The default says the sink cannot: a touch-only path answers
    /// [`InputOutcome::Unsupported`] rather than pretending.
    fn key(&mut self, _k: &KeyEvent) -> Result<InputOutcome, SinkError> {
        Ok(InputOutcome::Unsupported)
    }

    /// Cancels every pointer this sink still holds down and releases every key it holds.
    /// Idempotent. Called on every transition away from the holder, on close, and on drop.
    fn release_all(&mut self);
}
