use crate::adb::cmd::{AdbCmd, Reject, Stdin};
use std::fmt;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

/// Longest accepted device serial.
pub const MAX_SERIAL_LEN: usize = 64;

/// How to reach the adb server (started separately with a pinned adb binary).
#[derive(Clone, Debug)]
pub struct ClientConfig {
    /// The adb server, normally `127.0.0.1:5037`.
    pub server: SocketAddr,
    /// Connect timeout.
    pub connect_timeout: Duration,
    /// Deadline for one whole command, output included.
    pub command_timeout: Duration,
    /// Most output bytes read from one command.
    pub max_output: usize,
}

impl ClientConfig {
    /// Defaults for a local server: 5 s connect, 30 s per command, 64 MiB of output (a 4K
    /// screencap is about 33 MiB).
    pub fn local(server: SocketAddr) -> Self {
        Self {
            server,
            connect_timeout: Duration::from_secs(5),
            command_timeout: Duration::from_secs(30),
            max_output: 64 * 1024 * 1024,
        }
    }
}

/// Why an adb exchange failed.
#[derive(Debug)]
pub enum AdbError {
    /// A socket error.
    Io(String),
    /// The adb server answered `FAIL` with this message.
    Fail(String),
    /// The server spoke out of turn.
    Protocol(String),
    /// A deadline passed.
    Timeout,
    /// The command printed more than the cap.
    TooLarge,
    /// The command is not valid (a range, an argument count).
    Rejected(Reject),
    /// The serial is not `[A-Za-z0-9._:-]{1,64}`.
    BadSerial,
    /// The caller's stdin stream did not have the bytes it promised.
    ShortStdin,
}

impl fmt::Display for AdbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AdbError::Io(m) => write!(f, "adb socket: {m}"),
            AdbError::Fail(m) => write!(f, "adb: {m}"),
            AdbError::Protocol(m) => write!(f, "adb protocol: {m}"),
            AdbError::Timeout => f.write_str("adb: timed out"),
            AdbError::TooLarge => f.write_str("adb: output too large"),
            AdbError::Rejected(r) => write!(f, "{r}"),
            AdbError::BadSerial => f.write_str("adb: bad device serial"),
            AdbError::ShortStdin => f.write_str("adb: the stream ended before its promised size"),
        }
    }
}

impl std::error::Error for AdbError {}

fn io(e: std::io::Error) -> AdbError {
    match e.kind() {
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => AdbError::Timeout,
        _ => AdbError::Io(e.to_string()),
    }
}

/// An abstract-namespace socket on the device that the platform may connect to (via the adb
/// transport, not a forwarded TCP port).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AbstractSocket {
    /// `scrcpy_<scid>` with `tunnel_forward=true`.
    Scrcpy(u32),
}

impl AbstractSocket {
    /// The adb service string.
    pub fn service(self) -> String {
        match self {
            AbstractSocket::Scrcpy(scid) => format!("localabstract:scrcpy_{scid:08x}"),
        }
    }
}

/// A blocking adb smart-socket client.
#[derive(Clone, Debug)]
pub struct AdbClient {
    cfg: ClientConfig,
}

fn valid_serial(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_SERIAL_LEN
        && !s.starts_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
}

fn send_request(s: &mut TcpStream, payload: &str) -> Result<(), AdbError> {
    if payload.len() > 0xffff {
        return Err(AdbError::Protocol("request too long".into()));
    }
    let msg = format!("{:04x}{payload}", payload.len());
    s.write_all(msg.as_bytes()).map_err(io)?;
    let mut status = [0u8; 4];
    s.read_exact(&mut status).map_err(io)?;
    match &status {
        b"OKAY" => Ok(()),
        b"FAIL" => {
            let mut len = [0u8; 4];
            s.read_exact(&mut len).map_err(io)?;
            let n = std::str::from_utf8(&len)
                .ok()
                .and_then(|t| usize::from_str_radix(t, 16).ok())
                .filter(|n| *n <= 4096)
                .ok_or_else(|| AdbError::Protocol("bad FAIL length".into()))?;
            let mut m = vec![0u8; n];
            s.read_exact(&mut m).map_err(io)?;
            Err(AdbError::Fail(String::from_utf8_lossy(&m).into_owned()))
        }
        _ => Err(AdbError::Protocol("unexpected status".into())),
    }
}

impl AdbClient {
    /// A client for `cfg`.
    pub fn new(cfg: ClientConfig) -> Self {
        Self { cfg }
    }

    fn connect(&self) -> Result<TcpStream, AdbError> {
        let s =
            TcpStream::connect_timeout(&self.cfg.server, self.cfg.connect_timeout).map_err(io)?;
        s.set_nodelay(true).map_err(io)?;
        s.set_read_timeout(Some(self.cfg.command_timeout))
            .map_err(io)?;
        s.set_write_timeout(Some(self.cfg.command_timeout))
            .map_err(io)?;
        Ok(s)
    }

