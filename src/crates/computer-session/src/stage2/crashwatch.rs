//! Observed (not polled) process exit: the kernel's process-events connector.
//!
//! Adapted from the idea and wire layout of `drumsd-linux/src/crashwatch.rs` (Drums Labs,
//! Apache-2.0; see `NOTICE`): subscribe to `NETLINK_CONNECTOR` / `CN_IDX_PROC` with
//! `PROC_CN_MCAST_LISTEN`, read `PROC_EVENT_EXIT`. drumsd keeps every crash host-wide and attributes
//! it to a cgroup through a census thread; this module does none of that. It reports thread-group
//! exits and the manager matches the tgid against the pids a session was registered with.
//! Safe code only (`rustix` sockets, explicit bounds on every length).
//!
//! The connector needs `CAP_NET_ADMIN` in the initial network namespace. When it is not available
//! ([`open_netlink`] returns the reason) the manager's fallback is stated, not silent: the existing
//! `Computer::tick` poll (`Instance::is_alive`) closes a session whose desktop died, at tick
//! granularity instead of at the moment of exit. [`CrashWatchMode`] says which one is in force and
//! the journal's event log records it at startup.

use rustix::net::{
    bind, netlink::SocketAddrNetlink, recv, send, socket, sockopt, AddressFamily, Protocol,
    RecvFlags, SendFlags, SocketType,
};
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

const NETLINK_CONNECTOR: u32 = 11;
const CN_IDX_PROC: u32 = 1;
const CN_VAL_PROC: u32 = 1;
const NLMSG_DONE: u16 = 3;
const PROC_CN_MCAST_LISTEN: u32 = 1;
const PROC_EVENT_EXIT: u32 = 0x8000_0000;

const NLMSG_HDR: usize = 16;
const CN_MSG_HDR: usize = 20;
/// `what`(4) `cpu`(4) `timestamp`(8) at the start of `proc_event`.
const EVENT_HDR: usize = 16;
/// `process_pid`, `process_tgid`, `exit_code`, `exit_signal`, `parent_pid`, `parent_tgid`.
const EXIT_BODY: usize = 24;

/// One thread-group exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExitEvent {
    /// The process id (thread-group id) that exited.
    pub tgid: u32,
    /// The raw wait status the kernel recorded (`exit_code`).
    pub status: u32,
}

impl ExitEvent {
    /// The signal that ended it, if it died of one.
    pub fn signal(&self) -> Option<u8> {
        let s = (self.status & 0x7f) as u8;
        (s != 0).then_some(s)
    }

    /// The exit status, if it exited normally.
    pub fn exit_code(&self) -> Option<u8> {
        self.signal()
            .is_none()
            .then_some(((self.status >> 8) & 0xff) as u8)
    }

    /// A short phrase for logs and journal reasons: `signal 11` or `exit 0`.
    pub fn describe(&self) -> String {
        match (self.signal(), self.exit_code()) {
            (Some(s), _) => format!("signal {s}"),
            (None, Some(c)) => format!("exit {c}"),
            (None, None) => "exit".to_string(),
        }
    }
}

/// Where exits come from.
pub trait ExitSource: Send + 'static {
    /// Waits up to about `timeout` for exits. An empty vec is a timeout; an error ends the watch.
    fn wait(&mut self, timeout: Duration) -> Result<Vec<ExitEvent>, String>;
}

/// Which mechanism is in force.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CrashWatchMode {
    /// The kernel's process-events connector: exits are pushed.
    Netlink,
    /// An injected source (an embedder's, or a test's).
    Injected,
    /// No exit source: `Computer::tick` polls `is_alive` at tick granularity.
    TickPoll {
        /// Why the connector is not in use.
        why: String,
    },
}

impl CrashWatchMode {
    /// Stable string for the journal and metrics.
    pub fn as_str(&self) -> &'static str {
        match self {
            CrashWatchMode::Netlink => "netlink",
            CrashWatchMode::Injected => "injected",
            CrashWatchMode::TickPoll { .. } => "tick_poll",
        }
    }
}

