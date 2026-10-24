//! [`Replicator`]: ships the local, already-durable files to external sinks from its own thread.
//!
//! The pipeline that runs under a Computer's lock only ever touches local files. This thread tails
//! them (resuming from a byte offset, never re-parsing what it has shipped), pushes new events to an
//! [`AuditSink`] and new anchors to an [`AnchorSink`], and retries with exponential backoff. The
//! local log is the outbox: nothing is queued in memory, so a slow or dead receiver costs the
//! Computer nothing, and a restart simply starts over (receivers are idempotent).
//!
//! It exits by itself once the final (sealing) anchor and every event before it have been shipped.

use crate::anchor::{AnchorSink, SignedAnchor};
use crate::appendfile::split_lines;
use crate::sink::{AuditSink, MAX_LINE};
use crate::util::b64_decode;
use computer_takeover::Event;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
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
}

impl Default for ReplicatorConfig {
    fn default() -> Self {
        Self {
            interval: Duration::from_millis(500),
            batch_events: 256,
            backoff_max: Duration::from_secs(30),
        }
    }
}

/// Progress and health, readable from any thread.
#[derive(Debug, Default)]
pub struct ReplicatorStats {
    /// Events delivered.
    pub shipped_events: AtomicU64,
    /// Anchors delivered.
    pub shipped_anchors: AtomicU64,
    /// Failed attempts since the start.
    pub failures: AtomicU64,
    /// Set once everything up to and including the final anchor was delivered.
    pub done: AtomicBool,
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

/// Reads whole lines from `offset`, at most `limit` bytes.
fn read_from(path: &Path, offset: u64, limit: u64) -> Option<Vec<u8>> {
    let mut f = File::open(path).ok()?;
    f.seek(SeekFrom::Start(offset)).ok()?;
    let mut buf = Vec::new();
    f.take(limit).read_to_end(&mut buf).ok()?;
    Some(buf)
}

struct Cursor {
    offset: u64,
    header_skipped: bool,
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
            let mut ev_cur = Cursor {
                offset: 0,
                header_skipped: false,
            };
            let mut an_cur = Cursor {
                offset: 0,
                header_skipped: true,
            };
            let mut sealed_shipped = false;
            let mut backoff = cfg.interval;
            while !sp.load(Ordering::Relaxed) {
                let mut ok = true;
                let mut progressed = false;
                if let Some(sink) = events.as_mut() {
                    match ship_events(&log, sink.as_mut(), &mut ev_cur, &cfg, &st) {
                        Ok(p) => progressed |= p,
                        Err(e) => {
                            st.fail(e);
                            ok = false;
                        }
                    }
                }
                if ok {
                    if let Some(sink) = anchor_sink.as_mut() {
                        match ship_anchors(&anchors, sink.as_mut(), &mut an_cur, &st) {
                            Ok((p, sealed)) => {
                                progressed |= p;
                                sealed_shipped |= sealed;
                            }
                            Err(e) => {
                                st.fail(e);
                                ok = false;
                            }
                        }
                    } else {
                        sealed_shipped = true;
                    }
                }
                let log_len = std::fs::metadata(&log).map(|m| m.len()).unwrap_or(0);
                let events_done =
                    events.is_none() || (ev_cur.header_skipped && ev_cur.offset >= log_len);
                if ok && sealed_shipped && events_done {
                    st.done.store(true, Ordering::SeqCst);
                    return;
                }
                backoff = if ok {
                    cfg.interval
                } else {
                    (backoff * 2).min(cfg.backoff_max).max(cfg.interval)
                };
                let wait = if progressed && ok {
                    Duration::from_millis(20)
                } else {
                    backoff
                };
                let until = Instant::now() + wait;
                while Instant::now() < until && !sp.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(10).min(wait));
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

fn ship_events(
    log: &Path,
    sink: &mut dyn AuditSink,
    cur: &mut Cursor,
    cfg: &ReplicatorConfig,
    st: &ReplicatorStats,
) -> Result<bool, crate::AuditError> {
    let Some(bytes) = read_from(log, cur.offset, 4 * 1024 * 1024) else {
        return Ok(false);
    };
    let lines = split_lines(&bytes);
    let mut progressed = false;
    let mut idx = 0usize;
    if !cur.header_skipped {
        match lines.complete.first() {
            Some((_, h)) => {
                idx = 1;
                cur.offset += h.len() as u64 + 1;
                cur.header_skipped = true;
                progressed = true;
            }
            None => return Ok(false),
        }
    }
    let rest = &lines.complete[idx..];
    for group in rest.chunks(cfg.batch_events.max(1)) {
        let mut batch = Vec::with_capacity(group.len());
        let mut bytes_in_group = 0u64;
        for (_, line) in group {
            if line.len() > MAX_LINE {
                return Err(crate::AuditError::TooLarge);
            }
            let e: Event =
                serde_json::from_slice(line).map_err(|e| crate::AuditError::Corrupt {
                    path: log.to_path_buf(),
                    offset: cur.offset + bytes_in_group,
                    why: e.to_string(),
                })?;
            batch.push(e);
            bytes_in_group += line.len() as u64 + 1;
        }
        sink.append(&batch)?;
        st.shipped_events
            .fetch_add(batch.len() as u64, Ordering::Relaxed);
        cur.offset += bytes_in_group;
        progressed = true;
    }
    Ok(progressed)
}

fn ship_anchors(
    path: &Path,
    sink: &mut dyn AnchorSink,
    cur: &mut Cursor,
    st: &ReplicatorStats,
) -> Result<(bool, bool), crate::AuditError> {
    let Some(bytes) = read_from(path, cur.offset, 1024 * 1024) else {
        return Ok((false, false));
    };
    let lines = split_lines(&bytes);
    let mut progressed = false;
    let mut sealed = false;
    for (_, line) in &lines.complete {
        let corrupt = |why: &str| crate::AuditError::Corrupt {
            path: path.to_path_buf(),
            offset: cur.offset,
            why: why.to_string(),
        };
        let text = std::str::from_utf8(line).map_err(|_| corrupt("not UTF-8"))?;
        let raw = b64_decode(text).ok_or_else(|| corrupt("not base64"))?;
        let a = SignedAnchor::parse(&raw)?;
        sink.publish(&a)?;
        st.shipped_anchors.fetch_add(1, Ordering::Relaxed);
        sealed |= a.anchor.trigger == crate::AnchorTrigger::Final;
        cur.offset += line.len() as u64 + 1;
        progressed = true;
    }
    Ok((progressed, sealed))
}
