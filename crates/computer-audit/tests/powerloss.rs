#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Power loss, on a real (small) ext4 filesystem on a loop device.
//!
//! `kill -9` leaves the page cache intact, so `crash.rs` cannot show that an acknowledged record
//! survives a cut power cord. Here the writer runs on an ext4 image (at most 48 MB, mounted with
//! a ten-minute journal commit interval so nothing reaches the disk except what the writer
//! forces). Each time the writer says "acknowledged", the writer is stopped, the **backing file of
//! the loop device** is copied (that copy holds exactly the blocks the filesystem has written to
//! the device, not what is still in its page cache: the disk a power cut would leave behind), the
//! copy is mounted (ext4 replays its journal, as after a real power loss) and the audit record on
//! it is checked: every acknowledged event is there, the chain verifies, the anchors verify against
//! it, and no anchor outlives the events it covers.
//!
//! A control proves the method has teeth: a writer that "acknowledges" without `fsync` loses its
//! data in the same experiment.
//!
//! Needs root, `losetup`, `mkfs.ext4` and `mount`; otherwise the tests say so and pass, unless
//! `COMPUTER_AUDIT_REQUIRE_POWERLOSS=1`. Limits of the method: it is a point-in-time image with
//! the device cache as the filesystem left it, not a model of a device that reorders or drops
//! writes it acknowledged (`dm-flakey`/`dm-log-writes` are not available in the sandbox).

mod common;

use common::*;
use computer_audit::{
    parse_anchor_file, parse_log, verify_with_anchor, AnchorPolicy, DurableAudit, DurableConfig,
    FileAnchorSink, FileAuditSink, KeyProvider, SoftKey, SystemWallClock, VerifyOptions,
};
use computer_takeover::{AuditHook, Flush, Principal};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

const COMPUTER: &str = "c-power";
const IMAGE_MB: u64 = 48;

fn seed_key() -> Arc<SoftKey> {
    Arc::new(SoftKey::from_seed(computer_audit::DEFAULT_KEY_NAME, [9; 32]).unwrap())
}

/// Entry point of the re-executed writer. A no-op in an ordinary run.
#[test]
fn child_main() {
    let Ok(mode) = std::env::var("POWERLOSS_CHILD") else {
        return;
    };
    let root = PathBuf::from(std::env::var("POWERLOSS_ROOT").unwrap());
    match mode.as_str() {
        "durable" => {
            let audit_dir = root.join("audit");
            let anchor_dir = root.join("anchors");
            let sink =
                FileAuditSink::open(&computer_audit::log_path(&audit_dir, COMPUTER), COMPUTER)
                    .unwrap();
            let anchors =
                FileAnchorSink::open(&computer_audit::anchor_path(&anchor_dir, COMPUTER)).unwrap();
            let mut a = DurableAudit::create(
                COMPUTER,
                Box::new(sink),
                Box::new(anchors),
                seed_key() as Arc<dyn KeyProvider>,
                DurableConfig {
                    policy: AnchorPolicy {
                        every_n_events: 1000,
                        interval: Duration::from_secs(3600),
                        on_transition: true,
                    },
                    fail_grace: Duration::from_secs(60),
                },
                Arc::new(SystemWallClock),
            )
            .unwrap();
            let mut m = machine(COMPUTER);
            let alice = Principal::new("alice").unwrap();
            let mut t = 10u64;
            let ack = |a: &DurableAudit| {
                let events = a.persisted().unwrap().len();
                let anchors = a.newest_anchor().map_or(0, |x| x.anchor.seq + 1);
                println!("ACK {events} {anchors}");
            };
            a.flush(&mut m, Flush::Transition).unwrap();
            ack(&a);
            loop {
                m.request_takeover(t, &alice, "x").unwrap();
                a.flush(&mut m, Flush::Transition).unwrap();
                ack(&a);
                t += 10;
                m.release(t, &alice).unwrap();
                a.flush(&mut m, Flush::Transition).unwrap();
                ack(&a);
                t += 10;
                m.agent_request_resume(t).unwrap();
                a.flush(&mut m, Flush::Transition).unwrap();
                ack(&a);
                t += 10;
                std::thread::sleep(Duration::from_millis(15));
            }
        }
        "nosync" => {
            // The control: append whole records with plain write(2) and call it acknowledged.
            use std::io::Write;
            let dir = root.join("audit");
            std::fs::create_dir_all(&dir).unwrap();
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join("raw.log"))
                .unwrap();
            let mut n = 0u64;
            loop {
                f.write_all(format!("record {n} {}\n", "x".repeat(200)).as_bytes())
                    .unwrap();
                n += 1;
                println!("ACK {n} 0");
                std::thread::sleep(Duration::from_millis(15));
            }
        }
        other => panic!("unknown mode {other}"),
    }
}

