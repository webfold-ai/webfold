#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `wait_serving` against a scripted fake X server, so the timing and the failure modes are
//! deterministic: late socket, late reply, wrong cookie, death before the socket exists, a
//! timeout, a socket directory that does not exist yet, and the no-pidfd fallback.

use computer_display::x11::{pidfd_of, wait_serving, Cookie, DisplayAddr, Liveness};
use std::io::{Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

struct Dir(PathBuf);
impl Dir {
    fn new(tag: &str) -> Dir {
        let mut b = [0u8; 6];
        std::fs::File::open("/dev/urandom")
            .unwrap()
            .read_exact(&mut b)
            .unwrap();
        let p = std::env::temp_dir().join(
            format!("cx11-ready-{tag}-{}-{b:02x?}", std::process::id())
                .replace([' ', ',', '[', ']'], ""),
        );
        std::fs::DirBuilder::new().mode(0o700).create(&p).unwrap();
        Dir(p)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn addr(dir: &Path, cookie: &Cookie) -> DisplayAddr {
    DisplayAddr {
        number: 7,
        socket_dir: dir.to_path_buf(),
        cookie: cookie.clone(),
    }
}

/// A fake server: binds after `bind_after`, answers after `reply_after`, and replies `1` only
/// when the request carries `accept_cookie`.
fn fake_server(
    dir: PathBuf,
    bind_after: Duration,
    reply_after: Duration,
    accept_cookie: Cookie,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        thread::sleep(bind_after);
        let l = UnixListener::bind(dir.join("X7")).unwrap();
        let (mut s, _) = l.accept().unwrap();
        let mut hdr = [0u8; 12];
        s.read_exact(&mut hdr).unwrap();
        let name_len = usize::from(u16::from_le_bytes([hdr[6], hdr[7]]));
        let data_len = usize::from(u16::from_le_bytes([hdr[8], hdr[9]]));
        let pad = |n: usize| (4 - n % 4) % 4;
        let mut rest = vec![0u8; name_len + pad(name_len) + data_len + pad(data_len)];
        s.read_exact(&mut rest).unwrap();
        let data = &rest[name_len + pad(name_len)..][..data_len];
        thread::sleep(reply_after);
        let ok = data == accept_cookie.expose();
        s.write_all(&[u8::from(ok), 0, 0, 0, 0, 0, 0, 0]).unwrap();
    })
}

fn live_forever<'a>(f: &'a mut dyn FnMut() -> bool) -> Liveness<'a> {
    Liveness {
        pidfd: None,
        alive: f,
    }
}

#[test]
fn waits_for_a_late_socket_and_a_late_reply_then_succeeds() {
    let d = Dir::new("late");
    let cookie = Cookie::random().unwrap();
    let srv = fake_server(
        d.0.clone(),
        Duration::from_millis(120),
        Duration::from_millis(80),
        cookie.clone(),
    );
    let t = Instant::now();
    let mut alive = || true;
    wait_serving(
        &addr(&d.0, &cookie),
        live_forever(&mut alive),
        Duration::from_secs(10),
    )
    .unwrap();
    let took = t.elapsed();
    srv.join().unwrap();
    assert!(took >= Duration::from_millis(190), "{took:?}");
    assert!(
        took < Duration::from_millis(900),
        "readiness must follow the events closely, took {took:?}"
    );
}

#[test]
fn a_wrong_cookie_is_reported_as_a_refusal_not_as_ready() {
    let d = Dir::new("cookie");
    let good = Cookie::random().unwrap();
    let ours = Cookie::random().unwrap();
    let srv = fake_server(d.0.clone(), Duration::from_millis(10), Duration::ZERO, good);
    let mut alive = || true;
    let e = wait_serving(
        &addr(&d.0, &ours),
        live_forever(&mut alive),
        Duration::from_secs(5),
    )
    .unwrap_err()
    .to_string();
    srv.join().unwrap();
    assert!(e.contains("refused"), "{e}");
}

#[test]
fn a_process_that_dies_before_its_socket_exists_is_reported_at_once() {
    let d = Dir::new("dies");
    let cookie = Cookie::random().unwrap();
    let mut child = std::process::Command::new("/bin/sleep")
        .arg("0.1")
        .spawn()
        .unwrap();
    let fd = pidfd_of(child.id()).expect("this kernel has pidfds");
    let t = Instant::now();
    let mut alive = || true; // the pidfd, not this, must notice
    let e = wait_serving(
        &addr(&d.0, &cookie),
        Liveness {
            pidfd: Some(std::os::fd::AsFd::as_fd(&fd)),
            alive: &mut alive,
        },
        Duration::from_secs(20),
    )
    .unwrap_err()
    .to_string();
    let _ = child.wait();
    assert!(e.contains("exited"), "{e}");
    assert!(
        t.elapsed() < Duration::from_secs(3),
        "must not wait out the timeout: {:?}",
        t.elapsed()
    );
}

#[test]
fn without_a_pidfd_the_liveness_callback_still_notices_death() {
    let d = Dir::new("nofd");
    let cookie = Cookie::random().unwrap();
    let t = Instant::now();
    let mut calls = 0;
    let mut alive = || {
        calls += 1;
        calls < 3
    };
    let e = wait_serving(
        &addr(&d.0, &cookie),
        live_forever(&mut alive),
        Duration::from_secs(20),
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("exited"), "{e}");
    assert!(t.elapsed() < Duration::from_secs(2));
}

#[test]
fn a_server_that_never_appears_times_out_but_is_not_called_dead() {
    let d = Dir::new("never");
    let cookie = Cookie::random().unwrap();
    let t = Instant::now();
    let mut alive = || true;
    let e = wait_serving(
        &addr(&d.0, &cookie),
        live_forever(&mut alive),
        Duration::from_millis(200),
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("did not become ready"), "{e}");
    let took = t.elapsed();
    assert!(
        took >= Duration::from_millis(200) && took < Duration::from_secs(2),
        "{took:?}"
    );
}

#[test]
fn a_socket_directory_that_does_not_exist_yet_is_waited_for() {
    let d = Dir::new("nodir");
    let cookie = Cookie::random().unwrap();
    let sub = d.0.join("x11");
    let sub2 = sub.clone();
    let c2 = cookie.clone();
    let creator = thread::spawn(move || {
        thread::sleep(Duration::from_millis(60));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&sub2)
            .unwrap();
        fake_server(sub2, Duration::from_millis(20), Duration::ZERO, c2)
            .join()
            .unwrap();
    });
    let mut alive = || true;
    wait_serving(
        &addr(&sub, &cookie),
        live_forever(&mut alive),
        Duration::from_secs(10),
    )
    .unwrap();
    creator.join().unwrap();
}
