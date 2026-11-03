//! The host-guest protocol: typed messages in length-prefixed frames, plus the mutual
//! authentication that opens every connection.
//!
//! ```text
//! frame := length:u32be  type:u8  body        length counts type + body, 1 ..= MAX_FRAME
//! ```
//!
//! One connection has one [`Role`], fixed by its `Hello`; the guest accepts only the messages that
//! belong to that role and ends the connection on anything else. Every decoder is bounded: no length
//! field is trusted before it is checked, nothing is allocated from an unchecked length, and a
//! message must consume its frame exactly.
//!
//! Authentication is a three-message exchange that proves both ends hold the per-Computer session
//! key (delivered to the guest on a private block device, never on the kernel command line):
//!
//! ```text
//! host  → guest   Hello    { version, role, nonce_h }
//! guest → host    HelloAck { version, caps, nonce_g, mac_g = HMAC(key, "guest" ‖ role ‖ nonce_h ‖ nonce_g), size }
//! host  → guest   Auth     { mac_h = HMAC(key, "host" ‖ role ‖ nonce_g ‖ nonce_h) }
//! guest → host    AuthOk
//! ```
//!
//! The nonces are fresh per connection, so neither MAC can be replayed on another connection or
//! reflected (the two MACs carry different labels and swap the nonce order). The key itself never
//! crosses the wire.

use computer_display::{Damage, Rect};
use sha2::{Digest, Sha256};
use std::fmt;
use std::io::{self, Read, Write};
use subtle::ConstantTimeEq;

/// Protocol version this build speaks.
pub const VERSION: u16 = 1;
/// Largest pixel payload in one `Pixels` message, in bytes.
pub const MAX_PIXEL_BYTES: usize = 1 << 20;
/// Largest frame (type byte plus body) either side accepts.
pub const MAX_FRAME: usize = MAX_PIXEL_BYTES + 64;
/// Longest string in any message.
pub const MAX_STR: usize = 4096;
/// Most arguments in an `Exec`.
pub const MAX_ARGS: usize = 64;
/// Most environment entries in an `Exec`.
pub const MAX_ENV: usize = 32;
/// Most workloads a `StatusReply` lists.
pub const MAX_STATUS_ENTRIES: usize = 64;
/// Most rectangles in a `DamageReply`.
pub const MAX_DAMAGE_RECTS: usize = 256;
/// Nonce length.
pub const NONCE_LEN: usize = 16;
/// MAC length.
pub const MAC_LEN: usize = 32;
/// Session key length.
pub const KEY_LEN: usize = 32;

/// What a connection is for. Fixed by the `Hello`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    /// `Exec`, `Status`, `Shutdown`.
    Control,
    /// `Size`, `Grab`, `Damage`.
    Frames,
    /// `Key`, `Pointer`, `ReleaseAll`.
    Input,
    /// `Ping` only. A separate connection so a slow `Exec` cannot make a healthy guest look hung.
    Heartbeat,
    /// `Rekey` only: the one-shot exchange that gives a guest restored from a snapshot its own
    /// session key. The only role a parked guest answers.
    Restore,
}

impl Role {
    fn to_u8(self) -> u8 {
        match self {
            Role::Control => 1,
            Role::Frames => 2,
            Role::Input => 3,
            Role::Heartbeat => 4,
            Role::Restore => 5,
        }
    }

    fn from_u8(b: u8) -> Option<Role> {
        Some(match b {
            1 => Role::Control,
            2 => Role::Frames,
            3 => Role::Input,
            4 => Role::Heartbeat,
            5 => Role::Restore,
            _ => return None,
        })
    }

    /// The label byte used in the MACs.
    pub fn label(self) -> u8 {
        self.to_u8()
    }
}

/// What the guest can do and what it verified about itself at boot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Caps(pub u32);

impl Caps {
    /// A display is up and framebuffer access works.
    pub const DISPLAY: u32 = 1;
    /// Input injection works.
    pub const INPUT: u32 = 1 << 1;
    /// Workloads can be started.
    pub const EXEC: u32 = 1 << 2;
    /// The guest can power itself off on request.
    pub const SHUTDOWN: u32 = 1 << 3;
    /// The guest checked its own network devices at boot and found none besides loopback. This is
    /// the guest's word, collected before any workload runs; the enforcement is that the VMM was
    /// never given a network device.
    pub const NO_NETWORK: u32 = 1 << 4;
    /// The workload runs as a non-root user with `no_new_privs`.
    pub const WORKLOAD_UNPRIVILEGED: u32 = 1 << 5;
    /// Every capability a complete guest reports.
    pub const ALL_BASE: u32 =
        Self::DISPLAY | Self::INPUT | Self::EXEC | Self::SHUTDOWN | Self::WORKLOAD_UNPRIVILEGED;

    /// True when every bit of `want` is set.
    pub fn has(self, want: u32) -> bool {
        self.0 & want == want
    }
}

/// Failure codes carried by `Error`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorCode {
    /// The message is not allowed for this connection's role or state.
    NotAllowed,
    /// The request was invalid.
    Invalid,
    /// The guest could not do it.
    Failed,
    /// A limit was reached.
    Limit,
    /// Authentication failed.
    Auth,
    /// Something not covered above.
    Other(u16),
}

