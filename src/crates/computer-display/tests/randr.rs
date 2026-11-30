#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Resizing a real Xvfb at run time: size, refresh, physical size, events, capture and input
//! across a resize, and the limits.

use computer_display::x11::{
    dpi_for, DisplayError, X11Display, X11Frames, X11Input, XvfbOptions, XvfbServer, MAX_MODES,
};
use computer_display::{Damage, FrameSource, InputSink, Rect};
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::ConnectionExt as _;
use x11rb::wrapper::ConnectionExt as _;

struct Fx {
    xvfb: XvfbServer,
    dir: PathBuf,
}

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn start(w: u16, h: u16, max: Option<(u16, u16)>) -> Fx {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "cx11-randr-{}-{}",
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let mut o = XvfbOptions::new(dir.clone());
    o.width = w;
    o.height = h;
    o.max_size = max;
    let xvfb = XvfbServer::start(o).expect("Xvfb must start");
    Fx { xvfb, dir }
}

fn geometry(fx: &Fx) -> (u16, u16) {
    let (c, sn) = fx.xvfb.addr().connect().unwrap();
    let root = c.setup().roots[sn].root;
    let g = c.get_geometry(root).unwrap().reply().unwrap();
    (g.width, g.height)
}

#[test]
fn starts_at_the_requested_size_even_when_the_maximum_is_larger() {
    let fx = start(640, 480, Some((1920, 1080)));
    assert_eq!(geometry(&fx), (640, 480));
    assert_eq!(fx.xvfb.size(), (640, 480));
    assert_eq!(fx.xvfb.max_size(), (1920, 1080));
    let d = fx.xvfb.display_control().unwrap();
    let s = d.state().unwrap();
    assert_eq!((s.width, s.height), (640, 480));
    assert_eq!(s.max_size, (1920, 1080));
    assert_eq!(s.refresh_mhz, 60_000);
    // The initial size is also the physical size at 96 dpi.
    assert_eq!(dpi_for(640, s.width_mm), 96);
}

#[test]
fn without_a_maximum_the_start_size_is_the_maximum() {
    let fx = start(640, 480, None);
    let mut d = fx.xvfb.display_control().unwrap();
    assert_eq!(d.state().unwrap().max_size, (640, 480));
    assert!(matches!(
        d.set_geometry(641, 480, 60, 96),
        Err(DisplayError::OutOfRange(_))
    ));
    assert_eq!(geometry(&fx), (640, 480));
}

#[test]
fn resizes_to_every_shape_a_viewer_can_ask_for_and_back() {
    let fx = start(1280, 800, Some((2560, 2560)));
    let mut d = fx.xvfb.display_control().unwrap();
    for (w, h) in [
        (390u16, 844u16),
        (844, 390),
        (412, 915),
        (1920, 1080),
        (1080, 2560),
        (2560, 1440),
        (200, 200),
        (1280, 800),
        (2560, 2560),
        (1, 1),
    ] {
        let s = d.set_geometry(w, h, 60, 96).unwrap();
        assert_eq!((s.width, s.height), (w, h));
        assert_eq!(geometry(&fx), (w, h), "{w}x{h}");
    }
}

#[test]
fn impossible_requests_fail_before_anything_changes() {
    let fx = start(800, 600, Some((1024, 768)));
    let mut d = fx.xvfb.display_control().unwrap();
    for (w, h, hz, dpi) in [
        (0u16, 600u16, 60u32, 96u32),
        (800, 0, 60, 96),
        (1025, 600, 60, 96),
        (800, 769, 60, 96),
        (u16::MAX, u16::MAX, 60, 96),
        (800, 600, 0, 96),
        (800, 600, 9, 96),
        (800, 600, 241, 96),
        (800, 600, u32::MAX, 96),
        (800, 600, 60, 0),
        (800, 600, 60, 47),
        (800, 600, 60, 481),
        (800, 600, 60, u32::MAX),
    ] {
        let r = d.set_geometry(w, h, hz, dpi);
        assert!(
            matches!(r, Err(DisplayError::OutOfRange(_))),
            "{w}x{h}@{hz} {dpi}dpi -> {r:?}"
        );
        assert_eq!(
            geometry(&fx),
            (800, 600),
            "{w}x{h}@{hz} {dpi}dpi changed the screen"
        );
    }
}

