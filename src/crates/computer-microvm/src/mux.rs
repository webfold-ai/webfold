//! Many authenticated protocol connections over one byte stream.
//!
//! The production transport is `AF_VSOCK`: every role of the host-guest protocol opens its own
//! connection (see [`crate::proto`]). Where there is no vsock device but there is a single
//! character stream between host and guest (a virtio-serial port or a serial line, for instance
//! a QEMU guest running under software emulation in the kernel lab, `deploy/lab/desktop/`), the same protocol
//! runs over this multiplexer: [`Mux`] carries any number of independent connections, each
//! appearing at both ends as an ordinary [`UnixStream`], so the agent and the host link are
//! unchanged and nothing in the protocol or its authentication knows the difference.
//!
//! This is a transport, not a security boundary: the protocol's mutual HMAC on every connection
//! is still what authenticates. The multiplexer only has to be bounded and to fail closed: a frame
//! is at most [`MAX_PAYLOAD`] bytes, an unknown frame kind or an oversized length closes the whole
//! link, nothing is allocated from an unchecked length, and a channel the peer opened to a port
//! nobody listens on is refused.
//!
//! Wire format (all integers big-endian): `kind: u8, channel: u32, length: u32, payload`.
//!
//! | kind | name | direction | payload |
//! |---|---|---|---|
//! | 0 | `Hello` | guest to host, repeated until acknowledged | none |
//! | 1 | `HelloAck` | host to guest | none |
//! | 2 | `Open` | initiator to acceptor | the port, `u32` |
//! | 3 | `OpenOk` | acceptor to initiator | none |
//! | 4 | `OpenErr` | acceptor to initiator | none |
//! | 5 | `Data` | both | bytes of the channel |
//! | 6 | `Close` | both | none |
//!
//! There is no flow control per channel: the protocol is request and reply on every connection, so
//! at most one message per channel is in flight, and a reader that stops reading stalls only the
//! link it shares, which is the physical stream's own back-pressure.

use crate::stream::{Duplex, Listener, Peer};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::time::Duration;

/// Longest payload of one frame.
pub const MAX_PAYLOAD: usize = 32 * 1024;
const HEADER: usize = 9;
/// How often a guest repeats `Hello` until the host answers.
const HELLO_EVERY: Duration = Duration::from_millis(250);

const K_HELLO: u8 = 0;
const K_HELLO_ACK: u8 = 1;
const K_OPEN: u8 = 2;
const K_OPEN_OK: u8 = 3;
const K_OPEN_ERR: u8 = 4;
const K_DATA: u8 = 5;
const K_CLOSE: u8 = 6;

/// Which end of the link this is. The guest announces itself; the host waits for the
/// announcement before it opens anything (a host that opened channels at a guest still booting
/// would leave a backlog of stale requests in the stream).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The host: initiates channels (odd ids).
    Host,
    /// The guest: accepts channels and says `Hello` until it is acknowledged (even ids).
    Guest,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

struct Acceptor {
    port: u32,
    tx: mpsc::Sender<UnixStream>,
}

type OpenReply = mpsc::Sender<bool>;