impl ErrorCode {
    fn to_u16(self) -> u16 {
        match self {
            ErrorCode::NotAllowed => 1,
            ErrorCode::Invalid => 2,
            ErrorCode::Failed => 3,
            ErrorCode::Limit => 4,
            ErrorCode::Auth => 5,
            ErrorCode::Other(n) => n.max(100),
        }
    }

    fn from_u16(n: u16) -> ErrorCode {
        match n {
            1 => ErrorCode::NotAllowed,
            2 => ErrorCode::Invalid,
            3 => ErrorCode::Failed,
            4 => ErrorCode::Limit,
            5 => ErrorCode::Auth,
            n => ErrorCode::Other(n),
        }
    }
}

/// Resource limits for a workload, applied in the guest with `setrlimit`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WireLimits {
    /// `RLIMIT_CPU` seconds.
    pub cpu_seconds: u64,
    /// `RLIMIT_AS` bytes.
    pub address_space_bytes: u64,
    /// `RLIMIT_NOFILE`.
    pub open_files: u64,
    /// `RLIMIT_NPROC`: per user id, and the workload has its own uid in the guest, so this is a
    /// real per-Computer bound here.
    pub processes: u64,
    /// `RLIMIT_FSIZE` bytes.
    pub file_size_bytes: u64,
}

/// A request to start a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExecRequest {
    /// Absolute path inside the guest.
    pub program: String,
    /// Arguments.
    pub args: Vec<String>,
    /// Extra environment entries.
    pub env: Vec<(String, String)>,
    /// Limits.
    pub limits: WireLimits,
}

/// One workload as the guest sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WireWorkload {
    /// Id handed out by `ExecOk`.
    pub id: u32,
    /// Still running.
    pub running: bool,
    /// Exit code or `128 + signal`, once finished.
    pub exit_code: Option<i32>,
}

/// The guest's answer to `Status`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusInfo {
    /// The display server is running.
    pub display_up: bool,
    /// Milliseconds since the agent started.
    pub uptime_ms: u64,
    /// Every workload started so far.
    pub workloads: Vec<WireWorkload>,
}

/// Every message of the protocol, both directions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Msg {
    /// Host opens a connection.
    Hello {
        /// Protocol version.
        version: u16,
        /// What the connection is for.
        role: Role,
        /// Host nonce.
        nonce: [u8; NONCE_LEN],
    },
    /// Guest answers and proves it holds the key.
    HelloAck {
        /// Protocol version.
        version: u16,
        /// Capabilities.
        caps: Caps,
        /// Guest nonce.
        nonce: [u8; NONCE_LEN],
        /// Guest MAC.
        mac: [u8; MAC_LEN],
        /// Screen width.
        width: u16,
        /// Screen height.
        height: u16,
    },
    /// Host proves it holds the key.
    Auth {
        /// Host MAC.
        mac: [u8; MAC_LEN],
    },
    /// Authentication succeeded; requests may follow.
    AuthOk,
    /// A request was refused or failed.
    Error {
        /// Why.
        code: ErrorCode,
        /// Short human-readable text (bounded; never contains input).
        message: String,
    },
    /// Liveness probe.
    Ping {
        /// Echoed back.
        seq: u64,
    },
    /// Answer to `Ping`.
    Pong {
        /// The probe's number.
        seq: u64,
        /// The display server is running.
        display_up: bool,
    },
    /// Start a workload.
    Exec(ExecRequest),
    /// The workload started.
    ExecOk {
        /// Its id.
        id: u32,
    },
    /// Ask for the guest's state.
    Status,
    /// The guest's state.
    StatusReply(StatusInfo),
    /// Stop workloads and the display, then power off.
    Shutdown,
    /// Shutdown has begun; the connection will close.
    ShutdownAck,
    /// Ask for the screen size.
    Size,
    /// The screen size.
    SizeReply {
        /// Width.
        width: u16,
        /// Height.
        height: u16,
    },
    /// Grab a rectangle (at most `MAX_PIXEL_BYTES` of pixels).
    Grab(Rect),
    /// Pixels for a `Grab`: B, G, R, unused per pixel, rows top to bottom.
    Pixels {
        /// The rectangle.
        rect: Rect,
        /// `rect.w * rect.h * 4` bytes.
        data: Vec<u8>,
    },
    /// Ask what changed since the last `Damage`.
    Damage,
    /// What changed.
    DamageReply(Damage),
    /// A key went down or up.
    Key {
        /// Down or up.
        down: bool,
        /// X11 keysym.
        keysym: u32,
    },
    /// The pointer moved or a button changed.
    Pointer {
        /// Button mask.
        buttons: u8,
        /// X.
        x: u16,
        /// Y.
        y: u16,
    },
    /// Release every key and button held.
    ReleaseAll,
    /// Control: get ready to be snapshotted. Refused once any workload has ever been started. The
    /// guest closes every other connection, forgets nothing it needs, and from now on answers only
    /// the `Restore` role until it is re-keyed.
    Park,
    /// The guest is parked.
    ParkOk,
    /// Restore: give a parked guest its own session key. `sealed` is the new key masked with a
    /// pad derived from the old key and `nonce`; `mac` authenticates `nonce` and `sealed` under the
    /// old key. Accepted once.
    Rekey {
        /// Fresh per restore, chosen by the host.
        nonce: [u8; NONCE_LEN],
        /// New key XOR pad.
        sealed: [u8; KEY_LEN],
        /// MAC under the old key.
        mac: [u8; MAC_LEN],
    },
    /// The guest now holds the new key and has dropped the old one; `mac` proves it holds the new
    /// key (and so did not merely echo the request).
    RekeyOk {
        /// MAC under the new key.
        mac: [u8; MAC_LEN],
    },
}