#[test]
fn refresh_rate_and_physical_size_follow_the_request() {
    let fx = start(1280, 800, Some((1920, 1200)));
    let mut d = fx.xvfb.display_control().unwrap();
    let s = d.set_geometry(1280, 800, 144, 192).unwrap();
    assert_eq!(s.refresh_mhz, 144_000);
    assert_eq!(dpi_for(1280, s.width_mm), 192);
    assert_eq!(dpi_for(800, s.height_mm), 192);
    // Changing only the resolution keeps size and refresh.
    let s = d.set_dpi(120).unwrap();
    assert_eq!((s.width, s.height, s.refresh_mhz), (1280, 800, 144_000));
    assert_eq!(dpi_for(1280, s.width_mm), 120);
    assert!(d.set_dpi(10).is_err());
    // xdpyinfo reports what the core protocol says.
    let (c, sn) = fx.xvfb.addr().connect().unwrap();
    let scr = &c.setup().roots[sn];
    // (This connection was opened after the change, so its setup data has the new size.)
    assert_eq!(u32::from(scr.width_in_millimeters), s.width_mm);
    assert_eq!(u32::from(scr.height_in_millimeters), s.height_mm);
}

#[test]
fn xft_dpi_is_written_and_other_resources_survive() {
    let fx = start(640, 480, None);
    let mut d = fx.xvfb.display_control().unwrap();
    assert_eq!(d.xft_dpi().unwrap(), None);
    d.set_xft_dpi(144).unwrap();
    assert_eq!(d.xft_dpi().unwrap(), Some(144));
    // Someone else's line is kept, and a second write replaces only ours.
    let (c, sn) = fx.xvfb.addr().connect().unwrap();
    let root = c.setup().roots[sn].root;
    let atom = c
        .intern_atom(false, b"RESOURCE_MANAGER")
        .unwrap()
        .reply()
        .unwrap()
        .atom;
    let cur = c
        .get_property(
            false,
            root,
            atom,
            x11rb::protocol::xproto::AtomEnum::STRING,
            0,
            4096,
        )
        .unwrap()
        .reply()
        .unwrap();
    let mut text = String::from_utf8(cur.value).unwrap();
    text.push_str("URxvt.font:\tmono\n");
    c.change_property8(
        x11rb::protocol::xproto::PropMode::REPLACE,
        root,
        atom,
        x11rb::protocol::xproto::AtomEnum::STRING,
        text.as_bytes(),
    )
    .unwrap()
    .check()
    .unwrap();
    d.set_xft_dpi(192).unwrap();
    assert_eq!(d.xft_dpi().unwrap(), Some(192));
    let cur = c
        .get_property(
            false,
            root,
            atom,
            x11rb::protocol::xproto::AtomEnum::STRING,
            0,
            4096,
        )
        .unwrap()
        .reply()
        .unwrap();
    let text = String::from_utf8(cur.value).unwrap();
    assert!(text.contains("URxvt.font:\tmono"), "{text:?}");
    assert_eq!(text.matches("Xft.dpi").count(), 1, "{text:?}");
    assert!(d.set_xft_dpi(5).is_err());
}

#[test]
fn the_mode_list_does_not_grow_without_bound() {
    let fx = start(1024, 768, Some((1280, 1024)));
    let mut d = fx.xvfb.display_control().unwrap();
    for i in 0..60u16 {
        d.set_geometry(300 + i * 13, 300 + i * 7, 60, 96).unwrap();
    }
    let (c, sn) = fx.xvfb.addr().connect().unwrap();
    let root = c.setup().roots[sn].root;
    let res = c
        .randr_get_screen_resources_current(root)
        .unwrap()
        .reply()
        .unwrap();
    assert!(
        res.modes.len() <= MAX_MODES + 3,
        "{} modes after 60 sizes",
        res.modes.len()
    );
    assert_eq!(geometry(&fx), (300 + 59 * 13, 300 + 59 * 7));
}

