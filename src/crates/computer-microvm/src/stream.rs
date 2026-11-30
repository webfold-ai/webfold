//! Byte streams between host and guest, behind two small traits so the protocol code is the same
//! over a real `AF_VSOCK` socket, a Firecracker/cloud-hypervisor vsock unix socket, or a plain unix
//! socket (the stand-in used where no vsock device exists).

use std::io::{self, Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::Duration;

/// A connected, bidirectional byte stream with deadlines.
pub trait Duplex: Read + Write + Send + 'static {
    /// Sets the read and write deadlines (`None` blocks forever).
    fn set_timeouts(&self, read: Option<Duration>, write: Option<Duration>) -> io::Result<()>;
    /// Shuts both directions down; any blocked reader or writer returns.
    fn shutdown(&self) -> io::Result<()>;
    /// A second handle to the same stream (to shut it down from another thread).
    fn try_clone_box(&self) -> io::Result<Box<dyn Duplex>>;
}

impl Duplex for UnixStream {
    fn set_timeouts(&self, read: Option<Duration>, write: Option<Duration>) -> io::Result<()> {
        self.set_read_timeout(read)?;
        self.set_write_timeout(write)
    }
    fn shutdown(&self) -> io::Result<()> {
        UnixStream::shutdown(self, std::net::Shutdown::Both)
    }
    fn try_clone_box(&self) -> io::Result<Box<dyn Duplex>> {
        Ok(Box::new(self.try_clone()?))
    }
}

impl Duplex for Box<dyn Duplex> {
    fn set_timeouts(&self, read: Option<Duration>, write: Option<Duration>) -> io::Result<()> {
        (**self).set_timeouts(read, write)
    }
    fn shutdown(&self) -> io::Result<()> {
        (**self).shutdown()
    }
    fn try_clone_box(&self) -> io::Result<Box<dyn Duplex>> {
        (**self).try_clone_box()
    }
}

/// Longest unix socket path the kernel accepts (`sun_path` is 108 bytes including the NUL).
pub const MAX_SUN_PATH: usize = 107;

/// Connects to a unix socket whatever the length of its path.
///
/// A jailer chroot path (`<base>/<exec name>/<36-character id>/root/run/firecracker.socket`) easily
/// passes the 107 bytes `sun_path` allows. For such a path the connection goes through a descriptor
/// of the socket's directory (`/proc/self/fd/N/<name>`), which is always short.
pub fn uds_connect(path: &std::path::Path) -> io::Result<UnixStream> {
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;
    if path.as_os_str().as_bytes().len() <= MAX_SUN_PATH {
        return UnixStream::connect(path);
    }
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "socket path has no directory",
        ));
    };
    let handle = std::fs::File::open(dir)?;
    let via = std::path::PathBuf::from(format!("/proc/self/fd/{}", handle.as_raw_fd())).join(name);
    UnixStream::connect(via)
}

/// What the guest knows about who connected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Peer {
    /// The peer's vsock context id, for vsock transports.
    pub vsock_cid: Option<u32>,
}

/// Accepts connections without blocking forever, so the agent can stop.
pub trait Listener: Send + Sync + 'static {
    /// The next connection, or `None` when none is waiting right now.
    fn try_accept(&self) -> io::Result<Option<(Box<dyn Duplex>, Peer)>>;
    /// For logs.
    fn describe(&self) -> String;
}

/// A unix-socket listener (tests, development, and any host without a vsock device).
pub struct UnixListenerAdapter {
    inner: UnixListener,
    path: String,
}

impl UnixListenerAdapter {
    /// Binds `path` (which must not exist) with mode 0600 semantics left to the caller's umask and
    /// directory; switches to non-blocking.
    pub fn bind(path: &std::path::Path) -> io::Result<Self> {
        let inner = UnixListener::bind(path)?;
        inner.set_nonblocking(true)?;
        Ok(Self {
            inner,
            path: path.display().to_string(),
        })
    }
}

