#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! End-to-end tests of the RFB server against the in-process client, over in-memory streams.

use computer_rfb::client::RfbClient;
use computer_rfb::{
    serve, Damage, FrameSource, InputSink, PixelFormat, Rect, RfbConfig, RfbError, SessionStats,
    SinkError, SourceError,
};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::task::JoinHandle;

#[derive(Clone, Copy, PartialEq)]
enum Hint {
    Unknown,
    Exact,
}

struct Inner {
    w: u16,
    h: u16,
    px: Vec<u8>,
    dirty: Vec<Rect>,
    hint: Hint,
    grabs: usize,
    grabbed_pixels: usize,
    fail: bool,
}

#[derive(Clone)]
struct Screen(Arc<Mutex<Inner>>);

impl Screen {
    fn new(w: u16, h: u16, hint: Hint) -> Self {
        let mut px = vec![0u8; usize::from(w) * usize::from(h) * 4];
        for y in 0..usize::from(h) {
            for x in 0..usize::from(w) {
                let o = (y * usize::from(w) + x) * 4;
                px[o] = (x % 256) as u8;
                px[o + 1] = (y % 256) as u8;
                px[o + 2] = ((x / 7 + y / 5) % 256) as u8;
            }
        }
        Screen(Arc::new(Mutex::new(Inner {
            w,
            h,
            px,
            dirty: Vec::new(),
            hint,
            grabs: 0,
            grabbed_pixels: 0,
            fail: false,
        })))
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
        g.dirty.push(r);
    }

    fn resize(&self, w: u16, h: u16) {
        let mut g = self.0.lock().unwrap();
        g.w = w;
        g.h = h;
        g.px = vec![0x40; usize::from(w) * usize::from(h) * 4];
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
        if g.fail {
            return Err(SourceError("boom".into()));
        }
        g.grabs += 1;
        g.grabbed_pixels += r.area();
        let w = usize::from(g.w);
        let mut out = Vec::new();
        for y in usize::from(r.y)..usize::from(r.y) + usize::from(r.h) {
            let o = (y * w + usize::from(r.x)) * 4;
            out.extend_from_slice(&g.px[o..o + usize::from(r.w) * 4]);
        }
        // Make the padding byte noisy: the server must ignore it.
        for p in out.chunks_exact_mut(4) {
            p[3] = 0xAB;
        }
        Ok(out)
    }
    fn damage(&mut self) -> Result<Damage, SourceError> {
        let mut g = self.0.lock().unwrap();
        if g.hint == Hint::Unknown {
            g.dirty.clear();
            return Ok(Damage::Unknown);
        }
        let d = std::mem::take(&mut g.dirty);
        Ok(if d.is_empty() {
            Damage::None
        } else {
            Damage::Rects(d)
        })
    }
}

#[derive(Debug, PartialEq, Clone)]
enum Ev {
    Key(bool, u32),
    Pointer(u8, u16, u16),
    ReleaseAll,
}

#[derive(Clone, Default)]
struct Sink {
    log: Arc<Mutex<Vec<Ev>>>,
    refuse: bool,
    fatal: bool,
}

impl InputSink for Sink {
    fn key(&mut self, down: bool, keysym: u32) -> Result<(), SinkError> {
        if self.fatal {
            return Err(SinkError::Fatal("dead".into()));
        }
        if self.refuse {
            return Err(SinkError::Refused);
        }
        self.log.lock().unwrap().push(Ev::Key(down, keysym));
        Ok(())
    }
    fn pointer(&mut self, b: u8, x: u16, y: u16) -> Result<(), SinkError> {
        if self.refuse {
            return Err(SinkError::Refused);
        }
        self.log.lock().unwrap().push(Ev::Pointer(b, x, y));
        Ok(())
    }
    fn release_all(&mut self) {
        self.log.lock().unwrap().push(Ev::ReleaseAll);
    }
}

type Server = JoinHandle<Result<SessionStats, RfbError>>;

fn cfg() -> RfbConfig {
    RfbConfig {
        handshake_timeout: Duration::from_millis(1500),
        write_timeout: Duration::from_millis(1500),
        idle_timeout: Duration::from_secs(20),
        max_fps: 60,
        ..RfbConfig::default()
    }
}

async fn start(screen: &Screen, sink: &Sink, cfg: RfbConfig) -> (RfbClient<DuplexStream>, Server) {
    let (a, b) = duplex(1 << 20);
    let srv = tokio::spawn(serve(b, screen.clone(), sink.clone(), cfg));
    let c = RfbClient::connect(a, "RFB 003.008\n").await.unwrap();
    (c, srv)
}