    fn transport(&self, serial: &str) -> Result<TcpStream, AdbError> {
        if !valid_serial(serial) {
            return Err(AdbError::BadSerial);
        }
        let mut s = self.connect()?;
        send_request(&mut s, &format!("host:transport:{serial}"))?;
        Ok(s)
    }

    /// The adb server's protocol version (`host:version`).
    pub fn server_version(&self) -> Result<u32, AdbError> {
        let mut s = self.connect()?;
        send_request(&mut s, "host:version")?;
        let mut len = [0u8; 4];
        s.read_exact(&mut len).map_err(io)?;
        let n = std::str::from_utf8(&len)
            .ok()
            .and_then(|t| usize::from_str_radix(t, 16).ok())
            .filter(|n| (1..=8).contains(n))
            .ok_or_else(|| AdbError::Protocol("bad version length".into()))?;
        let mut v = vec![0u8; n];
        s.read_exact(&mut v).map_err(io)?;
        std::str::from_utf8(&v)
            .ok()
            .and_then(|t| u32::from_str_radix(t, 16).ok())
            .ok_or_else(|| AdbError::Protocol("bad version".into()))
    }

    /// Runs a command that takes no stdin and returns what it printed.
    pub fn run(&self, serial: &str, cmd: &AdbCmd) -> Result<Vec<u8>, AdbError> {
        self.run_with(serial, cmd, None)
    }

    /// Runs a command, supplying the stream for [`Stdin::Stream`] commands (an APK, a jar): exactly
    /// the promised number of bytes are read from `data` and written.
    pub fn run_with(
        &self,
        serial: &str,
        cmd: &AdbCmd,
        data: Option<&mut dyn Read>,
    ) -> Result<Vec<u8>, AdbError> {
        cmd.check().map_err(AdbError::Rejected)?;
        let req = cmd.request();
        let deadline = Instant::now() + self.cfg.command_timeout;
        let mut s = self.transport(serial)?;
        send_request(&mut s, &req.service)?;
        match (&req.stdin, data) {
            (Stdin::None, _) => {}
            (Stdin::Fixed(bytes), _) => s.write_all(bytes).map_err(io)?,
            (Stdin::Stream(n), Some(src)) => {
                let mut left = *n;
                let mut buf = vec![0u8; 64 * 1024];
                while left > 0 {
                    let want = usize::try_from(left).unwrap_or(usize::MAX).min(buf.len());
                    let got = src.read(&mut buf[..want]).map_err(io)?;
                    if got == 0 {
                        return Err(AdbError::ShortStdin);
                    }
                    s.write_all(&buf[..got]).map_err(io)?;
                    left -= got as u64;
                }
            }
            (Stdin::Stream(_), None) => return Err(AdbError::ShortStdin),
        }
        read_to_end(&mut s, self.cfg.max_output, deadline)
    }

    /// Starts a long-running command (a scrcpy server) and returns the stream without reading its
    /// output. The command lives as long as the stream is open: dropping it ends the process.
    /// Only commands that take no stdin can be started this way.
    pub fn start(&self, serial: &str, cmd: &AdbCmd) -> Result<TcpStream, AdbError> {
        cmd.check().map_err(AdbError::Rejected)?;
        let req = cmd.request();
        if req.stdin != Stdin::None {
            return Err(AdbError::Rejected(Reject(
                "a started command takes no stdin",
            )));
        }
        let mut s = self.transport(serial)?;
        send_request(&mut s, &req.service)?;
        s.set_read_timeout(None).map_err(io)?;
        Ok(s)
    }

    /// Connects to an abstract socket on the device through the adb transport and hands back the
    /// raw stream (scrcpy's video and control sockets).
    pub fn open_abstract(&self, serial: &str, name: AbstractSocket) -> Result<TcpStream, AdbError> {
        let mut s = self.transport(serial)?;
        send_request(&mut s, &name.service())?;
        Ok(s)
    }
}

fn read_to_end(s: &mut TcpStream, max: usize, deadline: Instant) -> Result<Vec<u8>, AdbError> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let left = deadline
            .checked_duration_since(Instant::now())
            .ok_or(AdbError::Timeout)?;
        s.set_read_timeout(Some(left.max(Duration::from_millis(1))))
            .map_err(io)?;
        match s.read(&mut buf) {
            Ok(0) => return Ok(out),
            Ok(n) => {
                if out.len() + n > max {
                    return Err(AdbError::TooLarge);
                }
                out.extend_from_slice(&buf[..n]);
            }
            Err(e) => return Err(io(e)),
        }
    }
}
