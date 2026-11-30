//! [`Replicator`]: ships the local, already-durable files to external sinks from its own thread,
//! and keeps doing so across outages, restarts and a receiver that lost its data.
//!
//! The pipeline that runs under a Computer's lock only ever touches local files. This thread tails
//! them and pushes new events to an [`AuditSink`] and new anchors to an [`AnchorSink`]. **The
//! local log is the outbox**: nothing is queued in memory, so a slow or dead receiver costs the
//! Computer nothing.
//!
//! # Guarantees
//!
//! * **Ordering.** One batch is in flight at a time, in log order; the persisted cursor advances
//!   only after a `2xx`. Events always go before the anchors that cover them in a pass. A
//!   receiver enforces contiguity as well (`computer-audit-receiver` answers `409 gap`).
//! * **Durable replay.** With a `state_path` the acknowledged position (byte offset, next
//!   sequence number, the last acknowledged event) is persisted atomically after every
//!   acknowledged batch. After a crash, restart or outage the shipper resumes there instead of
//!   from the start. The state is *advisory*: a state file that does not match the log (the log
//!   was replaced, the file was damaged) is ignored and shipping starts over, which is always safe
//!   because receivers are idempotent.
//! * **At least once, idempotent.** A batch whose acknowledgement was lost is sent again; the
//!   receiver recognises events it holds by sequence number and content and stores nothing twice.
//!   Batch ids (`<computer>:<first_seq>`) travel as `webhook-id`/`Idempotency-Key`.
//! * **Receiver amnesia.** If the receiver answers `409 gap` (it holds fewer events than this
//!   sender believes it delivered: restored from a backup, wiped), the shipper rewinds to the
//!   start and re-ships; the receiver skips what it still has.
//! * **Bounded memory.** At most `read_chunk` bytes of the log are read at a time and a request
//!   carries at most `batch_events` events and `max_batch_bytes` bytes, whatever the backlog.
//! * **Backoff with jitter.** After a failure the pause doubles up to `backoff_max`, and each
//!   sleep is drawn from `[pause/2, pause]` so a fleet of gateways does not hit a recovering
//!   receiver in lockstep.
//! * **Conflicts are loud, not retried hot.** A receiver that holds *different* events for a
//!   sequence number (`409`), or refuses with `4xx`, sets [`ReplicatorStats::stuck`] and is
//!   retried only at the longest backoff: that needs an operator, and a restart of the
//!   receiver may fix it.
//!
//! It exits by itself once the final (sealing) anchor and every event before it have been shipped.

use crate::anchor::{AnchorSink, SignedAnchor};
use crate::appendfile::split_lines;
use crate::error::AuditError;
use crate::fsutil::{private_open, sync_dir};
use crate::sink::{AuditSink, MAX_LINE};
use crate::util::b64_decode;
use computer_takeover::Event;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Tuning of a [`Replicator`].
#[derive(Clone, Debug)]
pub struct ReplicatorConfig {
    /// Pause between passes when there is nothing to do.
    pub interval: Duration,
    /// Most events per request.
    pub batch_events: usize,
    /// Longest backoff after repeated failures.
    pub backoff_max: Duration,
    /// Most bytes of events per request (a batch is cut short to fit, never below one event).
    pub max_batch_bytes: usize,
    /// Most bytes of the log read at once.
    pub read_chunk: usize,
    /// Spread each backoff over `[b/2, b]`. On by default.
    pub jitter: bool,
    /// Seed of the jitter (tests); `None`: OS randomness.
    pub jitter_seed: Option<u64>,
    /// Where the acknowledged position is persisted (`None`: not persisted, shipping restarts
    /// from the beginning after a restart).
    pub state_path: Option<PathBuf>,
}

impl Default for ReplicatorConfig {
    fn default() -> Self {
        Self {
            interval: Duration::from_millis(500),
            batch_events: 256,
            backoff_max: Duration::from_secs(30),
            max_batch_bytes: 512 * 1024,
            read_chunk: 4 * 1024 * 1024,
            jitter: true,
            jitter_seed: None,
            state_path: None,
        }
    }
}