struct Shared {
    side: Side,
    writer: Mutex<Box<dyn Write + Send>>,
    /// channel id -> the mux's end of the channel's socket pair (incoming data is written here).
    chans: Mutex<HashMap<u32, Arc<UnixStream>>>,
    /// Opens waiting for the peer's answer.
    pending: Mutex<HashMap<u32, OpenReply>>,
    acceptor: Mutex<Option<Acceptor>>,
    next_id: AtomicU32,
    peer_seen: AtomicBool,
    closed: AtomicBool,
    /// Shuts the physical stream down (a socket can; a character device cannot and has none).
    closer: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Shared {
    fn send(&self, kind: u8, chan: u32, payload: &[u8]) -> io::Result<()> {
        debug_assert!(payload.len() <= MAX_PAYLOAD);
        let mut frame = Vec::with_capacity(HEADER + payload.len());
        frame.push(kind);
        frame.extend_from_slice(&chan.to_be_bytes());
        frame.extend_from_slice(
            &u32::try_from(payload.len())
                .unwrap_or(u32::MAX)
                .to_be_bytes(),
        );
        frame.extend_from_slice(payload);
        // One write of a whole frame under the lock: frames of different channels never interleave.
        let mut w = lock(&self.writer);
        let r = w.write_all(&frame).and_then(|()| w.flush());
        if r.is_err() {
            drop(w);
            self.close_all();
        }
        r
    }

    /// Ends the link: every channel sees end-of-file, every waiting open fails.
    fn close_all(&self) {
        self.closed.store(true, Ordering::SeqCst);
        for (_, s) in lock(&self.chans).drain() {
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
        lock(&self.pending).clear();
        lock(&self.acceptor).take();
        if let Some(close) = lock(&self.closer).take() {
            close();
        }
    }

    fn forget(&self, chan: u32) {
        if let Some(s) = lock(&self.chans).remove(&chan) {
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
    }

    /// Starts the thread that copies a channel's bytes into `Data` frames until it ends.
    fn pump(self: &Arc<Self>, chan: u32, mut from: UnixStream) {
        let me = self.clone();
        let spawned = std::thread::Builder::new()
            .name(format!("mux-chan-{chan}"))
            .spawn(move || {
                let mut buf = vec![0u8; MAX_PAYLOAD];
                loop {
                    match from.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if me.send(K_DATA, chan, &buf[..n]).is_err() {
                                return;
                            }
                        }
                    }
                }
                // The local user closed (or the channel was torn down): tell the peer, once.
                if lock(&me.chans).contains_key(&chan) {
                    me.forget(chan);
                    let _ = me.send(K_CLOSE, chan, &[]);
                }
            });
        if spawned.is_err() {
            self.forget(chan);
            let _ = self.send(K_CLOSE, chan, &[]);
        }
    }

    fn on_open(self: &Arc<Self>, chan: u32, payload: &[u8]) {
        let Ok(raw) = <[u8; 4]>::try_from(payload) else {
            let _ = self.send(K_OPEN_ERR, chan, &[]);
            return;
        };
        let port = u32::from_be_bytes(raw);
        let acceptor = lock(&self.acceptor);
        let Some(a) = acceptor.as_ref().filter(|a| a.port == port) else {
            drop(acceptor);
            let _ = self.send(K_OPEN_ERR, chan, &[]);
            return;
        };
        let Ok((user, mine)) = UnixStream::pair() else {
            drop(acceptor);
            let _ = self.send(K_OPEN_ERR, chan, &[]);
            return;
        };
        let Ok(reader) = mine.try_clone() else {
            drop(acceptor);
            let _ = self.send(K_OPEN_ERR, chan, &[]);
            return;
        };
        let tx = a.tx.clone();
        drop(acceptor);
        lock(&self.chans).insert(chan, Arc::new(mine));
        if self.send(K_OPEN_OK, chan, &[]).is_err() {
            return;
        }
        self.pump(chan, reader);
        if tx.send(user).is_err() {
            self.forget(chan);
            let _ = self.send(K_CLOSE, chan, &[]);
        }
    }

    fn on_data(&self, chan: u32, payload: &[u8]) {
        let stream = lock(&self.chans).get(&chan).cloned();
        let Some(s) = stream else {
            return; // late data for a channel that is already gone
        };
        if (&*s).write_all(payload).is_err() {
            // The local user stopped reading: end the channel.
            self.forget(chan);
            let _ = self.send(K_CLOSE, chan, &[]);
        }
    }

    /// Handles one frame. `Err` means the link is unusable.
    fn on_frame(self: &Arc<Self>, kind: u8, chan: u32, payload: &[u8]) -> Result<(), &'static str> {
        self.peer_seen.store(true, Ordering::SeqCst);
        match kind {
            K_HELLO => {
                if self.side != Side::Host {
                    return Err("a guest was greeted");
                }
                let _ = self.send(K_HELLO_ACK, 0, &[]);
            }
            K_HELLO_ACK => {
                if self.side != Side::Guest {
                    return Err("a host was greeted");
                }
            }
            K_OPEN => self.on_open(chan, payload),
            K_OPEN_OK | K_OPEN_ERR => {
                if let Some(reply) = lock(&self.pending).remove(&chan) {
                    let _ = reply.send(kind == K_OPEN_OK);
                }
            }
            K_DATA => self.on_data(chan, payload),
            K_CLOSE => self.forget(chan),
            _ => return Err("unknown frame kind"),
        }
        Ok(())
    }
}