impl Listener for UnixListenerAdapter {
    fn try_accept(&self) -> io::Result<Option<(Box<dyn Duplex>, Peer)>> {
        match self.inner.accept() {
            Ok((s, _)) => {
                s.set_nonblocking(false)?;
                Ok(Some((Box::new(s), Peer::default())))
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(e) => Err(e),
        }
    }
    fn describe(&self) -> String {
        format!("unix:{}", self.path)
    }
}

/// A connected `AF_VSOCK` stream.
pub struct VsockStream {
    fd: OwnedFd,
}

impl VsockStream {
    fn from_fd(fd: OwnedFd) -> Self {
        Self { fd }
    }

    /// Connects to `(cid, port)`.
    pub fn connect(cid: u32, port: u32) -> io::Result<Self> {
        let fd = crate::vsock::connect(cid, port)?;
        Ok(Self::from_fd(fd))
    }
}

impl Read for VsockStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        rustix::io::read(&self.fd, buf).map_err(io::Error::from)
    }
}

impl Write for VsockStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        rustix::io::write(&self.fd, buf).map_err(io::Error::from)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Duplex for VsockStream {
    fn set_timeouts(&self, read: Option<Duration>, write: Option<Duration>) -> io::Result<()> {
        use rustix::net::sockopt::{set_socket_timeout, Timeout};
        set_socket_timeout(&self.fd, Timeout::Recv, read)?;
        set_socket_timeout(&self.fd, Timeout::Send, write)?;
        Ok(())
    }
    fn shutdown(&self) -> io::Result<()> {
        rustix::net::shutdown(&self.fd, rustix::net::Shutdown::Both).map_err(io::Error::from)
    }
    fn try_clone_box(&self) -> io::Result<Box<dyn Duplex>> {
        Ok(Box::new(VsockStream {
            fd: self.fd.as_fd().try_clone_to_owned()?,
        }))
    }
}

/// An `AF_VSOCK` listener (the real guest transport).
pub struct VsockListener {
    fd: OwnedFd,
    port: u32,
}

impl VsockListener {
    /// Listens on `port` for any context id, non-blocking.
    pub fn bind(port: u32) -> io::Result<Self> {
        let fd = crate::vsock::listen(port)?;
        Ok(Self { fd, port })
    }
}

impl Listener for VsockListener {
    fn try_accept(&self) -> io::Result<Option<(Box<dyn Duplex>, Peer)>> {
        use rustix::net::{accept_with, SocketFlags};
        match accept_with(&self.fd, SocketFlags::CLOEXEC) {
            Ok(fd) => {
                let cid = crate::vsock::peer_cid(&fd).ok();
                Ok(Some((
                    Box::new(VsockStream::from_fd(fd)),
                    Peer { vsock_cid: cid },
                )))
            }
            Err(rustix::io::Errno::AGAIN) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    fn describe(&self) -> String {
        format!("vsock:*:{}", self.port)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn a_socket_with_a_path_longer_than_sun_path_can_still_be_reached() {
        let d = tempfile::tempdir().unwrap();
        let mut dir = d.path().to_path_buf();
        while dir.as_os_str().len() < 150 {
            dir.push("a-rather-long-directory-name");
        }
        std::fs::create_dir_all(&dir).unwrap();
        let sock = dir.join("firecracker.socket");
        assert!(sock.as_os_str().len() > MAX_SUN_PATH);
        assert!(
            UnixStream::connect(&sock).is_err(),
            "the plain connect cannot"
        );
        // Bind through the same trick (a server needs it too, in this test only).
        let handle = std::fs::File::open(&dir).unwrap();
        let via = format!(
            "/proc/self/fd/{}/firecracker.socket",
            std::os::fd::AsRawFd::as_raw_fd(&handle)
        );
        let l = UnixListener::bind(via).unwrap();
        let t = std::thread::spawn(move || l.accept().map(|_| ()));
        uds_connect(&sock).unwrap();
        t.join().unwrap().unwrap();
        // And short paths and missing sockets behave as before.
        assert!(uds_connect(&d.path().join("missing")).is_err());
    }
}
