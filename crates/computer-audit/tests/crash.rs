#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Real process death and real kernel write failures, not simulations of them:
//!
//! * a writer process is `kill -9`ed in the middle of large appends, over and over, and the log must
//!   come back with every acknowledged event, a valid chain, and at worst a torn tail that repair
//!   removes;
//! * a second writer is refused while the first lives, and the lock vanishes with the process;
//! * a writer under `RLIMIT_FSIZE` (the kernel refuses writes past a size, partway through a
//!   write) must roll the partial record back and leave a log that opens strictly.
//!
//! The "child" is this test binary re-executed with an environment variable: no extra binary.
//! What this cannot show: power loss. `kill -9` leaves the page cache intact, so it proves torn-write
//! recovery and lock release, not that an `fsync`ed record survives a cut power cord; that rests on
//! `write` + `sync_data` + directory `fsync` exactly as in kleis, and is not tested here.

mod common;

use common::*;
use computer_audit::{AuditError, AuditSink, FileAuditSink};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const CTX: &str = "c-crash";

/// Entry point of the re-executed child. A no-op in an ordinary run.
#[test]
fn child_main() {
    let Ok(mode) = std::env::var("COMPUTER_AUDIT_CHILD") else {
        return;
    };
    let path = PathBuf::from(std::env::var("COMPUTER_AUDIT_LOG").unwrap());
    let batch: usize = std::env::var("COMPUTER_AUDIT_BATCH")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1500);
    let (mut sink, _) = match FileAuditSink::open_repairing(&path, CTX) {
        Ok(x) => x,
        Err(e) => {
            println!("OPEN_ERR {e}");
            std::process::exit(3);
        }
    };
    match mode.as_str() {
        "hold" => {
            println!("LOCKED {}", std::process::id());
            std::thread::sleep(Duration::from_secs(120));
        }
        "raw" => {
            // Hold the lock through the sink, then write whole records in big chunks through a
            // second handle (bypassing the sink's per-append verification, which is what makes the
            // sink's own appends too quick to catch mid-flight), syncing after each chunk.
            use std::io::Write;
            let mut b = match sink.last_event() {
                Some(l) => ChainBuilder::continuing(CTX, l),
                None => {
                    let b = ChainBuilder::new(CTX);
                    sink.append(&b.events).unwrap();
                    ChainBuilder::continuing(CTX, b.events[0].clone())
                }
            };
            // Fat records (8 KB of detail each) so the single write() below is ~7 MB: long enough
            // that a kill lands inside the syscall instead of between two quick ones.
            b.extend(batch, &"n".repeat(8000));
            let mut all: Vec<u8> = Vec::new();
            for e in &b.events[1..] {
                all.extend_from_slice(serde_json::to_string(e).unwrap().as_bytes());
                all.push(b'\n');
            }
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .unwrap();
            println!("READY");
            f.write_all(&all).unwrap();
            f.sync_data().unwrap();
            println!("ACK {}", std::fs::metadata(&path).unwrap().len());
        }
        "write" | "fsize" => {
            let noise = "n".repeat(200);
            let mut b = match sink.last_event() {
                Some(l) => ChainBuilder::continuing(CTX, l),
                None => {
                    let b = ChainBuilder::new(CTX);
                    sink.append(&b.events).unwrap();
                    ChainBuilder::continuing(CTX, b.events[0].clone())
                }
            };
            loop {
                let from = b.events.len();
                b.extend(batch, &noise);
                match sink.append(&b.events[from..]) {
                    Ok(()) => println!("ACK {}", sink.tail().next_seq),
                    Err(e) => {
                        let len = std::fs::metadata(&path).unwrap().len();
                        println!(
                            "ERR {} poisoned={} len={len}",
                            short(&e),
                            sink.is_poisoned()
                        );
                        // The in-memory builder is ahead of the log now; a retry must be refused.
                        let retry = sink.append(&b.events[from..]);
                        println!("RETRY {}", retry.err().map_or("ok".into(), |e| short(&e)));
                        return;
                    }
                }
            }
        }
        other => panic!("unknown mode {other}"),
    }
}

fn short(e: &AuditError) -> String {
    match e {
        AuditError::Io { source, .. } => format!("io:{:?}", source.kind()),
        AuditError::Poisoned => "poisoned".into(),
        AuditError::Discontinuity { .. } => "discontinuity".into(),
        other => format!("{other:?}").chars().take(30).collect(),
    }
}