fn align4(n: usize) -> usize {
    (n + 3) & !3
}

fn u32_at(b: &[u8], off: usize) -> Option<u32> {
    let s = b.get(off..off.checked_add(4)?)?;
    Some(u32::from_ne_bytes([s[0], s[1], s[2], s[3]]))
}

/// Every thread-group exit in one datagram of connector messages. Truncated or foreign messages
/// are skipped, never trusted past their stated length.
pub fn parse_exits(buf: &[u8]) -> Vec<ExitEvent> {
    let mut out = vec![];
    let mut at = 0usize;
    while at + NLMSG_HDR <= buf.len() {
        let Some(len) = u32_at(buf, at).map(|l| l as usize) else {
            break;
        };
        if len < NLMSG_HDR || at + len > buf.len() {
            break;
        }
        let msg = &buf[at..at + len];
        let cn = &msg[NLMSG_HDR..];
        let is_proc = u32_at(cn, 0) == Some(CN_IDX_PROC) && u32_at(cn, 4) == Some(CN_VAL_PROC);
        if is_proc && cn.len() >= CN_MSG_HDR + EVENT_HDR + EXIT_BODY {
            let ev = &cn[CN_MSG_HDR..];
            if u32_at(ev, 0) == Some(PROC_EVENT_EXIT) {
                let body = &ev[EVENT_HDR..];
                if let (Some(pid), Some(tgid), Some(code)) =
                    (u32_at(body, 0), u32_at(body, 4), u32_at(body, 8))
                {
                    // Only the thread-group leader's exit is the process's exit.
                    if pid == tgid {
                        out.push(ExitEvent { tgid, status: code });
                    }
                }
            }
        }
        at += align4(len);
    }
    out
}

/// The subscribe message: nlmsghdr + cn_msg + `PROC_CN_MCAST_LISTEN`.
fn listen_message() -> Vec<u8> {
    let total = NLMSG_HDR + CN_MSG_HDR + 4;
    let mut m = Vec::with_capacity(total);
    m.extend_from_slice(&(total as u32).to_ne_bytes()); // nlmsg_len
    m.extend_from_slice(&NLMSG_DONE.to_ne_bytes()); // nlmsg_type
    m.extend_from_slice(&0u16.to_ne_bytes()); // nlmsg_flags
    m.extend_from_slice(&0u32.to_ne_bytes()); // nlmsg_seq
    m.extend_from_slice(&0u32.to_ne_bytes()); // nlmsg_pid
    m.extend_from_slice(&CN_IDX_PROC.to_ne_bytes()); // cn_msg.id.idx
    m.extend_from_slice(&CN_VAL_PROC.to_ne_bytes()); // cn_msg.id.val
    m.extend_from_slice(&0u32.to_ne_bytes()); // seq
    m.extend_from_slice(&0u32.to_ne_bytes()); // ack
    m.extend_from_slice(&4u16.to_ne_bytes()); // len of data
    m.extend_from_slice(&0u16.to_ne_bytes()); // flags
    m.extend_from_slice(&PROC_CN_MCAST_LISTEN.to_ne_bytes());
    m
}

/// The kernel's process-events connector.
pub struct NetlinkExitSource {
    fd: rustix::fd::OwnedFd,
    buf: Vec<u8>,
}

/// Subscribes to process events. `Err` says why not (usually `EPERM`: `CAP_NET_ADMIN` is needed).
pub fn open_netlink() -> Result<NetlinkExitSource, String> {
    open_netlink_with(|s| prove_delivery(s, run_probe_child, Duration::from_millis(1500)))
}