fn read_exact_or_eof(r: &mut dyn Read, buf: &mut [u8]) -> io::Result<bool> {
    let mut got = 0;
    while got < buf.len() {
        match r.read(&mut buf[got..]) {
            Ok(0) => return Ok(false),
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}

fn read_loop(shared: &Arc<Shared>, reader: &mut dyn Read) {
    let mut payload = vec![0u8; MAX_PAYLOAD];
    loop {
        let mut head = [0u8; HEADER];
        match read_exact_or_eof(reader, &mut head) {
            Ok(true) => {}
            Ok(false) | Err(_) => break,
        }
        let kind = head[0];
        let chan = u32::from_be_bytes([head[1], head[2], head[3], head[4]]);
        let len = u32::from_be_bytes([head[5], head[6], head[7], head[8]]) as usize;
        if len > MAX_PAYLOAD {
            break;
        }
        match read_exact_or_eof(reader, &mut payload[..len]) {
            Ok(true) => {}
            Ok(false) | Err(_) => break,
        }
        if shared.on_frame(kind, chan, &payload[..len]).is_err() {
            break;
        }
    }
    shared.close_all();
}

/// One end of a multiplexed link.
pub struct Mux {
    shared: Arc<Shared>,
}

impl Mux {
    /// Starts the multiplexer over a character stream: frames are read from `reader`, written to
    /// `writer`. A guest end starts announcing itself at once.
    pub fn start(
        reader: Box<dyn Read + Send>,
        writer: Box<dyn Write + Send>,
        side: Side,
    ) -> io::Result<Mux> {
        Self::start_with_closer(reader, writer, side, None)
    }

    /// As [`Mux::start`], with a function that shuts the physical stream down when the link ends (for
    /// a socket, `UnixStream::shutdown`), so the peer sees the end and the reader thread returns.
    pub fn start_with_closer(
        mut reader: Box<dyn Read + Send>,
        writer: Box<dyn Write + Send>,
        side: Side,
        closer: Option<Box<dyn FnOnce() + Send>>,
    ) -> io::Result<Mux> {
        let shared = Arc::new(Shared {
            side,
            writer: Mutex::new(writer),
            chans: Mutex::new(HashMap::new()),
            pending: Mutex::new(HashMap::new()),
            acceptor: Mutex::new(None),
            next_id: AtomicU32::new(if side == Side::Host { 1 } else { 2 }),
            peer_seen: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            closer: Mutex::new(closer),
        });
        let s = shared.clone();
        std::thread::Builder::new()
            .name("mux-read".into())
            .spawn(move || read_loop(&s, &mut *reader))?;
        if side == Side::Guest {
            let s = shared.clone();
            std::thread::Builder::new()
                .name("mux-hello".into())
                .spawn(move || {
                    // Until the host has said anything: a host that connected late missed the first.
                    while !s.closed.load(Ordering::SeqCst) && !s.peer_seen.load(Ordering::SeqCst) {
                        if s.send(K_HELLO, 0, &[]).is_err() {
                            return;
                        }
                        std::thread::sleep(HELLO_EVERY);
                    }
                })?;
        }
        Ok(Mux { shared })
    }

    /// True once the peer has been heard from (a host: the guest agent announced itself).
    pub fn peer_ready(&self) -> bool {
        self.shared.peer_seen.load(Ordering::SeqCst)
    }

    /// True once the link is down.
    pub fn is_closed(&self) -> bool {
        self.shared.closed.load(Ordering::SeqCst)
    }

    /// Ends the link and every channel on it.
    pub fn shutdown(&self) {
        self.shared.close_all();
    }

    /// Opens a channel to `port` at the peer. Fails with `ConnectionRefused` while the peer has not
    /// announced itself or nothing listens on the port, `TimedOut` when it does not answer.
    pub fn connect(&self, port: u32, timeout: Duration) -> io::Result<UnixStream> {
        let sh = &self.shared;
        if sh.closed.load(Ordering::SeqCst) {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "the link is down",
            ));
        }
        if sh.side == Side::Host && !sh.peer_seen.load(Ordering::SeqCst) {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionRefused,
                "the guest has not announced itself yet",
            ));
        }
        let chan = sh.next_id.fetch_add(2, Ordering::SeqCst);
        let (user, mine) = UnixStream::pair()?;
        let reader = mine.try_clone()?;
        let (tx, rx) = mpsc::channel();
        lock(&sh.pending).insert(chan, tx);
        lock(&sh.chans).insert(chan, Arc::new(mine));
        if let Err(e) = sh.send(K_OPEN, chan, &port.to_be_bytes()) {
            lock(&sh.pending).remove(&chan);
            sh.forget(chan);
            return Err(e);
        }
        match rx.recv_timeout(timeout) {
            Ok(true) => {
                sh.pump(chan, reader);
                Ok(user)
            }
            Ok(false) => {
                sh.forget(chan);
                Err(io::Error::new(
                    io::ErrorKind::ConnectionRefused,
                    "nothing listens on that port in the guest",
                ))
            }
            Err(_) => {
                lock(&sh.pending).remove(&chan);
                sh.forget(chan);
                let _ = sh.send(K_CLOSE, chan, &[]);
                Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "no answer to the open",
                ))
            }
        }
    }

    /// Accepts channels the peer opens to `port`. One listener at a time.
    pub fn listen(&self, port: u32) -> io::Result<MuxListener> {
        let (tx, rx) = mpsc::channel();
        let mut slot = lock(&self.shared.acceptor);
        if slot.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                "already listening",
            ));
        }
        *slot = Some(Acceptor { port, tx });
        Ok(MuxListener {
            rx: Mutex::new(rx),
            port,
        })
    }
}

