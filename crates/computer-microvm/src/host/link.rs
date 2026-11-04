//! The host's side of the guest link: connecting through the VMM's vsock proxy, the mutual
//! authentication, and the `FrameSource` / `InputSink` / control clients built on it.
//!
//! The host treats the guest as hostile. Every read has a deadline; every reply is checked against
//! the request that provoked it (a `Pixels` message must carry exactly the rectangle asked for and
//! exactly `w * h * 4` bytes); sizes are bounded by [`crate::proto`] before anything is allocated;
//! nothing the guest says is used as a path, a command or a format string; and a guest-supplied
//! error text is shown escaped.

use super::error::LinkError;
use crate::proto::{
    self, Caps, ErrorCode, ExecRequest, Msg, ProtoError, Role, StatusInfo, KEY_LEN,
    MAX_PIXEL_BYTES, NONCE_LEN, VERSION,
};
use crate::stream::{Duplex, VsockStream};
use computer_display::{Damage, FrameSource, InputSink, Rect, SinkError, SourceError};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How the host reaches a port in the guest.
pub trait Connector: Send + Sync + 'static {
    /// Opens a stream to `port` in the guest.
    fn connect(&self, port: u32, timeout: Duration) -> io::Result<Box<dyn Duplex>>;
    /// For logs.
    fn describe(&self) -> String;
}

/// Firecracker's (and cloud-hypervisor's) host-initiated vsock: connect to the VMM's unix socket
/// and ask it to forward to a guest port with `CONNECT <port>\n`; it answers `OK <n>\n`.
pub struct VsockUds {
    /// The unix socket the VMM created for the vsock device.
    pub path: PathBuf,
}

impl Connector for VsockUds {
    fn connect(&self, port: u32, timeout: Duration) -> io::Result<Box<dyn Duplex>> {
        let mut s = crate::stream::uds_connect(&self.path)?;
        s.set_write_timeout(Some(timeout))?;
        s.set_read_timeout(Some(timeout))?;
        s.write_all(format!("CONNECT {port}\n").as_bytes())?;
        // Read the one-line answer a byte at a time: anything after it belongs to the guest
        // protocol and must not be consumed here.
        let mut line = Vec::with_capacity(16);
        loop {
            let mut b = [0u8; 1];
            match s.read(&mut b)? {
                0 => return Err(io::Error::new(
                    io::ErrorKind::ConnectionRefused,
                    "the VMM closed the vsock connection (nothing listens on that guest port yet)",
                )),
                _ if b[0] == b'\n' => break,
                _ => line.push(b[0]),
            }
            if line.len() > 32 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "vsock proxy answer too long",
                ));
            }
        }
        if !line.starts_with(b"OK ") {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionRefused,
                "vsock proxy refused the connection",
            ));
        }
        Ok(Box::new(s))
    }
    fn describe(&self) -> String {
        format!("vsock-uds:{}", self.path.display())
    }
}

/// Native `AF_VSOCK` to a context id (Kata, QEMU, and any VMM that uses `vhost-vsock`).
pub struct AfVsock {
    /// The guest's context id.
    pub cid: u32,
}

impl Connector for AfVsock {
    fn connect(&self, port: u32, _timeout: Duration) -> io::Result<Box<dyn Duplex>> {
        Ok(Box::new(VsockStream::connect(self.cid, port)?))
    }
    fn describe(&self) -> String {
        format!("af-vsock:{}", self.cid)
    }
}

/// What the host needs to talk to one guest.
#[derive(Clone)]
pub struct GuestLink {
    connector: Arc<dyn Connector>,
    key: [u8; KEY_LEN],
    port: u32,
    required_caps: u32,
    connect_timeout: Duration,
    io_timeout: Duration,
}

impl std::fmt::Debug for GuestLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GuestLink")
            .field("connector", &self.connector.describe())
            .field("port", &self.port)
            .field("key", &"<redacted>")
            .finish()
    }
}