/// A protocol failure.
#[derive(Debug)]
pub enum ProtoError {
    /// The transport failed (including a timeout, which surfaces as `WouldBlock` or `TimedOut`).
    Io(io::Error),
    /// The peer closed the connection cleanly between frames.
    Closed,
    /// A frame or field exceeds its bound.
    TooLarge(&'static str),
    /// The bytes do not form a message.
    Malformed(&'static str),
    /// A message type this version does not know.
    UnknownType(u8),
}

impl fmt::Display for ProtoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProtoError::Io(e) => write!(f, "transport: {e}"),
            ProtoError::Closed => f.write_str("peer closed the connection"),
            ProtoError::TooLarge(w) => write!(f, "{w} exceeds its bound"),
            ProtoError::Malformed(w) => write!(f, "malformed message: {w}"),
            ProtoError::UnknownType(t) => write!(f, "unknown message type {t}"),
        }
    }
}

impl std::error::Error for ProtoError {}

impl From<io::Error> for ProtoError {
    fn from(e: io::Error) -> Self {
        ProtoError::Io(e)
    }
}

impl ProtoError {
    /// True when the failure was a read or write deadline.
    pub fn is_timeout(&self) -> bool {
        matches!(self, ProtoError::Io(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut))
    }
}

// Message type bytes.
const T_HELLO: u8 = 1;
const T_HELLO_ACK: u8 = 2;
const T_AUTH: u8 = 3;
const T_AUTH_OK: u8 = 4;
const T_ERROR: u8 = 5;
const T_PING: u8 = 10;
const T_PONG: u8 = 11;
const T_EXEC: u8 = 12;
const T_EXEC_OK: u8 = 13;
const T_STATUS: u8 = 14;
const T_STATUS_REPLY: u8 = 15;
const T_SHUTDOWN: u8 = 16;
const T_SHUTDOWN_ACK: u8 = 17;
const T_SIZE: u8 = 20;
const T_SIZE_REPLY: u8 = 21;
const T_GRAB: u8 = 22;
const T_PIXELS: u8 = 23;
const T_DAMAGE: u8 = 24;
const T_DAMAGE_REPLY: u8 = 25;
const T_KEY: u8 = 30;
const T_POINTER: u8 = 31;
const T_RELEASE_ALL: u8 = 32;
const T_PARK: u8 = 40;
const T_PARK_OK: u8 = 41;
const T_REKEY: u8 = 42;
const T_REKEY_OK: u8 = 43;

struct Enc(Vec<u8>);

impl Enc {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn i32(&mut self, v: i32) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn raw(&mut self, v: &[u8]) {
        self.0.extend_from_slice(v);
    }
    fn str(&mut self, s: &str) -> Result<(), ProtoError> {
        if s.len() > MAX_STR {
            return Err(ProtoError::TooLarge("string"));
        }
        // MAX_STR fits in u16.
        self.u16(u16::try_from(s.len()).map_err(|_| ProtoError::TooLarge("string"))?);
        self.raw(s.as_bytes());
        Ok(())
    }
    fn rect(&mut self, r: &Rect) {
        self.u16(r.x);
        self.u16(r.y);
        self.u16(r.w);
        self.u16(r.h);
    }
}

struct Dec<'a>(&'a [u8]);

impl<'a> Dec<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], ProtoError> {
        if self.0.len() < n {
            return Err(ProtoError::Malformed("truncated"));
        }
        let (head, tail) = self.0.split_at(n);
        self.0 = tail;
        Ok(head)
    }
    fn u8(&mut self) -> Result<u8, ProtoError> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, ProtoError> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32, ProtoError> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Result<u64, ProtoError> {
        let b = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(u64::from_be_bytes(a))
    }
    fn i32(&mut self) -> Result<i32, ProtoError> {
        let b = self.take(4)?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn bool(&mut self) -> Result<bool, ProtoError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(ProtoError::Malformed("boolean")),
        }
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], ProtoError> {
        let b = self.take(N)?;
        let mut a = [0u8; N];
        a.copy_from_slice(b);
        Ok(a)
    }
    fn str(&mut self) -> Result<String, ProtoError> {
        let n = usize::from(self.u16()?);
        if n > MAX_STR {
            return Err(ProtoError::TooLarge("string"));
        }
        String::from_utf8(self.take(n)?.to_vec()).map_err(|_| ProtoError::Malformed("utf-8"))
    }
    fn rect(&mut self) -> Result<Rect, ProtoError> {
        Ok(Rect {
            x: self.u16()?,
            y: self.u16()?,
            w: self.u16()?,
            h: self.u16()?,
        })
    }
    fn done(&self) -> Result<(), ProtoError> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(ProtoError::Malformed("trailing bytes"))
        }
    }
}