async fn update(c: &mut RfbClient<DuplexStream>) -> Vec<Rect> {
    tokio::time::timeout(Duration::from_secs(5), c.read_update())
        .await
        .expect("no update within 5s")
        .unwrap()
}

#[tokio::test]
async fn handshake_serverinit_and_first_full_update_raw() {
    let screen = Screen::new(150, 90, Hint::Exact);
    let (mut c, srv) = start(&screen, &Sink::default(), cfg()).await;
    assert_eq!((c.width, c.height), (150, 90));
    assert_eq!(c.name, "Computer");
    assert_eq!(c.fmt, PixelFormat::NATIVE);
    c.set_encodings(&[0]).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    assert!(c.last_rects.iter().all(|(_, e)| *e == 0));
    assert_eq!(c.fb, screen.snapshot(), "pixels must round-trip exactly");
    drop(c);
    let stats = srv.await.unwrap().unwrap();
    assert_eq!(stats.encoding, "raw");
    assert_eq!(stats.updates, 1);
}

#[tokio::test]
async fn zrle_round_trips_pixels_and_is_smaller_than_raw() {
    let screen = Screen::new(300, 130, Hint::Exact);
    // Make half of it flat so compression has something to bite on.
    screen.paint(
        Rect {
            x: 0,
            y: 0,
            w: 300,
            h: 70,
        },
        [9, 8, 7],
    );
    let (mut c, srv) = start(&screen, &Sink::default(), cfg()).await;
    c.set_encodings(&[16, 0, -223]).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    assert!(c.last_rects.iter().all(|(_, e)| *e == 16));
    assert_eq!(c.fb, screen.snapshot());
    drop(c);
    let stats = srv.await.unwrap().unwrap();
    assert_eq!(stats.encoding, "zrle");
    assert!(stats.bytes_out < 300 * 130 * 4, "{} bytes", stats.bytes_out);
}

#[tokio::test]
async fn older_handshakes_work() {
    for v in ["RFB 003.007\n", "RFB 003.003\n", "RFB 003.889\n"] {
        let screen = Screen::new(64, 64, Hint::Exact);
        let (a, b) = duplex(1 << 16);
        let srv = tokio::spawn(serve(b, screen.clone(), Sink::default(), cfg()));
        let mut c = RfbClient::connect(a, v).await.unwrap();
        c.set_encodings(&[0]).await.unwrap();
        c.request_full().await.unwrap();
        update(&mut c).await;
        assert_eq!(c.fb, screen.snapshot(), "{v:?}");
        drop(c);
        srv.await.unwrap().unwrap();
    }
}

#[tokio::test]
async fn incremental_updates_send_only_changed_tiles() {
    for hint in [Hint::Exact, Hint::Unknown] {
        let screen = Screen::new(256, 192, hint);
        let (mut c, srv) = start(&screen, &Sink::default(), cfg()).await;
        c.set_encodings(&[0]).await.unwrap();
        c.request_full().await.unwrap();
        update(&mut c).await;
        let full_bytes_rects = c.last_rects.len();
        assert!(full_bytes_rects >= 3);

        // Nothing changed: no update arrives while the request stays pending.
        c.request(true, Rect::full(256, 192)).await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(250), c.read_update())
                .await
                .is_err(),
            "no change must mean no update ({:?})",
            if hint == Hint::Exact {
                "exact"
            } else {
                "unknown"
            }
        );

        // Paint 10x10 in one tile; exactly that tile is sent.
        screen.paint(
            Rect {
                x: 70,
                y: 70,
                w: 10,
                h: 10,
            },
            [1, 2, 3],
        );
        update(&mut c).await;
        assert_eq!(c.last_rects.len(), 1, "{:?}", c.last_rects);
        let r = c.last_rects[0].0;
        // Never more than the tile, and always covering the change. With an exact damage hint the
        // rectangle is clipped to the damaged area; with none it is the whole tile.
        assert!(
            r.x >= 64 && r.y >= 64 && r.right() <= 128 && r.bottom() <= 128,
            "{r:?}"
        );
        assert!(
            r.x <= 70 && r.y <= 70 && r.right() >= 80 && r.bottom() >= 80,
            "{r:?}"
        );
        if hint == Hint::Unknown {
            assert_eq!(
                r,
                Rect {
                    x: 64,
                    y: 64,
                    w: 64,
                    h: 64
                }
            );
        }
        assert_eq!(c.fb, screen.snapshot());

        // Two separated tiles in one row, plus an adjacent pair: runs are coalesced.
        c.request(true, Rect::full(256, 192)).await.unwrap();
        screen.paint(
            Rect {
                x: 0,
                y: 0,
                w: 4,
                h: 4,
            },
            [5, 5, 5],
        );
        screen.paint(
            Rect {
                x: 130,
                y: 0,
                w: 4,
                h: 4,
            },
            [6, 6, 6],
        );
        screen.paint(
            Rect {
                x: 200,
                y: 0,
                w: 56,
                h: 4,
            },
            [7, 7, 7],
        );
        update(&mut c).await;
        let rects: Vec<Rect> = c.last_rects.iter().map(|(r, _)| *r).collect();
        // Tile 0 alone; tiles 2 and 3 are adjacent, so they travel as one run.
        assert_eq!(rects.len(), 2, "{rects:?}");
        assert_eq!((rects[1].x, rects[1].right()), (128, 256), "{rects:?}");
        assert_eq!(c.fb, screen.snapshot());
        drop(c);
        srv.await.unwrap().unwrap();
    }
}