impl Drop for Mux {
    fn drop(&mut self) {
        self.shared.close_all();
    }
}

/// The guest agent's listener over a multiplexed link.
///
/// Every connection it yields is reported as coming from the host's context id: the character
/// stream is a point-to-point link to the host and nothing else can write to it, which is the
/// property the vsock context-id check establishes on the real transport.
pub struct MuxListener {
    rx: Mutex<mpsc::Receiver<UnixStream>>,
    port: u32,
}

impl Listener for MuxListener {
    fn try_accept(&self) -> io::Result<Option<(Box<dyn Duplex>, Peer)>> {
        match lock(&self.rx).try_recv() {
            Ok(s) => Ok(Some((
                Box::new(s),
                Peer {
                    vsock_cid: Some(crate::vsock::CID_HOST),
                },
            ))),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "the link to the host is down",
            )),
        }
    }
    fn describe(&self) -> String {
        format!("mux:{}", self.port)
    }
}

/// The agent's listener over a character device (a virtio-serial port such as `/dev/vport0p1`, or a
/// serial line), keeping the link alive for as long as the listener lives.
pub struct CharListener {
    _mux: Mux,
    inner: MuxListener,
}

impl Listener for CharListener {
    fn try_accept(&self) -> io::Result<Option<(Box<dyn Duplex>, Peer)>> {
        self.inner.try_accept()
    }
    fn describe(&self) -> String {
        format!("char+{}", self.inner.describe())
    }
}

