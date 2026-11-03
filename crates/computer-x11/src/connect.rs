//! Connecting to a private X display with an explicit MIT-MAGIC-COOKIE.
//!
//! Connections go straight to the display's unix socket and carry the cookie in the setup request.
//! Nothing here reads `$DISPLAY` or `$XAUTHORITY`, so concurrent Computers in one process cannot
//! pick up each other's environment.

use std::fmt;
use std::io::Write;
use std::os::fd::OwnedFd;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use x11rb::rust_connection::{DefaultStream, RustConnection};

/// The X authorization protocol used.
pub const AUTH_NAME: &[u8] = b"MIT-MAGIC-COOKIE-1";

/// Cookie length in bytes.
pub const COOKIE_LEN: usize = 16;

/// A 128-bit MIT-MAGIC-COOKIE. `Debug` never prints it.
#[derive(Clone, PartialEq, Eq)]
pub struct Cookie([u8; COOKIE_LEN]);

impl Cookie {
    /// A fresh cookie from the operating system's CSPRNG.
    pub fn random() -> Result<Cookie, X11Error> {
        let mut b = [0u8; COOKIE_LEN];
        getrandom::fill(&mut b).map_err(|e| X11Error::Setup(format!("no randomness: {e}")))?;
        Ok(Cookie(b))
    }

    /// Wraps existing bytes.
    pub fn from_bytes(b: [u8; COOKIE_LEN]) -> Cookie {
        Cookie(b)
    }

    /// The raw bytes (handle with care).
    pub fn expose(&self) -> &[u8; COOKIE_LEN] {
        &self.0
    }
}

impl fmt::Debug for Cookie {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Cookie(<redacted>)")
    }
}

/// Everything that can go wrong talking to X.
#[derive(Debug)]
pub enum X11Error {
    /// Could not start or reach the server.
    Setup(String),
    /// The X connection or a request failed.
    Protocol(String),
}

impl fmt::Display for X11Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            X11Error::Setup(m) => write!(f, "X11 setup: {m}"),
            X11Error::Protocol(m) => write!(f, "X11: {m}"),
        }
    }
}

impl std::error::Error for X11Error {}

impl<E: fmt::Display> From<(&'static str, E)> for X11Error {
    fn from((what, e): (&'static str, E)) -> Self {
        X11Error::Protocol(format!("{what}: {e}"))
    }
}

/// The window a window manager reports as active.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveWindow {
    /// The process that owns it (`_NET_WM_PID`), when the window says.
    pub pid: Option<u32>,
    /// Its title, when it has one.
    pub title: Option<String>,
}

/// Where a private display lives and how to authenticate to it.
#[derive(Clone, Debug)]
pub struct DisplayAddr {
    /// Display number (`:N`).
    pub number: u32,
    /// Directory holding the `X<N>` unix socket (normally `/tmp/.X11-unix`).
    pub socket_dir: PathBuf,
    /// The cookie the server was started with.
    pub cookie: Cookie,
}

impl DisplayAddr {
    /// `":N"`.
    pub fn display_string(&self) -> String {
        format!(":{}", self.number)
    }

    /// The unix socket path.
    pub fn socket_path(&self) -> PathBuf {
        self.socket_dir.join(format!("X{}", self.number))
    }

    /// Opens an authenticated connection. Returns the connection and the screen number.
    pub fn connect(&self) -> Result<(RustConnection, usize), X11Error> {
        let (conn, screen, _fd) = self.connect_with_fd()?;
        Ok((conn, screen))
    }

    /// Like [`DisplayAddr::connect`], and also returns a duplicate of the connection's socket
    /// descriptor. It becomes readable whenever the server has sent something, so an async runtime
    /// can wait on it instead of polling the connection.
    pub fn connect_with_fd(&self) -> Result<(RustConnection, usize, OwnedFd), X11Error> {
        let stream = UnixStream::connect(self.socket_path()).map_err(|e| {
            X11Error::Setup(format!(
                "cannot reach {}: {e}",
                self.socket_path().display()
            ))
        })?;
        let dup = OwnedFd::from(
            stream
                .try_clone()
                .map_err(|e| X11Error::Setup(format!("socket: {e}")))?,
        );
        let (stream, _peer) = DefaultStream::from_unix_stream(stream)
            .map_err(|e| X11Error::Setup(format!("socket: {e}")))?;
        let conn = RustConnection::connect_to_stream_with_auth_info(
            stream,
            0,
            AUTH_NAME.to_vec(),
            self.cookie.expose().to_vec(),
        )
        .map_err(|e| X11Error::Setup(format!("X handshake refused: {e}")))?;
        Ok((conn, 0, dup))
    }

