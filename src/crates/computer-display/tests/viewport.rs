#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Resizing, views, continuous updates, touch and live tuning, end to end over in-memory streams.

use computer_display::client::RfbClient;
use computer_display::{
    serve_with, Damage, DesktopControl, FrameSource, InputSink, PointerKind, Rect, ResizeDenied,
    RfbConfig, RfbError, Rotation, ServeOptions, SessionStats, SinkError, SourceError,
    StreamTuning, TouchEvent, TouchPhase, ViewSpec, ViewTransform,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{duplex, DuplexStream};
use tokio::sync::watch;
use tokio::task::JoinHandle;

struct Inner {
    w: u16,
    h: u16,
    px: Vec<u8>,
    /// One damage queue per viewer, like one DAMAGE object per X connection.
    dirty: Vec<Vec<Rect>>,
    epoch: u64,
    /// The next grab fails the way a grab outside a just-shrunk screen does.
    fail_next_grab: bool,
    /// The next grab first resizes the screen, then fails: a resize that races a capture.
    resize_on_grab: Option<(u16, u16)>,
}

struct Screen(Arc<Mutex<Inner>>, usize);

impl Clone for Screen {
    fn clone(&self) -> Self {
        let mut g = self.0.lock().unwrap();
        g.dirty.push(Vec::new());
        Screen(self.0.clone(), g.dirty.len() - 1)
    }
}

fn pattern(w: u16, h: u16, salt: u8) -> Vec<u8> {
    let mut px = vec![0u8; usize::from(w) * usize::from(h) * 4];
    for y in 0..usize::from(h) {
        for x in 0..usize::from(w) {
            let o = (y * usize::from(w) + x) * 4;
            px[o] = (x % 251) as u8 ^ salt;
            px[o + 1] = (y % 241) as u8;
            px[o + 2] = ((x / 3 + y / 2) % 256) as u8;
        }
    }
    px
}

impl Screen {
    fn new(w: u16, h: u16) -> Self {
        Screen(
            Arc::new(Mutex::new(Inner {
                w,
                h,
                px: pattern(w, h, 0),
                dirty: vec![Vec::new()],
                epoch: 0,
                fail_next_grab: false,
                resize_on_grab: None,
            })),
            0,
        )
    }

    fn paint(&self, r: Rect, bgr: [u8; 3]) {
        let mut g = self.0.lock().unwrap();
        let w = usize::from(g.w);
        for y in usize::from(r.y)..usize::from(r.y) + usize::from(r.h) {
            for x in usize::from(r.x)..usize::from(r.x) + usize::from(r.w) {
                let o = (y * w + x) * 4;
                g.px[o..o + 3].copy_from_slice(&bgr);
            }
        }
        for q in &mut g.dirty {
            q.push(r);
        }
    }

    /// The screen changes size, as RandR does: new contents, a new epoch, everything damaged.
    fn resize(&self, w: u16, h: u16) {
        let mut g = self.0.lock().unwrap();
        Self::resize_locked(&mut g, w, h);
    }

    fn resize_locked(g: &mut Inner, w: u16, h: u16) {
        g.w = w;
        g.h = h;
        g.px = pattern(w, h, 0x55);
        g.epoch += 1;
        for q in &mut g.dirty {
            *q = vec![Rect::full(w, h)];
        }
    }

    fn size(&self) -> (u16, u16) {
        let g = self.0.lock().unwrap();
        (g.w, g.h)
    }

    fn snapshot(&self) -> Vec<u8> {
        self.0
            .lock()
            .unwrap()
            .px
            .chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2], 0])
            .collect()
    }
}

impl FrameSource for Screen {
    fn size(&mut self) -> Result<(u16, u16), SourceError> {
        let g = self.0.lock().unwrap();
        Ok((g.w, g.h))
    }
    fn grab(&mut self, r: Rect) -> Result<Vec<u8>, SourceError> {
        let mut g = self.0.lock().unwrap();
        if let Some((w, h)) = g.resize_on_grab.take() {
            Self::resize_locked(&mut g, w, h);
            return Err(SourceError("BadMatch".into()));
        }
        if std::mem::take(&mut g.fail_next_grab) {
            return Err(SourceError("BadMatch".into()));
        }
        if r.right() > u32::from(g.w) || r.bottom() > u32::from(g.h) {
            return Err(SourceError("BadMatch: outside the screen".into()));
        }
        let w = usize::from(g.w);
        let mut out = Vec::new();
        for y in usize::from(r.y)..usize::from(r.y) + usize::from(r.h) {
            let o = (y * w + usize::from(r.x)) * 4;
            out.extend_from_slice(&g.px[o..o + usize::from(r.w) * 4]);
        }
        for p in out.chunks_exact_mut(4) {
            p[3] = 0xAB;
        }
        Ok(out)
    }
    fn damage(&mut self) -> Result<Damage, SourceError> {
        let mut g = self.0.lock().unwrap();
        let d = std::mem::take(&mut g.dirty[self.1]);
        Ok(if d.is_empty() {
            Damage::None
        } else {
            Damage::Rects(d)
        })
    }
    fn epoch(&mut self) -> u64 {
        self.0.lock().unwrap().epoch
    }
}

#[derive(Debug, PartialEq, Clone)]
enum Ev {
    Key(bool, u32),
    Pointer(u8, u16, u16),
    Touch(TouchEvent),
}