/// An authenticated connection with a fixed role.
pub struct Session {
    stream: Box<dyn Duplex>,
    /// What the guest reported.
    pub caps: Caps,
    /// The screen size the guest reported.
    pub size: (u16, u16),
}

impl Session {
    /// Sends one message.
    pub fn send(&mut self, m: &Msg) -> Result<(), LinkError> {
        proto::write_msg(&mut self.stream, m).map_err(LinkError::from)
    }

    /// Receives one message; a guest `Error` becomes [`LinkError::Guest`].
    pub fn recv(&mut self) -> Result<Msg, LinkError> {
        match proto::read_msg(&mut self.stream)? {
            Msg::Error { code, message } => Err(LinkError::Guest { code, message }),
            m => Ok(m),
        }
    }

    /// Sends a request and returns the reply.
    pub fn request(&mut self, m: &Msg) -> Result<Msg, LinkError> {
        self.send(m)?;
        self.recv()
    }

    /// Ends the connection.
    pub fn close(&mut self) {
        let _ = self.stream.shutdown();
    }

    fn set_io_timeout(&self, t: Duration) {
        let _ = self.stream.set_timeouts(Some(t), Some(t));
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.close();
    }
}

impl GuestLink {
    /// A link through `connector` to the guest agent on `port`, authenticated with `key`.
    pub fn new(
        connector: Arc<dyn Connector>,
        key: [u8; KEY_LEN],
        port: u32,
        required_caps: u32,
        connect_timeout: Duration,
        io_timeout: Duration,
    ) -> Self {
        Self {
            connector,
            key,
            port,
            required_caps,
            connect_timeout,
            io_timeout,
        }
    }