#[test]
fn frames_notice_the_resize_and_capture_the_new_geometry() {
    let fx = start(640, 480, Some((1280, 1024)));
    let mut frames = X11Frames::connect(fx.xvfb.addr(), true).unwrap();
    assert_eq!(frames.size().unwrap(), (640, 480));
    let e0 = frames.epoch();
    let mut d = fx.xvfb.display_control().unwrap();
    d.set_geometry(1000, 700, 60, 96).unwrap();
    // The notification is on the connection by the time the request has been answered.
    let deadline = Instant::now() + Duration::from_secs(2);
    while frames.epoch() == e0 {
        assert!(Instant::now() < deadline, "no resize notification");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(frames.size().unwrap(), (1000, 700));
    // The damage answer after a resize is "everything", never rectangles of the old geometry.
    assert_eq!(frames.damage().unwrap(), Damage::Unknown);
    let px = frames.grab(Rect::full(1000, 700)).unwrap();
    assert_eq!(px.len(), 1000 * 700 * 4);
    // A grab of the old geometry's far corner after shrinking is an error, not garbage.
    d.set_geometry(400, 300, 60, 96).unwrap();
    assert!(frames.grab(Rect::full(1000, 700)).is_err());
    assert_eq!(frames.size().unwrap(), (400, 300));
    let px = frames.grab(Rect::full(400, 300)).unwrap();
    assert_eq!(px.len(), 400 * 300 * 4);
}

#[test]
fn a_geometry_change_wakes_the_wake_descriptor() {
    let fx = start(640, 480, Some((800, 600)));
    let mut frames = X11Frames::connect(fx.xvfb.addr(), true).unwrap();
    let fd = frames.wake_fd().expect("damage gives a wake descriptor");
    // Drain whatever the connection setup left.
    let _ = frames.damage().unwrap();
    let mut d = fx.xvfb.display_control().unwrap();
    d.set_geometry(500, 400, 60, 96).unwrap();
    let pfd = rustix::event::PollFd::new(&fd, rustix::event::PollFlags::IN);
    let mut fds = [pfd];
    let n = rustix::event::poll(
        &mut fds,
        Some(&rustix::event::Timespec {
            tv_sec: 2,
            tv_nsec: 0,
        }),
    )
    .unwrap();
    assert_eq!(n, 1, "the descriptor must become readable on a resize");
}

#[test]
fn pointer_events_stay_inside_the_screen_after_a_shrink_and_a_grow() {
    let fx = start(800, 600, Some((1600, 1200)));
    let mut input = X11Input::connect(fx.xvfb.addr()).unwrap();
    let mut d = fx.xvfb.display_control().unwrap();
    let (c, sn) = fx.xvfb.addr().connect().unwrap();
    let root = c.setup().roots[sn].root;
    let at = |c: &x11rb::rust_connection::RustConnection| {
        let p = c.query_pointer(root).unwrap().reply().unwrap();
        (p.root_x, p.root_y)
    };
    input.pointer(0, 799, 599).unwrap();
    c.get_input_focus().unwrap().reply().unwrap();
    assert_eq!(at(&c), (799, 599));
    d.set_geometry(400, 300, 60, 96).unwrap();
    std::thread::sleep(Duration::from_millis(60));
    input.pointer(0, 799, 599).unwrap();
    c.get_input_focus().unwrap().reply().unwrap();
    assert_eq!(at(&c), (399, 299), "clamped to the new, smaller screen");
    assert_eq!(input.screen_size(), (400, 300));
    d.set_geometry(1600, 1200, 60, 96).unwrap();
    std::thread::sleep(Duration::from_millis(60));
    input.pointer(0, 1599, 1199).unwrap();
    c.get_input_focus().unwrap().reply().unwrap();
    assert_eq!(at(&c), (1599, 1199), "the grown screen is reachable");
    assert_eq!(input.screen_size(), (1600, 1200));
    // Absurd coordinates are clamped, never passed through.
    input.pointer(0, u16::MAX, u16::MAX).unwrap();
    c.get_input_focus().unwrap().reply().unwrap();
    assert_eq!(at(&c), (1599, 1199));
}

#[test]
fn timing_of_a_resize_is_reported() {
    let fx = start(1280, 800, Some((2560, 1600)));
    let mut d: X11Display = fx.xvfb.display_control().unwrap();
    let mut worst = Duration::ZERO;
    let mut total = Duration::ZERO;
    let sizes = [
        (1920u16, 1080u16),
        (390, 844),
        (844, 390),
        (2560, 1440),
        (1280, 800),
    ];
    let n = 25;
    for i in 0..n {
        let (w, h) = sizes[i % sizes.len()];
        let t = Instant::now();
        d.set_geometry(w, h, 60, 96).unwrap();
        let took = t.elapsed();
        worst = worst.max(took);
        total += took;
    }
    println!(
        "RANDR resize: mean {:?}, worst {:?} over {n} resizes",
        total / n as u32,
        worst
    );
    assert!(
        worst < Duration::from_millis(500),
        "a resize took {worst:?}"
    );
}