#[derive(Clone, Default)]
struct Sink {
    log: Arc<Mutex<Vec<Ev>>>,
}

impl InputSink for Sink {
    fn key(&mut self, down: bool, keysym: u32) -> Result<(), SinkError> {
        self.log.lock().unwrap().push(Ev::Key(down, keysym));
        Ok(())
    }
    fn pointer(&mut self, b: u8, x: u16, y: u16) -> Result<(), SinkError> {
        self.log.lock().unwrap().push(Ev::Pointer(b, x, y));
        Ok(())
    }
    fn touch(&mut self, ev: TouchEvent) -> Result<(), SinkError> {
        self.log.lock().unwrap().push(Ev::Touch(ev));
        Ok(())
    }
    fn release_all(&mut self) {}
}

/// Resizes the fake screen on behalf of viewers, with a ledger like the gateway's.
struct Ctl {
    screen: Screen,
    max: (u16, u16),
    delay: Duration,
    deny: Mutex<Option<ResizeDenied>>,
    calls: Mutex<Vec<(u64, u16, u16)>>,
    ledger: Mutex<(u64, Option<u64>)>,
}

impl Ctl {
    fn new(screen: &Screen) -> Arc<Ctl> {
        Arc::new(Ctl {
            screen: screen.clone(),
            max: (1600, 1200),
            delay: Duration::ZERO,
            deny: Mutex::new(None),
            calls: Mutex::new(Vec::new()),
            ledger: Mutex::new((0, None)),
        })
    }
}

impl DesktopControl for Ctl {
    fn resize(&self, viewer: u64, width: u16, height: u16) -> Result<(), ResizeDenied> {
        self.calls.lock().unwrap().push((viewer, width, height));
        std::thread::sleep(self.delay);
        if let Some(d) = *self.deny.lock().unwrap() {
            return Err(d);
        }
        if width > self.max.0 || height > self.max.1 || width < 64 || height < 64 {
            return Err(ResizeDenied::OutOfResources);
        }
        if self.screen.size() != (width, height) {
            self.screen.resize(width, height);
        }
        let mut l = self.ledger.lock().unwrap();
        l.0 += 1;
        l.1 = Some(viewer);
        Ok(())
    }
    fn last_resize(&self) -> (u64, Option<u64>) {
        *self.ledger.lock().unwrap()
    }
}

type Server = JoinHandle<Result<SessionStats, RfbError>>;

fn cfg() -> RfbConfig {
    RfbConfig {
        handshake_timeout: Duration::from_millis(1500),
        write_timeout: Duration::from_millis(1500),
        idle_timeout: Duration::from_secs(20),
        max_fps: 200,
        burst: 8,
        ..RfbConfig::default()
    }
}

async fn start(
    screen: &Screen,
    sink: &Sink,
    opts: ServeOptions,
) -> (RfbClient<DuplexStream>, Server) {
    let (a, b) = duplex(1 << 21);
    let srv = tokio::spawn(serve_with(b, screen.clone(), sink.clone(), cfg(), opts));
    let c = RfbClient::connect(a, "RFB 003.008\n").await.unwrap();
    (c, srv)
}

fn opts_with(ctl: &Arc<Ctl>, viewer: u64) -> ServeOptions {
    ServeOptions {
        viewer,
        control: Some(ctl.clone()),
        ..ServeOptions::default()
    }
}

const EXT_ENCS: &[i32] = &[16, 0, -223, -308];

async fn update(c: &mut RfbClient<DuplexStream>) -> Vec<Rect> {
    tokio::time::timeout(Duration::from_secs(5), c.read_update())
        .await
        .expect("no update within 5s")
        .unwrap()
}

/// Reads updates until the client's picture equals `want` (a request is outstanding throughout).
async fn until_equal(c: &mut RfbClient<DuplexStream>, want: &[u8], what: &str) {
    let end = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if c.fb == want {
            return;
        }
        let left = end.saturating_duration_since(tokio::time::Instant::now());
        assert!(!left.is_zero(), "{what}: the picture never became right");
        match tokio::time::timeout(left, c.read_update()).await {
            Ok(r) => {
                r.unwrap();
                let (w, h) = (c.width, c.height);
                c.request(true, Rect::full(w, h)).await.unwrap();
            }
            Err(_) => panic!("{what}: no update in time"),
        }
    }
}

// ---- ExtendedDesktopSize and SetDesktopSize ------------------------------------------------------

