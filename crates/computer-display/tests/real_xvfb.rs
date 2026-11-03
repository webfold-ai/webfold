#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Tests against a real Xvfb started by each test (random display number, private 0700 directory,
//! fresh MIT-MAGIC-COOKIE, killed on drop).

use computer_display::x11::{
    CaptureMode, Cookie, DisplayAddr, FrameOptions, ShmPolicy, X11Frames, X11Input, XvfbOptions,
    XvfbServer,
};
use computer_display::{Damage, FrameSource, InputSink, Rect};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    ChangeWindowAttributesAux, ConnectionExt as _, CreateWindowAux, EventMask, InputFocus,
    KeyButMask, Window, WindowClass,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::COPY_DEPTH_FROM_PARENT;

struct Fixture {
    xvfb: XvfbServer,
    _dir: TempDir,
}

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> TempDir {
        let mut b = [0u8; 8];
        getrandom_fill(&mut b);
        let name = format!("cx11-test-{}-{:02x?}", std::process::id(), b)
            .replace([' ', ',', '[', ']'], "");
        let p = std::env::temp_dir().join(name);
        std::fs::DirBuilder::new().mode(0o700).create(&p).unwrap();
        TempDir(p)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn getrandom_fill(b: &mut [u8]) {
    // /dev/urandom is fine for a test directory name.
    use std::io::Read;
    std::fs::File::open("/dev/urandom")
        .unwrap()
        .read_exact(b)
        .unwrap();
}

fn fixture() -> Fixture {
    let dir = TempDir::new();
    let mut o = XvfbOptions::new(dir.0.clone());
    o.width = 640;
    o.height = 480;
    let xvfb = XvfbServer::start(o).expect("Xvfb must start");
    Fixture { xvfb, _dir: dir }
}

fn sync(conn: &RustConnection) {
    conn.get_input_focus().unwrap().reply().unwrap();
}

fn window(conn: &RustConnection, root: Window, r: Rect, color: u32, mask: EventMask) -> Window {
    let id = conn.generate_id().unwrap();
    conn.create_window(
        COPY_DEPTH_FROM_PARENT,
        id,
        root,
        r.x as i16,
        r.y as i16,
        r.w,
        r.h,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new()
            .background_pixel(color)
            .event_mask(mask)
            .override_redirect(1),
    )
    .unwrap();
    conn.map_window(id).unwrap();
    conn.flush().unwrap();
    sync(conn);
    id
}

fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("timed out waiting for {what}");
}

#[test]
fn the_cookie_is_enforced_and_tcp_is_off() {
    let fx = fixture();
    // The right cookie works.
    fx.xvfb.addr().connect().unwrap();
    // A wrong cookie is refused by the server.
    let wrong = DisplayAddr {
        cookie: Cookie::from_bytes([7u8; 16]),
        ..fx.xvfb.addr().clone()
    };
    assert!(
        wrong.connect().is_err(),
        "a connection with the wrong cookie must be refused"
    );
    // No cookie at all is refused too.
    let none = x11rb::rust_connection::RustConnection::connect_to_stream(
        x11rb::rust_connection::DefaultStream::from_unix_stream(
            std::os::unix::net::UnixStream::connect(fx.xvfb.addr().socket_path()).unwrap(),
        )
        .unwrap()
        .0,
        0,
    );
    assert!(
        none.is_err(),
        "an unauthenticated connection must be refused"
    );
    // -nolisten tcp: nothing on 6000 + display.
    let port = 6000 + fx.xvfb.addr().number;
    if port <= u32::from(u16::MAX) {
        assert!(std::net::TcpStream::connect(("127.0.0.1", port as u16)).is_err());
    }
}

#[test]
fn xauthority_file_is_private_and_well_formed() {
    let fx = fixture();
    let p = fx.xvfb.xauthority();
    let mode = std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let data = std::fs::read(p).unwrap();
    assert_eq!(&data[..2], &65535u16.to_be_bytes());
    let text = String::from_utf8_lossy(&data);
    assert!(text.contains("MIT-MAGIC-COOKIE-1"));
    assert!(text.contains(&fx.xvfb.addr().number.to_string()));
    assert!(data.ends_with(fx.xvfb.addr().cookie.expose()));
}

#[test]
fn xvfb_refuses_a_group_readable_session_dir() {
    let dir = TempDir::new();
    std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o750)).unwrap();
    let err = XvfbServer::start(XvfbOptions::new(dir.0.clone())).unwrap_err();
    assert!(err.to_string().contains("must not be accessible"), "{err}");
}