/// Progress and health, readable from any thread.
#[derive(Debug, Default)]
pub struct ReplicatorStats {
    /// Events delivered (this run).
    pub shipped_events: AtomicU64,
    /// Anchors delivered (this run).
    pub shipped_anchors: AtomicU64,
    /// Failed attempts since the start.
    pub failures: AtomicU64,
    /// Set once everything up to and including the final anchor was delivered.
    pub done: AtomicBool,
    /// Set while the receiver is refusing in a way that needs an operator (a conflict, a `4xx`).
    pub stuck: AtomicBool,
    /// Times the receiver said it was behind and shipping started over.
    pub rewinds: AtomicU64,
    /// The sequence number up to which events are acknowledged (exclusive).
    pub acked_events: AtomicU64,
    /// The sequence number up to which anchors are acknowledged (exclusive).
    pub acked_anchors: AtomicU64,
    /// The most recent pause the shipper chose, in milliseconds.
    pub last_pause_ms: AtomicU64,
    /// The most recent failure.
    pub last_error: Mutex<Option<String>>,
}

impl ReplicatorStats {
    fn fail(&self, e: impl std::fmt::Display) {
        self.failures.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut g) = self.last_error.lock() {
            *g = Some(e.to_string());
        }
    }
}

/// A running replication thread.
pub struct Replicator {
    stop: Arc<AtomicBool>,
    stats: Arc<ReplicatorStats>,
    handle: Option<JoinHandle<()>>,
}

/// Reads up to `limit` bytes from `offset`.
fn read_from(path: &Path, offset: u64, limit: u64) -> Option<Vec<u8>> {
    let mut f = File::open(path).ok()?;
    f.seek(SeekFrom::Start(offset)).ok()?;
    let mut buf = Vec::new();
    f.take(limit).read_to_end(&mut buf).ok()?;
    Some(buf)
}

// ---- persisted position ------------------------------------------------------------------------

/// Where one stream stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StreamPosition {
    /// Byte offset of the first unacknowledged line.
    pub offset: u64,
    /// How many items (events or anchors) are acknowledged.
    pub next_seq: u64,
    /// Byte offset of the newest acknowledged line (0 and `next_seq == 0`: none).
    pub last_offset: u64,
}

/// The persisted state of one Computer's shipping.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShipState {
    /// Format version (1).
    pub v: u32,
    /// Events.
    pub events: StreamPosition,
    /// Anchors.
    pub anchors: StreamPosition,
    /// Everything through the sealing anchor was acknowledged.
    pub done: bool,
}

impl ShipState {
    /// Reads the state file; a missing, unreadable or malformed file is "start from the beginning".
    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice::<ShipState>(&b).ok())
            .filter(|s| s.v == 1)
            .unwrap_or(ShipState {
                v: 1,
                ..ShipState::default()
            })
    }

    /// Writes the state atomically (temporary file, `fsync`, rename, directory `fsync`).
    pub fn store(&self, path: &Path) -> std::io::Result<()> {
        let mut tmp = path.as_os_str().to_os_string();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        let body = serde_json::to_vec(self).map_err(std::io::Error::other)?;
        {
            let mut f = private_open(false).truncate(true).open(&tmp)?;
            f.write_all(&body)?;
            f.write_all(b"\n")?;
            f.sync_all()?;
        }
        std::fs::rename(&tmp, path)?;
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            sync_dir(dir)?;
        }
        Ok(())
    }
}

// ---- jitter ------------------------------------------------------------------------------------

/// A tiny xorshift generator for jitter. Not for anything secret.
struct Jitter(u64);