/// Opens the character device `path` as the guest end of a multiplexed link and listens on `port`.
/// A terminal (a serial line) is put into raw mode first; a virtio port is not a terminal and is
/// used as it is. The device node may appear a moment after boot, so it is retried for `wait`.
pub fn open_char_listener(
    path: &std::path::Path,
    port: u32,
    wait: Duration,
) -> io::Result<CharListener> {
    use std::os::unix::fs::OpenOptionsExt;
    let deadline = std::time::Instant::now() + wait;
    let file = loop {
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOCTTY)
            .open(path)
        {
            Ok(f) => break f,
            Err(e) if std::time::Instant::now() < deadline => {
                let _ = e;
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(e),
        }
    };
    if rustix::termios::isatty(&file) {
        use rustix::termios::{tcgetattr, tcsetattr, OptionalActions, SpecialCodeIndex};
        let mut t = tcgetattr(&file).map_err(io::Error::from)?;
        t.make_raw();
        t.special_codes[SpecialCodeIndex::VMIN] = 1;
        t.special_codes[SpecialCodeIndex::VTIME] = 0;
        tcsetattr(&file, OptionalActions::Now, &t).map_err(io::Error::from)?;
    }
    let writer = file.try_clone()?;
    let mux = Mux::start(Box::new(file), Box::new(writer), Side::Guest)?;
    let inner = mux.listen(port)?;
    Ok(CharListener { _mux: mux, inner })
}

/// The device node of the virtio-serial port named `name` (the name the VMM gave it, such as
/// `computer.agent`), found through sysfs: the node's number depends on how many virtio devices
/// came first, and there is no udev in the guest to make a stable `/dev/virtio-ports/<name>` link.
pub fn find_virtio_port(name: &str) -> Option<std::path::PathBuf> {
    let dir = std::fs::read_dir("/sys/class/virtio-ports").ok()?;
    for e in dir.flatten() {
        let Ok(n) = std::fs::read_to_string(e.path().join("name")) else {
            continue;
        };
        if n.trim() == name {
            return Some(std::path::Path::new("/dev").join(e.file_name()));
        }
    }
    None
}