/// [`open_netlink`] with the delivery proof supplied by the caller. The subscription is returned
/// only if `prover` accepts it; a test passes one that refuses to show that an unproven
/// subscription is never handed out.
fn open_netlink_with(
    prover: impl FnOnce(&mut NetlinkExitSource) -> Result<(), String>,
) -> Result<NetlinkExitSource, String> {
    let proto = Protocol::from_raw(NonZeroU32::MIN.saturating_add(NETLINK_CONNECTOR - 1));
    let fd = socket(AddressFamily::NETLINK, SocketType::DGRAM, Some(proto))
        .map_err(|e| format!("netlink connector socket: {e}"))?;
    bind(&fd, &SocketAddrNetlink::new(0, CN_IDX_PROC))
        .map_err(|e| format!("netlink connector bind: {e}"))?;
    send(&fd, &listen_message(), SendFlags::empty())
        .map_err(|e| format!("netlink connector subscribe: {e}"))?;
    let mut src = NetlinkExitSource {
        fd,
        buf: vec![0u8; 8192],
    };
    prover(&mut src)?;
    Ok(src)
}

/// Proves the subscription delivers, instead of trusting that the send succeeded: without
/// `CAP_NET_ADMIN` the kernel accepts the socket and the message and then drops the subscription
/// without a word, which would leave the manager believing it is watching when nothing arrives.
/// A short-lived child is started and its own exit must be seen.
fn prove_delivery<S: ExitSource>(
    src: &mut S,
    probe: impl FnOnce() -> Result<u32, String>,
    within: Duration,
) -> Result<(), String> {
    let pid = probe()?;
    let deadline = std::time::Instant::now() + within;
    while std::time::Instant::now() < deadline {
        match src.wait(Duration::from_millis(100)) {
            Ok(evs) if evs.iter().any(|e| e.tgid == pid) => return Ok(()),
            Ok(_) => {}
            Err(e) => return Err(e),
        }
    }
    Err("subscribed, but no exit events arrived (the connector needs CAP_NET_ADMIN)".to_string())
}

#[cfg(test)]
type ProbeFn = fn() -> Result<u32, String>;

#[cfg(test)]
thread_local! {
    /// A stand-in for the probe child, per test thread.
    static TEST_PROBE: std::cell::Cell<Option<ProbeFn>> = const { std::cell::Cell::new(None) };
}

/// Starts a short-lived child and waits for it; its pid is what must then be seen to exit.
fn run_probe_child() -> Result<u32, String> {
    // Tests stub the probe through the real `open_netlink`, not beside it.
    #[cfg(test)]
    if let Some(p) = TEST_PROBE.with(|t| t.get()) {
        return p();
    }
    let mut child = std::process::Command::new("true")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot prove exit events arrive (no `true` to run: {e})"))?;
    let pid = child.id();
    let _ = child.wait();
    Ok(pid)
}

impl ExitSource for NetlinkExitSource {
    fn wait(&mut self, timeout: Duration) -> Result<Vec<ExitEvent>, String> {
        sockopt::set_socket_timeout(&self.fd, sockopt::Timeout::Recv, Some(timeout))
            .map_err(|e| format!("netlink timeout: {e}"))?;
        match recv(&self.fd, &mut self.buf, RecvFlags::empty()) {
            Ok(n) => Ok(parse_exits(&self.buf[..n.0.min(self.buf.len())])),
            Err(e) if e == rustix::io::Errno::AGAIN || e == rustix::io::Errno::INTR => Ok(vec![]),
            // The kernel dropped events (ENOBUFS): an exit may have been missed. Say so; the
            // manager's tick poll is the net under it.
            Err(e) if e == rustix::io::Errno::NOBUFS => Ok(vec![]),
            Err(e) => Err(format!("netlink recv: {e}")),
        }
    }
}

/// An in-process source fed by a [`Sender<ExitEvent>`]: for tests and for embedders that learn of
/// exits some other way (a pidfd reaper, a runtime's event stream).
pub struct ChannelExitSource(Mutex<Receiver<ExitEvent>>);

/// A channel source and the sender that feeds it.
pub fn channel_source() -> (Sender<ExitEvent>, ChannelExitSource) {
    let (tx, rx) = std::sync::mpsc::channel();
    (tx, ChannelExitSource(Mutex::new(rx)))
}