#[tokio::test]
async fn damage_hint_limits_what_is_grabbed() {
    let screen = Screen::new(512, 384, Hint::Exact);
    let (mut c, srv) = start(&screen, &Sink::default(), cfg()).await;
    c.set_encodings(&[16]).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    let before = screen.0.lock().unwrap().grabbed_pixels;
    c.request(true, Rect::full(512, 384)).await.unwrap();
    screen.paint(
        Rect {
            x: 300,
            y: 300,
            w: 8,
            h: 8,
        },
        [1, 1, 1],
    );
    update(&mut c).await;
    let grabbed = screen.0.lock().unwrap().grabbed_pixels - before;
    assert!(
        grabbed <= 8 * 8,
        "grabbed {grabbed} pixels for an 8x8 change"
    );
    assert_eq!(c.fb, screen.snapshot());
    drop(c);
    srv.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_client_chosen_pixel_format_is_honoured_in_raw_and_zrle() {
    for enc in [0, 16] {
        for (r, g, b, be) in [(0, 8, 16, false), (8, 16, 0, true), (16, 8, 0, true)] {
            let screen = Screen::new(100, 70, Hint::Exact);
            let (mut c, srv) = start(&screen, &Sink::default(), cfg()).await;
            let fmt = PixelFormat {
                big_endian: be,
                red_shift: r,
                green_shift: g,
                blue_shift: b,
                ..PixelFormat::NATIVE
            };
            c.set_pixel_format(fmt).await.unwrap();
            c.set_encodings(&[enc]).await.unwrap();
            c.request_full().await.unwrap();
            update(&mut c).await;
            assert_eq!(c.fb, screen.snapshot(), "enc {enc} fmt {fmt:?}");
            drop(c);
            srv.await.unwrap().unwrap();
        }
    }
}

#[tokio::test]
async fn input_reaches_the_sink_clamped_and_everything_is_released_on_disconnect() {
    let screen = Screen::new(100, 80, Hint::Exact);
    let sink = Sink::default();
    let (mut c, srv) = start(&screen, &sink, cfg()).await;
    c.key(true, 0xffe1).await.unwrap();
    c.key(true, 0x41).await.unwrap();
    c.pointer(1, 10, 20).await.unwrap();
    c.pointer(0, 60000, 60000).await.unwrap();
    c.cut_text(b"secret clipboard").await.unwrap();
    // A trailing request lets us know the earlier messages were consumed.
    c.set_encodings(&[0]).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    drop(c);
    let stats = srv.await.unwrap().unwrap();
    assert_eq!(stats.keys, 2);
    assert_eq!(stats.pointers, 2);
    assert_eq!(stats.cut_text_dropped, 1);
    let log = sink.log.lock().unwrap().clone();
    assert_eq!(
        log,
        vec![
            Ev::Key(true, 0xffe1),
            Ev::Key(true, 0x41),
            Ev::Pointer(1, 10, 20),
            Ev::Pointer(0, 99, 79),
            Ev::ReleaseAll,
        ]
    );
}

#[tokio::test]
async fn release_all_runs_even_when_the_connection_dies_badly() {
    let screen = Screen::new(40, 40, Hint::Exact);
    let sink = Sink::default();
    let (mut c, srv) = start(&screen, &sink, cfg()).await;
    c.key(true, 0x41).await.unwrap();
    c.send_raw(&[99, 99, 99]).await.unwrap(); // unknown message type
    let r = srv.await.unwrap();
    assert!(matches!(r, Err(RfbError::Protocol(_))));
    assert_eq!(sink.log.lock().unwrap().last(), Some(&Ev::ReleaseAll));
}

#[tokio::test]
async fn refused_input_is_counted_and_a_fatal_sink_ends_the_connection() {
    let screen = Screen::new(40, 40, Hint::Exact);
    let sink = Sink {
        refuse: true,
        ..Sink::default()
    };
    let (mut c, srv) = start(&screen, &sink, cfg()).await;
    c.key(true, 1).await.unwrap();
    c.pointer(1, 1, 1).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    drop(c);
    assert_eq!(srv.await.unwrap().unwrap().inputs_refused, 2);

    let sink = Sink {
        fatal: true,
        ..Sink::default()
    };
    let (mut c, srv) = start(&screen, &sink, cfg()).await;
    c.key(true, 1).await.unwrap();
    assert!(matches!(srv.await.unwrap(), Err(RfbError::Sink(_))));
    let _ = c.send_raw(&[0]).await;
}

#[tokio::test]
async fn unsupported_pixel_formats_end_the_connection_cleanly() {
    for tweak in 0..4 {
        let screen = Screen::new(40, 40, Hint::Exact);
        let (mut c, srv) = start(&screen, &Sink::default(), cfg()).await;
        let mut f = PixelFormat::NATIVE;
        match tweak {
            0 => f.bits_per_pixel = 16,
            1 => f.true_colour = false,
            2 => f.red_max = 31,
            _ => f.red_shift = 24,
        }
        c.set_pixel_format(f).await.unwrap();
        let r = srv.await.unwrap();
        assert!(matches!(r, Err(RfbError::Unsupported(_))), "{tweak}: {r:?}");
    }
}

#[tokio::test]
async fn oversized_cut_text_and_encoding_floods_are_refused() {
    let screen = Screen::new(40, 40, Hint::Exact);
    let (mut c, srv) = start(
        &screen,
        &Sink::default(),
        RfbConfig {
            max_cut_text: 1000,
            ..cfg()
        },
    )
    .await;
    c.send_raw(&[6, 0, 0, 0, 0, 0, 0x10, 0]).await.unwrap(); // 4096 declared
    assert!(srv.await.unwrap().is_err());

    let (mut c2, srv2) = start(&screen, &Sink::default(), cfg()).await;
    c2.send_raw(&[2, 0, 0xff, 0xff]).await.unwrap();
    assert!(srv2.await.unwrap().is_err());
    let _ = c.send_raw(&[0]).await;
}

#[tokio::test]
async fn bad_handshakes_are_refused() {
    let screen = Screen::new(40, 40, Hint::Exact);
    for bad in [
        &b"HTTP/1.1 200\n"[..],
        &b"RFB 003.008"[..], // short, then closes
        &b"RFB 004.000\n"[..],
        &b"RFB 3.8      \n"[..],
        &b"RFB 003.00x\n"[..],
        &[0xff; 12][..],
    ] {
        let (mut a, b) = duplex(4096);
        let srv = tokio::spawn(serve(b, screen.clone(), Sink::default(), cfg()));
        let mut hello = [0u8; 12];
        a.read_exact(&mut hello).await.unwrap();
        a.write_all(bad).await.unwrap();
        drop(a);
        assert!(
            srv.await.unwrap().is_err(),
            "{:?}",
            String::from_utf8_lossy(bad)
        );
    }
    // A client that picks a security type we never offered.
    let (mut a, b) = duplex(4096);
    let srv = tokio::spawn(serve(b, screen.clone(), Sink::default(), cfg()));
    let mut buf = [0u8; 12];
    a.read_exact(&mut buf).await.unwrap();
    a.write_all(b"RFB 003.008\n").await.unwrap();
    let mut types = [0u8; 2];
    a.read_exact(&mut types).await.unwrap();
    assert_eq!(types, [1, 1], "exactly one type, None, is offered");
    a.write_all(&[2]).await.unwrap(); // VNC auth
    assert!(matches!(srv.await.unwrap(), Err(RfbError::Protocol(_))));
}

#[tokio::test]
async fn a_silent_client_times_out_in_the_handshake() {
    let screen = Screen::new(40, 40, Hint::Exact);
    let (a, b) = duplex(4096);
    let started = Instant::now();
    let r = serve(
        b,
        screen,
        Sink::default(),
        RfbConfig {
            handshake_timeout: Duration::from_millis(200),
            ..cfg()
        },
    )
    .await;
    assert!(matches!(r, Err(RfbError::Timeout("handshake"))), "{r:?}");
    assert!(started.elapsed() < Duration::from_secs(2));
    drop(a);
}

#[tokio::test]
async fn a_client_that_never_reads_cannot_hold_the_server() {
    // A tiny transport buffer and a client that stops reading: the write must time out.
    let screen = Screen::new(400, 300, Hint::Exact);
    let (a, b) = duplex(512);
    let srv = tokio::spawn(serve(
        b,
        screen.clone(),
        Sink::default(),
        RfbConfig {
            write_timeout: Duration::from_millis(300),
            ..cfg()
        },
    ));
    let mut c = RfbClient::connect(a, "RFB 003.008\n").await.unwrap();
    c.set_encodings(&[0]).await.unwrap();
    c.request_full().await.unwrap();
    let r = tokio::time::timeout(Duration::from_secs(5), srv)
        .await
        .expect("server stuck")
        .unwrap();
    assert!(matches!(r, Err(RfbError::Timeout(_))), "{r:?}");
    drop(c);
}

#[tokio::test]
async fn an_idle_client_is_dropped() {
    let screen = Screen::new(40, 40, Hint::Exact);
    let (c, srv) = start(
        &screen,
        &Sink::default(),
        RfbConfig {
            idle_timeout: Duration::from_millis(300),
            ..cfg()
        },
    )
    .await;
    let r = tokio::time::timeout(Duration::from_secs(5), srv)
        .await
        .expect("stuck")
        .unwrap();
    assert!(matches!(r, Err(RfbError::Timeout("idle"))), "{r:?}");
    drop(c);
}

#[tokio::test]
async fn frame_rate_is_capped() {
    let screen = Screen::new(128, 128, Hint::Exact);
    let (mut c, srv) = start(
        &screen,
        &Sink::default(),
        RfbConfig {
            max_fps: 10,
            // The sustained cap: no stored burst, so every update waits for its interval.
            burst: 1,
            ..cfg()
        },
    )
    .await;
    c.set_encodings(&[0]).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    let started = Instant::now();
    let mut n = 0;
    while started.elapsed() < Duration::from_millis(1000) {
        c.request(true, Rect::full(128, 128)).await.unwrap();
        screen.paint(
            Rect {
                x: 0,
                y: 0,
                w: 2,
                h: 2,
            },
            [n as u8, 0, 0],
        );
        if tokio::time::timeout(Duration::from_millis(300), c.read_update())
            .await
            .is_ok()
        {
            n += 1;
        }
    }
    assert!((5..=12).contains(&n), "{n} updates in 1s at max_fps=10");
    drop(c);
    srv.await.unwrap().unwrap();
}

#[tokio::test]
async fn desktop_resize_is_announced_when_supported_and_refused_when_not() {
    let screen = Screen::new(80, 60, Hint::Exact);
    let (mut c, srv) = start(&screen, &Sink::default(), cfg()).await;
    c.set_encodings(&[16, -223]).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    screen.resize(120, 90);
    c.request(true, Rect::full(80, 60)).await.unwrap();
    update(&mut c).await;
    assert_eq!((c.width, c.height), (120, 90));
    assert_eq!(c.last_rects[0].1, -223);
    c.request_full().await.unwrap();
    update(&mut c).await;
    assert_eq!(c.fb, screen.snapshot());
    drop(c);
    srv.await.unwrap().unwrap();

    let screen = Screen::new(80, 60, Hint::Exact);
    let (mut c, srv) = start(&screen, &Sink::default(), cfg()).await;
    c.set_encodings(&[16]).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    screen.resize(120, 90);
    c.request(true, Rect::full(80, 60)).await.unwrap();
    assert!(matches!(srv.await.unwrap(), Err(RfbError::Unsupported(_))));
}

#[tokio::test]
async fn source_failures_and_absurd_sizes_end_the_connection() {
    let screen = Screen::new(40, 40, Hint::Exact);
    let (mut c, srv) = start(&screen, &Sink::default(), cfg()).await;
    screen.0.lock().unwrap().fail = true;
    c.request_full().await.unwrap();
    assert!(matches!(srv.await.unwrap(), Err(RfbError::Source(_))));

    let big = Screen::new(2000, 2000, Hint::Exact);
    let (a, b) = duplex(4096);
    let r = serve(
        b,
        big,
        Sink::default(),
        RfbConfig {
            max_pixels: 1_000_000,
            ..cfg()
        },
    )
    .await;
    assert!(matches!(r, Err(RfbError::Unsupported(_))));
    drop(a);
}

/// Deterministic hostile byte streams after a valid handshake: the server must end (error or EOF),
/// never panic, never hang, and the sink must always be released.
#[tokio::test]
async fn random_hostile_streams_never_panic_or_hang() {
    let mut state = 0xdead_beef_cafe_f00du64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let screen = Screen::new(70, 50, Hint::Exact);
    for round in 0..120 {
        let sink = Sink::default();
        let (a, b) = duplex(1 << 16);
        let srv = tokio::spawn(serve(
            b,
            screen.clone(),
            sink.clone(),
            RfbConfig {
                idle_timeout: Duration::from_millis(300),
                ..cfg()
            },
        ));
        let mut c = RfbClient::connect(a, "RFB 003.008\n").await.unwrap();
        let len = (next() % 2000) as usize;
        let mut junk: Vec<u8> = (0..len).map(|_| next() as u8).collect();
        // Half the rounds start from valid message type bytes to reach deeper parser states.
        if round % 2 == 0 {
            for chunk in junk.chunks_mut(9) {
                chunk[0] = (next() % 7) as u8;
            }
        }
        let _ = c.send_raw(&junk).await;
        let res = tokio::time::timeout(Duration::from_secs(5), srv)
            .await
            .unwrap_or_else(|_| panic!("round {round}: server hung"))
            .unwrap_or_else(|e| panic!("round {round}: server task panicked: {e}"));
        let _ = res; // Ok (idle/EOF) or Err: both are fine, a panic or hang is not
        assert_eq!(
            sink.log.lock().unwrap().last(),
            Some(&Ev::ReleaseAll),
            "round {round}"
        );
        drop(c);
    }
}

#[tokio::test]
async fn a_huge_declared_cut_text_is_streamed_past_and_the_session_continues() {
    let screen = Screen::new(40, 40, Hint::Exact);
    let (mut c, srv) = start(
        &screen,
        &Sink::default(),
        RfbConfig {
            max_cut_text: 1 << 20,
            ..cfg()
        },
    )
    .await;
    c.send_raw(&[6, 0, 0, 0, 0, 0x0f, 0xff, 0xff])
        .await
        .unwrap(); // 1 MiB - 1 declared
    let mut left = 0x000f_ffffusize;
    let zeros = vec![0u8; 64 * 1024];
    while left > 0 {
        let n = left.min(zeros.len());
        c.send_raw(&zeros[..n]).await.unwrap();
        left -= n;
    }
    c.set_encodings(&[0]).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    assert_eq!(c.fb, screen.snapshot());
    drop(c);
    let stats = srv.await.unwrap().unwrap();
    assert_eq!(stats.cut_text_dropped, 1);
}

#[tokio::test]
async fn damage_hints_are_drained_while_the_client_asks_for_nothing() {
    let screen = Screen::new(64, 64, Hint::Exact);
    let calls = Arc::new(Mutex::new(0usize));
    struct Counting(Screen, Arc<Mutex<usize>>);
    impl FrameSource for Counting {
        fn size(&mut self) -> Result<(u16, u16), SourceError> {
            self.0.size()
        }
        fn grab(&mut self, r: Rect) -> Result<Vec<u8>, SourceError> {
            self.0.grab(r)
        }
        fn damage(&mut self) -> Result<Damage, SourceError> {
            *self.1.lock().unwrap() += 1;
            self.0.damage()
        }
    }
    let (a, b) = duplex(1 << 16);
    let srv = tokio::spawn(serve(
        b,
        Counting(screen.clone(), calls.clone()),
        Sink::default(),
        cfg(),
    ));
    let mut c = RfbClient::connect(a, "RFB 003.008\n").await.unwrap();
    c.set_encodings(&[0]).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    let before = *calls.lock().unwrap();
    // Silence from the client for a second: the source is still polled, so a real X source keeps
    // its event queue empty.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let drained = *calls.lock().unwrap() - before;
    assert!(drained >= 3, "only {drained} drains in 1.1 s of silence");
    // And what was drained is not lost: a change made during the silence is sent on the next request.
    screen.paint(
        Rect {
            x: 8,
            y: 8,
            w: 4,
            h: 4,
        },
        [9, 9, 9],
    );
    tokio::time::sleep(Duration::from_millis(400)).await;
    c.request(true, Rect::full(64, 64)).await.unwrap();
    update(&mut c).await;
    assert_eq!(c.fb, screen.snapshot());
    drop(c);
    srv.await.unwrap().unwrap();
}

// ---- the latency pipeline: pacing, wake-ups, concurrent input, adaptive encoding ---------------

/// An isolated change must not wait for the previous update's frame interval: the cap is a token
/// bucket, so a few updates may follow each other at once after a quiet moment.
#[tokio::test]
async fn an_isolated_change_is_not_delayed_by_the_frame_interval() {
    let screen = Screen::new(128, 128, Hint::Exact);
    let (mut c, srv) = start(
        &screen,
        &Sink::default(),
        RfbConfig {
            max_fps: 30,
            ..cfg()
        },
    )
    .await;
    c.set_encodings(&[0]).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;
    // Two changes right behind the first update (the bucket holds three).
    for n in 0..2u8 {
        c.request(true, Rect::full(128, 128)).await.unwrap();
        tokio::time::sleep(Duration::from_millis(3)).await;
        let t0 = Instant::now();
        screen.paint(
            Rect {
                x: 10,
                y: 10,
                w: 4,
                h: 4,
            },
            [n + 1, 0, 0],
        );
        update(&mut c).await;
        let took = t0.elapsed();
        assert!(
            took < Duration::from_millis(20),
            "change {n} took {took:?}: it waited for the 33 ms frame interval"
        );
    }
    drop(c);
    srv.await.unwrap().unwrap();
}

/// After the burst is spent the sustained cap applies again.
#[tokio::test]
async fn the_burst_is_bounded_and_then_the_cap_applies() {
    let screen = Screen::new(128, 128, Hint::Exact);
    let (mut c, srv) = start(
        &screen,
        &Sink::default(),
        RfbConfig {
            max_fps: 5,
            burst: 3,
            ..cfg()
        },
    )
    .await;
    c.set_encodings(&[0]).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await; // spends the first of three tokens
    let t0 = Instant::now();
    let mut times = Vec::new();
    for n in 0..4u8 {
        c.request(true, Rect::full(128, 128)).await.unwrap();
        screen.paint(
            Rect {
                x: 0,
                y: 0,
                w: 2,
                h: 2,
            },
            [n + 1, 0, 0],
        );
        update(&mut c).await;
        times.push(t0.elapsed());
    }
    // Two stored tokens: the first two follow at once; the third and fourth wait 200 ms each.
    assert!(times[1] < Duration::from_millis(100), "{times:?}");
    assert!(times[2] > Duration::from_millis(120), "{times:?}");
    assert!(times[3] > Duration::from_millis(320), "{times:?}");
    drop(c);
    srv.await.unwrap().unwrap();
}

/// A source with a wake descriptor is not polled: the server sleeps until the descriptor says
/// there is news, and then sends at once.
#[tokio::test]
async fn a_source_with_a_wake_fd_is_woken_not_polled() {
    use std::io::{Read, Write};
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;

    struct Woken {
        screen: Screen,
        news: UnixStream,
        calls: Arc<Mutex<usize>>,
    }
    impl FrameSource for Woken {
        fn size(&mut self) -> Result<(u16, u16), SourceError> {
            self.screen.size()
        }
        fn grab(&mut self, r: Rect) -> Result<Vec<u8>, SourceError> {
            self.screen.grab(r)
        }
        fn damage(&mut self) -> Result<Damage, SourceError> {
            *self.calls.lock().unwrap() += 1;
            let mut sink = [0u8; 64];
            while let Ok(n) = self.news.read(&mut sink) {
                if n == 0 {
                    break;
                }
            }
            self.screen.damage()
        }
        fn wake_fd(&self) -> Option<OwnedFd> {
            self.news.try_clone().ok().map(OwnedFd::from)
        }
    }

    let screen = Screen::new(128, 128, Hint::Exact);
    let (server_end, mut poke) = UnixStream::pair().unwrap();
    server_end.set_nonblocking(true).unwrap();
    let calls = Arc::new(Mutex::new(0usize));
    let (a, b) = duplex(1 << 20);
    let srv = tokio::spawn(serve(
        b,
        Woken {
            screen: screen.clone(),
            news: server_end,
            calls: calls.clone(),
        },
        Sink::default(),
        cfg(),
    ));
    let mut c = RfbClient::connect(a, "RFB 003.008\n").await.unwrap();
    c.set_encodings(&[0]).await.unwrap();
    c.request_full().await.unwrap();
    update(&mut c).await;

    // Idle with a request pending: nothing polls (the housekeeping drain runs every 250 ms).
    c.request(true, Rect::full(128, 128)).await.unwrap();
    let before = *calls.lock().unwrap();
    tokio::time::sleep(Duration::from_millis(600)).await;
    let polled = *calls.lock().unwrap() - before;
    assert!(
        polled <= 4,
        "{polled} damage calls in 600 ms of waiting: the source is being polled"
    );

    // News arrives: the update follows at once.
    let t0 = Instant::now();
    screen.paint(
        Rect {
            x: 20,
            y: 20,
            w: 6,
            h: 6,
        },
        [4, 5, 6],
    );
    poke.write_all(b"x").unwrap();
    update(&mut c).await;
    let took = t0.elapsed();
    assert!(
        took < Duration::from_millis(40),
        "update took {took:?} after the wake"
    );
    assert_eq!(c.fb, screen.snapshot());
    drop(c);
    srv.await.unwrap().unwrap();
}

/// Input is applied while a large update is stuck being written to a client that is not reading.
#[tokio::test]
async fn input_is_applied_while_an_update_is_being_written() {
    let screen = Screen::new(512, 384, Hint::Exact);
    let sink = Sink::default();
    let (a, b) = duplex(4096); // far smaller than the 786 KB update
    let srv = tokio::spawn(serve(
        b,
        screen.clone(),
        sink.clone(),
        RfbConfig {
            write_timeout: Duration::from_secs(10),
            ..cfg()
        },
    ));
    let mut c = RfbClient::connect(a, "RFB 003.008\n").await.unwrap();
    c.set_encodings(&[0]).await.unwrap();
    c.request_full().await.unwrap();
    // Do not read. Let the server fill the pipe and block on the write.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let t0 = Instant::now();
    c.key(true, 0x61).await.unwrap();
    c.key(false, 0x61).await.unwrap();
    c.pointer(1, 5, 6).await.unwrap();
    loop {
        if sink.log.lock().unwrap().len() >= 3 {
            break;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(2),
            "input waited for the stuck write: {:?}",
            sink.log.lock().unwrap()
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(
        sink.log.lock().unwrap().clone(),
        vec![
            Ev::Key(true, 0x61),
            Ev::Key(false, 0x61),
            Ev::Pointer(1, 5, 6)
        ]
    );
    // And the update still arrives intact once the client reads.
    update(&mut c).await;
    assert_eq!(c.fb, screen.snapshot());
    drop(c);
    srv.await.unwrap().unwrap();
}

/// Pixels of random-looking content, big enough to be a candidate for Raw.
fn noise_screen(w: u16, h: u16) -> Screen {
    let screen = Screen::new(w, h, Hint::Exact);
    let mut s = 0x9e37_79b9_7f4a_7c15u64;
    let mut g = screen.0.lock().unwrap();
    for p in g.px.chunks_exact_mut(4) {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        p[..3].copy_from_slice(&s.to_le_bytes()[..3]);
    }
    drop(g);
    screen
}

/// Runs two full-screen updates of `screen` over `stream_between` and returns the encodings of the
/// rectangles of the second one.
async fn second_update_encodings(screen: &Screen, slow_link: bool) -> Vec<i32> {
    let (c_end, s_end) = if slow_link {
        // A relay that moves the server's bytes in small pieces with a pause each: about 4 MB/s.
        let (c_end, relay_c) = duplex(1 << 20);
        let (relay_s, s_end) = duplex(8192);
        let (mut from_server, mut to_server) = tokio::io::split(relay_s);
        let (mut from_client, mut to_client) = tokio::io::split(relay_c);
        tokio::spawn(async move {
            let mut buf = vec![0u8; 8192];
            loop {
                let Ok(n) = from_server.read(&mut buf).await else {
                    break;
                };
                if n == 0 || to_client.write_all(&buf[..n]).await.is_err() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        });
        tokio::spawn(async move {
            let mut buf = vec![0u8; 8192];
            loop {
                let Ok(n) = from_client.read(&mut buf).await else {
                    break;
                };
                if n == 0 || to_server.write_all(&buf[..n]).await.is_err() {
                    break;
                }
            }
        });
        (c_end, s_end)
    } else {
        duplex(1 << 20)
    };
    let srv = tokio::spawn(serve(
        s_end,
        screen.clone(),
        Sink::default(),
        RfbConfig {
            write_timeout: Duration::from_secs(30),
            max_fps: 1000,
            ..cfg()
        },
    ));
    let mut c = RfbClient::connect(c_end, "RFB 003.008\n").await.unwrap();
    c.set_encodings(&[16, 0]).await.unwrap();
    c.request_full().await.unwrap();
    tokio::time::timeout(Duration::from_secs(30), c.read_update())
        .await
        .unwrap()
        .unwrap();
    c.request_full().await.unwrap();
    tokio::time::timeout(Duration::from_secs(30), c.read_update())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(c.fb, screen.snapshot(), "pixels must round-trip exactly");
    let encs = c.last_rects.iter().map(|(_, e)| *e).collect();
    drop(c);
    srv.abort();
    encs
}

/// Content ZRLE cannot shrink is sent Raw once the link has shown itself to be fast, and stays
/// ZRLE on a slow one; compressible content stays ZRLE either way.
#[tokio::test]
async fn adaptive_encoding_uses_raw_for_noise_only_on_a_fast_link() {
    let noise = noise_screen(640, 480); // 1.2 MB: large enough for the link estimate
    let fast = second_update_encodings(&noise, false).await;
    assert!(fast.iter().all(|e| *e == 0), "fast link, noise: {fast:?}");
    let slow = second_update_encodings(&noise, true).await;
    assert!(slow.iter().all(|e| *e == 16), "slow link, noise: {slow:?}");

    let flat = Screen::new(640, 480, Hint::Exact);
    flat.paint(Rect::full(640, 480), [3, 4, 5]);
    let fast_flat = second_update_encodings(&flat, false).await;
    assert!(
        fast_flat.iter().all(|e| *e == 16),
        "fast link, flat: {fast_flat:?}"
    );
}