#[test]
fn drop_kills_xvfb_and_removes_its_socket() {
    let fx = fixture();
    let sock = fx.xvfb.addr().socket_path();
    let pid = fx.xvfb.pid().unwrap();
    assert!(sock.exists());
    drop(fx);
    assert!(!sock.exists(), "socket must be removed");
    assert!(
        !PathBuf::from(format!("/proc/{pid}")).exists()
            || std::fs::read_to_string(format!("/proc/{pid}/stat"))
                .map(|s| s.contains(") Z"))
                .unwrap_or(true),
        "Xvfb must be gone"
    );
}

#[test]
fn grabbed_pixels_equal_the_window_colour() {
    let fx = fixture();
    let (conn, sn) = fx.xvfb.addr().connect().unwrap();
    let root = conn.setup().roots[sn].root;
    let r = Rect {
        x: 10,
        y: 20,
        w: 100,
        h: 80,
    };
    window(&conn, root, r, 0x0033_6699, EventMask::EXPOSURE);
    let mut frames = X11Frames::connect(fx.xvfb.addr(), true).unwrap();
    assert_eq!(frames.size().unwrap(), (640, 480));
    wait_until("the window to be painted", || {
        frames
            .grab(Rect {
                x: 10,
                y: 20,
                w: 1,
                h: 1,
            })
            .unwrap()[..3]
            == [0x99, 0x66, 0x33]
    });
    let px = frames.grab(r).unwrap();
    assert_eq!(px.len(), 100 * 80 * 4);
    assert!(
        px.chunks_exact(4).all(|p| p[..3] == [0x99, 0x66, 0x33]),
        "every pixel of the window must have the window colour"
    );
    // Just outside the window the colour must differ (root background).
    let outside = frames
        .grab(Rect {
            x: 9,
            y: 20,
            w: 1,
            h: 1,
        })
        .unwrap();
    assert_ne!(outside[..3], [0x99, 0x66, 0x33]);
    // A full-screen grab has the right size and contains the window at the right place.
    let full = frames.grab(Rect::full(640, 480)).unwrap();
    assert_eq!(full.len(), 640 * 480 * 4);
    let o = (25 * 640 + 15) * 4;
    assert_eq!(full[o..o + 3], [0x99, 0x66, 0x33]);
}

#[test]
fn damage_reports_changes_and_polling_fallback_reports_unknown() {
    let fx = fixture();
    let (conn, sn) = fx.xvfb.addr().connect().unwrap();
    let root = conn.setup().roots[sn].root;
    let mut frames = X11Frames::connect(fx.xvfb.addr(), true).unwrap();
    assert!(frames.has_damage(), "Xvfb has the DAMAGE extension");
    // DAMAGE reports only what is new relative to the server-side region that is still pending
    // (initially the whole screen), and `damage()` empties that region with a request that is
    // not waited for. The window below is created on another connection, and the server does
    // not order requests across connections, so without a round trip here the map can be
    // handled before the subtract; its damage is then merged into the pending region and
    // cleared without an event. Wait for the subtract to be handled first.
    let _ = frames.damage().unwrap();
    frames.size().unwrap();
    let win = window(
        &conn,
        root,
        Rect {
            x: 200,
            y: 150,
            w: 60,
            h: 40,
        },
        0x00ff_0000,
        EventMask::EXPOSURE,
    );
    let mut seen = Vec::new();
    wait_until("damage for the new window", || {
        if let Damage::Rects(r) = frames.damage().unwrap() {
            seen.extend(r);
        }
        seen.iter()
            .any(|r| r.x <= 200 && r.y <= 150 && r.right() >= 260 && r.bottom() >= 190)
    });
    // Quiet again: nothing changes, damage says so.
    std::thread::sleep(Duration::from_millis(100));
    let _ = frames.damage().unwrap();
    assert_eq!(frames.damage().unwrap(), Damage::None);
    // Repaint a corner of the window: damage covers it, and not the whole screen.
    conn.change_window_attributes(
        win,
        &ChangeWindowAttributesAux::new().background_pixel(0x0000_ff00),
    )
    .unwrap();
    conn.clear_area(false, win, 0, 0, 10, 10).unwrap();
    conn.flush().unwrap();
    sync(&conn);
    let mut got = Vec::new();
    wait_until("damage for the repaint", || {
        if let Damage::Rects(r) = frames.damage().unwrap() {
            got.extend(r);
        }
        !got.is_empty()
    });
    assert!(got.iter().all(|r| r.area() < 640 * 480 / 4), "{got:?}");
    assert!(
        got.iter()
            .any(|r| r.x <= 205 && r.y <= 155 && r.right() > 205 && r.bottom() > 155),
        "{got:?}"
    );
    let px = frames
        .grab(Rect {
            x: 200,
            y: 150,
            w: 1,
            h: 1,
        })
        .unwrap();
    assert_eq!(px[..3], [0x00, 0xff, 0x00]);

    let mut polling = X11Frames::connect(fx.xvfb.addr(), false).unwrap();
    assert!(!polling.has_damage());
    assert_eq!(polling.damage().unwrap(), Damage::Unknown);
}