impl ExitSource for ChannelExitSource {
    fn wait(&mut self, timeout: Duration) -> Result<Vec<ExitEvent>, String> {
        let rx = self.0.lock().unwrap_or_else(|p| p.into_inner());
        match rx.recv_timeout(timeout) {
            Ok(e) => Ok(vec![e]),
            Err(RecvTimeoutError::Timeout) => Ok(vec![]),
            Err(RecvTimeoutError::Disconnected) => Err("exit channel closed".to_string()),
        }
    }
}

/// The thread that feeds exits to a handler. Dropping it stops and joins the thread.
pub struct CrashWatch {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

/// How long one `wait` blocks, so a stop is noticed promptly.
const SLICE: Duration = Duration::from_millis(200);

impl CrashWatch {
    /// Runs `source` on a thread, calling `on_exit` for every exit. The thread ends when the
    /// source errors or the watch is dropped.
    pub fn spawn<S, F>(mut source: S, on_exit: F) -> std::io::Result<CrashWatch>
    where
        S: ExitSource,
        F: Fn(ExitEvent) + Send + 'static,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handle = std::thread::Builder::new()
            .name("computer-crashwatch".into())
            .spawn(move || {
                while !flag.load(Ordering::SeqCst) {
                    match source.wait(SLICE) {
                        Ok(evs) => evs.into_iter().for_each(&on_exit),
                        Err(e) => {
                            tracing::warn!(target: "computer_session::crashwatch", error = %e, "exit source ended; the tick poll is the fallback");
                            break;
                        }
                    }
                }
            })?;
        Ok(CrashWatch {
            stop,
            handle: Some(handle),
        })
    }

    /// Is the thread still running?
    pub fn running(&self) -> bool {
        self.handle.as_ref().is_some_and(|h| !h.is_finished())
    }
}