    /// Connects, authenticates both ways, and checks the guest's capabilities.
    pub fn open(&self, role: Role) -> Result<Session, LinkError> {
        let mut stream = self
            .connector
            .connect(self.port, self.connect_timeout)
            .map_err(LinkError::Connect)?;
        stream
            .set_timeouts(Some(self.io_timeout), Some(self.io_timeout))
            .map_err(LinkError::Connect)?;
        let mut nonce_h = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce_h).map_err(|_| LinkError::Untrusted("no randomness"))?;
        proto::write_msg(
            &mut stream,
            &Msg::Hello {
                version: VERSION,
                role,
                nonce: nonce_h,
            },
        )?;
        let (caps, nonce_g, mac, width, height) = match proto::read_msg(&mut stream)? {
            Msg::HelloAck {
                version,
                caps,
                nonce,
                mac,
                width,
                height,
            } if version == VERSION => (caps, nonce, mac, width, height),
            Msg::HelloAck { .. } => return Err(LinkError::Untrusted("protocol version mismatch")),
            Msg::Error { code, message } => return Err(LinkError::Guest { code, message }),
            _ => return Err(LinkError::Untrusted("expected HelloAck")),
        };
        // The guest speaks first in proving the key: nothing is sent to an unauthenticated guest
        // beyond a nonce, and no MAC of ours reaches a guest that cannot produce its own.
        if !proto::macs_equal(&mac, &proto::guest_mac(&self.key, role, &nonce_h, &nonce_g)) {
            return Err(LinkError::Untrusted("guest failed authentication"));
        }
        if !caps.has(self.required_caps) {
            return Err(LinkError::MissingCaps(self.required_caps & !caps.0));
        }
        proto::write_msg(
            &mut stream,
            &Msg::Auth {
                mac: proto::host_mac(&self.key, role, &nonce_h, &nonce_g),
            },
        )?;
        match proto::read_msg(&mut stream)? {
            Msg::AuthOk => {}
            Msg::Error { code, message } => return Err(LinkError::Guest { code, message }),
            _ => return Err(LinkError::Untrusted("expected AuthOk")),
        }
        Ok(Session {
            stream,
            caps,
            size: (width, height),
        })
    }

    /// Retries [`GuestLink::open`] until it succeeds, `deadline` passes, or `alive` reports that the
    /// VMM is gone. Authentication and capability failures are final, not retried: a guest that
    /// answers wrongly will not start answering rightly.
    pub fn wait_ready(
        &self,
        role: Role,
        deadline: Instant,
        alive: &mut dyn FnMut() -> Result<(), super::error::MicroVmError>,
    ) -> Result<Session, super::error::MicroVmError> {
        loop {
            alive()?;
            match self.open(role) {
                Ok(s) => return Ok(s),
                Err(e @ (LinkError::Untrusted(_) | LinkError::MissingCaps(_))) => {
                    return Err(e.into())
                }
                // Final too: a guest that says the role is not allowed in its state (a restore of
                // something that was never parked, a parked guest asked for a normal role) will
                // not change its mind.
                Err(LinkError::Guest {
                    code: code @ (ErrorCode::Auth | ErrorCode::NotAllowed),
                    message,
                }) => return Err(LinkError::Guest { code, message }.into()),
                Err(_) => {}
            }
            if Instant::now() >= deadline {
                return Err(LinkError::NotReady.into());
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    }

    /// The session key this link authenticates with (the template's key is stored with its
    /// snapshot; nothing else reads it).
    pub fn key(&self) -> [u8; KEY_LEN] {
        self.key
    }

    /// Finishes a restore: over `session` (a connection in [`Role::Restore`]), moves the parked
    /// guest from this link's key to `new_key`, checks it proves it holds the new key, and returns
    /// a link that authenticates with the new key. The old key is refused by the guest from here
    /// on; this link must not be used again.
    pub fn complete_rekey(
        &self,
        mut session: Session,
        new_key: [u8; KEY_LEN],
    ) -> Result<GuestLink, LinkError> {
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce).map_err(|_| LinkError::Untrusted("no randomness"))?;
        let msg = proto::seal_rekey(&self.key, &new_key, nonce);
        match session.request(&msg)? {
            Msg::RekeyOk { mac }
                if proto::macs_equal(&mac, &proto::rekey_ok_mac(&new_key, &nonce)) =>
            {
                Ok(GuestLink {
                    key: new_key,
                    ..self.clone()
                })
            }
            Msg::RekeyOk { .. } => Err(LinkError::Untrusted("guest failed the rekey proof")),
            _ => Err(LinkError::Untrusted("unexpected reply to Rekey")),
        }
    }

    /// A frame source on a new connection.
    pub fn frame_source(&self) -> Result<GuestFrames, LinkError> {
        let s = self.open(Role::Frames)?;
        let size = s.size;
        Ok(GuestFrames { session: s, size })
    }

    /// An input sink on a new connection.
    pub fn input_sink(&self) -> Result<GuestInput, LinkError> {
        Ok(GuestInput {
            session: self.open(Role::Input)?,
        })
    }

    /// The control client.
    pub fn control(&self) -> GuestControl {
        GuestControl {
            link: self.clone(),
            session: Mutex::new(None),
        }
    }
}

fn io_failed(e: &LinkError) -> bool {
    matches!(e, LinkError::Proto(ProtoError::Io(_) | ProtoError::Closed))
}

/// `FrameSource` over the link. Big grabs are split into bands that fit one message.
pub struct GuestFrames {
    session: Session,
    size: (u16, u16),
}

fn src_err(e: LinkError) -> SourceError {
    SourceError(e.to_string())
}

impl FrameSource for GuestFrames {
    fn size(&mut self) -> Result<(u16, u16), SourceError> {
        // The guest's screen is fixed for its lifetime (no resize is offered).
        Ok(self.size)
    }