/// True when the descriptor becomes readable within `within`.
fn readable_within(fd: &std::os::fd::OwnedFd, within: Duration) -> bool {
    use rustix::event::{poll, PollFd, PollFlags};
    use rustix::fs::Timespec;
    let mut fds = [PollFd::new(fd, PollFlags::IN)];
    let timeout = Timespec {
        tv_sec: i64::try_from(within.as_secs()).unwrap_or(i64::MAX),
        tv_nsec: i64::from(within.subsec_nanos()),
    };
    poll(&mut fds, Some(&timeout)).is_ok_and(|n| n > 0)
}

#[test]
fn the_wake_descriptor_is_readable_exactly_when_the_server_has_news() {
    let fx = fixture();
    let (conn, sn) = fx.xvfb.addr().connect().unwrap();
    let root = conn.setup().roots[sn].root;
    let mut frames = X11Frames::connect(fx.xvfb.addr(), true).unwrap();
    let fd = frames
        .wake_fd()
        .expect("a DAMAGE source offers a wake descriptor");
    // The first answer is the whole screen; after it the connection is quiet.
    wait_until("the initial damage", || {
        matches!(frames.damage().unwrap(), Damage::Rects(_))
    });
    frames.size().unwrap(); // the subtract is handled before anything below
    while frames.damage().unwrap() != Damage::None {}
    assert!(
        !readable_within(&fd, Duration::from_millis(100)),
        "nothing happened, nothing to read"
    );
    // A window appears on another connection: the descriptor becomes readable by itself.
    window(
        &conn,
        root,
        Rect {
            x: 50,
            y: 60,
            w: 30,
            h: 20,
        },
        0x0012_3456,
        EventMask::EXPOSURE,
    );
    assert!(
        readable_within(&fd, Duration::from_secs(2)),
        "damage must wake the descriptor"
    );
    let mut seen = Vec::new();
    wait_until("the damage itself", || {
        if let Damage::Rects(r) = frames.damage().unwrap() {
            seen.extend(r);
        }
        !seen.is_empty()
    });
    // A source built without DAMAGE offers nothing to wait on.
    let polling = X11Frames::connect(fx.xvfb.addr(), false).unwrap();
    assert!(polling.wake_fd().is_none());
}

#[test]
fn grabbing_several_rectangles_at_once_equals_grabbing_them_one_by_one() {
    let fx = fixture();
    let (conn, sn) = fx.xvfb.addr().connect().unwrap();
    let root = conn.setup().roots[sn].root;
    for (i, r) in [
        Rect {
            x: 0,
            y: 0,
            w: 100,
            h: 100,
        },
        Rect {
            x: 300,
            y: 200,
            w: 50,
            h: 70,
        },
    ]
    .into_iter()
    .enumerate()
    {
        window(
            &conn,
            root,
            r,
            0x0010_2030 * (i as u32 + 1),
            EventMask::EXPOSURE,
        );
    }
    let mut frames = X11Frames::connect(fx.xvfb.addr(), true).unwrap();
    let rects = [
        Rect {
            x: 10,
            y: 10,
            w: 20,
            h: 5,
        },
        Rect {
            x: 290,
            y: 190,
            w: 70,
            h: 90,
        },
        Rect {
            x: 600,
            y: 400,
            w: 40,
            h: 80,
        },
    ];
    // Paint is asynchronous: wait for the windows before comparing.
    wait_until("the windows to be painted", || {
        frames.grab(rects[0]).unwrap()[..3] != [0, 0, 0]
            && frames
                .grab(Rect {
                    x: 310,
                    y: 210,
                    w: 1,
                    h: 1,
                })
                .unwrap()[..3]
                != [0, 0, 0]
    });
    let mut together = Vec::new();
    frames.grab_regions(&rects, &mut together).unwrap();
    let mut one_by_one = Vec::new();
    for r in rects {
        one_by_one.extend(frames.grab(r).unwrap());
    }
    assert_eq!(
        together.len(),
        rects.iter().map(|r| r.area() * 4).sum::<usize>()
    );
    assert_eq!(together, one_by_one);
    // A single rectangle and an empty list behave too.
    let mut one = vec![1, 2, 3];
    frames.grab_regions(&rects[..1], &mut one).unwrap();
    assert_eq!(one, frames.grab(rects[0]).unwrap());
    frames.grab_regions(&[], &mut one).unwrap();
    assert!(one.is_empty());
}