    /// True when the root window carries the property `name` (of any type). A window manager that
    /// is up announces itself with `_NET_SUPPORTING_WM_CHECK`.
    pub fn has_root_property(&self, name: &str) -> Result<bool, X11Error> {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};
        let (conn, screen) = self.connect()?;
        let root = conn
            .setup()
            .roots
            .get(screen)
            .ok_or_else(|| X11Error::Setup("no screen".into()))?
            .root;
        let atom = conn
            .intern_atom(true, name.as_bytes())
            .map_err(|e| X11Error::Setup(format!("intern {name}: {e}")))?
            .reply()
            .map_err(|e| X11Error::Setup(format!("intern {name}: {e}")))?
            .atom;
        if atom == 0 {
            return Ok(false);
        }
        let reply = conn
            .get_property(false, root, atom, AtomEnum::ANY, 0, 1)
            .map_err(|e| X11Error::Setup(format!("get {name}: {e}")))?
            .reply()
            .map_err(|e| X11Error::Setup(format!("get {name}: {e}")))?;
        Ok(reply.type_ != 0u32)
    }

    /// The window the window manager reports as active (`_NET_ACTIVE_WINDOW`): its owner's process
    /// id (`_NET_WM_PID`) and title (`_NET_WM_NAME`, else `WM_NAME`). `Ok(None)` when no window
    /// manager is running or nothing is active; each field is `None` when the window does not
    /// carry it.
    pub fn active_window(&self) -> Result<Option<ActiveWindow>, X11Error> {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};
        let (conn, screen) = self.connect()?;
        let root = conn
            .setup()
            .roots
            .get(screen)
            .ok_or_else(|| X11Error::Setup("no screen".into()))?
            .root;
        let err = |what: &str, e: &dyn std::fmt::Display| X11Error::Setup(format!("{what}: {e}"));
        let atom = |name: &str| -> Result<u32, X11Error> {
            Ok(conn
                .intern_atom(true, name.as_bytes())
                .map_err(|e| err(name, &e))?
                .reply()
                .map_err(|e| err(name, &e))?
                .atom)
        };
        let get = |window: u32, name: &str, ty: u32, len: u32| -> Result<Vec<u8>, X11Error> {
            let a = atom(name)?;
            if a == 0 {
                return Ok(Vec::new());
            }
            Ok(conn
                .get_property(false, window, a, ty, 0, len)
                .map_err(|e| err(name, &e))?
                .reply()
                .map_err(|e| err(name, &e))?
                .value)
        };
        let active = get(root, "_NET_ACTIVE_WINDOW", AtomEnum::WINDOW.into(), 1)?;
        let Some(window) = active
            .get(..4)
            .map(|b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]]))
            .filter(|w| *w != 0)
        else {
            return Ok(None);
        };
        let pid = get(window, "_NET_WM_PID", AtomEnum::CARDINAL.into(), 1)?
            .get(..4)
            .map(|b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]]));
        let mut title = get(window, "_NET_WM_NAME", 0, 256)?;
        if title.is_empty() {
            title = get(window, "WM_NAME", 0, 256)?;
        }
        Ok(Some(ActiveWindow {
            pid,
            title: String::from_utf8(title).ok().filter(|t| !t.is_empty()),
        }))
    }

    /// Sets a STRING property on the root window, as a session's accessibility launcher does for
    /// `AT_SPI_BUS`. Qt 5 reads the accessibility bus address from that property synchronously
    /// while its application object is created; without it, Qt 5 asks the session bus instead,
    /// and an application that starts before that answer arrives never registers (measured).
    pub fn set_root_property(&self, name: &str, value: &str) -> Result<(), X11Error> {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, PropMode};
        use x11rb::wrapper::ConnectionExt as _;
        let (conn, screen) = self.connect()?;
        let root = conn
            .setup()
            .roots
            .get(screen)
            .ok_or_else(|| X11Error::Setup("no screen".into()))?
            .root;
        let atom = conn
            .intern_atom(false, name.as_bytes())
            .map_err(|e| X11Error::Setup(format!("intern {name}: {e}")))?
            .reply()
            .map_err(|e| X11Error::Setup(format!("intern {name}: {e}")))?
            .atom;
        conn.change_property8(
            PropMode::REPLACE,
            root,
            atom,
            AtomEnum::STRING,
            value.as_bytes(),
        )
        .map_err(|e| X11Error::Setup(format!("set {name}: {e}")))?;
        conn.sync()
            .map_err(|e| X11Error::Setup(format!("set {name}: {e}")))
    }
}

/// Writes an Xauthority file holding one wildcard-family MIT-MAGIC-COOKIE-1 entry for `display`,
/// with mode 0600. The wildcard family matches any host name, which is what a container wants.
pub fn write_xauthority(path: &Path, display: u32, cookie: &Cookie) -> Result<(), X11Error> {
    let number = display.to_string();
    let mut buf = Vec::new();
    buf.extend_from_slice(&65535u16.to_be_bytes()); // FamilyWild
    for field in [&b""[..], number.as_bytes(), AUTH_NAME, &cookie.0[..]] {
        let len = u16::try_from(field.len()).map_err(|_| X11Error::Setup("auth field".into()))?;
        buf.extend_from_slice(&len.to_be_bytes());
        buf.extend_from_slice(field);
    }
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| X11Error::Setup(format!("cannot create {}: {e}", path.display())))?;
    // No fsync: the cookie is fresh per start and the file lives in a per-Computer directory that
    // is removed on destroy and by crash recovery. After a power loss the server it authenticated
    // is gone too, so durability would only add a disk flush to every create.
    f.write_all(&buf)
        .map_err(|e| X11Error::Setup(format!("cannot write {}: {e}", path.display())))
}