impl Jitter {
    fn new(seed: Option<u64>) -> Self {
        let s = seed.unwrap_or_else(|| {
            let mut b = [0u8; 8];
            let _ = getrandom::fill(&mut b);
            u64::from_le_bytes(b)
        });
        Self(s | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// A pause drawn from `[base/2, base]` (equal jitter), or `base` when jitter is off.
    fn pause(&mut self, base: Duration, on: bool) -> Duration {
        if !on {
            return base;
        }
        let ms = u64::try_from(base.as_millis()).unwrap_or(u64::MAX);
        let half = ms / 2;
        Duration::from_millis(half + self.next() % (ms - half + 1))
    }
}

/// The pause after `failures` consecutive failures: `interval * 2^failures`, capped.
pub(crate) fn backoff_for(failures: u32, interval: Duration, max: Duration) -> Duration {
    let mult = 1u32.checked_shl(failures.min(20)).unwrap_or(u32::MAX);
    interval.saturating_mul(mult).min(max).max(interval)
}

// ---- the thread --------------------------------------------------------------------------------

/// What one pass over the two streams did.
struct Pass {
    ok: bool,
    progressed: bool,
    rewound: bool,
    stuck: bool,
}

impl Default for Pass {
    fn default() -> Self {
        Self {
            ok: true,
            progressed: false,
            rewound: false,
            stuck: false,
        }
    }
}

impl Pass {
    /// Records a failure and reacts to what kind it is: a receiver that is behind makes that
    /// stream start over; a conflict or a refusal marks the shipper stuck.
    fn failed(
        &mut self,
        e: AuditError,
        which: u8,
        events: &mut Option<Box<dyn AuditSink>>,
        anchor_sink: &mut Option<Box<dyn AnchorSink>>,
        streams: &mut Streams,
        st: &ReplicatorStats,
    ) {
        match &e {
            AuditError::ReceiverBehind { .. } => {
                st.rewinds.fetch_add(1, Ordering::Relaxed);
                if which == 0 {
                    if let Some(s) = events.as_mut() {
                        s.rewind();
                    }
                    streams.state.events = StreamPosition::default();
                    streams.ev_ready = false;
                } else {
                    if let Some(s) = anchor_sink.as_mut() {
                        s.rewind();
                    }
                    streams.state.anchors = StreamPosition::default();
                    streams.an_ready = false;
                }
                streams.state.done = false;
                self.rewound = true;
            }
            AuditError::Chain { .. }
            | AuditError::AnchorConflict { .. }
            | AuditError::Http {
                retryable: false, ..
            } => self.stuck = true,
            _ => {}
        }
        st.fail(e);
        self.ok = false;
    }
}

struct Streams {
    state: ShipState,
    ev_ready: bool,
    an_ready: bool,
    header_end: u64,
}

impl Replicator {
    /// Starts shipping `log` to `events` and `anchors` to `anchor_sink` (either may be absent).
    pub fn spawn(
        log: PathBuf,
        anchors: PathBuf,
        mut events: Option<Box<dyn AuditSink>>,
        mut anchor_sink: Option<Box<dyn AnchorSink>>,
        cfg: ReplicatorConfig,
    ) -> Replicator {
        let stop = Arc::new(AtomicBool::new(false));
        let stats = Arc::new(ReplicatorStats::default());
        let (st, sp) = (stats.clone(), stop.clone());
        let handle = std::thread::spawn(move || {
            let mut streams = Streams {
                state: cfg
                    .state_path
                    .as_deref()
                    .map(ShipState::load)
                    .unwrap_or(ShipState {
                        v: 1,
                        ..ShipState::default()
                    }),
                ev_ready: false,
                an_ready: false,
                header_end: 0,
            };
            let mut jitter = Jitter::new(cfg.jitter_seed);
            let mut failures = 0u32;
            while !sp.load(Ordering::Relaxed) {
                let mut pass = Pass::default();
                if let Some(sink) = events.as_mut() {
                    match ship_events(&log, sink.as_mut(), &mut streams, &cfg, &st) {
                        Ok(p) => pass.progressed |= p,
                        Err(e) => {
                            pass.failed(e, 0, &mut events, &mut anchor_sink, &mut streams, &st)
                        }
                    }
                }
                if pass.ok {
                    if let Some(sink) = anchor_sink.as_mut() {
                        match ship_anchors(&anchors, sink.as_mut(), &mut streams, &cfg, &st) {
                            Ok(p) => pass.progressed |= p,
                            Err(e) => {
                                pass.failed(e, 1, &mut events, &mut anchor_sink, &mut streams, &st)
                            }
                        }
                    }
                }
                let Pass {
                    ok,
                    progressed,
                    rewound,
                    stuck,
                } = pass;
                st.stuck.store(stuck, Ordering::Relaxed);
                let log_len = std::fs::metadata(&log).map(|m| m.len()).unwrap_or(0);
                let events_done = events.is_none()
                    || (streams.ev_ready
                        && streams.state.events.offset >= log_len
                        && streams.state.events.offset >= streams.header_end);
                let anchors_len = std::fs::metadata(&anchors).map(|m| m.len()).unwrap_or(0);
                let sealed_shipped = anchor_sink.is_none()
                    || (streams.an_ready
                        && streams.state.anchors.offset >= anchors_len
                        && newest_is_final(&anchors, &streams.state.anchors));
                if ok && sealed_shipped && events_done {
                    streams.state.done = true;
                    persist(&cfg, &streams.state);
                    st.done.store(true, Ordering::SeqCst);
                    return;
                }
                if ok {
                    failures = 0;
                } else {
                    failures = failures.saturating_add(1);
                }
                let base = if stuck {
                    cfg.backoff_max
                } else if ok {
                    cfg.interval
                } else {
                    backoff_for(failures, cfg.interval, cfg.backoff_max)
                };
                let wait = if rewound {
                    Duration::from_millis(5)
                } else if progressed && ok {
                    Duration::from_millis(20)
                } else if ok {
                    base
                } else {
                    jitter.pause(base, cfg.jitter)
                };
                st.last_pause_ms.store(
                    u64::try_from(wait.as_millis()).unwrap_or(u64::MAX),
                    Ordering::Relaxed,
                );
                let until = Instant::now() + wait;
                while Instant::now() < until && !sp.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(5).min(wait));
                }
            }
        });
        Replicator {
            stop,
            stats,
            handle: Some(handle),
        }
    }

