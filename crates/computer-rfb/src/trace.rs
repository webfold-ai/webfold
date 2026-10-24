//! Per-hop timestamps for the latency harness.
//!
//! With the `hop-trace` cargo feature, [`mark`] appends `(hop, Instant::now())` to a process-wide
//! log that [`take`] drains; without it `mark` is an empty inline function, so production builds
//! carry no cost and no global state. The log exists so a test can say where the time goes between
//! "an input event arrived" and "the viewer holds the new pixels" instead of guessing; it is not
//! part of the protocol and nothing in it leaves the process.

/// A point on the input-to-pixels path, in the order a key press passes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hop {
    /// The test client is about to send the input (or draw).
    ClientSend,
    /// The gateway received the WebSocket message carrying the input.
    WsIn,
    /// The RFB connection task read the bytes.
    RfbRead,
    /// The input sink returned (XTEST requests written to the X socket).
    Injected,
    /// The task woke because the frame source's connection became readable.
    XWake,
    /// The frame source reported damage.
    Damage,
    /// The blocking step that captures and encodes began (a worker thread picked it up).
    StepStart,
    /// The pixels of the damaged region were captured.
    Grabbed,
    /// The tiles were diffed against the shadow framebuffer.
    Diffed,
    /// The changed rectangles were encoded.
    Encoded,
    /// The update was written (and flushed) to the connection's stream.
    Written,
    /// The gateway handed the bytes to the WebSocket.
    WsOut,
    /// The test client received the WebSocket message.
    ClientRecv,
    /// The test client decoded the update and sees the new pixels.
    ClientVisible,
}

#[cfg(feature = "hop-trace")]
mod imp {
    use super::Hop;
    use std::sync::Mutex;
    use std::time::Instant;

    static LOG: Mutex<Vec<(Hop, Instant)>> = Mutex::new(Vec::new());
    const MAX: usize = 1 << 20;

    pub fn mark(h: Hop) {
        let now = Instant::now();
        if let Ok(mut g) = LOG.lock() {
            if g.len() < MAX {
                g.push((h, now));
            }
        }
    }

    pub fn take() -> Vec<(Hop, Instant)> {
        LOG.lock()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default()
    }
}

/// Records that `hop` was reached now (a no-op without the `hop-trace` feature).
#[cfg(feature = "hop-trace")]
pub fn mark(hop: Hop) {
    imp::mark(hop);
}

/// Records that `hop` was reached now (a no-op without the `hop-trace` feature).
#[cfg(not(feature = "hop-trace"))]
#[inline(always)]
pub fn mark(_hop: Hop) {}

/// Drains the log (only with the `hop-trace` feature).
#[cfg(feature = "hop-trace")]
pub fn take() -> Vec<(Hop, std::time::Instant)> {
    imp::take()
}