fn frames_with(fx: &Fixture, shm: ShmPolicy) -> Result<X11Frames, computer_display::x11::X11Error> {
    X11Frames::connect_with(fx.xvfb.addr(), FrameOptions { damage: true, shm })
}

#[test]
fn shared_memory_capture_is_a_visible_choice_and_returns_the_same_pixels() {
    let fx = fixture();
    let (conn, sn) = fx.xvfb.addr().connect().unwrap();
    let root = conn.setup().roots[sn].root;
    window(
        &conn,
        root,
        Rect {
            x: 30,
            y: 40,
            w: 200,
            h: 100,
        },
        0x0040_80c0,
        EventMask::EXPOSURE,
    );
    let mut plain = frames_with(&fx, ShmPolicy::Off).unwrap();
    assert_eq!(plain.capture_mode(), CaptureMode::GetImage);
    // `Required` either gives shared memory or says why not; `Auto` then agrees with it.
    let mut shm = match frames_with(&fx, ShmPolicy::Required) {
        Ok(f) => {
            assert_eq!(f.capture_mode(), CaptureMode::Shm);
            assert_eq!(
                frames_with(&fx, ShmPolicy::Auto).unwrap().capture_mode(),
                CaptureMode::Shm
            );
            f
        }
        Err(e) => {
            assert!(e.to_string().contains("MIT-SHM"), "{e}");
            let auto = frames_with(&fx, ShmPolicy::Auto).unwrap();
            assert_eq!(auto.capture_mode(), CaptureMode::GetImage);
            auto
        }
    };
    wait_until("the window to be painted", || {
        plain
            .grab(Rect {
                x: 31,
                y: 41,
                w: 1,
                h: 1,
            })
            .unwrap()[..3]
            == [0xc0, 0x80, 0x40]
    });
    // Whole screen, a window, and an odd-sized rectangle straddling the window's edge.
    for r in [
        Rect::full(640, 480),
        Rect {
            x: 30,
            y: 40,
            w: 200,
            h: 100,
        },
        Rect {
            x: 211,
            y: 97,
            w: 53,
            h: 61,
        },
        Rect {
            x: 639,
            y: 479,
            w: 1,
            h: 1,
        },
    ] {
        assert_eq!(plain.grab(r).unwrap(), shm.grab(r).unwrap(), "{r:?}");
    }
    // Several rectangles in one call, then a single one: the buffer is reused and resized.
    let rects = [
        Rect {
            x: 0,
            y: 0,
            w: 300,
            h: 200,
        },
        Rect {
            x: 100,
            y: 300,
            w: 50,
            h: 50,
        },
    ];
    let (mut a, mut b) = (Vec::new(), Vec::new());
    plain.grab_regions(&rects, &mut a).unwrap();
    shm.grab_regions(&rects, &mut b).unwrap();
    assert_eq!(a, b);
    shm.grab_regions(&rects[1..], &mut b).unwrap();
    plain.grab_regions(&rects[1..], &mut a).unwrap();
    assert_eq!(a, b);
    assert_eq!(b.len(), 50 * 50 * 4);
}

