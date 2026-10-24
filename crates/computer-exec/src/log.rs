//! [`EventLog`]: the ordered, bounded, resumable record of one exec's events.
//!
//! Backends write to it; readers (the gateway's SSE handler, the manager's audit watcher, tests)
//! read from it by sequence number and may block for more. The log is where the rules every tier
//! must obey are enforced once, instead of trusted per tier:
//!
//! * `started` is first, and nothing is accepted before it;
//! * exactly one terminal event (`exit`, `cancelled`, `error`) ends the stream and nothing is
//!   accepted after it;
//! * stdout and stderr share one output budget; past it the log keeps the prefix, emits one
//!   `truncated`, drops the rest and tells the writer to stop ([`OutputFlow::Stop`]);
//! * output is cut into chunks of at most [`MAX_CHUNK`] bytes, so one event is never huge;
//! * only [`LogConfig::retain_bytes`] of payload are kept. A reader that asks for an older
//!   sequence number gets a `gap` event naming exactly what is gone, never silence.

use crate::event::{CancelReason, ExecEvent, ExecEventBody};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Largest payload of one stdout/stderr event.
pub const MAX_CHUNK: usize = 32 * 1024;

/// Bounds of one log.
#[derive(Clone, Copy, Debug)]
pub struct LogConfig {
    /// Total stdout plus stderr bytes accepted before truncation.
    pub max_output_bytes: u64,
    /// Payload bytes kept for late and resuming readers.
    pub retain_bytes: usize,
}

impl Default for LogConfig {
    fn default() -> Self {
        Self {
            max_output_bytes: 4 << 20,
            retain_bytes: 8 << 20,
        }
    }
}

/// What a writer must do after offering output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFlow {
    /// Keep going.
    Continue,
    /// The budget is spent (or the exec already ended): stop the program and finish with
    /// `cancelled { output_limit }`.
    Stop,
}

/// How an exec ended, as the log saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Terminal {
    /// Exited by itself.
    Exit {
        /// Exit code.
        code: Option<i32>,
        /// Terminating signal.
        signal: Option<i32>,
    },
    /// Stopped from outside.
    Cancelled(CancelReason),
    /// Failed or hit a limit.
    Error(String),
}

/// Counters of one log.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogStats {
    /// Stdout bytes accepted.
    pub stdout_bytes: u64,
    /// Stderr bytes accepted.
    pub stderr_bytes: u64,
    /// Whether output was cut.
    pub truncated: bool,
    /// How it ended (`None` while running).
    pub terminal: Option<Terminal>,
    /// The sequence number the next event will take.
    pub next_seq: u64,
    /// Whether `paused` was ever emitted.
    pub was_paused: bool,
}

/// What a read returned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    /// The events, oldest first; a leading `gap` when the request was older than the window.
    pub events: Vec<ExecEvent>,
    /// Ask for this sequence number next.
    pub next: u64,
    /// True when the stream ended and `next` is past the terminal event.
    pub done: bool,
}

struct Inner {
    events: VecDeque<(ExecEvent, usize)>,
    retained: usize,
    next_seq: u64,
    stats: LogStats,
    started: bool,
    closed: bool,
}

/// See the module documentation.
pub struct EventLog {
    cfg: LogConfig,
    t0: Instant,
    inner: Mutex<Inner>,
    cv: Condvar,
}