impl Msg {
    /// Encodes the message as `type ‖ body` (no length prefix).
    pub fn encode(&self) -> Result<Vec<u8>, ProtoError> {
        let mut e = Enc(Vec::with_capacity(64));
        match self {
            Msg::Hello {
                version,
                role,
                nonce,
            } => {
                e.u8(T_HELLO);
                e.u16(*version);
                e.u8(role.to_u8());
                e.raw(nonce);
            }
            Msg::HelloAck {
                version,
                caps,
                nonce,
                mac,
                width,
                height,
            } => {
                e.u8(T_HELLO_ACK);
                e.u16(*version);
                e.u32(caps.0);
                e.raw(nonce);
                e.raw(mac);
                e.u16(*width);
                e.u16(*height);
            }
            Msg::Auth { mac } => {
                e.u8(T_AUTH);
                e.raw(mac);
            }
            Msg::AuthOk => e.u8(T_AUTH_OK),
            Msg::Error { code, message } => {
                e.u8(T_ERROR);
                e.u16(code.to_u16());
                e.str(message)?;
            }
            Msg::Ping { seq } => {
                e.u8(T_PING);
                e.u64(*seq);
            }
            Msg::Pong { seq, display_up } => {
                e.u8(T_PONG);
                e.u64(*seq);
                e.u8(u8::from(*display_up));
            }
            Msg::Exec(x) => {
                e.u8(T_EXEC);
                e.str(&x.program)?;
                if x.args.len() > MAX_ARGS || x.env.len() > MAX_ENV {
                    return Err(ProtoError::TooLarge("exec lists"));
                }
                e.u8(x.args.len() as u8);
                for a in &x.args {
                    e.str(a)?;
                }
                e.u8(x.env.len() as u8);
                for (k, v) in &x.env {
                    e.str(k)?;
                    e.str(v)?;
                }
                e.u64(x.limits.cpu_seconds);
                e.u64(x.limits.address_space_bytes);
                e.u64(x.limits.open_files);
                e.u64(x.limits.processes);
                e.u64(x.limits.file_size_bytes);
            }
            Msg::ExecOk { id } => {
                e.u8(T_EXEC_OK);
                e.u32(*id);
            }
            Msg::Status => e.u8(T_STATUS),
            Msg::StatusReply(s) => {
                e.u8(T_STATUS_REPLY);
                e.u8(u8::from(s.display_up));
                e.u64(s.uptime_ms);
                if s.workloads.len() > MAX_STATUS_ENTRIES {
                    return Err(ProtoError::TooLarge("status list"));
                }
                e.u8(s.workloads.len() as u8);
                for w in &s.workloads {
                    e.u32(w.id);
                    e.u8(u8::from(w.running));
                    match w.exit_code {
                        Some(c) => {
                            e.u8(1);
                            e.i32(c);
                        }
                        None => e.u8(0),
                    }
                }
            }
            Msg::Shutdown => e.u8(T_SHUTDOWN),
            Msg::ShutdownAck => e.u8(T_SHUTDOWN_ACK),
            Msg::Size => e.u8(T_SIZE),
            Msg::SizeReply { width, height } => {
                e.u8(T_SIZE_REPLY);
                e.u16(*width);
                e.u16(*height);
            }
            Msg::Grab(r) => {
                e.u8(T_GRAB);
                e.rect(r);
            }
            Msg::Pixels { rect, data } => {
                e.u8(T_PIXELS);
                e.rect(rect);
                if data.len() > MAX_PIXEL_BYTES {
                    return Err(ProtoError::TooLarge("pixels"));
                }
                e.raw(data);
            }
            Msg::Damage => e.u8(T_DAMAGE),
            Msg::DamageReply(d) => {
                e.u8(T_DAMAGE_REPLY);
                match d {
                    Damage::Unknown => e.u8(0),
                    Damage::None => e.u8(1),
                    Damage::Rects(rs) => {
                        if rs.len() > MAX_DAMAGE_RECTS {
                            return Err(ProtoError::TooLarge("damage list"));
                        }
                        e.u8(2);
                        e.u16(rs.len() as u16);
                        for r in rs {
                            e.rect(r);
                        }
                    }
                }
            }
            Msg::Key { down, keysym } => {
                e.u8(T_KEY);
                e.u8(u8::from(*down));
                e.u32(*keysym);
            }
            Msg::Pointer { buttons, x, y } => {
                e.u8(T_POINTER);
                e.u8(*buttons);
                e.u16(*x);
                e.u16(*y);
            }
            Msg::ReleaseAll => e.u8(T_RELEASE_ALL),
            Msg::Park => e.u8(T_PARK),
            Msg::ParkOk => e.u8(T_PARK_OK),
            Msg::Rekey { nonce, sealed, mac } => {
                e.u8(T_REKEY);
                e.raw(nonce);
                e.raw(sealed);
                e.raw(mac);
            }
            Msg::RekeyOk { mac } => {
                e.u8(T_REKEY_OK);
                e.raw(mac);
            }
        }
        if e.0.len() > MAX_FRAME {
            return Err(ProtoError::TooLarge("frame"));
        }
        Ok(e.0)
    }