/// Prints what each capture path costs. Run with `-- --ignored --nocapture`.
#[test]
#[ignore = "measurement"]
fn measure_capture_paths() {
    let fx = fixture();
    let mut plain = frames_with(&fx, ShmPolicy::Off).unwrap();
    let mut shm = frames_with(&fx, ShmPolicy::Required).unwrap();
    eprintln!(
        "capture cost per call (release build is the one to quote), median / p90 in microseconds"
    );
    for (name, r) in [
        (
            "16x16",
            Rect {
                x: 100,
                y: 100,
                w: 16,
                h: 16,
            },
        ),
        (
            "64x64",
            Rect {
                x: 100,
                y: 100,
                w: 64,
                h: 64,
            },
        ),
        (
            "300x200",
            Rect {
                x: 0,
                y: 0,
                w: 300,
                h: 200,
            },
        ),
        ("640x480", Rect::full(640, 480)),
    ] {
        for (label, f) in [("GetImage", &mut plain), ("MIT-SHM ", &mut shm)] {
            let mut buf = Vec::new();
            let mut t = Vec::new();
            for i in 0..600 {
                let t0 = Instant::now();
                f.grab_regions(&[r], &mut buf).unwrap();
                if i >= 100 {
                    t.push(t0.elapsed().as_secs_f64() * 1e6);
                }
            }
            t.sort_by(|a, b| a.total_cmp(b));
            eprintln!(
                "  {name:>8} {label}: {:>8.1} / {:>8.1}",
                t[t.len() / 2],
                t[t.len() * 9 / 10]
            );
        }
    }
}

#[test]
fn a_change_merged_into_the_pending_region_is_still_seen_by_the_next_grab() {
    // The first `damage()` on a fresh connection reports the whole screen. A change that the
    // server handles while that region is still pending adds no event of its own and is cleared
    // by the subtract, so correctness rests on the caller grabbing after `damage()` returns.
    let fx = fixture();
    let (conn, sn) = fx.xvfb.addr().connect().unwrap();
    let root = conn.setup().roots[sn].root;
    let mut frames = X11Frames::connect(fx.xvfb.addr(), true).unwrap();
    assert!(frames.has_damage());
    let r = Rect {
        x: 200,
        y: 150,
        w: 60,
        h: 40,
    };
    window(&conn, root, r, 0x00ff_0000, EventMask::EXPOSURE);
    let first = frames.damage().unwrap();
    assert!(
        matches!(&first, Damage::Rects(rs) if rs.iter().any(|d| d.x == 0 && d.y == 0 && d.w >= 640 && d.h >= 480)),
        "{first:?}"
    );
    assert_eq!(frames.damage().unwrap(), Damage::None);
    let px = frames.grab(r).unwrap();
    assert!(
        px.chunks_exact(4).all(|p| p[..3] == [0x00, 0x00, 0xff]),
        "the grab after damage() must show the window"
    );
}

// ---- input ---------------------------------------------------------------------------------

#[derive(Debug, PartialEq, Clone, Copy)]
enum Ev {
    Key {
        down: bool,
        keysym: u32,
        shift: bool,
    },
    Button {
        down: bool,
        button: u8,
        x: i16,
        y: i16,
    },
}

struct Listener {
    conn: RustConnection,
}

impl Listener {
    fn new(fx: &Fixture) -> Listener {
        let (conn, sn) = fx.xvfb.addr().connect().unwrap();
        let root = conn.setup().roots[sn].root;
        let win = window(
            &conn,
            root,
            Rect {
                x: 0,
                y: 0,
                w: 400,
                h: 300,
            },
            0x0011_2233,
            EventMask::KEY_PRESS
                | EventMask::KEY_RELEASE
                | EventMask::BUTTON_PRESS
                | EventMask::BUTTON_RELEASE,
        );
        conn.set_input_focus(InputFocus::POINTER_ROOT, win, x11rb::CURRENT_TIME)
            .unwrap();
        conn.flush().unwrap();
        sync(&conn);
        Listener { conn }
    }

    fn keysym(&self, keycode: u8, shifted: bool) -> u32 {
        let setup = self.conn.setup();
        let m = self
            .conn
            .get_keyboard_mapping(setup.min_keycode, setup.max_keycode - setup.min_keycode + 1)
            .unwrap()
            .reply()
            .unwrap();
        let per = usize::from(m.keysyms_per_keycode);
        let row = usize::from(keycode - setup.min_keycode) * per;
        let (plain, up) = (m.keysyms[row], m.keysyms[row + 1]);
        if shifted && up != 0 {
            up
        } else {
            plain
        }
    }