    fn grab(&mut self, rect: Rect) -> Result<Vec<u8>, SourceError> {
        let (w, h) = self.size;
        if rect.is_empty() || rect.intersect(&Rect::full(w, h)) != rect {
            return Err(SourceError("rectangle outside the screen".into()));
        }
        let row_bytes = usize::from(rect.w) * 4;
        let rows_per_band = (MAX_PIXEL_BYTES / row_bytes).clamp(1, usize::from(u16::MAX));
        let mut out = Vec::with_capacity(rect.area() * 4);
        let mut y = 0usize;
        while y < usize::from(rect.h) {
            let rows = rows_per_band.min(usize::from(rect.h) - y);
            let band = Rect {
                x: rect.x,
                y: rect.y + u16::try_from(y).map_err(|_| SourceError("band offset".into()))?,
                w: rect.w,
                h: u16::try_from(rows).map_err(|_| SourceError("band height".into()))?,
            };
            match self.session.request(&Msg::Grab(band)).map_err(src_err)? {
                Msg::Pixels { rect: got, data } if got == band && data.len() == band.area() * 4 => {
                    out.extend_from_slice(&data);
                }
                Msg::Pixels { .. } => {
                    return Err(SourceError("the guest sent the wrong pixels".into()))
                }
                _ => return Err(SourceError("unexpected reply to Grab".into())),
            }
            y += rows;
        }
        Ok(out)
    }

    fn damage(&mut self) -> Result<Damage, SourceError> {
        match self.session.request(&Msg::Damage).map_err(src_err)? {
            Msg::DamageReply(Damage::Rects(rs)) => {
                // Clamp what the guest claims to the screen; a hostile list cannot widen a grab.
                let full = Rect::full(self.size.0, self.size.1);
                Ok(Damage::Rects(
                    rs.into_iter()
                        .map(|r| r.intersect(&full))
                        .filter(|r| !r.is_empty())
                        .collect(),
                ))
            }
            Msg::DamageReply(d) => Ok(d),
            _ => Err(SourceError("unexpected reply to Damage".into())),
        }
    }
}

/// `InputSink` over the link. Events are written without waiting for a reply.
pub struct GuestInput {
    session: Session,
}

impl GuestInput {
    fn push(&mut self, m: &Msg) -> Result<(), SinkError> {
        self.session
            .send(m)
            .map_err(|e| SinkError::Fatal(e.to_string()))
    }
}

impl InputSink for GuestInput {
    fn key(&mut self, down: bool, keysym: u32) -> Result<(), SinkError> {
        self.push(&Msg::Key { down, keysym })
    }
    fn pointer(&mut self, buttons: u8, x: u16, y: u16) -> Result<(), SinkError> {
        self.push(&Msg::Pointer { buttons, x, y })
    }
    fn release_all(&mut self) {
        let _ = self.session.send(&Msg::ReleaseAll);
    }
}