impl EventLog {
    /// A new, empty log.
    pub fn new(cfg: LogConfig) -> Arc<Self> {
        Arc::new(Self {
            cfg,
            t0: Instant::now(),
            inner: Mutex::new(Inner {
                events: VecDeque::new(),
                retained: 0,
                next_seq: 0,
                stats: LogStats::default(),
                started: false,
                closed: false,
            }),
            cv: Condvar::new(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn elapsed_ms(&self) -> u64 {
        u64::try_from(self.t0.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn push_locked(&self, g: &mut Inner, body: ExecEventBody) {
        let size = match &body {
            ExecEventBody::Stdout { data } | ExecEventBody::Stderr { data } => data.len() + 32,
            _ => 64,
        };
        let ev = ExecEvent {
            seq: g.next_seq,
            at_ms: self.elapsed_ms(),
            body,
        };
        g.next_seq += 1;
        g.stats.next_seq = g.next_seq;
        g.retained += size;
        g.events.push_back((ev, size));
        // Evict the oldest, but never the event just added.
        while g.retained > self.cfg.retain_bytes && g.events.len() > 1 {
            if let Some((_, s)) = g.events.pop_front() {
                g.retained -= s;
            }
        }
        self.cv.notify_all();
    }

    /// Appends a control event. Returns `false` (and records nothing) when it breaks the rules:
    /// before `started`, a second `started`, anything after a terminal event, a `gap` (readers
    /// synthesise those), or output (use [`EventLog::stdout`] / [`EventLog::stderr`]).
    pub fn push(&self, body: ExecEventBody) -> bool {
        let mut g = self.lock();
        if g.closed {
            return false;
        }
        match &body {
            ExecEventBody::Started => {
                if g.started {
                    return false;
                }
                g.started = true;
            }
            ExecEventBody::Gap { .. }
            | ExecEventBody::Stdout { .. }
            | ExecEventBody::Stderr { .. }
            | ExecEventBody::Truncated { .. } => return false,
            _ if !g.started => return false,
            _ => {}
        }
        if let ExecEventBody::Paused { .. } = body {
            g.stats.was_paused = true;
        }
        if body.is_terminal() {
            g.stats.terminal = Some(match &body {
                ExecEventBody::Exit { code, signal } => Terminal::Exit {
                    code: *code,
                    signal: *signal,
                },
                ExecEventBody::Cancelled { reason } => Terminal::Cancelled(*reason),
                ExecEventBody::Error { code } => Terminal::Error(code.clone()),
                _ => return false,
            });
            g.closed = true;
        }
        self.push_locked(&mut g, body);
        true
    }

    /// `started`.
    pub fn started(&self) -> bool {
        self.push(ExecEventBody::Started)
    }

    /// Terminal: the program ended by itself.
    pub fn exit(&self, code: Option<i32>, signal: Option<i32>) -> bool {
        self.push(ExecEventBody::Exit { code, signal })
    }

    /// Terminal: stopped from outside.
    pub fn cancelled(&self, reason: CancelReason) -> bool {
        self.push(ExecEventBody::Cancelled { reason })
    }

    /// Terminal: failed or hit a limit.
    pub fn error(&self, code: &str) -> bool {
        self.push(ExecEventBody::Error {
            code: code.to_string(),
        })
    }

    /// Non-terminal: the exec froze for a human.
    pub fn paused(&self, epoch: u64) -> bool {
        self.push(ExecEventBody::Paused {
            by: "human".to_string(),
            epoch,
        })
    }

    /// Non-terminal: the exec thawed.
    pub fn resumed(&self, epoch: u64) -> bool {
        self.push(ExecEventBody::Resumed { epoch })
    }

    /// Standard output.
    pub fn stdout(&self, data: &[u8]) -> OutputFlow {
        self.output(data, false)
    }

    /// Standard error.
    pub fn stderr(&self, data: &[u8]) -> OutputFlow {
        self.output(data, true)
    }

    fn output(&self, data: &[u8], err: bool) -> OutputFlow {
        let mut g = self.lock();
        if g.closed || !g.started || g.stats.truncated {
            return OutputFlow::Stop;
        }
        let mut rest = data;
        while !rest.is_empty() {
            let used = g.stats.stdout_bytes + g.stats.stderr_bytes;
            let room = usize::try_from(self.cfg.max_output_bytes.saturating_sub(used))
                .unwrap_or(usize::MAX);
            if room == 0 {
                // Bytes are waiting and the budget is spent.
                g.stats.truncated = true;
                self.push_locked(&mut g, ExecEventBody::Truncated { bytes: used });
                return OutputFlow::Stop;
            }
            let take = rest.len().min(MAX_CHUNK).min(room);
            let (head, tail) = rest.split_at(take);
            rest = tail;
            let n = take as u64;
            if err {
                g.stats.stderr_bytes += n;
                self.push_locked(
                    &mut g,
                    ExecEventBody::Stderr {
                        data: head.to_vec(),
                    },
                );
            } else {
                g.stats.stdout_bytes += n;
                self.push_locked(
                    &mut g,
                    ExecEventBody::Stdout {
                        data: head.to_vec(),
                    },
                );
            }
        }
        OutputFlow::Continue
    }

    /// Counters and the outcome.
    pub fn stats(&self) -> LogStats {
        self.lock().stats.clone()
    }

    /// True once a terminal event is in.
    pub fn is_done(&self) -> bool {
        self.lock().closed
    }

    /// Everything from `seq` that is available now (at most `max` events). Never blocks.
    pub fn read_from(&self, seq: u64, max: usize) -> Read {
        Self::read_locked(&self.lock(), seq, max)
    }

    /// Like [`EventLog::read_from`], but waits up to `timeout` for the first event at or after
    /// `seq` (or for the stream to end).
    pub fn wait_from(&self, seq: u64, max: usize, timeout: Duration) -> Read {
        let deadline = Instant::now() + timeout;
        let mut g = self.lock();
        loop {
            if g.next_seq > seq || g.closed {
                return Self::read_locked(&g, seq, max);
            }
            let now = Instant::now();
            if now >= deadline {
                return Self::read_locked(&g, seq, max);
            }
            g = match self.cv.wait_timeout(g, deadline - now) {
                Ok((g, _)) => g,
                Err(p) => p.into_inner().0,
            };
        }
    }

    /// Blocks until the stream has ended or `timeout` passes; returns how it ended.
    pub fn wait_done(&self, timeout: Duration) -> Option<Terminal> {
        let deadline = Instant::now() + timeout;
        let mut g = self.lock();
        while !g.closed {
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            g = match self.cv.wait_timeout(g, deadline - now) {
                Ok((g, _)) => g,
                Err(p) => p.into_inner().0,
            };
        }
        g.stats.terminal.clone()
    }

    fn read_locked(g: &Inner, seq: u64, max: usize) -> Read {
        let first = g.events.front().map_or(g.next_seq, |(e, _)| e.seq);
        let mut events = Vec::new();
        let mut from = seq;
        if seq < first {
            events.push(ExecEvent {
                seq,
                at_ms: g.events.front().map_or(0, |(e, _)| e.at_ms),
                body: ExecEventBody::Gap {
                    from: seq,
                    to: first - 1,
                },
            });
            from = first;
        }
        let skip = usize::try_from(from.saturating_sub(first)).unwrap_or(usize::MAX);
        for (e, _) in g.events.iter().skip(skip).take(max.max(1)) {
            events.push(e.clone());
        }
        let next = events
            .iter()
            .rev()
            .find(|e| !matches!(e.body, ExecEventBody::Gap { .. }))
            .map_or(from, |e| e.seq + 1);
        let done = g.closed && next >= g.next_seq;
        Read { events, next, done }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn log(max_out: u64, retain: usize) -> Arc<EventLog> {
        EventLog::new(LogConfig {
            max_output_bytes: max_out,
            retain_bytes: retain,
        })
    }

    #[test]
    fn started_comes_first_and_a_terminal_ends_everything() {
        let l = log(1000, 1 << 20);
        assert!(!l.exit(Some(0), None), "nothing before started");
        assert_eq!(l.stdout(b"x"), OutputFlow::Stop);
        assert!(l.started());
        assert!(!l.started(), "started once");
        assert_eq!(l.stdout(b"x"), OutputFlow::Continue);
        assert!(l.exit(Some(0), None));
        assert!(!l.cancelled(CancelReason::Client), "one terminal only");
        assert_eq!(l.stdout(b"y"), OutputFlow::Stop, "nothing after the end");
        let r = l.read_from(0, 100);
        let kinds: Vec<_> = r.events.iter().map(|e| e.body.kind()).collect();
        assert_eq!(kinds, ["started", "stdout", "exit"]);
        assert!(r.done);
        let seqs: Vec<_> = r.events.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, [0, 1, 2]);
    }

    #[test]
    fn output_is_capped_once_with_a_truncated_marker() {
        let l = log(100, 1 << 20);
        l.started();
        assert_eq!(l.stdout(&[b'a'; 60]), OutputFlow::Continue);
        assert_eq!(l.stderr(&[b'b'; 60]), OutputFlow::Stop);
        assert_eq!(l.stdout(b"more"), OutputFlow::Stop);
        let s = l.stats();
        assert_eq!(s.stdout_bytes + s.stderr_bytes, 100);
        assert!(s.truncated);
        let r = l.read_from(0, 100);
        let trunc: Vec<_> = r
            .events
            .iter()
            .filter(|e| matches!(e.body, ExecEventBody::Truncated { .. }))
            .collect();
        assert_eq!(trunc.len(), 1);
        assert_eq!(trunc[0].body, ExecEventBody::Truncated { bytes: 100 });
    }

    #[test]
    fn large_writes_are_chunked() {
        let l = log(10 << 20, 64 << 20);
        l.started();
        l.stdout(&vec![1u8; 100_000]);
        let r = l.read_from(0, 100);
        for e in &r.events {
            if let ExecEventBody::Stdout { data } = &e.body {
                assert!(data.len() <= MAX_CHUNK);
            }
        }
        assert_eq!(l.stats().stdout_bytes, 100_000);
    }

    #[test]
    fn an_old_reader_gets_a_gap_never_silence() {
        let l = log(10 << 20, 3000);
        l.started();
        for _ in 0..50 {
            l.stdout(&[7u8; 1000]);
        }
        l.exit(Some(0), None);
        let r = l.read_from(0, 1000);
        let ExecEventBody::Gap { from, to } = r.events[0].body.clone() else {
            panic!("expected a gap first, got {:?}", r.events[0]);
        };
        assert_eq!(from, 0);
        let second = &r.events[1];
        assert_eq!(second.seq, to + 1, "the gap names exactly what is missing");
        assert!(r.done);
        // A resumer from inside the window gets no gap.
        let r2 = l.read_from(second.seq, 1000);
        assert!(!matches!(r2.events[0].body, ExecEventBody::Gap { .. }));
        assert_eq!(r2.events[0].seq, second.seq);
    }

    #[test]
    fn readers_can_resume_and_wait() {
        let l = log(1000, 1 << 20);
        l.started();
        let r = l.read_from(0, 10);
        assert_eq!(r.next, 1);
        assert!(!r.done);
        let l2 = l.clone();
        let h = std::thread::spawn(move || l2.wait_from(1, 10, Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(50));
        l.stdout(b"late");
        let got = h.join().unwrap();
        assert_eq!(got.events.len(), 1);
        assert_eq!(got.next, 2);
        let empty = l.wait_from(2, 10, Duration::from_millis(20));
        assert!(empty.events.is_empty() && !empty.done);
    }

    #[test]
    fn nobody_can_inject_gap_or_truncated() {
        let l = log(1000, 1 << 20);
        l.started();
        assert!(!l.push(ExecEventBody::Gap { from: 0, to: 1 }));
        assert!(!l.push(ExecEventBody::Truncated { bytes: 1 }));
        assert!(!l.push(ExecEventBody::Stdout { data: vec![1] }));
    }
}