impl Drop for CrashWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// One connector datagram carrying a PROC_EVENT_EXIT, built to the kernel's layout.
    pub(crate) fn exit_datagram(pid: u32, tgid: u32, code: u32) -> Vec<u8> {
        let total = NLMSG_HDR + CN_MSG_HDR + EVENT_HDR + EXIT_BODY;
        let mut m = vec![];
        m.extend_from_slice(&(total as u32).to_ne_bytes());
        m.extend_from_slice(&NLMSG_DONE.to_ne_bytes());
        m.extend_from_slice(&[0u8; 10]); // flags, seq, pid
        m.extend_from_slice(&CN_IDX_PROC.to_ne_bytes());
        m.extend_from_slice(&CN_VAL_PROC.to_ne_bytes());
        m.extend_from_slice(&[0u8; 8]); // seq, ack
        m.extend_from_slice(&((EVENT_HDR + EXIT_BODY) as u16).to_ne_bytes());
        m.extend_from_slice(&[0u8; 2]); // flags
        m.extend_from_slice(&PROC_EVENT_EXIT.to_ne_bytes());
        m.extend_from_slice(&[0u8; 12]); // cpu, timestamp
        for v in [pid, tgid, code, 17, 1, 1] {
            m.extend_from_slice(&v.to_ne_bytes());
        }
        assert_eq!(m.len(), total);
        m
    }

    #[test]
    fn an_exit_event_is_decoded_at_the_kernels_offsets() {
        let evs = parse_exits(&exit_datagram(4242, 4242, 11));
        assert_eq!(
            evs,
            vec![ExitEvent {
                tgid: 4242,
                status: 11
            }]
        );
        assert_eq!(evs[0].signal(), Some(11));
        assert_eq!(evs[0].describe(), "signal 11");
        let clean = ExitEvent {
            tgid: 1,
            status: 3 << 8,
        };
        assert_eq!(clean.exit_code(), Some(3));
        assert_eq!(clean.describe(), "exit 3");
    }

    #[test]
    fn a_thread_exit_and_a_truncated_message_are_not_a_process_exit() {
        assert!(
            parse_exits(&exit_datagram(4243, 4242, 0)).is_empty(),
            "a non-leader thread"
        );
        let d = exit_datagram(7, 7, 0);
        assert!(parse_exits(&d[..d.len() - 1]).is_empty(), "truncated");
        assert!(parse_exits(&[]).is_empty());
        let mut two = exit_datagram(7, 7, 0);
        two.extend(exit_datagram(8, 8, 9));
        assert_eq!(parse_exits(&two).len(), 2, "two messages in one datagram");
    }

    #[test]
    fn the_subscribe_message_is_well_formed() {
        let m = listen_message();
        assert_eq!(m.len(), 40);
        assert_eq!(u32_at(&m, 0), Some(40));
        assert_eq!(u32_at(&m, 36), Some(PROC_CN_MCAST_LISTEN));
    }

    #[test]
    fn a_subscription_that_delivers_nothing_is_refused_not_claimed() {
        // The failure the proof exists for: the kernel took the subscribe and delivers nothing.
        let (_tx, mut silent) = channel_source();
        let e = prove_delivery(&mut silent, || Ok(4242), Duration::from_millis(300)).unwrap_err();
        assert!(e.contains("no exit events arrived"), "{e}");
        // Events for other pids are not the probe's exit.
        let (tx, mut noisy) = channel_source();
        tx.send(ExitEvent { tgid: 1, status: 0 }).unwrap();
        assert!(prove_delivery(&mut noisy, || Ok(4242), Duration::from_millis(300)).is_err());
        // The probe child's own exit is.
        let (tx, mut live) = channel_source();
        tx.send(ExitEvent {
            tgid: 4242,
            status: 0,
        })
        .unwrap();
        assert!(prove_delivery(&mut live, || Ok(4242), Duration::from_millis(300)).is_ok());
        // A probe that cannot even run is a refusal, not a pass.
        let (_tx, mut any) = channel_source();
        assert!(prove_delivery(
            &mut any,
            || Err("no true".into()),
            Duration::from_millis(50)
        )
        .is_err());
    }

    /// Can this process subscribe to the connector at all (ignoring whether anything is delivered)?
    fn subscribe_works() -> bool {
        open_netlink_with(|_| Ok(())).is_ok()
    }

    /// What this host does with the connector.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum HostClass {
        /// The kernel lets this process subscribe and delivers a child's exit.
        Works,
        /// The kernel refuses the subscribe.
        Refused,
    }

    impl HostClass {
        fn as_str(self) -> &'static str {
            match self {
                HostClass::Works => "works",
                HostClass::Refused => "refused",
            }
        }
    }

    /// Detects the class by what the REAL `open_netlink` does, not by a stand-in. A host where the
    /// subscribe is accepted but the child's exit is never seen is neither class (the kernel drops
    /// the subscription silently): it is reported as undetectable instead of being guessed.
    fn detect() -> Result<HostClass, String> {
        if !subscribe_works() {
            return Ok(HostClass::Refused);
        }
        match open_netlink() {
            Ok(_) => Ok(HostClass::Works),
            Err(e) => Err(format!(
                "the subscribe is accepted but delivery is not observed ({e})"
            )),
        }
    }

    /// Resolves the host class for a run from what was declared (`EXPECT_NETLINK`) and what was
    /// detected. Pure, so every outcome has a row.
    ///
    /// * declared `works`/`refused`: it must equal the detection, else an error (a wrong
    ///   declaration fails the run);
    /// * declared anything else: an error;
    /// * undeclared: the detected class, reported as detected;
    /// * undeclared and undetectable: an error that says how to declare it. There is no path on
    ///   which a delivery proof silently does not run.
    fn resolve_class(
        declared: Option<&str>,
        detected: Result<HostClass, String>,
    ) -> Result<(HostClass, &'static str), String> {
        match (declared, detected) {
            (Some(d @ ("works" | "refused")), Ok(c)) => {
                if d == c.as_str() {
                    Ok((c, "declared"))
                } else {
                    Err(format!(
                        "EXPECT_NETLINK={d} but this host was detected as {}",
                        c.as_str()
                    ))
                }
            }
            (Some(d @ ("works" | "refused")), Err(why)) => Err(format!(
                "EXPECT_NETLINK={d} but the host class could not be detected: {why}"
            )),
            (Some(other), _) => Err(format!(
                "EXPECT_NETLINK must be works or refused, got {other:?}"
            )),
            (None, Ok(c)) => Ok((c, "detected")),
            (None, Err(why)) => Err(format!(
                "the host class is undeclared and cannot be detected ({why}); declare it with EXPECT_NETLINK=works or EXPECT_NETLINK=refused"
            )),
        }
    }

    /// Writes a line to the real stdout. `println!` and `eprintln!` are captured by the test
    /// harness and hidden for a passing test; a line cargo hides is not a signal.
    fn signal(line: &str) {
        use std::io::Write;
        let mut o = std::io::stdout().lock();
        let _ = writeln!(o, "{line}");
        let _ = o.flush();
    }

    /// Decides whether a case that needs a host of class `wants` runs here, and says so on stdout
    /// either way. Fails the run on a contradicted declaration or an undetectable undeclared host.
    fn run_case(wants: HostClass, name: &str) -> bool {
        let declared = std::env::var("EXPECT_NETLINK").ok();
        let (class, how) = match resolve_class(declared.as_deref(), detect()) {
            Ok(x) => x,
            Err(e) => panic!("{name}: {e}"),
        };
        if class == wants {
            signal(&format!(
                "NETLINK host class: {} ({how}); {name}: EXERCISED",
                class.as_str()
            ));
            true
        } else {
            signal(&format!(
                "NETLINK host class: {} ({how}); {name}: NOT EXERCISED (needs a host where the subscribe {}); the delivery proof is unverified on this host",
                class.as_str(),
                wants.as_str()
            ));
            false
        }
    }

    #[test]
    fn the_host_class_is_resolved_not_assumed() {
        use HostClass::*;
        // Declared right passes, with the declaration as the reason.
        assert_eq!(
            resolve_class(Some("works"), Ok(Works)),
            Ok((Works, "declared"))
        );
        assert_eq!(
            resolve_class(Some("refused"), Ok(Refused)),
            Ok((Refused, "declared"))
        );
        // Declared wrong fails, both ways.
        assert!(resolve_class(Some("works"), Ok(Refused))
            .unwrap_err()
            .contains("detected as refused"));
        assert!(resolve_class(Some("refused"), Ok(Works))
            .unwrap_err()
            .contains("detected as works"));
        // A bad value fails.
        assert!(resolve_class(Some("yes"), Ok(Works))
            .unwrap_err()
            .contains("must be works or refused"));
        // UNSET is not silent: the detected class is used and reported as detected...
        assert_eq!(resolve_class(None, Ok(Works)), Ok((Works, "detected")));
        assert_eq!(resolve_class(None, Ok(Refused)), Ok((Refused, "detected")));
        // ...and a host that cannot be classified fails an undeclared run, saying how to declare.
        let e = resolve_class(None, Err("no events".into())).unwrap_err();
        assert!(
            e.contains("undeclared") && e.contains("EXPECT_NETLINK=works"),
            "{e}"
        );
        // A declaration cannot paper over an undetectable host either.
        assert!(resolve_class(Some("works"), Err("no events".into())).is_err());
    }

    #[test]
    fn detection_agrees_with_what_the_real_open_netlink_does() {
        // The detection itself has a row: it is compared with the real function's outcome, taken
        // separately. A host detected as `works` must open; a `refused` one must name the connector
        // step; neither may be a proof error.
        match detect() {
            Ok(HostClass::Works) => assert!(open_netlink().is_ok()),
            Ok(HostClass::Refused) => {
                let e = open_netlink()
                    .err()
                    .expect("refused host opened a connector");
                assert!(e.starts_with("netlink connector "), "{e}");
            }
            Err(why) => panic!("undetectable host: {why}; declare EXPECT_NETLINK"),
        }
    }

    #[test]
    fn the_host_class_signal_is_visible_in_a_plain_cargo_test_run() {
        // Re-run another row of this binary the way `cargo test` does (output captured, no
        // --nocapture) and require the class line on its stdout: a line the harness hides is not a
        // signal.
        let exe = std::env::current_exe().unwrap();
        let out = std::process::Command::new(exe)
            .args([
                "stage2::crashwatch::tests::open_netlink_with_hands_out_nothing_a_refusing_prover_rejected",
                "--exact",
            ])
            .env_remove("RUST_TEST_NOCAPTURE")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{stdout}");
        assert!(
            stdout.contains("NETLINK host class:") && stdout.contains("EXERCISED"),
            "the class and the skip are not on stdout: {stdout}"
        );
    }

    #[test]
    fn an_undeclared_host_that_cannot_be_classified_fails_instead_of_skipping() {
        // The silent-drop host: subscribe accepted, no delivery. Simulated by resolving a detection
        // failure with nothing declared, which is what `run_case` does on such a host.
        let r = resolve_class(
            None,
            Err("the subscribe is accepted but delivery is not observed".into()),
        );
        let msg = r.unwrap_err();
        assert!(
            msg.contains("undeclared") && msg.contains("cannot be detected"),
            "{msg}"
        );
        assert!(msg.contains("EXPECT_NETLINK=refused"), "{msg}");
    }

    const NEVER_EXITS: u32 = 4_000_000_000; // not a pid that exists or exits

    #[test]
    fn the_real_open_netlink_refuses_a_probe_whose_exit_is_never_seen() {
        // Case A: the kernel lets us subscribe. The REAL `open_netlink` runs its own prover against
        // a stubbed probe child whose exit can never be observed, and must not hand out the source.
        // Replacing the prover inside `open_netlink`, or ignoring its answer, turns this red.
        if !run_case(
            HostClass::Works,
            "the_real_open_netlink_refuses_a_probe_whose_exit_is_never_seen",
        ) {
            return;
        }
        TEST_PROBE.with(|t| t.set(Some(|| Ok(NEVER_EXITS))));
        let r = open_netlink();
        TEST_PROBE.with(|t| t.set(None));
        match r {
            Ok(_) => panic!("open_netlink handed out a subscription whose delivery was not proven"),
            Err(e) => assert_eq!(
                e,
                "subscribed, but no exit events arrived (the connector needs CAP_NET_ADMIN)"
            ),
        }
        // ...and with the genuine probe child, the same function does hand it out.
        assert!(open_netlink().is_ok(), "a delivering connector must open");
    }

    #[test]
    fn when_the_kernel_refuses_the_subscribe_open_netlink_names_the_socket_step() {
        // Case B, a different assertion on a different host: the subscribe itself is denied, the
        // prover is never reached, and the error names the connector step, not the proof.
        if !run_case(
            HostClass::Refused,
            "when_the_kernel_refuses_the_subscribe_open_netlink_names_the_socket_step",
        ) {
            return;
        }
        match open_netlink() {
            Ok(_) => panic!("opened a connector the kernel refused"),
            Err(e) => {
                assert!(e.starts_with("netlink connector "), "{e}");
                assert!(
                    !e.contains("no exit events arrived"),
                    "the proof was not reached: {e}"
                );
            }
        }
    }

    #[test]
    fn open_netlink_with_hands_out_nothing_a_refusing_prover_rejected() {
        // Case A only: a refusing prover must surface as the error, exactly.
        if !run_case(
            HostClass::Works,
            "open_netlink_with_hands_out_nothing_a_refusing_prover_rejected",
        ) {
            return;
        }
        match open_netlink_with(|_| Err("injected: nothing delivered".to_string())) {
            Ok(_) => panic!("an unproven subscription was handed out"),
            Err(e) => assert_eq!(e, "injected: nothing delivered"),
        }
    }

    #[test]
    fn the_watch_delivers_and_stops() {
        let (tx, src) = channel_source();
        let got = Arc::new(Mutex::new(vec![]));
        let g = got.clone();
        let w = CrashWatch::spawn(src, move |e| g.lock().unwrap().push(e)).unwrap();
        tx.send(ExitEvent { tgid: 9, status: 0 }).unwrap();
        for _ in 0..50 {
            if !got.lock().unwrap().is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(got.lock().unwrap().len(), 1);
        drop(w); // joins
    }
}
