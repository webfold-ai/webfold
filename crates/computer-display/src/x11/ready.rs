//! Waiting for a display to serve, without polling.
//!
//! A started X server is "ready" when it answers a connection setup request, which happens only
//! after it has finished initialising (extensions, the keymap compiler, ...). Polling for that
//! (try to connect, sleep, try again) adds the sleep to every start and burns CPU while the
//! server is busy. This module waits on events instead:
//!
//! 1. an inotify watch on the socket directory wakes us the moment `X<N>` is created;
//! 2. a connection to it is accepted by the kernel as soon as the server has called `listen`, and
//!    the server answers the setup request when it begins serving, so one blocking exchange (with
//!    a `poll` deadline) is the readiness signal, with no retry loop;
//! 3. a pidfd of the server (or of the container's init) wakes us if it dies first.
//!
//! The probe sends the real cookie and requires the success reply, so a server that is up but
//! would refuse us is reported as such.

use crate::x11::connect::{DisplayAddr, X11Error, AUTH_NAME};
use rustix::event::{poll, PollFd, PollFlags};
use rustix::fs::inotify::{self, CreateFlags, WatchFlags};
use rustix::io::Errno;
use std::io::{Read, Write};
use std::os::fd::BorrowedFd;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

/// How the wait learns that the server is gone.
pub struct Liveness<'a> {
    /// A pidfd of the process (becomes readable when it exits). Preferred: no wakeups at all.
    pub pidfd: Option<BorrowedFd<'a>>,
    /// Asked on every slice when there is no pidfd, and once more before reporting a timeout.
    pub alive: &'a mut dyn FnMut() -> bool,
}

const SLICE_WITHOUT_PIDFD: Duration = Duration::from_millis(10);

fn left(deadline: Instant) -> Option<Duration> {
    deadline.checked_duration_since(Instant::now())
}

fn timeout_ms(d: Duration) -> rustix::event::Timespec {
    rustix::event::Timespec {
        tv_sec: i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
        tv_nsec: i64::from(d.subsec_nanos()),
    }
}