// ---- the loop-mounted filesystem ----------------------------------------------------------------

fn sh(cmd: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(cmd)
        .args(args)
        .output()
        .map_err(|e| format!("{cmd}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(format!(
            "{cmd} {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        ))
    }
}

/// An ext4 image, attached to a loop device and mounted. Unmounts and detaches on drop.
struct Fs {
    image: PathBuf,
    mount: PathBuf,
    loopdev: String,
}

impl Fs {
    fn from_image(image: &Path, mount: &Path) -> Result<Fs, String> {
        std::fs::create_dir_all(mount).map_err(|e| e.to_string())?;
        let loopdev = sh("losetup", &["-f", "--show", image.to_str().unwrap()])?;
        let fs = Fs {
            image: image.to_path_buf(),
            mount: mount.to_path_buf(),
            loopdev,
        };
        // commit=600: no periodic journal commit; only what the writer forces reaches the device.
        sh(
            "mount",
            &[
                "-o",
                "commit=600,noatime",
                &fs.loopdev,
                mount.to_str().unwrap(),
            ],
        )?;
        Ok(fs)
    }

    fn create(dir: &Path) -> Result<Fs, String> {
        let image = dir.join("disk.img");
        let f = std::fs::File::create(&image).map_err(|e| e.to_string())?;
        f.set_len(IMAGE_MB * 1024 * 1024)
            .map_err(|e| e.to_string())?;
        drop(f);
        sh(
            "mkfs.ext4",
            &["-q", "-F", "-O", "has_journal", image.to_str().unwrap()],
        )?;
        Fs::from_image(&image, &dir.join("mnt"))
    }

    /// The bytes the device holds right now (sparse copy: the image is mostly holes).
    fn snapshot(&self, to: &Path) {
        sh(
            "cp",
            &[
                "--sparse=always",
                self.image.to_str().unwrap(),
                to.to_str().unwrap(),
            ],
        )
        .unwrap();
    }
}

impl Drop for Fs {
    fn drop(&mut self) {
        let _ = sh("umount", &["-l", self.mount.to_str().unwrap()]);
        let _ = sh("losetup", &["-d", &self.loopdev]);
    }
}

/// Whether the environment can do this at all.
fn can_loop_mount() -> Result<(), String> {
    if !rustix::process::geteuid().is_root() {
        return Err("not root".into());
    }
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    drop(Fs::create(dir.path())?);
    Ok(())
}

macro_rules! need_loop {
    () => {
        if let Err(why) = can_loop_mount() {
            assert!(
                std::env::var("COMPUTER_AUDIT_REQUIRE_POWERLOSS").as_deref() != Ok("1"),
                "power-loss tests required but unavailable: {why}"
            );
            eprintln!("SKIPPED: loop-mounted ext4 is not available here ({why})");
            return;
        }
    };
}

// ---- the writer ---------------------------------------------------------------------------------

struct Writer {
    child: Child,
    rx: mpsc::Receiver<String>,
    last: (usize, u64),
}

impl Writer {
    fn spawn(mode: &str, root: &Path) -> Writer {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "child_main", "--nocapture", "--test-threads=1"])
            .env("POWERLOSS_CHILD", mode)
            .env("POWERLOSS_ROOT", root)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let out = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for l in BufReader::new(out).lines().map_while(Result::ok) {
                if tx.send(l).is_err() {
                    break;
                }
            }
        });
        Writer {
            child,
            rx,
            last: (0, 0),
        }
    }

    /// Takes whatever acknowledgements have arrived; returns the newest `(events, anchors)`.
    fn drain(&mut self) -> (usize, u64) {
        while let Ok(l) = self.rx.try_recv() {
            if let Some(i) = l.find("ACK ") {
                let mut it = l[i + 4..].split(' ');
                if let (Some(Ok(e)), Some(Ok(a))) = (
                    it.next().map(str::parse::<usize>),
                    it.next().map(str::parse::<u64>),
                ) {
                    self.last = (e, a);
                }
            }
        }
        self.last
    }

    fn wait_for_progress(&mut self, beyond: usize) {
        let end = Instant::now() + Duration::from_secs(30);
        while self.drain().0 <= beyond {
            assert!(Instant::now() < end, "the writer made no progress");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn signal(&self, sig: &str) {
        sh("kill", &[sig, &self.child.id().to_string()]).unwrap();
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Stops the writer, copies the device, resumes it. The acknowledgements read *after* the stop are
/// all things the writer had completed (and fsynced) before it was stopped.
fn power_cut(w: &mut Writer, fs: &Fs, copy: &Path) -> (usize, u64) {
    w.signal("-STOP");
    std::thread::sleep(Duration::from_millis(40));
    let acked = w.drain();
    fs.snapshot(copy);
    w.signal("-CONT");
    acked
}

// ---- tests --------------------------------------------------------------------------------------

#[test]
fn every_acknowledged_event_and_anchor_survives_a_power_cut_at_any_moment() {
    need_loop!();
    let dir = tempfile::tempdir().unwrap();
    let fs = Fs::create(dir.path()).unwrap();
    let mut w = Writer::spawn("durable", &fs.mount);
    let verifier = seed_key().verifier().unwrap();
    let mut checked = 0;
    let mut min_events_seen = usize::MAX;
    let mut previous = 0usize;
    for round in 0..12 {
        w.wait_for_progress(previous);
        // A varying pause so cuts land at different points in a transition's write sequence.
        std::thread::sleep(Duration::from_millis([0, 3, 7, 11, 17, 23][round % 6]));
        let copy = dir.path().join(format!("cut{round}.img"));
        let (events, anchors) = power_cut(&mut w, &fs, &copy);
        previous = events;
        // "Power returns": mount the copy (ext4 replays its journal) and look.
        let m2 = dir.path().join(format!("m{round}"));
        let after = Fs::from_image(&copy, &m2)
            .unwrap_or_else(|e| panic!("round {round}: the cut image does not mount: {e}"));
        let log = computer_audit::log_path(&m2.join("audit"), COMPUTER);
        let anchor_file = computer_audit::anchor_path(&m2.join("anchors"), COMPUTER);
        let bytes = std::fs::read(&log).unwrap_or_else(|e| {
            panic!("round {round}: the log is gone ({e}); {events} events were acknowledged")
        });
        let parsed = parse_log(&log, &bytes).unwrap_or_else(|e| panic!("round {round}: {e}"));
        assert!(
            parsed.events.len() >= events,
            "round {round}: {} events on the cut disk, {events} were acknowledged",
            parsed.events.len()
        );
        computer_takeover::verify_chain(COMPUTER, &parsed.events).unwrap();
        let abytes = std::fs::read(&anchor_file).unwrap_or_default();
        let pa = parse_anchor_file(&anchor_file, &abytes).unwrap();
        assert!(
            pa.anchors.len() as u64 >= anchors,
            "round {round}: {} anchors on the cut disk, {anchors} were acknowledged",
            pa.anchors.len()
        );
        // Anchors and events agree: no anchor is durable that its events are not.
        let mut o = VerifyOptions::new(vec![verifier.clone()]);
        o.max_unanchored = Some(u64::MAX);
        verify_with_anchor(&parsed, &pa.anchors, &o)
            .unwrap_or_else(|e| panic!("round {round}: the cut record does not verify: {e}"));
        min_events_seen = min_events_seen.min(parsed.events.len());
        drop(after);
        let _ = std::fs::remove_file(&copy);
        checked += 1;
    }
    eprintln!("power cuts survived: {checked}, smallest record seen: {min_events_seen} events");
    assert!(checked >= 12);
}

#[test]
fn the_control_a_writer_that_never_syncs_loses_what_it_acknowledged() {
    need_loop!();
    let dir = tempfile::tempdir().unwrap();
    let fs = Fs::create(dir.path()).unwrap();
    let mut w = Writer::spawn("nosync", &fs.mount);
    w.wait_for_progress(50);
    let copy = dir.path().join("cut.img");
    let (acked, _) = power_cut(&mut w, &fs, &copy);
    let m2 = dir.path().join("m2");
    let _after = Fs::from_image(&copy, &m2).unwrap();
    let on_disk = std::fs::read_to_string(m2.join("audit/raw.log"))
        .map(|t| t.lines().count())
        .unwrap_or(0);
    assert!(acked >= 50);
    assert!(
        on_disk < acked,
        "the method must be able to see lost data: {on_disk} lines on the cut disk vs {acked} acknowledged"
    );
}