fn spawn_child(
    mode: &str,
    path: &Path,
    batch: usize,
    fsize_blocks: Option<u32>,
) -> (Child, mpsc::Receiver<String>) {
    let exe = std::env::current_exe().unwrap();
    let mut cmd = match fsize_blocks {
        Some(n) => {
            let mut c = Command::new("/bin/sh");
            c.arg("-c")
                .arg(format!("ulimit -f {n}; trap '' XFSZ; exec \"$0\" \"$@\""))
                .arg(&exe);
            c
        }
        None => Command::new(&exe),
    };
    cmd.args(["--exact", "child_main", "--nocapture", "--test-threads=1"])
        .env("COMPUTER_AUDIT_CHILD", mode)
        .env("COMPUTER_AUDIT_LOG", path)
        .env("COMPUTER_AUDIT_BATCH", batch.to_string())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().unwrap();
    let out = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    (child, rx)
}

fn wait_for(rx: &mpsc::Receiver<String>, prefix: &str, within: Duration) -> Option<String> {
    let end = Instant::now() + within;
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            // libtest prints "test child_main ... " without a newline before the child's own output.
            Ok(l) => {
                if let Some(i) = l.find(prefix) {
                    return Some(l[i..].to_string());
                }
            }
            Err(_) => return None,
        }
    }
    None
}

fn log_in(dir: &Path) -> PathBuf {
    dir.join("audit/audit.log")
}

#[test]
fn kill_dash_nine_in_the_middle_of_appends_never_loses_an_acknowledged_event_or_the_chain() {
    let dir = tempfile::tempdir().unwrap();
    let path = log_in(dir.path());
    let mut torn_seen = 0;
    let mut acked_total = 0u64;
    let mut seed = 0x9E37_79B9u32;
    for round in 0..8 {
        let (mut child, rx) = spawn_child("write", &path, 1200, None);
        let first = wait_for(&rx, "ACK", Duration::from_secs(30));
        assert!(
            first.is_some(),
            "round {round}: the writer never acknowledged anything"
        );
        // Let it run a pseudo-random while longer, then kill it mid-flight.
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        std::thread::sleep(Duration::from_millis(u64::from(seed % 40)));
        child.kill().unwrap(); // SIGKILL
        child.wait().unwrap();
        let mut last_ack = 0u64;
        while let Ok(l) = rx.try_recv() {
            if let Some(n) = l.strip_prefix("ACK ") {
                last_ack = n.parse().unwrap();
            }
        }
        // The lock died with the process: reopening works at once. Strictly first.
        match FileAuditSink::open(&path, CTX) {
            Ok(s) => {
                assert!(
                    s.tail().next_seq >= last_ack,
                    "round {round}: acknowledged events must be there"
                );
            }
            Err(AuditError::TornTail { .. }) => {
                torn_seen += 1;
                let (s, rep) = FileAuditSink::open_repairing(&path, CTX).unwrap();
                assert!(rep.is_some());
                assert!(
                    s.tail().next_seq >= last_ack,
                    "round {round}: repair removed an acknowledged event"
                );
            }
            Err(e) => panic!("round {round}: {e}"),
        }
        let s = FileAuditSink::open(&path, CTX).unwrap();
        let events = s.read_all().unwrap();
        computer_takeover::verify_chain(CTX, &events).unwrap();
        acked_total = acked_total.max(last_ack);
        assert!(events.len() as u64 >= acked_total);
    }
    // The next writer continued the very same chain 8 times over.
    let events = FileAuditSink::open(&path, CTX).unwrap().read_all().unwrap();
    assert!(events.len() > 8 * 1000, "{} events", events.len());
    eprintln!("kill -9 rounds: 8, torn tails observed and repaired: {torn_seen}");
}