/// Polls `fds` until one is ready or `d` passes. Returns the number ready (0 = timed out).
fn poll_for(fds: &mut [PollFd<'_>], d: Duration) -> Result<usize, X11Error> {
    let ts = timeout_ms(d);
    loop {
        match poll(fds, Some(&ts)) {
            Ok(n) => return Ok(n),
            Err(Errno::INTR) => continue,
            Err(e) => return Err(X11Error::Setup(format!("poll: {e}"))),
        }
    }
}

fn setup_request(addr: &DisplayAddr) -> Vec<u8> {
    let name = AUTH_NAME;
    let data = addr.cookie.expose();
    let pad = |n: usize| (4 - n % 4) % 4;
    let mut b = Vec::with_capacity(12 + name.len() + data.len() + 8);
    b.extend_from_slice(&[b'l', 0]); // little-endian
    b.extend_from_slice(&11u16.to_le_bytes());
    b.extend_from_slice(&0u16.to_le_bytes());
    b.extend_from_slice(&(name.len() as u16).to_le_bytes());
    b.extend_from_slice(&(data.len() as u16).to_le_bytes());
    b.extend_from_slice(&[0, 0]);
    b.extend_from_slice(name);
    b.extend(std::iter::repeat_n(0u8, pad(name.len())));
    b.extend_from_slice(data);
    b.extend(std::iter::repeat_n(0u8, pad(data.len())));
    b
}

/// Blocks until the display at `addr` answers an authenticated setup request, the process behind
/// it dies, or `timeout` passes.
pub fn wait_serving(
    addr: &DisplayAddr,
    live: Liveness<'_>,
    timeout: Duration,
) -> Result<(), X11Error> {
    let deadline = Instant::now() + timeout;
    let sock = addr.socket_path();
    let died = || X11Error::Setup("the display's process exited before it was ready".into());
    let slow = || X11Error::Setup("the display did not become ready in time".into());

    // 1. The socket appears. The watch is added before the first look, so no creation is missed.
    let ino = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)
        .map_err(|e| X11Error::Setup(format!("inotify: {e}")))?;
    // The directory may not exist yet (X creates `/tmp/.X11-unix` itself on a fresh host): then
    // look for it on a short timer, which only costs anything in that one-time case.
    loop {
        match inotify::add_watch(
            &ino,
            &addr.socket_dir,
            WatchFlags::CREATE | WatchFlags::MOVED_TO,
        ) {
            Ok(_) => break,
            Err(Errno::NOENT) => {
                let Some(rest) = left(deadline) else {
                    return Err(if (live.alive)() { slow() } else { died() });
                };
                if !(live.alive)() {
                    return Err(died());
                }
                std::thread::sleep(rest.min(Duration::from_millis(1)));
            }
            Err(e) => {
                return Err(X11Error::Setup(format!(
                    "inotify watch on {}: {e}",
                    addr.socket_dir.display()
                )))
            }
        }
    }
    let mut sink = [0u8; 512];
    while std::fs::symlink_metadata(&sock).is_err() {
        let Some(rest) = left(deadline) else {
            return Err(if (live.alive)() { slow() } else { died() });
        };
        let slice = if live.pidfd.is_some() {
            rest
        } else {
            rest.min(SLICE_WITHOUT_PIDFD)
        };
        let mut fds = vec![PollFd::new(&ino, PollFlags::IN)];
        if let Some(p) = live.pidfd.as_ref() {
            fds.push(PollFd::new(p, PollFlags::IN));
        }
        poll_for(&mut fds, slice)?;
        if live.pidfd.is_some() && fds[1].revents().intersects(PollFlags::IN | PollFlags::HUP) {
            return Err(died());
        }
        if live.pidfd.is_none() && !(live.alive)() {
            return Err(died());
        }
        if fds[0].revents().contains(PollFlags::IN) {
            // Drain; the loop condition looks at the path itself.
            let _ = rustix::io::read(&ino, &mut sink);
        }
    }

    // 2. Connect and exchange the setup request. `connect` can briefly refuse between the
    // server's bind and listen; that window is microseconds, so a short bounded retry suffices.
    let mut stream = loop {
        match UnixStream::connect(&sock) {
            Ok(s) => break s,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::NotFound
                ) =>
            {
                let Some(rest) = left(deadline) else {
                    return Err(slow());
                };
                if !(live.alive)() {
                    return Err(died());
                }
                std::thread::sleep(rest.min(Duration::from_micros(500)));
            }
            Err(e) => {
                return Err(X11Error::Setup(format!(
                    "cannot reach {}: {e}",
                    sock.display()
                )))
            }
        }
    };
    stream
        .write_all(&setup_request(addr))
        .map_err(|e| X11Error::Setup(format!("setup request: {e}")))?;
    loop {
        let Some(rest) = left(deadline) else {
            return Err(if (live.alive)() { slow() } else { died() });
        };
        let slice = if live.pidfd.is_some() {
            rest
        } else {
            rest.min(SLICE_WITHOUT_PIDFD)
        };
        let mut fds = vec![PollFd::new(&stream, PollFlags::IN)];
        if let Some(p) = live.pidfd.as_ref() {
            fds.push(PollFd::new(p, PollFlags::IN));
        }
        poll_for(&mut fds, slice)?;
        if fds[0].revents().intersects(PollFlags::IN | PollFlags::HUP) {
            break;
        }
        if live.pidfd.is_some() && fds[1].revents().intersects(PollFlags::IN | PollFlags::HUP) {
            return Err(died());
        }
        if live.pidfd.is_none() && !(live.alive)() {
            return Err(died());
        }
    }
    let mut first = [0u8; 1];
    match stream.read(&mut first) {
        Ok(1) if first[0] == 1 => Ok(()),
        Ok(1) => Err(X11Error::Setup(
            "the display refused the setup request (wrong cookie?)".into(),
        )),
        Ok(_) => Err(died()),
        Err(e) => Err(X11Error::Setup(format!("setup reply: {e}"))),
    }
}

/// Opens a pidfd for `pid`, or `None` where the kernel has none.
pub fn pidfd_of(pid: u32) -> Option<std::os::fd::OwnedFd> {
    let pid = rustix::process::Pid::from_raw(i32::try_from(pid).ok()?)?;
    rustix::process::pidfd_open(pid, rustix::process::PidfdFlags::empty()).ok()
}