    /// Decodes `type ‖ body`; the body must be consumed exactly.
    pub fn decode(buf: &[u8]) -> Result<Msg, ProtoError> {
        let mut d = Dec(buf);
        let t = d.u8()?;
        let msg = match t {
            T_HELLO => Msg::Hello {
                version: d.u16()?,
                role: Role::from_u8(d.u8()?).ok_or(ProtoError::Malformed("role"))?,
                nonce: d.array()?,
            },
            T_HELLO_ACK => Msg::HelloAck {
                version: d.u16()?,
                caps: Caps(d.u32()?),
                nonce: d.array()?,
                mac: d.array()?,
                width: d.u16()?,
                height: d.u16()?,
            },
            T_AUTH => Msg::Auth { mac: d.array()? },
            T_AUTH_OK => Msg::AuthOk,
            T_ERROR => Msg::Error {
                code: ErrorCode::from_u16(d.u16()?),
                message: d.str()?,
            },
            T_PING => Msg::Ping { seq: d.u64()? },
            T_PONG => Msg::Pong {
                seq: d.u64()?,
                display_up: d.bool()?,
            },
            T_EXEC => {
                let program = d.str()?;
                let n_args = usize::from(d.u8()?);
                if n_args > MAX_ARGS {
                    return Err(ProtoError::TooLarge("arguments"));
                }
                let mut args = Vec::with_capacity(n_args);
                for _ in 0..n_args {
                    args.push(d.str()?);
                }
                let n_env = usize::from(d.u8()?);
                if n_env > MAX_ENV {
                    return Err(ProtoError::TooLarge("environment"));
                }
                let mut env = Vec::with_capacity(n_env);
                for _ in 0..n_env {
                    let k = d.str()?;
                    let v = d.str()?;
                    env.push((k, v));
                }
                Msg::Exec(ExecRequest {
                    program,
                    args,
                    env,
                    limits: WireLimits {
                        cpu_seconds: d.u64()?,
                        address_space_bytes: d.u64()?,
                        open_files: d.u64()?,
                        processes: d.u64()?,
                        file_size_bytes: d.u64()?,
                    },
                })
            }
            T_EXEC_OK => Msg::ExecOk { id: d.u32()? },
            T_STATUS => Msg::Status,
            T_STATUS_REPLY => {
                let display_up = d.bool()?;
                let uptime_ms = d.u64()?;
                let n = usize::from(d.u8()?);
                if n > MAX_STATUS_ENTRIES {
                    return Err(ProtoError::TooLarge("status list"));
                }
                let mut workloads = Vec::with_capacity(n);
                for _ in 0..n {
                    let id = d.u32()?;
                    let running = d.bool()?;
                    let exit_code = if d.bool()? { Some(d.i32()?) } else { None };
                    workloads.push(WireWorkload {
                        id,
                        running,
                        exit_code,
                    });
                }
                Msg::StatusReply(StatusInfo {
                    display_up,
                    uptime_ms,
                    workloads,
                })
            }
            T_SHUTDOWN => Msg::Shutdown,
            T_SHUTDOWN_ACK => Msg::ShutdownAck,
            T_SIZE => Msg::Size,
            T_SIZE_REPLY => Msg::SizeReply {
                width: d.u16()?,
                height: d.u16()?,
            },
            T_GRAB => Msg::Grab(d.rect()?),
            T_PIXELS => {
                let rect = d.rect()?;
                let data = d.0.to_vec();
                d.0 = &[];
                if data.len() > MAX_PIXEL_BYTES {
                    return Err(ProtoError::TooLarge("pixels"));
                }
                Msg::Pixels { rect, data }
            }
            T_DAMAGE => Msg::Damage,
            T_DAMAGE_REPLY => Msg::DamageReply(match d.u8()? {
                0 => Damage::Unknown,
                1 => Damage::None,
                2 => {
                    let n = usize::from(d.u16()?);
                    if n > MAX_DAMAGE_RECTS {
                        return Err(ProtoError::TooLarge("damage list"));
                    }
                    let mut rs = Vec::with_capacity(n);
                    for _ in 0..n {
                        rs.push(d.rect()?);
                    }
                    Damage::Rects(rs)
                }
                _ => return Err(ProtoError::Malformed("damage kind")),
            }),
            T_KEY => Msg::Key {
                down: d.bool()?,
                keysym: d.u32()?,
            },
            T_POINTER => Msg::Pointer {
                buttons: d.u8()?,
                x: d.u16()?,
                y: d.u16()?,
            },
            T_RELEASE_ALL => Msg::ReleaseAll,
            T_PARK => Msg::Park,
            T_PARK_OK => Msg::ParkOk,
            T_REKEY => Msg::Rekey {
                nonce: d.array()?,
                sealed: d.array()?,
                mac: d.array()?,
            },
            T_REKEY_OK => Msg::RekeyOk { mac: d.array()? },
            other => return Err(ProtoError::UnknownType(other)),
        };
        d.done()?;
        Ok(msg)
    }
}

/// Writes one frame and flushes.
pub fn write_msg<W: Write>(w: &mut W, m: &Msg) -> Result<(), ProtoError> {
    let body = m.encode()?;
    let len = u32::try_from(body.len()).map_err(|_| ProtoError::TooLarge("frame"))?;
    let mut buf = Vec::with_capacity(4 + body.len());
    buf.extend_from_slice(&len.to_be_bytes());
    buf.extend_from_slice(&body);
    w.write_all(&buf)?;
    w.flush()?;
    Ok(())
}