    /// Collects exactly `n` events (waiting up to 5s) and asserts no more arrive.
    fn events(&self, n: usize) -> Vec<Ev> {
        let mut out = Vec::new();
        let end = Instant::now() + Duration::from_secs(5);
        while out.len() < n && Instant::now() < end {
            match self.conn.poll_for_event().unwrap() {
                Some(e) => {
                    if let Some(ev) = self.convert(e) {
                        out.push(ev);
                    }
                }
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        std::thread::sleep(Duration::from_millis(120));
        while let Some(e) = self.conn.poll_for_event().unwrap() {
            if let Some(ev) = self.convert(e) {
                out.push(ev);
            }
        }
        assert_eq!(out.len(), n, "wrong number of events: {out:?}");
        out
    }

    fn convert(&self, e: Event) -> Option<Ev> {
        match e {
            Event::KeyPress(k) | Event::KeyRelease(k) => {
                let down = k.response_type & 0x7f == 2;
                let shift = k.state.contains(KeyButMask::SHIFT);
                // For a Shift key press itself, the state is the state before the press.
                Some(Ev::Key {
                    down,
                    keysym: self.keysym(k.detail, shift),
                    shift,
                })
            }
            Event::ButtonPress(b) | Event::ButtonRelease(b) => Some(Ev::Button {
                down: b.response_type & 0x7f == 4,
                button: b.detail,
                x: b.event_x,
                y: b.event_y,
            }),
            _ => None,
        }
    }
}

const SHIFT_L: u32 = 0xffe1;

fn key(down: bool, keysym: u32, shift: bool) -> Ev {
    Ev::Key {
        down,
        keysym,
        shift,
    }
}

fn button(down: bool, button: u8, x: i16, y: i16) -> Ev {
    Ev::Button { down, button, x, y }
}

#[test]
fn pointer_events_arrive_with_the_right_coordinates_and_buttons() {
    let fx = fixture();
    let l = Listener::new(&fx);
    let mut input = X11Input::connect(fx.xvfb.addr()).unwrap();
    input.pointer(0, 50, 60).unwrap(); // motion only
    input.pointer(0b001, 50, 60).unwrap(); // left down
    input.pointer(0b000, 50, 60).unwrap(); // left up
    input.pointer(0b100, 120, 90).unwrap(); // move, right down
    input.pointer(0b000, 120, 90).unwrap();
    input.pointer(0b1000, 120, 90).unwrap(); // wheel up = button 4
    input.pointer(0b0000, 120, 90).unwrap();
    assert_eq!(
        l.events(6),
        vec![
            button(true, 1, 50, 60),
            button(false, 1, 50, 60),
            button(true, 3, 120, 90),
            button(false, 3, 120, 90),
            button(true, 4, 120, 90),
            button(false, 4, 120, 90),
        ]
    );
    // Coordinates beyond the screen are clamped, not an error.
    input.pointer(0b001, 60000, 60000).unwrap();
    input.pointer(0, 60000, 60000).unwrap();
}

#[test]
fn plain_keys_and_shift_states_arrive_as_the_right_keysyms() {
    let fx = fixture();
    let l = Listener::new(&fx);
    let mut input = X11Input::connect(fx.xvfb.addr()).unwrap();
    // 'a' unshifted.
    input.key(true, 0x61).unwrap();
    input.key(false, 0x61).unwrap();
    assert_eq!(
        l.events(2),
        vec![key(true, 0x61, false), key(false, 0x61, false)]
    );

    // 'A' with no Shift pressed by the client: a temporary Shift is wrapped around it.
    input.key(true, 0x41).unwrap();
    input.key(false, 0x41).unwrap();
    assert_eq!(
        l.events(4),
        vec![
            key(true, SHIFT_L, false),
            key(true, 0x41, true),
            key(false, 0x41, true),
            key(false, SHIFT_L, true),
        ]
    );

    // The client presses Shift itself and then sends '!' (a shifted keysym): no extra Shift.
    input.key(true, SHIFT_L).unwrap();
    input.key(true, 0x21).unwrap();
    input.key(false, 0x21).unwrap();
    input.key(false, SHIFT_L).unwrap();
    assert_eq!(
        l.events(4),
        vec![
            key(true, SHIFT_L, false),
            key(true, 0x21, true),
            key(false, 0x21, true),
            key(false, SHIFT_L, true),
        ]
    );

    // Shift held but the client sends the unshifted keysym '1': Shift is lifted for the stroke
    // and put back afterwards.
    input.key(true, SHIFT_L).unwrap();
    input.key(true, 0x31).unwrap();
    input.key(false, 0x31).unwrap();
    input.key(false, SHIFT_L).unwrap();
    assert_eq!(
        l.events(6),
        vec![
            key(true, SHIFT_L, false),
            key(false, SHIFT_L, true),
            key(true, 0x31, false),
            key(false, 0x31, false),
            key(true, SHIFT_L, false),
            key(false, SHIFT_L, true),
        ]
    );
}

#[test]
fn function_keys_do_not_disturb_modifiers() {
    let fx = fixture();
    let l = Listener::new(&fx);
    let mut input = X11Input::connect(fx.xvfb.addr()).unwrap();
    // Shift+Tab must stay Shift+Tab: Tab (0xff09) is not a character key.
    input.key(true, SHIFT_L).unwrap();
    input.key(true, 0xff09).unwrap();
    input.key(false, 0xff09).unwrap();
    input.key(false, SHIFT_L).unwrap();
    let ev = l.events(4);
    // With Shift held the Tab keycode yields ISO_Left_Tab (0xfe20): that is X11's own Shift+Tab,
    // and it proves Shift stayed down for the stroke.
    assert_eq!(
        ev[1],
        Ev::Key {
            down: true,
            keysym: 0xfe20,
            shift: true
        }
    );
    assert_eq!(
        ev[2],
        Ev::Key {
            down: false,
            keysym: 0xfe20,
            shift: true
        }
    );
}

#[test]
fn a_keysym_missing_from_the_layout_uses_a_spare_keycode() {
    let fx = fixture();
    let l = Listener::new(&fx);
    let mut input = X11Input::connect(fx.xvfb.addr()).unwrap();
    input.key(true, 0x20ac).unwrap(); // EuroSign is not on the default US layout
    let down = l.events(1);
    assert_eq!(down, vec![key(true, 0x20ac, false)]);
    input.key(false, 0x20ac).unwrap();
    assert_eq!(l.events(1), vec![key(false, 0x20ac, false)]);
}

#[test]
fn release_all_releases_every_held_key_and_button() {
    let fx = fixture();
    let l = Listener::new(&fx);
    let mut input = X11Input::connect(fx.xvfb.addr()).unwrap();
    input.pointer(0b001, 10, 10).unwrap();
    input.key(true, SHIFT_L).unwrap();
    input.key(true, 0x41).unwrap();
    assert_eq!(l.events(3).len(), 3);
    input.release_all();
    let ev = l.events(3);
    // Keys come up in reverse order of pressing, then the button.
    assert_eq!(
        ev[0],
        Ev::Key {
            down: false,
            keysym: 0x41,
            shift: true
        }
    );
    assert_eq!(
        ev[1],
        Ev::Key {
            down: false,
            keysym: SHIFT_L,
            shift: true
        }
    );
    assert_eq!(ev[2], button(false, 1, 10, 10));
    // A second call is a no-op.
    input.release_all();
    assert_eq!(l.events(0), vec![]);
}

#[test]
fn releasing_a_key_that_was_never_pressed_is_ignored() {
    let fx = fixture();
    let l = Listener::new(&fx);
    let mut input = X11Input::connect(fx.xvfb.addr()).unwrap();
    input.key(false, 0x61).unwrap();
    assert_eq!(l.events(0), vec![]);
}

#[test]
fn xvfb_is_started_with_nolisten_tcp_and_the_private_auth_file() {
    // This Xvfb build may already default to no TCP, so the port probe alone proves little: check
    // the flags we actually passed.
    let fx = fixture();
    let raw = std::fs::read(format!("/proc/{}/cmdline", fx.xvfb.pid().unwrap())).unwrap();
    let args: Vec<String> = raw
        .split(|b| *b == 0)
        .map(|a| String::from_utf8_lossy(a).into_owned())
        .collect();
    let pos = args
        .iter()
        .position(|a| a == "-nolisten")
        .expect("-nolisten");
    assert_eq!(args[pos + 1], "tcp");
    let auth = args.iter().position(|a| a == "-auth").expect("-auth");
    assert_eq!(
        std::path::Path::new(&args[auth + 1]),
        fx.xvfb.xauthority().as_path()
    );
}

#[test]
fn display_numbers_that_break_client_libraries_are_refused() {
    let dir = TempDir::new();
    let mut o = XvfbOptions::new(dir.0.clone());
    o.display_range = 59_000..=60_000;
    let err = XvfbServer::start(o).unwrap_err();
    assert!(err.to_string().contains("59535"), "{err}");
}