    /// Progress and health.
    pub fn stats(&self) -> Arc<ReplicatorStats> {
        self.stats.clone()
    }

    /// Whether the thread has delivered everything through the sealing anchor and exited.
    pub fn is_done(&self) -> bool {
        self.stats.done.load(Ordering::SeqCst)
    }

    /// Stops the thread and waits for it.
    pub fn shutdown(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for Replicator {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn persist(cfg: &ReplicatorConfig, state: &ShipState) {
    if let Some(p) = &cfg.state_path {
        // Best effort: if the state cannot be written the shipper still works, it just replays
        // more after a restart.
        let _ = state.store(p);
    }
}

/// Whether the last anchor shipped (the one ending at `pos`) is the sealing one.
fn newest_is_final(path: &Path, pos: &StreamPosition) -> bool {
    if pos.next_seq == 0 {
        return false;
    }
    let Some(bytes) = read_from(path, pos.last_offset, 8192) else {
        return false;
    };
    let lines = split_lines(&bytes);
    let Some((_, line)) = lines.complete.first() else {
        return false;
    };
    std::str::from_utf8(line)
        .ok()
        .and_then(b64_decode)
        .and_then(|raw| SignedAnchor::parse(&raw).ok())
        .is_some_and(|a| a.anchor.trigger == crate::AnchorTrigger::Final)
}

/// Positions the events stream: from the persisted state if it still matches the log, otherwise
/// from the start. Returns once `ev_ready`.
fn ready_events(log: &Path, sink: &mut dyn AuditSink, s: &mut Streams) -> Result<bool, AuditError> {
    if s.ev_ready {
        return Ok(true);
    }
    // The header line is always skipped; its length is the first offset.
    let Some(head) = read_from(log, 0, 4096) else {
        return Ok(false);
    };
    let Some(nl) = head.iter().position(|b| *b == b'\n') else {
        return Ok(false);
    };
    let header_end = nl as u64 + 1;
    s.header_end = header_end;
    let p = s.state.events;
    let mut resumed = false;
    if p.next_seq > 0 && p.offset > p.last_offset && p.last_offset >= header_end {
        // Does the log still hold the event we think we delivered last, at that place?
        if let Some(bytes) = read_from(log, p.last_offset, (p.offset - p.last_offset).min(1 << 20))
        {
            let lines = split_lines(&bytes);
            if let Some((_, line)) = lines.complete.first() {
                if let Ok(e) = serde_json::from_slice::<Event>(line) {
                    let len = line.len() as u64 + 1;
                    if e.seq + 1 == p.next_seq && p.last_offset + len == p.offset {
                        sink.resume_after(&e)?;
                        resumed = true;
                    }
                }
            }
        }
    }
    if !resumed {
        sink.rewind();
        s.state.events = StreamPosition {
            offset: header_end,
            next_seq: 0,
            last_offset: 0,
        };
    }
    s.ev_ready = true;
    Ok(true)
}

fn ship_events(
    log: &Path,
    sink: &mut dyn AuditSink,
    s: &mut Streams,
    cfg: &ReplicatorConfig,
    st: &ReplicatorStats,
) -> Result<bool, AuditError> {
    if !ready_events(log, sink, s)? {
        return Ok(false);
    }
    let Some(bytes) = read_from(log, s.state.events.offset, cfg.read_chunk as u64) else {
        return Ok(false);
    };
    let lines = split_lines(&bytes);
    let base = s.state.events.offset;
    let mut progressed = false;
    let mut idx = 0usize;
    let rest = &lines.complete[..];
    while idx < rest.len() {
        let mut batch = Vec::new();
        let mut bytes_in_batch = 0usize;
        let mut last_offset = 0u64;
        while idx < rest.len() && batch.len() < cfg.batch_events.max(1) {
            let (rel, line) = rest[idx];
            if line.len() > MAX_LINE {
                return Err(AuditError::TooLarge);
            }
            if !batch.is_empty() && bytes_in_batch + line.len() + 1 > cfg.max_batch_bytes {
                break;
            }
            let at = base + rel;
            let e: Event = serde_json::from_slice(line).map_err(|e| AuditError::Corrupt {
                path: log.to_path_buf(),
                offset: at,
                why: e.to_string(),
            })?;
            last_offset = at;
            bytes_in_batch += line.len() + 1;
            batch.push(e);
            idx += 1;
        }
        if batch.is_empty() {
            break;
        }
        sink.append(&batch)?;
        let end = last_offset + rest[idx - 1].1.len() as u64 + 1;
        s.state.events = StreamPosition {
            offset: end,
            next_seq: batch.last().map_or(s.state.events.next_seq, |e| e.seq + 1),
            last_offset,
        };
        s.state.done = false;
        persist(cfg, &s.state);
        st.shipped_events
            .fetch_add(batch.len() as u64, Ordering::Relaxed);
        st.acked_events
            .store(s.state.events.next_seq, Ordering::Relaxed);
        progressed = true;
    }
    Ok(progressed)
}

fn ready_anchors(
    path: &Path,
    sink: &mut dyn AnchorSink,
    s: &mut Streams,
) -> Result<bool, AuditError> {
    if s.an_ready {
        return Ok(true);
    }
    let p = s.state.anchors;
    let mut resumed = false;
    if p.next_seq > 0 && p.offset > p.last_offset {
        if let Some(bytes) = read_from(path, p.last_offset, (p.offset - p.last_offset).min(1 << 20))
        {
            let lines = split_lines(&bytes);
            if let Some((_, line)) = lines.complete.first() {
                let parsed = std::str::from_utf8(line)
                    .ok()
                    .and_then(b64_decode)
                    .and_then(|raw| SignedAnchor::parse(&raw).ok());
                if let Some(a) = parsed {
                    if a.anchor.seq + 1 == p.next_seq
                        && p.last_offset + line.len() as u64 + 1 == p.offset
                    {
                        sink.resume_after(&a);
                        resumed = true;
                    }
                }
            }
        }
    }
    if !resumed {
        sink.rewind();
        s.state.anchors = StreamPosition::default();
    }
    s.an_ready = true;
    Ok(true)
}

fn ship_anchors(
    path: &Path,
    sink: &mut dyn AnchorSink,
    s: &mut Streams,
    cfg: &ReplicatorConfig,
    st: &ReplicatorStats,
) -> Result<bool, AuditError> {
    ready_anchors(path, sink, s)?;
    let Some(bytes) = read_from(path, s.state.anchors.offset, 1024 * 1024) else {
        return Ok(false);
    };
    let lines = split_lines(&bytes);
    let base = s.state.anchors.offset;
    let mut progressed = false;
    for (rel, line) in &lines.complete {
        let at = base + rel;
        let corrupt = |why: &str| AuditError::Corrupt {
            path: path.to_path_buf(),
            offset: at,
            why: why.to_string(),
        };
        let text = std::str::from_utf8(line).map_err(|_| corrupt("not UTF-8"))?;
        let raw = b64_decode(text).ok_or_else(|| corrupt("not base64"))?;
        let a = SignedAnchor::parse(&raw)?;
        sink.publish(&a)?;
        st.shipped_anchors.fetch_add(1, Ordering::Relaxed);
        s.state.anchors = StreamPosition {
            offset: at + line.len() as u64 + 1,
            next_seq: a.anchor.seq + 1,
            last_offset: at,
        };
        s.state.done = false;
        persist(cfg, &s.state);
        st.acked_anchors
            .store(s.state.anchors.next_seq, Ordering::Relaxed);
        progressed = true;
    }
    Ok(progressed)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_up_to_the_cap_and_jitter_stays_inside_the_band() {
        let (i, max) = (Duration::from_millis(100), Duration::from_secs(5));
        let seq: Vec<_> = (0..8).map(|n| backoff_for(n, i, max).as_millis()).collect();
        assert_eq!(seq, [100, 200, 400, 800, 1600, 3200, 5000, 5000]);
        assert_eq!(backoff_for(1000, i, max), max, "no overflow");
        let mut j = Jitter::new(Some(7));
        let mut seen = std::collections::BTreeSet::new();
        for n in 0..2000 {
            let base = backoff_for(n % 8, i, max);
            let p = j.pause(base, true);
            assert!(
                p >= base / 2 && p <= base,
                "{p:?} outside [{:?}, {base:?}]",
                base / 2
            );
            seen.insert(p.as_millis());
        }
        assert!(
            seen.len() > 200,
            "the pauses are spread, not constant: {}",
            seen.len()
        );
        assert_eq!(j.pause(base_of(3), false), base_of(3));
        // The same seed gives the same sequence (deterministic tests); another seed does not.
        let (mut a, mut b, mut c) = (
            Jitter::new(Some(1)),
            Jitter::new(Some(1)),
            Jitter::new(Some(2)),
        );
        let ta: Vec<_> = (0..5).map(|_| a.next()).collect();
        assert_eq!(ta, (0..5).map(|_| b.next()).collect::<Vec<_>>());
        assert_ne!(ta, (0..5).map(|_| c.next()).collect::<Vec<_>>());
    }

    fn base_of(n: u64) -> Duration {
        Duration::from_millis(100 * n)
    }

    #[test]
    fn the_state_file_round_trips_and_garbage_means_start_over() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("ship.state");
        assert_eq!(ShipState::load(&p).events.next_seq, 0);
        let s = ShipState {
            v: 1,
            events: StreamPosition {
                offset: 900,
                next_seq: 12,
                last_offset: 800,
            },
            anchors: StreamPosition {
                offset: 50,
                next_seq: 3,
                last_offset: 10,
            },
            done: false,
        };
        s.store(&p).unwrap();
        assert_eq!(ShipState::load(&p), s);
        for garbage in [
            "",
            "{",
            "{\"v\":2}",
            "{\"v\":1,\"surprise\":1}",
            "\u{0}\u{0}",
        ] {
            std::fs::write(&p, garbage).unwrap();
            assert_eq!(ShipState::load(&p).events.next_seq, 0, "{garbage:?}");
        }
    }
}
