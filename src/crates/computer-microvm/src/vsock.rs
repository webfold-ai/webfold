//! The `AF_VSOCK` system calls. `rustix` has no vsock socket address, so `bind`, `connect` and
//! `getpeername` go through `libc` here. This is the only unsafe code in the crate; each block
//! passes a fully initialised `sockaddr_vm` of the right size to a call that only reads (or, for
//! `getpeername`, fills) it.
#![expect(
    unsafe_code,
    reason = "bind/connect/getpeername on AF_VSOCK need a raw sockaddr_vm"
)]

use rustix::net::{AddressFamily, SocketFlags, SocketType};
use std::io;
use std::os::fd::{AsRawFd, OwnedFd};

/// The host's context id.
pub const CID_HOST: u32 = libc::VMADDR_CID_HOST;

fn addr(cid: u32, port: u32) -> libc::sockaddr_vm {
    // SAFETY: sockaddr_vm is plain old data; all-zero is a valid value for every field.
    let mut a: libc::sockaddr_vm = unsafe { std::mem::zeroed() };
    a.svm_family = libc::AF_VSOCK as libc::sa_family_t;
    a.svm_cid = cid;
    a.svm_port = port;
    a
}

fn new_socket() -> io::Result<OwnedFd> {
    rustix::net::socket_with(
        AddressFamily::VSOCK,
        SocketType::STREAM,
        SocketFlags::CLOEXEC,
        None,
    )
    .map_err(io::Error::from)
}

const ADDR_LEN: libc::socklen_t = std::mem::size_of::<libc::sockaddr_vm>() as libc::socklen_t;

/// Connects a new stream socket to `(cid, port)`.
pub(crate) fn connect(cid: u32, port: u32) -> io::Result<OwnedFd> {
    let fd = new_socket()?;
    let a = addr(cid, port);
    // SAFETY: `a` is a valid, initialised sockaddr_vm and ADDR_LEN is its size; the fd is open.
    let r = unsafe {
        libc::connect(
            fd.as_raw_fd(),
            std::ptr::addr_of!(a).cast::<libc::sockaddr>(),
            ADDR_LEN,
        )
    };
    if r < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(fd)
}

/// A non-blocking listening socket on `port` for any context id.
pub(crate) fn listen(port: u32) -> io::Result<OwnedFd> {
    let fd = new_socket()?;
    let a = addr(libc::VMADDR_CID_ANY, port);
    // SAFETY: as in `connect`.
    let r = unsafe {
        libc::bind(
            fd.as_raw_fd(),
            std::ptr::addr_of!(a).cast::<libc::sockaddr>(),
            ADDR_LEN,
        )
    };
    if r < 0 {
        return Err(io::Error::last_os_error());
    }
    rustix::net::listen(&fd, 16)?;
    rustix::io::ioctl_fionbio(&fd, true)?;
    Ok(fd)
}

/// The context id of the peer of a connected socket.
pub(crate) fn peer_cid(fd: &OwnedFd) -> io::Result<u32> {
    let mut a = addr(0, 0);
    let mut len = ADDR_LEN;
    // SAFETY: `a` is a writable sockaddr_vm of ADDR_LEN bytes and `len` says so; the fd is open.
    let r = unsafe {
        libc::getpeername(
            fd.as_raw_fd(),
            std::ptr::addr_of_mut!(a).cast::<libc::sockaddr>(),
            &mut len,
        )
    };
    if r < 0 {
        return Err(io::Error::last_os_error());
    }
    if len < ADDR_LEN || i32::from(a.svm_family) != libc::AF_VSOCK {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a vsock address",
        ));
    }
    Ok(a.svm_cid)
}