#[tokio::test]
async fn the_first_update_tells_the_client_it_may_resize() {
    let screen = Screen::new(200, 120);
    let (mut c, srv) = start(&screen, &Sink::default(), ServeOptions::default()).await;
    c.set_encodings(EXT_ENCS).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    assert_eq!(c.size_events, vec![(0, 0, 200, 120)]);
    // The announcement answered the request; the pixels follow the next one.
    c.request_full().await.unwrap();
    update(&mut c).await;
    assert_eq!(c.fb, screen.snapshot());
    // A client that did not ask for it hears nothing of the kind.
    let (mut c2, srv2) = start(&screen, &Sink::default(), ServeOptions::default()).await;
    c2.set_encodings(&[16, 0, -223]).await.unwrap();
    c2.request_full().await.unwrap();
    update(&mut c2).await;
    assert!(c2.size_events.is_empty());
    assert_eq!(c2.fb, screen.snapshot());
    drop((c, c2));
    srv.await.unwrap().unwrap();
    srv2.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_client_resize_is_applied_answered_and_seen_by_the_other_viewer() {
    let screen = Screen::new(200, 120);
    let ctl = Ctl::new(&screen);
    let (mut a, sa) = start(&screen, &Sink::default(), opts_with(&ctl, 1)).await;
    let (mut b, sb) = start(&screen, &Sink::default(), opts_with(&ctl, 2)).await;
    for c in [&mut a, &mut b] {
        c.set_encodings(EXT_ENCS).await.unwrap();
        c.request_full().await.unwrap();
        update(c).await; // the announcement
        c.request_full().await.unwrap();
        update(c).await; // the pixels
    }
    a.set_desktop_size(320, 240).await.unwrap();
    a.request(true, Rect::full(200, 120)).await.unwrap();
    b.request(true, Rect::full(200, 120)).await.unwrap();
    update(&mut a).await;
    update(&mut b).await;
    assert_eq!((a.width, a.height), (320, 240));
    assert_eq!((b.width, b.height), (320, 240));
    assert_eq!(
        *a.size_events.last().unwrap(),
        (1, 0, 320, 240),
        "the asker: reason 1"
    );
    assert_eq!(
        *b.size_events.last().unwrap(),
        (2, 0, 320, 240),
        "the other: reason 2"
    );
    assert_eq!(ctl.calls.lock().unwrap().as_slice(), &[(1, 320, 240)]);
    // Both end up with the new screen's pixels.
    for c in [&mut a, &mut b] {
        c.request_full().await.unwrap();
    }
    until_equal(&mut a, &screen.snapshot(), "asker").await;
    until_equal(&mut b, &screen.snapshot(), "other").await;
    drop((a, b));
    sa.await.unwrap().unwrap();
    sb.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_resize_by_the_api_is_reason_zero() {
    let screen = Screen::new(200, 120);
    let ctl = Ctl::new(&screen);
    let (mut c, srv) = start(&screen, &Sink::default(), opts_with(&ctl, 1)).await;
    c.set_encodings(EXT_ENCS).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    c.request_full().await.unwrap();
    update(&mut c).await;
    screen.resize(256, 144);
    {
        let mut l = ctl.ledger.lock().unwrap();
        l.0 += 1;
        l.1 = None;
    }
    c.request(true, Rect::full(200, 120)).await.unwrap();
    update(&mut c).await;
    assert_eq!(*c.size_events.last().unwrap(), (0, 0, 256, 144));
    drop(c);
    srv.await.unwrap().unwrap();
}

#[tokio::test]
async fn refused_and_malformed_resizes_get_the_right_status_and_change_nothing() {
    let screen = Screen::new(200, 120);
    let ctl = Ctl::new(&screen);
    let (mut c, srv) = start(&screen, &Sink::default(), opts_with(&ctl, 1)).await;
    c.set_encodings(EXT_ENCS).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    c.request_full().await.unwrap();
    update(&mut c).await;

    async fn ask(c: &mut RfbClient<DuplexStream>) -> (u16, u16, u16, u16) {
        c.request(true, Rect::full(c.width, c.height))
            .await
            .unwrap();
        update(c).await;
        *c.size_events.last().unwrap()
    }

    // Too big: the control says out of resources (2).
    c.set_desktop_size(4000, 4000).await.unwrap();
    assert_eq!(ask(&mut c).await, (1, 2, 200, 120));
    // Administratively prohibited (1).
    *ctl.deny.lock().unwrap() = Some(ResizeDenied::Prohibited);
    c.set_desktop_size(300, 200).await.unwrap();
    assert_eq!(ask(&mut c).await, (1, 1, 200, 120));
    *ctl.deny.lock().unwrap() = None;
    // Invalid layouts (3): two screens, an offset screen, a screen that is not the size asked,
    // and a size of zero. None of them reaches the control.
    let before = ctl.calls.lock().unwrap().len();
    c.set_desktop_size_layout(300, 200, &[(1, 0, 0, 150, 200), (2, 150, 0, 150, 200)])
        .await
        .unwrap();
    assert_eq!(ask(&mut c).await.1, 3);
    c.set_desktop_size_layout(300, 200, &[(1, 5, 0, 300, 200)])
        .await
        .unwrap();
    assert_eq!(ask(&mut c).await.1, 3);
    c.set_desktop_size_layout(300, 200, &[(1, 0, 0, 301, 200)])
        .await
        .unwrap();
    assert_eq!(ask(&mut c).await.1, 3);
    c.set_desktop_size(0, 200).await.unwrap();
    assert_eq!(ask(&mut c).await.1, 3);
    c.set_desktop_size_layout(300, 200, &[]).await.unwrap();
    assert_eq!(ask(&mut c).await.1, 3);
    assert_eq!(
        ctl.calls.lock().unwrap().len(),
        before,
        "malformed layouts never reach the control"
    );
    assert_eq!(screen.size(), (200, 120));
    // A request for the size it already has is a success that changes nothing.
    c.set_desktop_size(200, 120).await.unwrap();
    assert_eq!(ask(&mut c).await, (1, 0, 200, 120));
    drop(c);
    srv.await.unwrap().unwrap();

    // Without a control the answer is "prohibited".
    let (mut c, srv) = start(&screen, &Sink::default(), ServeOptions::default()).await;
    c.set_encodings(EXT_ENCS).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    c.request_full().await.unwrap();
    update(&mut c).await;
    c.set_desktop_size(300, 200).await.unwrap();
    assert_eq!(ask(&mut c).await, (1, 1, 200, 120));
    // A client that never asked for ExtendedDesktopSize may not send SetDesktopSize at all.
    let (mut d, srv_d) = start(&screen, &Sink::default(), opts_with(&ctl, 9)).await;
    d.set_encodings(&[16, 0, -223]).await.unwrap();
    d.set_desktop_size(300, 200).await.unwrap();
    assert!(matches!(srv_d.await.unwrap(), Err(RfbError::Protocol(_))));
    drop(c);
    srv.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_storm_of_resize_requests_is_coalesced_and_the_last_one_wins() {
    let screen = Screen::new(200, 120);
    let mut ctl = Ctl::new(&screen);
    Arc::get_mut(&mut ctl).unwrap().delay = Duration::from_millis(20);
    let (mut c, srv) = start(&screen, &Sink::default(), opts_with(&ctl, 1)).await;
    c.set_encodings(EXT_ENCS).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    c.request_full().await.unwrap();
    update(&mut c).await;
    let mut m = Vec::new();
    for i in 0..300u16 {
        let (w, h) = (100 + (i % 200), 100 + (i % 100));
        m.extend([251, 0]);
        m.extend(w.to_be_bytes());
        m.extend(h.to_be_bytes());
        m.extend([1, 0]);
        m.extend(1u32.to_be_bytes());
        for v in [0u16, 0, w, h] {
            m.extend(v.to_be_bytes());
        }
        m.extend(0u32.to_be_bytes());
    }
    // Final size (the last request) is 299 % 200 + 100 = 199, 299 % 100 + 100 = 199.
    c.send_raw(&m).await.unwrap();
    c.request(true, Rect::full(200, 120)).await.unwrap();
    let want = screen.size();
    let _ = want;
    let end = tokio::time::Instant::now() + Duration::from_secs(5);
    while screen.size() != (199, 199) {
        assert!(
            tokio::time::Instant::now() < end,
            "final size never reached: {:?}",
            screen.size()
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let calls = ctl.calls.lock().unwrap().len();
    assert!(
        calls < 300 / 4,
        "{calls} resizes for 300 requests: they were not coalesced"
    );
    assert!(calls >= 1);
    drop(c);
    srv.await.unwrap().unwrap();
}

#[tokio::test]
async fn resizing_under_a_live_stream_never_shows_a_torn_frame() {
    let screen = Screen::new(200, 120);
    let ctl = Ctl::new(&screen);
    let (mut c, srv) = start(&screen, &Sink::default(), opts_with(&ctl, 1)).await;
    c.set_encodings(EXT_ENCS).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    c.request_full().await.unwrap();
    update(&mut c).await;
    // A painter hammers the screen while it changes size; the client keeps one request out.
    let painter = {
        let s = screen.clone();
        tokio::spawn(async move {
            for i in 0..400u32 {
                let (w, h) = s.size();
                let r = Rect {
                    x: (i % 50) as u16,
                    y: (i % 30) as u16,
                    w: 20.min(w),
                    h: 10.min(h),
                };
                s.paint(r, [(i % 256) as u8, 7, 9]);
                if i % 37 == 0 {
                    let sizes = [(300u16, 200u16), (150, 400), (640, 360), (200, 120)];
                    let (nw, nh) = sizes[(i / 37) as usize % sizes.len()];
                    s.resize(nw, nh);
                }
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
    };
    // read_update fails on any rectangle that does not fit the framebuffer the client has, which
    // is exactly a torn frame.
    let end = tokio::time::Instant::now() + Duration::from_secs(4);
    let mut updates = 0;
    while !painter.is_finished() && tokio::time::Instant::now() < end {
        let (w, h) = (c.width, c.height);
        c.request(true, Rect::full(w, h)).await.unwrap();
        if let Ok(r) = tokio::time::timeout(Duration::from_millis(300), c.read_update()).await {
            r.expect("a torn or invalid frame");
            updates += 1;
        }
    }
    painter.await.unwrap();
    assert!(updates > 5, "{updates} updates");
    // And the picture settles on the real screen.
    let (w, h) = (c.width, c.height);
    assert_eq!((w, h), screen.size());
    c.request_full().await.unwrap();
    until_equal(&mut c, &screen.snapshot(), "after the storm").await;
    drop(c);
    srv.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_grab_that_fails_because_the_screen_changed_is_not_an_error() {
    let screen = Screen::new(200, 120);
    let (mut c, srv) = start(&screen, &Sink::default(), ServeOptions::default()).await;
    c.set_encodings(EXT_ENCS).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    c.request_full().await.unwrap();
    update(&mut c).await;
    // The screen shrinks while the next capture is in flight, and that capture fails, as a
    // ShmGetImage past the new edge would.
    screen.0.lock().unwrap().resize_on_grab = Some((100, 60));
    screen.paint(
        Rect {
            x: 150,
            y: 90,
            w: 40,
            h: 25,
        },
        [1, 2, 3],
    );
    c.request(true, Rect::full(200, 120)).await.unwrap();
    update(&mut c).await;
    assert_eq!((c.width, c.height), (100, 60));
    c.request_full().await.unwrap();
    until_equal(&mut c, &screen.snapshot(), "after the failed grab").await;
    drop(c);
    srv.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_failing_source_with_no_geometry_change_still_ends_the_connection() {
    let screen = Screen::new(100, 60);
    let (mut c, srv) = start(&screen, &Sink::default(), ServeOptions::default()).await;
    screen.0.lock().unwrap().fail_next_grab = true;
    c.request_full().await.unwrap();
    assert!(matches!(srv.await.unwrap(), Err(RfbError::Source(_))));
}

// ---- continuous updates ---------------------------------------------------------------------------

#[tokio::test]
async fn continuous_updates_flow_without_requests_and_can_be_turned_off() {
    let screen = Screen::new(160, 100);
    let (mut c, srv) = start(&screen, &Sink::default(), ServeOptions::default()).await;
    c.set_encodings(&[16, 0, -313]).await.unwrap();
    // The server says it can: EndOfContinuousUpdates arrives with the first thing it writes.
    c.enable_continuous(true, Rect::full(160, 100))
        .await
        .unwrap();
    update(&mut c).await;
    assert!(c.end_of_continuous >= 1);
    assert_eq!(c.fb, screen.snapshot());
    // No request is ever sent again; changes still arrive.
    for i in 0..5u8 {
        screen.paint(
            Rect {
                x: 10 * u16::from(i),
                y: 5,
                w: 8,
                h: 8,
            },
            [i, 1, 2],
        );
        update(&mut c).await;
        assert_eq!(c.fb, screen.snapshot());
    }
    // Turning it off is acknowledged with EndOfContinuousUpdates, and updates stop.
    let seen = c.end_of_continuous;
    c.enable_continuous(false, Rect::default()).await.unwrap();
    screen.paint(
        Rect {
            x: 0,
            y: 0,
            w: 4,
            h: 4,
        },
        [9, 9, 9],
    );
    c.request(true, Rect::full(160, 100)).await.unwrap();
    update(&mut c).await; // the one the request asked for
    assert!(c.end_of_continuous > seen);
    screen.paint(
        Rect {
            x: 50,
            y: 50,
            w: 4,
            h: 4,
        },
        [8, 8, 8],
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(300), c.read_update())
            .await
            .is_err(),
        "an update arrived with no request and continuous updates off"
    );
    drop(c);
    srv.await.unwrap().unwrap();

    // Enabling it without having asked for the pseudo-encoding ends the connection.
    let (mut c, srv) = start(&screen, &Sink::default(), ServeOptions::default()).await;
    c.set_encodings(&[16, 0]).await.unwrap();
    c.enable_continuous(true, Rect::full(160, 100))
        .await
        .unwrap();
    assert!(matches!(srv.await.unwrap(), Err(RfbError::Protocol(_))));
    drop(c);
}

#[tokio::test]
async fn continuous_updates_survive_a_resize() {
    let screen = Screen::new(160, 100);
    let (mut c, srv) = start(&screen, &Sink::default(), ServeOptions::default()).await;
    c.set_encodings(&[16, 0, -223, -308, -313]).await.unwrap();
    c.enable_continuous(true, Rect::full(160, 100))
        .await
        .unwrap();
    update(&mut c).await; // announcement or pixels
    let end = tokio::time::Instant::now() + Duration::from_secs(5);
    while c.fb != screen.snapshot() {
        assert!(tokio::time::Instant::now() < end);
        update(&mut c).await;
    }
    screen.resize(220, 130);
    let end = tokio::time::Instant::now() + Duration::from_secs(5);
    while (c.width, c.height) != (220, 130) || c.fb != screen.snapshot() {
        assert!(
            tokio::time::Instant::now() < end,
            "continuous updates stopped after the resize"
        );
        update(&mut c).await;
    }
    drop(c);
    srv.await.unwrap().unwrap();
}

// ---- views ----------------------------------------------------------------------------------------

fn expected(screen: &Screen, spec: &ViewSpec) -> (Vec<u8>, (u16, u16)) {
    let (w, h) = screen.size();
    let t = ViewTransform::new(spec, w, h).unwrap();
    let mut out = Vec::new();
    t.render(
        &screen.snapshot(),
        &Rect::full(w, h),
        &Rect::full(t.out.0, t.out.1),
        &mut out,
    );
    (out, t.out)
}

#[tokio::test]
async fn a_view_is_a_cropped_shrunk_turned_framebuffer_and_input_maps_back() {
    let screen = Screen::new(400, 300);
    let spec = ViewSpec {
        crop: Some(Rect {
            x: 100,
            y: 50,
            w: 200,
            h: 150,
        }),
        scale_percent: 50,
        rotation: Rotation::R90,
        fit: None,
    };
    let sink = Sink::default();
    let (mut c, srv) = start(
        &screen,
        &sink,
        ServeOptions {
            view: spec,
            ..ServeOptions::default()
        },
    )
    .await;
    let (want, size) = expected(&screen, &spec);
    assert_eq!((c.width, c.height), size);
    assert_eq!(
        size,
        (75, 100),
        "150x200 turned a quarter: 75 wide, 100 tall"
    );
    c.set_encodings(&[16, 0, -223]).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    assert_eq!(c.fb, want);

    // A change inside the crop reaches this viewer; one outside it does not.
    c.request(true, Rect::full(size.0, size.1)).await.unwrap();
    screen.paint(
        Rect {
            x: 0,
            y: 0,
            w: 50,
            h: 50,
        },
        [1, 2, 3],
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(300), c.read_update())
            .await
            .is_err(),
        "damage outside the crop produced an update"
    );
    screen.paint(
        Rect {
            x: 150,
            y: 100,
            w: 40,
            h: 40,
        },
        [200, 100, 50],
    );
    update(&mut c).await;
    assert_eq!(c.fb, expected(&screen, &spec).0);
    assert!(c.last_rects.len() <= 2);

    // Pointer events are mapped back to the real screen.
    let t = ViewTransform::new(&spec, 400, 300).unwrap();
    for (x, y) in [(0u16, 0u16), (74, 99), (10, 20), (60, 90)] {
        c.pointer(1, x, y).await.unwrap();
        let (sx, sy) = t.to_source(x, y);
        let end = tokio::time::Instant::now() + Duration::from_secs(2);
        loop {
            if sink.log.lock().unwrap().last() == Some(&Ev::Pointer(1, sx, sy)) {
                break;
            }
            assert!(
                tokio::time::Instant::now() < end,
                "pointer {x},{y} did not arrive as {sx},{sy}: {:?}",
                sink.log.lock().unwrap()
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(
            (100..300).contains(&sx) && (50..200).contains(&sy),
            "{sx},{sy} outside the crop"
        );
    }
    // Far outside the viewer's framebuffer: still a pixel inside the crop.
    c.pointer(0, 60000, 60000).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    match sink.log.lock().unwrap().last() {
        Some(Ev::Pointer(_, x, y)) => assert!((100..300).contains(x) && (50..200).contains(y)),
        other => panic!("{other:?}"),
    }
    drop(c);
    srv.await.unwrap().unwrap();
}

#[tokio::test]
async fn several_viewers_with_different_views_each_see_the_right_thing() {
    let screen = Screen::new(320, 240);
    let specs = [
        ViewSpec::IDENTITY,
        ViewSpec {
            scale_percent: 25,
            ..ViewSpec::IDENTITY
        },
        ViewSpec {
            crop: Some(Rect {
                x: 200,
                y: 100,
                w: 120,
                h: 140,
            }),
            ..ViewSpec::IDENTITY
        },
        ViewSpec {
            fit: Some((90, 160)),
            rotation: Rotation::R270,
            ..ViewSpec::IDENTITY
        },
    ];
    let mut clients = Vec::new();
    for s in specs {
        clients.push(
            start(
                &screen,
                &Sink::default(),
                ServeOptions {
                    view: s,
                    ..ServeOptions::default()
                },
            )
            .await,
        );
    }
    for (c, _) in &mut clients {
        c.set_encodings(&[16, 0, -223]).await.unwrap();
        c.request_full().await.unwrap();
    }
    for ((c, _), s) in clients.iter_mut().zip(&specs) {
        update(c).await;
        assert_eq!(c.fb, expected(&screen, s).0, "{s:?}");
    }
    // One change, seen by every viewer in its own way.
    for (c, _) in &mut clients {
        c.request(true, Rect::full(c.width, c.height))
            .await
            .unwrap();
    }
    screen.paint(
        Rect {
            x: 210,
            y: 110,
            w: 30,
            h: 30,
        },
        [250, 5, 5],
    );
    for ((c, _), s) in clients.iter_mut().zip(&specs) {
        until_equal(c, &expected(&screen, s).0, &format!("{s:?}")).await;
    }
    drop(clients);
}

#[tokio::test]
async fn a_view_can_be_changed_by_the_viewer_or_pushed_from_outside() {
    let screen = Screen::new(400, 300);
    let (tx, rx) = watch::channel(ViewSpec::IDENTITY);
    let (mut c, srv) = start(
        &screen,
        &Sink::default(),
        ServeOptions {
            view_updates: Some(rx),
            ..ServeOptions::default()
        },
    )
    .await;
    c.set_encodings(&[16, 0, -223, -308, computer_display::ENC_EXT])
        .await
        .unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await; // announcement
    c.request_full().await.unwrap();
    update(&mut c).await;
    assert_eq!(c.fb, screen.snapshot());

    // The viewer asks (a phone zooming to a region).
    let zoom = ViewSpec {
        crop: Some(Rect {
            x: 50,
            y: 40,
            w: 200,
            h: 100,
        }),
        ..ViewSpec::IDENTITY
    };
    c.view_request(&zoom).await.unwrap();
    c.request(true, Rect::full(400, 300)).await.unwrap();
    update(&mut c).await;
    assert_eq!((c.width, c.height), (200, 100));
    assert_eq!(*c.size_events.last().unwrap(), (0, 0, 200, 100));
    c.request_full().await.unwrap();
    until_equal(&mut c, &expected(&screen, &zoom).0, "viewer zoom").await;

    // The API pushes another.
    let pushed = ViewSpec {
        scale_percent: 50,
        rotation: Rotation::R180,
        ..ViewSpec::IDENTITY
    };
    tx.send(pushed).unwrap();
    c.request(true, Rect::full(200, 100)).await.unwrap();
    update(&mut c).await;
    assert_eq!((c.width, c.height), (200, 150));
    c.request_full().await.unwrap();
    until_equal(&mut c, &expected(&screen, &pushed).0, "pushed view").await;

    // Back to the whole screen.
    tx.send(ViewSpec::IDENTITY).unwrap();
    c.request(true, Rect::full(200, 150)).await.unwrap();
    update(&mut c).await;
    assert_eq!((c.width, c.height), (400, 300));
    c.request_full().await.unwrap();
    until_equal(&mut c, &screen.snapshot(), "back to identity").await;
    drop(c);
    srv.await.unwrap().unwrap();
}

#[tokio::test]
async fn invalid_or_forbidden_view_requests_change_nothing() {
    let screen = Screen::new(400, 300);
    // Forbidden by the server's options.
    let (mut c, srv) = start(
        &screen,
        &Sink::default(),
        ServeOptions {
            allow_view_requests: false,
            ..ServeOptions::default()
        },
    )
    .await;
    c.set_encodings(&[16, 0, -223, computer_display::ENC_EXT])
        .await
        .unwrap();
    c.view_request(&ViewSpec {
        scale_percent: 50,
        ..ViewSpec::IDENTITY
    })
    .await
    .unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    assert_eq!((c.width, c.height), (400, 300));
    drop(c);
    let stats = srv.await.unwrap().unwrap();
    assert_eq!(stats.inputs_refused, 1);
    // Invalid (scale 5) is dropped too.
    let (mut c, srv) = start(&screen, &Sink::default(), ServeOptions::default()).await;
    c.set_encodings(&[16, 0, -223, computer_display::ENC_EXT])
        .await
        .unwrap();
    c.view_request(&ViewSpec {
        scale_percent: 5,
        ..ViewSpec::IDENTITY
    })
    .await
    .unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    assert_eq!((c.width, c.height), (400, 300));
    drop(c);
    assert_eq!(srv.await.unwrap().unwrap().inputs_refused, 1);
    // An extension message without the pseudo-encoding ends the connection.
    let (mut c, srv) = start(&screen, &Sink::default(), ServeOptions::default()).await;
    c.set_encodings(&[16, 0]).await.unwrap();
    c.view_request(&ViewSpec::IDENTITY).await.unwrap();
    assert!(matches!(srv.await.unwrap(), Err(RfbError::Protocol(_))));
    drop(c);
}

#[tokio::test]
async fn a_view_follows_the_screen_when_it_is_resized() {
    let screen = Screen::new(400, 300);
    let spec = ViewSpec {
        crop: Some(Rect {
            x: 200,
            y: 100,
            w: 150,
            h: 150,
        }),
        scale_percent: 50,
        ..ViewSpec::IDENTITY
    };
    let (mut c, srv) = start(
        &screen,
        &Sink::default(),
        ServeOptions {
            view: spec,
            ..ServeOptions::default()
        },
    )
    .await;
    c.set_encodings(&[16, 0, -223]).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    // The screen shrinks so that the crop only partly overlaps it: the view is cut back.
    screen.resize(260, 180);
    c.request(true, Rect::full(c.width, c.height))
        .await
        .unwrap();
    update(&mut c).await;
    let (_, size) = expected(&screen, &spec);
    assert_eq!((c.width, c.height), size);
    // Shrinks so that it no longer overlaps: the viewer gets the whole screen rather than nothing.
    screen.resize(150, 90);
    c.request(true, Rect::full(c.width, c.height))
        .await
        .unwrap();
    update(&mut c).await;
    assert_eq!(
        (c.width, c.height),
        (75, 45),
        "50 percent of the whole 150x90 screen"
    );
    c.request_full().await.unwrap();
    update(&mut c).await;
    drop(c);
    srv.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_viewer_with_a_view_cannot_resize_the_screen() {
    let screen = Screen::new(400, 300);
    let ctl = Ctl::new(&screen);
    let spec = ViewSpec {
        scale_percent: 50,
        ..ViewSpec::IDENTITY
    };
    let mut o = opts_with(&ctl, 1);
    o.view = spec;
    let (mut c, srv) = start(&screen, &Sink::default(), o).await;
    c.set_encodings(EXT_ENCS).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    c.set_desktop_size(300, 200).await.unwrap();
    c.request(true, Rect::full(200, 150)).await.unwrap();
    update(&mut c).await;
    assert_eq!(*c.size_events.last().unwrap(), (1, 1, 200, 150));
    assert!(ctl.calls.lock().unwrap().is_empty());
    assert_eq!(screen.size(), (400, 300));
    drop(c);
    srv.await.unwrap().unwrap();
}

// ---- touch ----------------------------------------------------------------------------------------

#[tokio::test]
async fn touch_events_are_mapped_through_the_view_and_need_the_extension() {
    let screen = Screen::new(400, 300);
    let sink = Sink::default();
    let spec = ViewSpec {
        crop: Some(Rect {
            x: 100,
            y: 100,
            w: 200,
            h: 100,
        }),
        ..ViewSpec::IDENTITY
    };
    let (mut c, srv) = start(
        &screen,
        &sink,
        ServeOptions {
            view: spec,
            ..ServeOptions::default()
        },
    )
    .await;
    c.set_encodings(&[16, 0, computer_display::ENC_EXT])
        .await
        .unwrap();
    let ev = TouchEvent {
        kind: PointerKind::Touch,
        phase: TouchPhase::Down,
        contact: 3,
        x: 10,
        y: 20,
        pressure: 500,
        buttons: 0,
    };
    c.touch(&ev).await.unwrap();
    let end = tokio::time::Instant::now() + Duration::from_secs(2);
    while sink.log.lock().unwrap().is_empty() {
        assert!(tokio::time::Instant::now() < end);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(
        sink.log.lock().unwrap().as_slice(),
        &[Ev::Touch(TouchEvent {
            x: 110,
            y: 120,
            ..ev
        })]
    );
    drop(c);
    srv.await.unwrap().unwrap();
    let (mut c, srv) = start(&screen, &sink, ServeOptions::default()).await;
    c.set_encodings(&[16, 0]).await.unwrap();
    c.touch(&ev).await.unwrap();
    assert!(matches!(srv.await.unwrap(), Err(RfbError::Protocol(_))));
    drop(c);
}

// ---- live tuning ----------------------------------------------------------------------------------

#[tokio::test]
async fn the_frame_rate_and_encoding_can_be_changed_while_streaming() {
    let screen = Screen::new(256, 192);
    let (tx, rx) = watch::channel(StreamTuning {
        max_fps: 5,
        burst: 1,
        allow_zrle: true,
        adaptive_raw: true,
        allow_view_requests: true,
    });
    let (mut c, srv) = start(
        &screen,
        &Sink::default(),
        ServeOptions {
            tuning: Some(rx),
            ..ServeOptions::default()
        },
    )
    .await;
    c.set_encodings(&[16, 0]).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    assert!(c.last_rects.iter().all(|(_, e)| *e == 16));

    async fn rate(c: &mut RfbClient<DuplexStream>, screen: &Screen) -> usize {
        let t0 = tokio::time::Instant::now();
        let mut n = 0;
        let mut i = 0u8;
        while t0.elapsed() < Duration::from_millis(1000) {
            c.request(true, Rect::full(256, 192)).await.unwrap();
            i = i.wrapping_add(1);
            screen.paint(
                Rect {
                    x: 0,
                    y: 0,
                    w: 8,
                    h: 8,
                },
                [i, i, i],
            );
            if tokio::time::timeout(Duration::from_millis(400), c.read_update())
                .await
                .is_ok()
            {
                n += 1;
            }
        }
        n
    }
    let slow = rate(&mut c, &screen).await;
    assert!(slow <= 8, "{slow} updates in a second at 5 fps");
    tx.send(StreamTuning {
        max_fps: 120,
        burst: 8,
        allow_zrle: false,
        adaptive_raw: true,
        allow_view_requests: true,
    })
    .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let fast = rate(&mut c, &screen).await;
    assert!(
        fast > slow * 3,
        "{fast} updates in a second at 120 fps vs {slow} at 5"
    );
    // ZRLE was switched off live: the next rectangles are Raw.
    c.request(true, Rect::full(256, 192)).await.unwrap();
    screen.paint(
        Rect {
            x: 100,
            y: 100,
            w: 8,
            h: 8,
        },
        [77, 66, 55],
    );
    update(&mut c).await;
    assert!(
        c.last_rects.iter().all(|(_, e)| *e == 0),
        "{:?}",
        c.last_rects
    );
    assert_eq!(c.fb, screen.snapshot());
    drop(c);
    let stats = srv.await.unwrap().unwrap();
    assert_eq!(stats.encoding, "raw");
}

#[tokio::test]
async fn view_requests_can_be_switched_off_live_and_the_owner_hears_of_the_ones_that_count() {
    let screen = Screen::new(400, 300);
    let (tx, rx) = watch::channel(StreamTuning::default());
    let heard = Arc::new(Mutex::new(Vec::new()));
    let h2 = heard.clone();
    let (mut c, srv) = start(
        &screen,
        &Sink::default(),
        ServeOptions {
            tuning: Some(rx),
            on_view: Some(Arc::new(move |v| h2.lock().unwrap().push(v))),
            ..ServeOptions::default()
        },
    )
    .await;
    c.set_encodings(&[16, 0, -223, computer_display::ENC_EXT])
        .await
        .unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    let half = ViewSpec {
        scale_percent: 50,
        ..ViewSpec::IDENTITY
    };
    c.view_request(&half).await.unwrap();
    c.request(true, Rect::full(400, 300)).await.unwrap();
    update(&mut c).await;
    assert_eq!((c.width, c.height), (200, 150));
    assert_eq!(heard.lock().unwrap().as_slice(), &[half]);
    // Switched off while the stream is open: the next request is refused and not reported.
    tx.send(StreamTuning {
        allow_view_requests: false,
        ..StreamTuning::default()
    })
    .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    c.view_request(&ViewSpec::IDENTITY).await.unwrap();
    c.request(true, Rect::full(200, 150)).await.unwrap();
    screen.paint(
        Rect {
            x: 0,
            y: 0,
            w: 20,
            h: 20,
        },
        [9, 9, 9],
    );
    update(&mut c).await;
    assert_eq!((c.width, c.height), (200, 150), "still the old view");
    assert_eq!(heard.lock().unwrap().len(), 1);
    drop(c);
    assert_eq!(srv.await.unwrap().unwrap().inputs_refused, 1);
}