/// Reads one frame. A clean end of stream before the first byte is [`ProtoError::Closed`]; the length
/// is checked before anything is allocated.
pub fn read_msg<R: Read>(r: &mut R) -> Result<Msg, ProtoError> {
    let mut len = [0u8; 4];
    let mut got = 0;
    while got < len.len() {
        match r.read(&mut len[got..]) {
            Ok(0) if got == 0 => return Err(ProtoError::Closed),
            Ok(0) => return Err(ProtoError::Malformed("truncated frame header")),
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
    let len = u32::from_be_bytes(len) as usize;
    if len == 0 {
        return Err(ProtoError::Malformed("empty frame"));
    }
    if len > MAX_FRAME {
        return Err(ProtoError::TooLarge("frame"));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).map_err(|e| {
        if e.kind() == io::ErrorKind::UnexpectedEof {
            ProtoError::Malformed("truncated frame")
        } else {
            ProtoError::Io(e)
        }
    })?;
    Msg::decode(&body)
}

/// HMAC-SHA-256 (RFC 2104), over the concatenation of `parts`.
pub fn hmac_sha256(key: &[u8], parts: &[&[u8]]) -> [u8; MAC_LEN] {
    const BLOCK: usize = 64;
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        k[..MAC_LEN].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(k.map(|b| b ^ 0x36));
    for p in parts {
        inner.update(p);
    }
    let inner = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(k.map(|b| b ^ 0x5c));
    outer.update(inner);
    let mut out = [0u8; MAC_LEN];
    out.copy_from_slice(&outer.finalize());
    out
}

/// The guest's MAC in `HelloAck`.
pub fn guest_mac(
    key: &[u8; KEY_LEN],
    role: Role,
    nonce_h: &[u8; NONCE_LEN],
    nonce_g: &[u8; NONCE_LEN],
) -> [u8; MAC_LEN] {
    hmac_sha256(key, &[b"tc-vm-guest-v1", &[role.label()], nonce_h, nonce_g])
}

/// The host's MAC in `Auth`.
pub fn host_mac(
    key: &[u8; KEY_LEN],
    role: Role,
    nonce_h: &[u8; NONCE_LEN],
    nonce_g: &[u8; NONCE_LEN],
) -> [u8; MAC_LEN] {
    hmac_sha256(key, &[b"tc-vm-host-v1", &[role.label()], nonce_g, nonce_h])
}

/// The pad that masks the new key in a `Rekey`.
fn rekey_pad(old: &[u8; KEY_LEN], nonce: &[u8; NONCE_LEN]) -> [u8; KEY_LEN] {
    hmac_sha256(old, &[b"tc-vm-rekey-pad-v1", nonce])
}

/// The MAC on a `Rekey`, under the old key.
pub fn rekey_mac(
    old: &[u8; KEY_LEN],
    nonce: &[u8; NONCE_LEN],
    sealed: &[u8; KEY_LEN],
) -> [u8; MAC_LEN] {
    hmac_sha256(old, &[b"tc-vm-rekey-mac-v1", nonce, sealed])
}

/// Builds the `Rekey` that moves a parked guest from `old` to `new`.
pub fn seal_rekey(old: &[u8; KEY_LEN], new: &[u8; KEY_LEN], nonce: [u8; NONCE_LEN]) -> Msg {
    let pad = rekey_pad(old, &nonce);
    let mut sealed = [0u8; KEY_LEN];
    for (o, (n, p)) in sealed.iter_mut().zip(new.iter().zip(pad.iter())) {
        *o = n ^ p;
    }
    Msg::Rekey {
        nonce,
        sealed,
        mac: rekey_mac(old, &nonce, &sealed),
    }
}

/// Guest side: checks a `Rekey` under `old` and returns the new key.
pub fn open_rekey(
    old: &[u8; KEY_LEN],
    nonce: &[u8; NONCE_LEN],
    sealed: &[u8; KEY_LEN],
    mac: &[u8; MAC_LEN],
) -> Option<[u8; KEY_LEN]> {
    if !macs_equal(mac, &rekey_mac(old, nonce, sealed)) {
        return None;
    }
    let pad = rekey_pad(old, nonce);
    let mut new = [0u8; KEY_LEN];
    for (o, (c, p)) in new.iter_mut().zip(sealed.iter().zip(pad.iter())) {
        *o = c ^ p;
    }
    Some(new)
}

/// The guest's proof that it holds the new key.
pub fn rekey_ok_mac(new: &[u8; KEY_LEN], nonce: &[u8; NONCE_LEN]) -> [u8; MAC_LEN] {
    hmac_sha256(new, &[b"tc-vm-rekey-ok-v1", nonce])
}

/// Constant-time MAC comparison.
pub fn macs_equal(a: &[u8; MAC_LEN], b: &[u8; MAC_LEN]) -> bool {
    a.ct_eq(b).into()
}

/// Lower-case hex.
pub fn to_hex(b: &[u8]) -> String {
    use fmt::Write as _;
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        let _ = write!(s, "{x:02x}");
    }
    s
}

/// Parses exactly `N` bytes of hex.
pub fn from_hex<const N: usize>(s: &str) -> Option<[u8; N]> {
    if s.len() != N * 2 || !s.is_ascii() {
        return None;
    }
    let mut out = [0u8; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn rt(m: &Msg) {
        let enc = m.encode().unwrap();
        assert_eq!(&Msg::decode(&enc).unwrap(), m, "{m:?}");
        let mut wire = Vec::new();
        write_msg(&mut wire, m).unwrap();
        assert_eq!(&read_msg(&mut wire.as_slice()).unwrap(), m);
    }

    fn samples() -> Vec<Msg> {
        vec![
            Msg::Hello {
                version: VERSION,
                role: Role::Frames,
                nonce: [7; NONCE_LEN],
            },
            Msg::HelloAck {
                version: VERSION,
                caps: Caps(Caps::ALL_BASE | Caps::NO_NETWORK),
                nonce: [9; NONCE_LEN],
                mac: [3; MAC_LEN],
                width: 1280,
                height: 800,
            },
            Msg::Auth { mac: [5; MAC_LEN] },
            Msg::AuthOk,
            Msg::Error {
                code: ErrorCode::Limit,
                message: "too many".into(),
            },
            Msg::Error {
                code: ErrorCode::Other(777),
                message: String::new(),
            },
            Msg::Ping { seq: u64::MAX },
            Msg::Pong {
                seq: 1,
                display_up: true,
            },
            Msg::Exec(ExecRequest {
                program: "/usr/bin/xterm".into(),
                args: vec!["-e".into(), "sh".into()],
                env: vec![("LANG".into(), "C".into())],
                limits: WireLimits {
                    cpu_seconds: 10,
                    address_space_bytes: 1 << 30,
                    open_files: 64,
                    processes: 32,
                    file_size_bytes: 1 << 20,
                },
            }),
            Msg::ExecOk { id: 4 },
            Msg::Status,
            Msg::StatusReply(StatusInfo {
                display_up: true,
                uptime_ms: 12345,
                workloads: vec![
                    WireWorkload {
                        id: 1,
                        running: true,
                        exit_code: None,
                    },
                    WireWorkload {
                        id: 2,
                        running: false,
                        exit_code: Some(-9),
                    },
                ],
            }),
            Msg::Shutdown,
            Msg::ShutdownAck,
            Msg::Size,
            Msg::SizeReply {
                width: 640,
                height: 480,
            },
            Msg::Grab(Rect {
                x: 1,
                y: 2,
                w: 3,
                h: 4,
            }),
            Msg::Pixels {
                rect: Rect {
                    x: 0,
                    y: 0,
                    w: 2,
                    h: 1,
                },
                data: vec![1, 2, 3, 4, 5, 6, 7, 8],
            },
            Msg::Damage,
            Msg::DamageReply(Damage::Unknown),
            Msg::DamageReply(Damage::None),
            Msg::DamageReply(Damage::Rects(vec![Rect::full(10, 10), Rect::full(1, 1)])),
            Msg::Key {
                down: true,
                keysym: 0xff0d,
            },
            Msg::Pointer {
                buttons: 5,
                x: 100,
                y: 200,
            },
            Msg::ReleaseAll,
            Msg::Park,
            Msg::ParkOk,
            Msg::Rekey {
                nonce: [1; NONCE_LEN],
                sealed: [2; KEY_LEN],
                mac: [3; MAC_LEN],
            },
            Msg::RekeyOk { mac: [4; MAC_LEN] },
        ]
    }

    #[test]
    fn a_rekey_opens_only_under_the_key_it_was_sealed_with() {
        let (old, new, other) = ([1u8; KEY_LEN], [2u8; KEY_LEN], [3u8; KEY_LEN]);
        let nonce = [9u8; NONCE_LEN];
        let Msg::Rekey { nonce, sealed, mac } = seal_rekey(&old, &new, nonce) else {
            panic!("not a rekey");
        };
        assert_ne!(sealed, new, "the new key is not on the wire in the clear");
        assert_eq!(open_rekey(&old, &nonce, &sealed, &mac), Some(new));
        assert_eq!(open_rekey(&other, &nonce, &sealed, &mac), None);
        let mut bad = sealed;
        bad[0] ^= 1;
        assert_eq!(open_rekey(&old, &nonce, &bad, &mac), None, "tampered");
        let mut n2 = nonce;
        n2[0] ^= 1;
        assert_eq!(open_rekey(&old, &n2, &sealed, &mac), None, "other nonce");
        // The proof of possession depends on the new key and the nonce.
        assert_ne!(rekey_ok_mac(&new, &nonce), rekey_ok_mac(&old, &nonce));
        assert_ne!(rekey_ok_mac(&new, &nonce), rekey_ok_mac(&new, &n2));
    }

    #[test]
    fn the_same_new_key_under_two_nonces_looks_unrelated_on_the_wire() {
        let (old, new) = ([1u8; KEY_LEN], [2u8; KEY_LEN]);
        let a = seal_rekey(&old, &new, [1; NONCE_LEN]);
        let b = seal_rekey(&old, &new, [2; NONCE_LEN]);
        let (Msg::Rekey { sealed: sa, .. }, Msg::Rekey { sealed: sb, .. }) = (a, b) else {
            panic!("not rekeys");
        };
        assert_ne!(sa, sb);
    }

    #[test]
    fn every_message_round_trips() {
        for m in samples() {
            rt(&m);
        }
    }

    #[test]
    fn every_prefix_of_every_message_is_rejected_without_panic() {
        for m in samples() {
            let enc = m.encode().unwrap();
            for cut in 0..enc.len() {
                // A proper prefix is never silently accepted as the same message.
                if let Ok(other) = Msg::decode(&enc[..cut]) {
                    assert_ne!(other, m);
                }
            }
        }
    }

    #[test]
    fn trailing_bytes_are_rejected() {
        for m in samples() {
            if matches!(m, Msg::Pixels { .. }) {
                continue; // the pixel body is "the rest of the frame" by design
            }
            let mut enc = m.encode().unwrap();
            enc.push(0);
            assert!(Msg::decode(&enc).is_err(), "{m:?}");
        }
    }

    #[test]
    fn oversized_and_empty_frames_are_refused_before_allocation() {
        let mut wire = Vec::new();
        wire.extend_from_slice(&((MAX_FRAME as u32) + 1).to_be_bytes());
        assert!(matches!(
            read_msg(&mut wire.as_slice()),
            Err(ProtoError::TooLarge(_))
        ));
        let mut wire = Vec::new();
        wire.extend_from_slice(&u32::MAX.to_be_bytes());
        assert!(matches!(
            read_msg(&mut wire.as_slice()),
            Err(ProtoError::TooLarge(_))
        ));
        assert!(matches!(
            read_msg(&mut 0u32.to_be_bytes().as_slice()),
            Err(ProtoError::Malformed(_))
        ));
        assert!(matches!(
            read_msg(&mut [].as_slice()),
            Err(ProtoError::Closed)
        ));
        assert!(matches!(
            read_msg(&mut [0u8, 0].as_slice()),
            Err(ProtoError::Malformed(_))
        ));
        // Header promises more than arrives.
        let mut wire = 10u32.to_be_bytes().to_vec();
        wire.push(T_STATUS);
        assert!(matches!(
            read_msg(&mut wire.as_slice()),
            Err(ProtoError::Malformed(_))
        ));
    }

    #[test]
    fn bad_fields_are_rejected() {
        assert!(matches!(
            Msg::decode(&[250]),
            Err(ProtoError::UnknownType(250))
        ));
        // bad boolean
        assert!(Msg::decode(&[T_KEY, 2, 0, 0, 0, 0]).is_err());
        // bad role
        let mut h = Msg::Hello {
            version: 1,
            role: Role::Control,
            nonce: [0; NONCE_LEN],
        }
        .encode()
        .unwrap();
        h[3] = 9;
        assert!(Msg::decode(&h).is_err());
        // too many args
        let mut e = vec![T_EXEC, 0, 0, 200];
        e.extend(std::iter::repeat_n(0, 300));
        assert!(matches!(Msg::decode(&e), Err(ProtoError::TooLarge(_))));
        // invalid utf-8
        assert!(Msg::decode(&[T_ERROR, 0, 3, 0, 2, 0xff, 0xfe]).is_err());
        // string longer than its bound
        assert!(Msg::Error {
            code: ErrorCode::Failed,
            message: "x".repeat(MAX_STR + 1)
        }
        .encode()
        .is_err());
        // too many damage rects
        let mut d = vec![T_DAMAGE_REPLY, 2];
        d.extend_from_slice(&((MAX_DAMAGE_RECTS as u16) + 1).to_be_bytes());
        assert!(matches!(Msg::decode(&d), Err(ProtoError::TooLarge(_))));
        // pixel payload over the bound
        let big = Msg::Pixels {
            rect: Rect::default(),
            data: vec![0; MAX_PIXEL_BYTES + 1],
        };
        assert!(big.encode().is_err());
    }

    #[test]
    fn random_garbage_never_panics_and_never_decodes_to_a_long_lived_allocation() {
        // A small deterministic xorshift: no panics, only Ok or Err.
        let mut s = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        };
        for _ in 0..20_000 {
            let n = (next() % 96) as usize;
            let buf: Vec<u8> = (0..n).map(|_| next() as u8).collect();
            let _ = Msg::decode(&buf);
            let mut wire = Vec::new();
            wire.extend_from_slice(&(n as u32).to_be_bytes());
            wire.extend_from_slice(&buf);
            let _ = read_msg(&mut wire.as_slice());
        }
    }

    #[test]
    fn hmac_matches_rfc_4231() {
        // Test case 1.
        let key = [0x0bu8; 20];
        let mac = hmac_sha256(&key, &[b"Hi There"]);
        assert_eq!(
            to_hex(&mac),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        // Test case 2.
        let mac = hmac_sha256(b"Jefe", &[b"what do ya want ", b"for nothing?"]);
        assert_eq!(
            to_hex(&mac),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        // Test case 6: a key longer than the block size.
        let key = [0xaau8; 131];
        let mac = hmac_sha256(
            &key,
            &[b"Test Using Larger Than Block-Size Key - Hash Key First"],
        );
        assert_eq!(
            to_hex(&mac),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn the_two_macs_differ_and_bind_role_and_both_nonces() {
        let key = [1u8; KEY_LEN];
        let (a, b) = ([2u8; NONCE_LEN], [3u8; NONCE_LEN]);
        let g = guest_mac(&key, Role::Control, &a, &b);
        let h = host_mac(&key, Role::Control, &a, &b);
        assert_ne!(g, h, "no reflection of one side's MAC as the other's");
        assert_ne!(g, guest_mac(&key, Role::Input, &a, &b));
        assert_ne!(g, guest_mac(&key, Role::Control, &b, &a));
        assert_ne!(g, guest_mac(&[9u8; KEY_LEN], Role::Control, &a, &b));
        assert!(macs_equal(&g, &g));
        assert!(!macs_equal(&g, &h));
    }

    #[test]
    fn hex_round_trips_and_rejects_bad_input() {
        let k = [0xabu8, 0x01, 0xff];
        assert_eq!(to_hex(&k), "ab01ff");
        assert_eq!(from_hex::<3>("ab01ff"), Some(k));
        assert_eq!(from_hex::<3>("ab01f"), None);
        assert_eq!(from_hex::<3>("ab01fg"), None);
        assert_eq!(from_hex::<3>("ab01ffaa"), None);
        assert_eq!(from_hex::<1>("é"), None);
    }
}