/// The control connection: workloads and shutdown. Reconnects when the guest dropped it.
pub struct GuestControl {
    link: GuestLink,
    session: Mutex<Option<Session>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl GuestControl {
    fn call(&self, m: &Msg, retry: bool) -> Result<Msg, LinkError> {
        let mut g = lock(&self.session);
        if g.is_none() {
            *g = Some(self.link.open(Role::Control)?);
        }
        let Some(s) = g.as_mut() else {
            return Err(LinkError::NotReady);
        };
        match s.request(m) {
            Ok(r) => Ok(r),
            Err(e) if io_failed(&e) => {
                *g = None;
                drop(g);
                if retry {
                    self.call(m, false)
                } else {
                    Err(e)
                }
            }
            Err(e) => Err(e),
        }
    }

    /// Starts a workload; returns its id.
    pub fn exec(&self, x: ExecRequest) -> Result<u32, LinkError> {
        // Not retried: a second attempt could start the program twice.
        match self.call(&Msg::Exec(x), false)? {
            Msg::ExecOk { id } => Ok(id),
            _ => Err(LinkError::Untrusted("unexpected reply to Exec")),
        }
    }

    /// The guest's state.
    pub fn status(&self) -> Result<StatusInfo, LinkError> {
        match self.call(&Msg::Status, true)? {
            Msg::StatusReply(s) => Ok(s),
            _ => Err(LinkError::Untrusted("unexpected reply to Status")),
        }
    }

    /// Asks the guest to get ready for a snapshot (see [`Msg::Park`]). Not retried.
    pub fn park(&self) -> Result<(), LinkError> {
        match self.call(&Msg::Park, false)? {
            Msg::ParkOk => Ok(()),
            _ => Err(LinkError::Untrusted("unexpected reply to Park")),
        }
    }

    /// Asks the guest to stop everything and power off.
    pub fn shutdown(&self) -> Result<(), LinkError> {
        match self.call(&Msg::Shutdown, false)? {
            Msg::ShutdownAck => Ok(()),
            _ => Err(LinkError::Untrusted("unexpected reply to Shutdown")),
        }
    }

    /// Drops the connection.
    pub fn close(&self) {
        if let Some(mut s) = lock(&self.session).take() {
            s.close();
        }
    }

    /// Shortens the deadline of the open connection (used while tearing down).
    pub fn set_io_timeout(&self, t: Duration) {
        if let Some(s) = lock(&self.session).as_ref() {
            s.set_io_timeout(t);
        }
    }
}

/// What the heartbeat has seen.
#[derive(Debug, Default)]
pub struct Health {
    missed: AtomicU32,
    display_down: AtomicBool,
    ever_ok: AtomicBool,
}

impl Health {
    /// Consecutive heartbeats that got no answer.
    pub fn missed(&self) -> u32 {
        self.missed.load(Ordering::SeqCst)
    }
    /// True once any heartbeat was answered.
    pub fn ever_ok(&self) -> bool {
        self.ever_ok.load(Ordering::SeqCst)
    }
    /// The guest reported its display server is gone.
    pub fn display_down(&self) -> bool {
        self.display_down.load(Ordering::SeqCst)
    }
}

/// The heartbeat thread: pings the guest on its own connection so a slow `Exec` or a busy frame
/// channel cannot make a healthy guest look hung, and a hung guest cannot hide behind them.
pub struct Heartbeat {
    health: Arc<Health>,
    stop: Option<mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Heartbeat {
    /// Starts pinging every `period`.
    pub fn start(link: GuestLink, first: Session, period: Duration) -> Heartbeat {
        let health = Arc::new(Health::default());
        health.ever_ok.store(true, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel::<()>();
        let h = health.clone();
        let thread = std::thread::Builder::new()
            .name("microvm-heartbeat".into())
            .spawn(move || {
                let mut session = Some(first);
                let mut seq = 0u64;
                while let Err(mpsc::RecvTimeoutError::Timeout) = rx.recv_timeout(period) {
                    if session.is_none() {
                        session = link.open(Role::Heartbeat).ok();
                    }
                    seq += 1;
                    let ok = match session.as_mut() {
                        Some(s) => match s.request(&Msg::Ping { seq }) {
                            Ok(Msg::Pong {
                                seq: got,
                                display_up,
                            }) if got == seq => {
                                h.display_down.store(!display_up, Ordering::SeqCst);
                                true
                            }
                            _ => false,
                        },
                        None => false,
                    };
                    if ok {
                        h.missed.store(0, Ordering::SeqCst);
                        h.ever_ok.store(true, Ordering::SeqCst);
                    } else {
                        session = None;
                        h.missed.fetch_add(1, Ordering::SeqCst);
                    }
                }
            })
            .ok();
        Heartbeat {
            health,
            stop: Some(tx),
            thread,
        }
    }

    /// The shared health record.
    pub fn health(&self) -> Arc<Health> {
        self.health.clone()
    }

    /// Stops the thread and waits for it.
    pub fn stop(&mut self) {
        if let Some(tx) = self.stop.take() {
            let _ = tx.send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Heartbeat {
    fn drop(&mut self) {
        self.stop();
    }
}