/// As [`open_char_listener`], for the virtio-serial port called `name`; waits up to `wait` for the
/// port to appear.
pub fn open_virtio_listener(name: &str, port: u32, wait: Duration) -> io::Result<CharListener> {
    let deadline = std::time::Instant::now() + wait;
    loop {
        if let Some(dev) = find_virtio_port(name) {
            return open_char_listener(&dev, port, Duration::from_secs(2));
        }
        if std::time::Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no virtio-serial port named {name:?}"),
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The host's way to reach the guest agent over a multiplexed link (a
/// [`Connector`](crate::host::link::Connector)).
#[cfg(feature = "host")]
pub struct MuxConnector {
    /// The link.
    pub mux: Arc<Mux>,
}

#[cfg(feature = "host")]
impl crate::host::link::Connector for MuxConnector {
    fn connect(&self, port: u32, timeout: Duration) -> io::Result<Box<dyn Duplex>> {
        Ok(Box::new(self.mux.connect(port, timeout)?))
    }
    fn describe(&self) -> String {
        "mux".to_string()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// Two ends joined back to back by a pair of unix streams.
    fn over(s: UnixStream, side: Side) -> Mux {
        let closer = s.try_clone().unwrap();
        Mux::start_with_closer(
            Box::new(s.try_clone().unwrap()),
            Box::new(s),
            side,
            Some(Box::new(move || {
                let _ = closer.shutdown(std::net::Shutdown::Both);
            })),
        )
        .unwrap()
    }

    fn pair() -> (Mux, Mux) {
        let (a, b) = UnixStream::pair().unwrap();
        (over(a, Side::Host), over(b, Side::Guest))
    }

    fn until(what: &str, mut f: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !f() {
            assert!(Instant::now() < end, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn accept(l: &MuxListener) -> Box<dyn Duplex> {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some((s, peer)) = l.try_accept().unwrap() {
                assert_eq!(peer.vsock_cid, Some(2), "reported as coming from the host");
                return s;
            }
            assert!(Instant::now() < end, "nothing was accepted");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn connected() -> (Mux, Mux, MuxListener) {
        let (host, guest) = pair();
        let l = guest.listen(10240).unwrap();
        until("the guest to announce itself", || host.peer_ready());
        (host, guest, l)
    }

    #[test]
    fn connections_carry_bytes_both_ways() {
        let (host, _guest, l) = connected();
        let mut c = host.connect(10240, Duration::from_secs(5)).unwrap();
        let mut s = accept(&l);
        c.write_all(b"ping").unwrap();
        let mut got = [0u8; 4];
        s.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"ping");
        s.write_all(b"pong!").unwrap();
        let mut got = [0u8; 5];
        c.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"pong!");
    }

    #[test]
    fn a_host_cannot_open_before_the_guest_announces_and_a_closed_port_is_refused() {
        let (a, b) = UnixStream::pair().unwrap();
        // Nothing on the other end: no announcement.
        let host = over(a, Side::Host);
        let e = host.connect(1, Duration::from_millis(50)).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::ConnectionRefused);
        let guest = over(b, Side::Guest);
        until("the announcement", || host.peer_ready());
        // The guest listens on nothing yet, then on another port.
        let e = host.connect(10240, Duration::from_secs(5)).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::ConnectionRefused);
        let _l = guest.listen(7).unwrap();
        let e = host.connect(10240, Duration::from_secs(5)).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::ConnectionRefused);
        assert!(guest.listen(8).is_err(), "one listener at a time");
    }

    #[test]
    fn many_channels_move_megabytes_at_once_without_mixing_bytes() {
        let (host, _guest, l) = connected();
        let host = Arc::new(host);
        let mut workers = Vec::new();
        for n in 0u8..4 {
            let h = host.clone();
            let mut c = h.connect(10240, Duration::from_secs(5)).unwrap();
            let mut s = accept(&l);
            // Each channel: the host sends 1.5 MiB of its own pattern, the guest echoes it back.
            let data: Vec<u8> = (0..1_500_000usize)
                .map(|i| (i as u8).wrapping_add(n))
                .collect();
            let want = data.clone();
            let w = std::thread::spawn(move || {
                let mut got = vec![0u8; 1_500_000];
                s.read_exact(&mut got).unwrap();
                s.write_all(&got).unwrap();
            });
            let r = std::thread::spawn(move || {
                let mut c2 = c.try_clone_box().unwrap();
                let t = std::thread::spawn(move || {
                    c2.write_all(&data).unwrap();
                });
                let mut back = vec![0u8; 1_500_000];
                c.read_exact(&mut back).unwrap();
                t.join().unwrap();
                assert!(back == want, "channel {n} came back different");
            });
            workers.push(w);
            workers.push(r);
        }
        for w in workers {
            w.join().unwrap();
        }
    }

    #[test]
    fn closing_one_end_of_a_channel_ends_the_other_and_leaves_the_link_up() {
        let (host, _guest, l) = connected();
        let mut c = host.connect(10240, Duration::from_secs(5)).unwrap();
        let mut s = accept(&l);
        Duplex::shutdown(&c).unwrap();
        let mut b = [0u8; 1];
        assert_eq!(s.read(&mut b).unwrap(), 0, "end of file at the guest");
        // The other direction, on a second channel.
        let mut c2 = host.connect(10240, Duration::from_secs(5)).unwrap();
        let s2 = accept(&l);
        s2.shutdown().unwrap();
        assert_eq!(c2.read(&mut b).unwrap(), 0, "end of file at the host");
        // The link still works.
        let mut c3 = host.connect(10240, Duration::from_secs(5)).unwrap();
        let mut s3 = accept(&l);
        c3.write_all(b"x").unwrap();
        s3.read_exact(&mut b).unwrap();
        assert!(!host.is_closed());
        let _ = c.write_all(b"late"); // writing to a closed channel is an error or a no-op, never a hang
    }

    #[test]
    fn losing_the_link_ends_every_channel_and_later_opens_fail() {
        let (host, guest, l) = connected();
        let mut c = host.connect(10240, Duration::from_secs(5)).unwrap();
        let _s = accept(&l);
        drop(guest);
        drop(l);
        let mut b = [0u8; 1];
        assert_eq!(c.read(&mut b).unwrap_or(0), 0);
        until("the host to notice", || host.is_closed());
        assert!(host.connect(10240, Duration::from_millis(100)).is_err());
    }

    #[test]
    fn a_hostile_peer_that_sends_an_oversized_or_unknown_frame_closes_the_link() {
        for frame in [
            // Open-ended length: far above the maximum, nothing is allocated from it.
            [&[K_DATA][..], &1u32.to_be_bytes(), &u32::MAX.to_be_bytes()].concat(),
            // Just above the maximum.
            [
                &[K_DATA][..],
                &1u32.to_be_bytes(),
                &((MAX_PAYLOAD as u32) + 1).to_be_bytes(),
            ]
            .concat(),
            // An unknown kind.
            [&[99u8][..], &1u32.to_be_bytes(), &0u32.to_be_bytes()].concat(),
        ] {
            let (a, mut b) = UnixStream::pair().unwrap();
            let host =
                Mux::start(Box::new(a.try_clone().unwrap()), Box::new(a), Side::Host).unwrap();
            b.write_all(&frame).unwrap();
            until("the link to close", || host.is_closed());
        }
    }

    #[test]
    fn a_guest_is_not_greeted_and_a_host_does_not_say_hello() {
        // A host that receives `HelloAck`, or a guest that receives `Hello`, is talking to a peer
        // that is not what it claims: the link closes.
        let (a, mut b) = UnixStream::pair().unwrap();
        let host = over(a, Side::Host);
        b.write_all(&[&[K_HELLO_ACK][..], &0u32.to_be_bytes(), &0u32.to_be_bytes()].concat())
            .unwrap();
        until("the host to refuse", || host.is_closed());
    }

    #[test]
    fn data_for_an_unknown_channel_and_a_malformed_open_are_ignored_or_refused_not_fatal() {
        let (a, mut b) = UnixStream::pair().unwrap();
        let guest = over(a, Side::Guest);
        let _l = guest.listen(5).unwrap();
        // Data for a channel nobody opened.
        b.write_all(
            &[
                &[K_DATA][..],
                &9u32.to_be_bytes(),
                &3u32.to_be_bytes(),
                b"abc",
            ]
            .concat(),
        )
        .unwrap();
        // An open with a payload of the wrong size is refused with OpenErr.
        b.write_all(
            &[
                &[K_OPEN][..],
                &9u32.to_be_bytes(),
                &1u32.to_be_bytes(),
                &[1],
            ]
            .concat(),
        )
        .unwrap();
        // Skip the guest's Hello frames, find the OpenErr for channel 9.
        b.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        loop {
            let mut head = [0u8; HEADER];
            b.read_exact(&mut head).unwrap();
            let len = u32::from_be_bytes([head[5], head[6], head[7], head[8]]) as usize;
            let mut p = vec![0u8; len];
            b.read_exact(&mut p).unwrap();
            if head[0] == K_OPEN_ERR {
                assert_eq!(u32::from_be_bytes([head[1], head[2], head[3], head[4]]), 9);
                break;
            }
        }
        assert!(!guest.is_closed());
    }
}