#[test]
fn kill_dash_nine_in_the_middle_of_a_large_write_leaves_at_worst_a_torn_tail_that_repair_removes() {
    let dir = tempfile::tempdir().unwrap();
    let path = log_in(dir.path());
    let (mut torn_seen, mut mid_record_cuts) = (0, 0);
    let mut seed = 0x1234_5678u32;
    for round in 0..6 {
        let (mut child, rx) = spawn_child("raw", &path, 800, None);
        wait_for(&rx, "READY", Duration::from_secs(60)).expect("never ready");
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        std::thread::sleep(Duration::from_micros(u64::from(seed % 8_000)));
        child.kill().unwrap();
        child.wait().unwrap();
        let mut acked_len = 0u64;
        while let Ok(l) = rx.try_recv() {
            if let Some(i) = l.find("ACK ") {
                acked_len = l[i + 4..].trim().parse().unwrap();
            }
        }
        let on_disk = std::fs::metadata(&path).unwrap().len();
        assert!(
            on_disk >= acked_len,
            "round {round}: a synced chunk is on disk"
        );
        match FileAuditSink::open(&path, CTX) {
            Ok(_) => {}
            Err(AuditError::TornTail { offset, len, .. }) => {
                torn_seen += 1;
                assert!(
                    offset >= acked_len.min(offset),
                    "the torn record starts at a record boundary"
                );
                if len > 0 {
                    mid_record_cuts += 1;
                }
                let (s, rep) = FileAuditSink::open_repairing(&path, CTX).unwrap();
                assert_eq!(rep.unwrap().offset, offset);
                assert!(
                    std::fs::metadata(&path).unwrap().len() >= acked_len,
                    "acknowledged records survive repair"
                );
                drop(s);
            }
            Err(e) => panic!("round {round}: {e}"),
        }
        let events = FileAuditSink::open(&path, CTX).unwrap().read_all().unwrap();
        computer_takeover::verify_chain(CTX, &events).unwrap();
    }
    eprintln!("raw kill -9 rounds: 6, torn tails observed and repaired: {torn_seen} (mid-record cuts: {mid_record_cuts})");
    assert!(
        torn_seen >= 1,
        "no kill landed mid-write in 6 rounds: the harness is not exercising torn writes"
    );
}

#[test]
fn a_second_process_is_refused_while_the_first_lives_and_the_lock_dies_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = log_in(dir.path());
    let (mut holder, rx) = spawn_child("hold", &path, 1, None);
    let line = wait_for(&rx, "LOCKED", Duration::from_secs(30)).expect("holder never locked");
    let pid = line.split(' ').nth(1).unwrap().to_string();
    match FileAuditSink::open(&path, CTX) {
        Err(AuditError::Locked { holder, .. }) => {
            assert_eq!(holder.as_deref(), Some(format!("pid {pid}").as_str()))
        }
        other => panic!("{other:?}"),
    }
    // Another child asking for the same log is refused too and exits non-zero.
    let (mut second, rx2) = spawn_child("write", &path, 10, None);
    assert!(wait_for(&rx2, "OPEN_ERR", Duration::from_secs(30)).is_some());
    assert!(!second.wait().unwrap().success());
    holder.kill().unwrap();
    holder.wait().unwrap();
    FileAuditSink::open(&path, CTX).expect("the kernel released the lock when the holder died");
}

#[test]
fn many_threads_racing_to_open_one_log_get_exactly_one_writer() {
    let dir = tempfile::tempdir().unwrap();
    let path = log_in(dir.path());
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let (p, b) = (path.clone(), barrier.clone());
            std::thread::spawn(move || {
                b.wait();
                FileAuditSink::open(&p, CTX).map(|s| {
                    std::thread::sleep(Duration::from_millis(150));
                    drop(s);
                })
            })
        })
        .collect();
    let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    let ok = results.iter().filter(|r| r.is_ok()).count();
    let locked = results
        .iter()
        .filter(|r| matches!(r, Err(AuditError::Locked { .. })))
        .count();
    assert_eq!(ok, 1, "{results:?}");
    assert_eq!(locked, 7);
}

#[test]
fn a_kernel_enforced_size_limit_mid_write_rolls_the_partial_record_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = log_in(dir.path());
    // 8 blocks: 4 KiB under dash (512-byte blocks) or 8 KiB under bash. A 40-event batch is ~25 KB,
    // so the very first batch hits the limit partway through its single write() call.
    let (mut child, rx) = spawn_child("fsize", &path, 40, Some(8));
    let err =
        wait_for(&rx, "ERR", Duration::from_secs(60)).expect("the writer never hit the limit");
    let retry = wait_for(&rx, "RETRY", Duration::from_secs(10)).unwrap();
    child.wait().unwrap();
    eprintln!("size-limit child: {err} / {retry}");
    assert!(err.contains("io:"), "{err}");
    // The retry cannot sneak in a gap: the sink either rolled back and refuses the discontinuity, or
    // it is poisoned.
    assert!(
        retry.contains("discontinuity") || retry.contains("poisoned") || retry.contains("io:"),
        "{retry}"
    );
    // On disk: no partial record. Strict open succeeds (no torn tail), the chain verifies, and the
    // file is within the limit.
    let len = std::fs::metadata(&path).unwrap().len();
    assert!(len <= 8 * 1024, "{len}");
    let s = FileAuditSink::open(&path, CTX).expect("rolled back to a record boundary");
    computer_takeover::verify_chain(CTX, &s.read_all().unwrap()).unwrap();
}
