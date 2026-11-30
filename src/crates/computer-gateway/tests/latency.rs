#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The input-to-pixels latency and throughput harness.
//!
//! Everything runs for real: a gateway on a loopback port, a real Xvfb, a real X11 client as the
//! workload, WebSocket clients speaking RFB. Each sample is timed from the moment the test client
//! hands an input (or a draw) to the network until the viewer's decoded framebuffer shows the new
//! pixels, and the time is split into hops with the `hop-trace` marks that the gateway, the RFB
//! server and the X11 frame source leave on the way (see `computer_display::trace`).
//!
//! The tests print tables (run with `--nocapture`) and fail only on generous thresholds, which are
//! a regression guard and not a benchmark. Numbers depend on the build profile and on what else
//! the machine is doing, so every table says both: for the headline numbers run
//!
//! ```text
//! cargo test --release -p computer-gateway --test latency -- --include-ignored --nocapture --test-threads=1
//! ```
//!
//! `LATENCY_SAMPLES` (default 200) sets the sample count.
//!
//! # How hops are attributed
//!
//! A sample is one input or draw that changes exactly one thing on the screen. Early hops
//! (`WsIn`, `RfbRead`, `Injected`, `XWake`, `Damage`) take the first mark after the previous hop;
//! late hops (`Grabbed` .. `ClientRecv`) take the last mark before the pixels became visible, so
//! that an update split in two is charged to the one that delivered the change. A hop that is
//! marked by two threads can come out a few microseconds out of order; offsets are clamped to be
//! monotonic, which can move a few microseconds between two neighbouring hops and never changes
//! the end-to-end time.

mod support;

use computer_display::client::RfbClient;
use computer_display::trace::{self, mark, Hop};
use computer_display::x11::X11Input;
use computer_display::{InputSink, Rect};
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use std::time::{Duration, Instant};
use support::*;
use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    ChangeWindowAttributesAux, ConnectionExt as _, CreateWindowAux, ImageFormat, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::COPY_DEPTH_FROM_PARENT;

const COLOR_A: u32 = 0x0033_6699;
const COLOR_B: u32 = 0x0099_3366;

fn samples() -> usize {
    std::env::var("LATENCY_SAMPLES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(200)
        .max(20)
}

fn profile() -> &'static str {
    if cfg!(debug_assertions) {
        "debug (unoptimised)"
    } else {
        "release"
    }
}

fn loadavg() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .map(|s| s.split_whitespace().take(3).collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
}

fn header(title: &str) {
    eprintln!(
        "\n== {title}\n   build: {}; load average at start: {}; {} CPUs",
        profile(),
        loadavg(),
        std::thread::available_parallelism().map_or(0, |n| n.get())
    );
}

// ---- statistics -----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct Stats {
    n: usize,
    min: f64,
    p50: f64,
    p90: f64,
    p99: f64,
    max: f64,
    mean: f64,
}

/// Percentiles by the nearest-rank method, in milliseconds.
fn stats(mut v: Vec<f64>) -> Stats {
    assert!(!v.is_empty(), "no samples");
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    let at = |p: f64| v[(((n as f64) * p).ceil() as usize).clamp(1, n) - 1];
    Stats {
        n,
        min: v[0],
        p50: at(0.50),
        p90: at(0.90),
        p99: at(0.99),
        max: v[n - 1],
        mean: v.iter().sum::<f64>() / n as f64,
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn print_total(label: &str, s: &Stats) {
    eprintln!(
        "   {label}: n={} min {:.2} | p50 {:.2} | p90 {:.2} | p99 {:.2} | max {:.2} | mean {:.2} ms",
        s.n, s.min, s.p50, s.p90, s.p99, s.max, s.mean
    );
}

// ---- WebSocket plumbing ---------------------------------------------------------------------

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Like the shared helper but with Nagle off on the client socket, so the harness measures the
/// gateway and not the test client's own TCP behaviour.
async fn connect_ws(f: &Fixture, id: &str, token: &str) -> Ws {
    let mut req = stream_url(f.addr, id, token).into_client_request().unwrap();
    let h = req.headers_mut();
    h.insert("x-ptyktos-tenant", TENANT.parse().unwrap());
    h.insert("origin", ORIGIN.parse().unwrap());
    h.insert("sec-websocket-protocol", "binary".parse().unwrap());
    let (ws, _) =
        tokio_tungstenite::connect_async_with_config(req, Some(WebSocketConfig::default()), true)
            .await
            .unwrap();
    ws
}

/// A WebSocket turned into a byte stream for `RfbClient`; marks `ClientRecv` per message.
fn marked_stream(ws: Ws) -> DuplexStream {
    let (a, b) = duplex(1 << 20);
    let (mut tx, mut rx) = ws.split();
    let (mut br, mut bw) = tokio::io::split(b);
    tokio::spawn(async move {
        while let Some(Ok(m)) = rx.next().await {
            if let Message::Binary(d) = m {
                mark(Hop::ClientRecv);
                if bw.write_all(&d).await.is_err() {
                    break;
                }
            }
        }
        let _ = bw.shutdown().await;
    });
    tokio::spawn(async move {
        let mut buf = vec![0u8; 8192];
        loop {
            match br.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if tx.send(Message::Binary(buf[..n].to_vec())).await.is_err() {
                        break;
                    }
                }
            }
        }
        let _ = tx.close().await;
    });
    a
}

async fn viewer(f: &Fixture, id: &str, token: &str) -> RfbClient<DuplexStream> {
    let s = marked_stream(connect_ws(f, id, token).await);
    tokio::time::timeout(
        Duration::from_secs(10),
        RfbClient::connect(s, "RFB 003.008\n"),
    )
    .await
    .expect("handshake timed out")
    .unwrap()
}

/// An RFB input client that writes straight to the WebSocket, so the time from `send` to the
/// gateway is the time of one WebSocket message and nothing else.
struct Human {
    tx: futures_util::stream::SplitSink<Ws, Message>,
    _keep: tokio::task::JoinHandle<()>,
}

impl Human {
    async fn connect(f: &Fixture, id: &str, token: &str) -> Human {
        let ws = connect_ws(f, id, token).await;
        let (mut tx, mut rx) = ws.split();
        let mut acc: Vec<u8> = Vec::new();
        async fn need(rx: &mut futures_util::stream::SplitStream<Ws>, acc: &mut Vec<u8>, n: usize) {
            while acc.len() < n {
                match tokio::time::timeout(Duration::from_secs(10), rx.next())
                    .await
                    .expect("RFB handshake timed out")
                {
                    Some(Ok(Message::Binary(d))) => acc.extend_from_slice(&d),
                    Some(Ok(_)) => {}
                    other => panic!("socket ended during the handshake: {other:?}"),
                }
            }
        }
        need(&mut rx, &mut acc, 12).await;
        tx.send(Message::Binary(b"RFB 003.008\n".to_vec()))
            .await
            .unwrap();
        need(&mut rx, &mut acc, 12 + 2).await;
        tx.send(Message::Binary(vec![1])).await.unwrap();
        need(&mut rx, &mut acc, 12 + 2 + 4).await;
        tx.send(Message::Binary(vec![1])).await.unwrap();
        need(&mut rx, &mut acc, 12 + 2 + 4 + 24).await;
        let name_len =
            u32::from_be_bytes(acc[12 + 2 + 4 + 20..12 + 2 + 4 + 24].try_into().unwrap());
        need(&mut rx, &mut acc, 12 + 2 + 4 + 24 + name_len as usize).await;
        // Keep reading so pings are answered and the socket never backs up.
        let keep = tokio::spawn(async move { while rx.next().await.is_some() {} });
        Human { tx, _keep: keep }
    }

    async fn send_raw(&mut self, m: Vec<u8>) {
        self.tx.send(Message::Binary(m)).await.unwrap();
    }

    async fn key(&mut self, down: bool, keysym: u32) {
        let mut m = vec![4, u8::from(down), 0, 0];
        m.extend(keysym.to_be_bytes());
        self.tx.send(Message::Binary(m)).await.unwrap();
    }
}

// ---- hop analysis ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Pick {
    First,
    Last,
}

/// Hop order and how each is picked. `ClientSend` is the start; `ClientVisible` the end.
const CHAIN: &[(Hop, Pick, &str)] = &[
    (
        Hop::WsIn,
        Pick::First,
        "gateway receives the WebSocket message",
    ),
    (Hop::RfbRead, Pick::First, "RFB task reads it"),
    (Hop::Injected, Pick::First, "XTEST requests written to X"),
    (
        Hop::XWake,
        Pick::First,
        "X repaints; frame task woken by X socket",
    ),
    (
        Hop::Damage,
        Pick::First,
        "damage read (incl. X repaint if no wake)",
    ),
    (
        Hop::StepStart,
        Pick::Last,
        "worker thread starts the capture step",
    ),
    (Hop::Grabbed, Pick::Last, "damaged pixels captured"),
    (Hop::Diffed, Pick::Last, "tiles diffed against the shadow"),
    (Hop::Encoded, Pick::Last, "rectangles encoded"),
    (Hop::Written, Pick::Last, "update written to the stream"),
    (Hop::WsOut, Pick::Last, "bridge hands it to the WebSocket"),
    (
        Hop::ClientRecv,
        Pick::Last,
        "client receives the WebSocket message",
    ),
    (
        Hop::ClientVisible,
        Pick::Last,
        "client decodes; pixels visible",
    ),
];

/// Hops that exist on a path with a human input (a WebSocket message and an RFB read).
const HUMAN: &[Hop] = &[Hop::WsIn, Hop::RfbRead, Hop::Injected];
/// Hops of a path that starts with an in-process injection.
const AGENT: &[Hop] = &[Hop::Injected];
/// A path that starts with a plain X draw.
const DRAWN: &[Hop] = &[];

/// Per-hop offsets (ms from `ClientSend`) for one sample; `None` where the hop was not marked.
fn offsets(log: &[(Hop, Instant)], start: &[Hop]) -> Option<Vec<Option<f64>>> {
    let t0 = log.iter().find(|(h, _)| *h == Hop::ClientSend)?.1;
    let vis = log.iter().rev().find(|(h, _)| *h == Hop::ClientVisible)?.1;
    let mut prev = t0;
    let mut out = Vec::new();
    for (hop, pick, _) in CHAIN {
        // The viewer's own requests also pass WsIn/RfbRead/Injected; only a path that starts
        // with that input counts them.
        if matches!(hop, Hop::WsIn | Hop::RfbRead | Hop::Injected) && !start.contains(hop) {
            out.push(None);
            continue;
        }
        let t = match pick {
            Pick::First => log
                .iter()
                .find(|(h, t)| h == hop && *t >= prev)
                .map(|(_, t)| *t),
            Pick::Last => log
                .iter()
                .rev()
                .find(|(h, t)| h == hop && *t <= vis && *t >= prev)
                .map(|(_, t)| *t),
        };
        match t {
            Some(t) => {
                prev = prev.max(t);
                out.push(Some(ms(prev.duration_since(t0))));
            }
            None => out.push(None),
        }
    }
    Some(out)
}

fn print_hops(all: &[Vec<Option<f64>>]) {
    eprintln!("   time to reach each hop from the one before (ms): median / p90 / max");
    let mut prev_col: Option<usize> = None;
    for (i, (_, _, label)) in CHAIN.iter().enumerate() {
        let present: Vec<&Vec<Option<f64>>> = all.iter().filter(|s| s[i].is_some()).collect();
        if present.len() < all.len() / 2 {
            continue; // a hop this scenario does not pass through
        }
        let deltas: Vec<f64> = present
            .iter()
            .filter_map(|s| {
                let here = s[i]?;
                let before = prev_col.and_then(|p| s[p]).unwrap_or(0.0);
                Some((here - before).max(0.0))
            })
            .collect();
        let st = stats(deltas);
        eprintln!(
            "     {:<46} {:>8.3} / {:>8.3} / {:>8.3}",
            label, st.p50, st.p90, st.max
        );
        prev_col = Some(i);
    }
}

// ---- the sampling loop ----------------------------------------------------------------------

/// A tiny xorshift so idle gaps are varied but identical from run to run.
struct Gaps(u64);
impl Gaps {
    fn next_ms(&mut self, lo: u64, hi: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        lo + self.0 % (hi - lo + 1)
    }
}

struct Run {
    totals: Vec<f64>,
    hops: Vec<Vec<Option<f64>>>,
}

/// Runs `n` samples. `trigger(i)` performs the input/draw for sample `i` and returns the pixel
/// `(x, y)` and `[B, G, R]` the viewer must show afterwards. The viewer keeps one incremental
/// request outstanding at all times, as noVNC does.
async fn sample_loop<F, Fut>(
    viewer: &mut RfbClient<DuplexStream>,
    n: usize,
    start: &[Hop],
    gap_ms: (u64, u64),
    mut trigger: F,
) -> Run
where
    F: FnMut(usize) -> Fut,
    Fut: std::future::Future<Output = (u16, u16, [u8; 3])>,
{
    let full = Rect::full(viewer.width, viewer.height);
    viewer.request(true, full).await.unwrap();
    let mut gaps = Gaps(0x9e37_79b9_7f4a_7c15);
    let mut run = Run {
        totals: Vec::new(),
        hops: Vec::new(),
    };
    // Warm-up: the first few samples pay for thread start-up and cold caches.
    for i in 0..n + 10 {
        tokio::time::sleep(Duration::from_millis(gaps.next_ms(gap_ms.0, gap_ms.1))).await;
        let _ = trace::take();
        let t0 = Instant::now();
        mark(Hop::ClientSend);
        let (x, y, want) = trigger(i).await;
        loop {
            let r = tokio::time::timeout(Duration::from_secs(5), viewer.read_update())
                .await
                .expect("no update after the input");
            r.unwrap();
            viewer.request(true, full).await.unwrap();
            if viewer.pixel(x, y) == Some(want) {
                break;
            }
        }
        mark(Hop::ClientVisible);
        let total = ms(t0.elapsed());
        let log = trace::take();
        if i >= 10 {
            run.totals.push(total);
            if let Some(o) = offsets(&log, start) {
                run.hops.push(o);
            }
        }
    }
    run
}

fn report(title: &str, run: &Run) -> Stats {
    header(title);
    let s = stats(run.totals.clone());
    print_total("end to end", &s);
    print_hops(&run.hops);
    s
}

// ---- scenarios ------------------------------------------------------------------------------

async fn start() -> (Fixture, String, String) {
    let f = Fixture::start().await;
    let id = f.create_probe().await;
    let view = f.mint(&id, "view", 3600).await;
    (f, id, view)
}

async fn take_over(f: &Fixture, id: &str) -> String {
    let ctl = f.mint(id, "control", 3600).await;
    assert_eq!(
        f.post_bearer(id, "takeover", &ctl, json!({})).await.status,
        200
    );
    ctl
}

/// A human's key press at the WebSocket until the workload's repaint (300x200 window) is visible.
async fn human_key(encodings: &[i32], gap_ms: (u64, u64), n: usize) -> Stats {
    let (f, id, view) = start().await;
    let ctl = take_over(&f, &id).await;
    let mut v = viewer(&f, &id, &view).await;
    let human = Human::connect(&f, &id, &ctl).await;
    v.set_encodings(encodings).await.unwrap();
    until_pixels(&mut v, "first frame", |c| {
        c.pixel(10, 10) == Some(bgr(COLOR_A))
    })
    .await;
    let human = std::sync::Arc::new(tokio::sync::Mutex::new(human));
    let run = sample_loop(&mut v, n, HUMAN, gap_ms, |i| {
        let want = if i.is_multiple_of(2) {
            COLOR_B
        } else {
            COLOR_A
        };
        let human = human.clone();
        async move {
            let mut human = human.lock().await;
            human.key(true, 0x61).await;
            human.key(false, 0x61).await;
            (10, 10, bgr(want))
        }
    })
    .await;
    report(
        &format!("human key at the WebSocket -> pixels visible (workload repaints 300x200; encodings {encodings:?}; {}-{} ms between keys)", gap_ms.0, gap_ms.1),
        &run,
    )
}

/// An X client draws a `w` x `h` window; the viewer must show it. No input path, so this is the
/// capture-to-glass pipeline on its own.
async fn draw(w: u16, h: u16, encodings: &[i32], n: usize) -> Stats {
    let (f, id, view) = start().await;
    let addr = f.computer(&id).x11_addr().expect("an X11 Computer");
    let (conn, screen) = addr.connect().unwrap();
    let root = conn.setup().roots[screen].root;
    let (wx, wy) = (320u16, 240u16);
    let win = conn.generate_id().unwrap();
    conn.create_window(
        COPY_DEPTH_FROM_PARENT,
        win,
        root,
        wx as i16,
        wy as i16,
        w,
        h,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new()
            .background_pixel(COLOR_A)
            .override_redirect(1),
    )
    .unwrap();
    conn.map_window(win).unwrap();
    conn.flush().unwrap();
    conn.get_input_focus().unwrap().reply().unwrap();
    let mut v = viewer(&f, &id, &view).await;
    v.set_encodings(encodings).await.unwrap();
    let (px, py) = (wx + 1, wy + 1);
    until_pixels(&mut v, "the window", |c| {
        c.pixel(px, py) == Some(bgr(COLOR_A))
    })
    .await;
    let run = sample_loop(&mut v, n, DRAWN, TYPING_GAP_MS, |i| {
        let want = if i.is_multiple_of(2) {
            COLOR_B
        } else {
            COLOR_A
        };
        let conn: &RustConnection = &conn;
        async move {
            conn.change_window_attributes(
                win,
                &ChangeWindowAttributesAux::new().background_pixel(want),
            )
            .unwrap();
            conn.clear_area(false, win, 0, 0, 0, 0).unwrap();
            conn.flush().unwrap();
            (px, py, bgr(want))
        }
    })
    .await;
    report(
        &format!(
            "X client draws {w}x{h} -> pixels visible (no input path; encodings {encodings:?})"
        ),
        &run,
    )
}

/// What an in-process agent does: XTEST straight into the display, no WebSocket and no RFB read.
async fn agent_key(n: usize) -> Stats {
    let (f, id, view) = start().await;
    let addr = f.computer(&id).x11_addr().expect("an X11 Computer");
    let inj = X11Input::connect(&addr).unwrap();
    let mut v = viewer(&f, &id, &view).await;
    v.set_encodings(&[16, 0]).await.unwrap();
    until_pixels(&mut v, "first frame", |c| {
        c.pixel(10, 10) == Some(bgr(COLOR_A))
    })
    .await;
    let inj = std::sync::Arc::new(std::sync::Mutex::new(inj));
    let run = sample_loop(&mut v, n, AGENT, TYPING_GAP_MS, |i| {
        let want = if i.is_multiple_of(2) {
            COLOR_B
        } else {
            COLOR_A
        };
        let inj = inj.clone();
        async move {
            let mut inj = inj.lock().unwrap();
            inj.key(true, 0x61).unwrap();
            mark(Hop::Injected);
            inj.key(false, 0x61).unwrap();
            (10, 10, bgr(want))
        }
    })
    .await;
    report(
        "agent key via XTEST -> pixels visible (workload repaints 300x200)",
        &run,
    )
}

// ---- throughput and CPU ---------------------------------------------------------------------

/// utime + stime of a process in clock ticks (assumed 100 per second, the Linux default).
fn cpu_ticks(pid: u32) -> u64 {
    cpu_ticks_path(&format!("/proc/{pid}/stat"))
}

fn cpu_ticks_path(path: &str) -> u64 {
    let Ok(s) = std::fs::read_to_string(path) else {
        return 0;
    };
    let Some((_, rest)) = s.rsplit_once(')') else {
        return 0;
    };
    let f: Vec<&str> = rest.split_whitespace().collect();
    // After the command: state(0) ppid(1) ... utime(11) stime(12).
    let get = |i: usize| f.get(i).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    get(11) + get(12)
}

/// Child processes of this test whose command is `name`.
fn children_named(name: &str) -> Vec<u32> {
    let me = std::process::id();
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir("/proc") {
        for e in rd.flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
                continue;
            };
            let Ok(s) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
                continue;
            };
            let Some((head, rest)) = s.rsplit_once(')') else {
                continue;
            };
            let comm = head.split_once('(').map_or("", |(_, c)| c);
            let ppid = rest
                .split_whitespace()
                .nth(1)
                .and_then(|p| p.parse::<u32>().ok());
            if comm == name && ppid == Some(me) {
                out.push(pid);
            }
        }
    }
    out
}

/// Reads whole FramebufferUpdates off a WebSocket without decoding them, and says how many bytes
/// each was. Costs next to nothing, so the process CPU time that remains is the server's.
struct Framing {
    rx: futures_util::stream::SplitStream<Ws>,
    tx: futures_util::stream::SplitSink<Ws, Message>,
    buf: std::collections::VecDeque<u8>,
}

impl Framing {
    async fn fill(&mut self, n: usize) {
        while self.buf.len() < n {
            match tokio::time::timeout(Duration::from_secs(10), self.rx.next())
                .await
                .expect("update stalled")
            {
                Some(Ok(Message::Binary(d))) => self.buf.extend(d.iter()),
                Some(Ok(_)) => {}
                other => panic!("socket ended: {other:?}"),
            }
        }
    }
    async fn take(&mut self, n: usize) -> Vec<u8> {
        self.fill(n).await;
        self.buf.drain(..n).collect()
    }
    async fn skip(&mut self, mut n: usize) {
        while n > 0 {
            if self.buf.is_empty() {
                self.fill(1).await;
            }
            let k = n.min(self.buf.len());
            self.buf.drain(..k);
            n -= k;
        }
    }
    async fn send(&mut self, m: Vec<u8>) {
        self.tx.send(Message::Binary(m)).await.unwrap();
    }
    async fn handshake(&mut self) {
        let _ = self.take(12).await;
        self.send(b"RFB 003.008\n".to_vec()).await;
        let _ = self.take(2).await;
        self.send(vec![1]).await;
        let _ = self.take(4).await;
        self.send(vec![1]).await;
        let head = self.take(24).await;
        let n = u32::from_be_bytes(head[20..24].try_into().unwrap()) as usize;
        let _ = self.take(n).await;
    }
    async fn set_encodings(&mut self, encs: &[i32]) {
        let mut m = vec![2, 0];
        m.extend((encs.len() as u16).to_be_bytes());
        for e in encs {
            m.extend(e.to_be_bytes());
        }
        self.send(m).await;
    }
    async fn request(&mut self, incremental: bool, w: u16, h: u16) {
        let mut m = vec![3, u8::from(incremental)];
        for v in [0u16, 0, w, h] {
            m.extend(v.to_be_bytes());
        }
        self.send(m).await;
    }
    /// Reads one update, returns (bytes on the wire, rectangles).
    async fn update(&mut self) -> (usize, usize) {
        let head = self.take(4).await;
        assert_eq!(head[0], 0, "not a FramebufferUpdate");
        let n = usize::from(u16::from_be_bytes([head[2], head[3]]));
        let mut bytes = 4;
        for _ in 0..n {
            let h = self.take(12).await;
            let w = usize::from(u16::from_be_bytes([h[4], h[5]]));
            let ht = usize::from(u16::from_be_bytes([h[6], h[7]]));
            let enc = i32::from_be_bytes([h[8], h[9], h[10], h[11]]);
            bytes += 12;
            match enc {
                0 => {
                    self.skip(w * ht * 4).await;
                    bytes += w * ht * 4;
                }
                16 => {
                    let l = self.take(4).await;
                    let len = u32::from_be_bytes(l.try_into().unwrap()) as usize;
                    self.skip(len).await;
                    bytes += 4 + len;
                }
                other => panic!("unexpected encoding {other}"),
            }
        }
        (bytes, n)
    }
}

async fn framing_client(f: &Fixture, id: &str, token: &str) -> Framing {
    let (tx, rx) = connect_ws(f, id, token).await.split();
    let mut c = Framing {
        rx,
        tx,
        buf: Default::default(),
    };
    c.handshake().await;
    c
}

/// Fills the screen with a full-size window drawn by `paint`.
fn full_screen_window(conn: &RustConnection, root: u32, w: u16, h: u16) -> u32 {
    let win = conn.generate_id().unwrap();
    conn.create_window(
        COPY_DEPTH_FROM_PARENT,
        win,
        root,
        0,
        0,
        w,
        h,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new()
            .background_pixel(0)
            .override_redirect(1),
    )
    .unwrap();
    conn.map_window(win).unwrap();
    conn.flush().unwrap();
    conn.get_input_focus().unwrap().reply().unwrap();
    win
}

/// Pseudo-random 32-bit pixels, strips of 60 rows (small enough for any X request limit).
fn paint_noise(conn: &RustConnection, win: u32, gc: u32, w: u16, h: u16, seed: u64) {
    let mut s = seed | 1;
    let mut y = 0u16;
    while y < h {
        let rows = 60.min(h - y);
        let mut data = vec![0u8; usize::from(w) * usize::from(rows) * 4];
        for px in data.chunks_exact_mut(4) {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            px.copy_from_slice(&(s as u32 & 0x00ff_ffff).to_le_bytes());
        }
        conn.put_image(
            ImageFormat::Z_PIXMAP,
            win,
            gc,
            w,
            rows,
            0,
            y as i16,
            0,
            24,
            &data,
        )
        .unwrap();
        y += rows;
    }
    conn.flush().unwrap();
}

struct Throughput {
    fps: f64,
    server_cpu_ms_per_frame: f64,
    xvfb_cpu_ms_per_frame: f64,
    kib_per_frame: f64,
}

/// How many full-screen updates per second reach a client, and what each costs in CPU.
///
/// `forced` asks for every frame non-incrementally (the server re-reads and re-sends the whole
/// screen each time). Otherwise a drawer repaints the whole screen continuously and the client
/// asks incrementally, which is what a video-like workload looks like to the gateway.
async fn throughput(encoding: i32, noise: bool, forced: bool, max_fps: u32) -> Throughput {
    let f = Fixture::start_with(|c| c.max_fps = max_fps).await;
    let id = f.create_probe().await;
    let view = f.mint(&id, "view", 3600).await;
    let addr = f.computer(&id).x11_addr().expect("an X11 Computer");
    let (conn, screen) = addr.connect().unwrap();
    let root = conn.setup().roots[screen].root;
    let (w, h) = (640u16, 480u16);
    let win = full_screen_window(&conn, root, w, h);
    let gc = conn.generate_id().unwrap();
    conn.create_gc(gc, win, &x11rb::protocol::xproto::CreateGCAux::new())
        .unwrap();
    if noise {
        paint_noise(&conn, win, gc, w, h, 7);
    } else {
        conn.change_window_attributes(
            win,
            &ChangeWindowAttributesAux::new().background_pixel(COLOR_A),
        )
        .unwrap();
        conn.clear_area(false, win, 0, 0, 0, 0).unwrap();
        conn.flush().unwrap();
    }
    conn.get_input_focus().unwrap().reply().unwrap();
    let mut c = framing_client(&f, &id, &view).await;
    c.set_encodings(&[encoding, 0]).await;
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let drawer_tid = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let drawer = if forced {
        None
    } else {
        let stop = stop.clone();
        let tid = drawer_tid.clone();
        Some(std::thread::spawn(move || {
            // The drawer stands in for another process (a video player); its CPU is not the gateway's.
            let id = std::fs::read_link("/proc/thread-self")
                .ok()
                .and_then(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .and_then(|n| n.parse::<u32>().ok())
                })
                .unwrap_or(0);
            tid.store(id, std::sync::atomic::Ordering::SeqCst);
            let mut i = 0u64;
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                if noise {
                    paint_noise(&conn, win, gc, w, h, 100 + i);
                } else {
                    let col = if i.is_multiple_of(2) {
                        COLOR_B
                    } else {
                        COLOR_A
                    };
                    let _ = conn.change_window_attributes(
                        win,
                        &ChangeWindowAttributesAux::new().background_pixel(col),
                    );
                    let _ = conn.clear_area(false, win, 0, 0, 0, 0);
                    let _ = conn.flush();
                }
                // A round trip so the drawer cannot run unboundedly ahead of the X server.
                let _ = conn.get_input_focus().map(|c| c.reply());
                i += 1;
            }
        }))
    };
    // Warm up for half a second, then measure for three.
    c.request(false, w, h).await;
    let warm = Instant::now();
    while warm.elapsed() < Duration::from_millis(500) {
        let _ = c.update().await;
        c.request(!forced, w, h).await;
    }
    let me = std::process::id();
    let xvfb = children_named("Xvfb");
    let dtid = drawer_tid.load(std::sync::atomic::Ordering::SeqCst);
    let drawer_ticks = || {
        if dtid == 0 {
            0
        } else {
            cpu_ticks_path(&format!("/proc/{me}/task/{dtid}/stat"))
        }
    };
    let (c0, x0, d0) = (
        cpu_ticks(me),
        xvfb.iter().map(|p| cpu_ticks(*p)).sum::<u64>(),
        drawer_ticks(),
    );
    let t0 = Instant::now();
    let (mut frames, mut bytes) = (0u64, 0usize);
    while t0.elapsed() < Duration::from_secs(3) {
        let (b, _) = c.update().await;
        bytes += b;
        frames += 1;
        c.request(!forced, w, h).await;
    }
    let secs = t0.elapsed().as_secs_f64();
    let (c1, x1, d1) = (
        cpu_ticks(me),
        xvfb.iter().map(|p| cpu_ticks(*p)).sum::<u64>(),
        drawer_ticks(),
    );
    let c1 = c1.saturating_sub(d1.saturating_sub(d0));
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    if let Some(d) = drawer {
        let _ = d.join();
    }
    let n = frames.max(1) as f64;
    Throughput {
        fps: frames as f64 / secs,
        server_cpu_ms_per_frame: c1.saturating_sub(c0) as f64 * 10.0 / n,
        xvfb_cpu_ms_per_frame: x1.saturating_sub(x0) as f64 * 10.0 / n,
        kib_per_frame: bytes as f64 / n / 1024.0,
    }
}

fn print_throughput(rows: &[(&str, Throughput)]) {
    eprintln!(
        "   {:<46} {:>8} {:>14} {:>14} {:>10}",
        "case", "frames/s", "gateway ms/fr", "Xvfb ms/fr", "KiB/frame"
    );
    for (name, t) in rows {
        eprintln!(
            "   {:<46} {:>8.1} {:>14.2} {:>14.2} {:>10.1}",
            name, t.fps, t.server_cpu_ms_per_frame, t.xvfb_cpu_ms_per_frame, t.kib_per_frame
        );
    }
}

// ---- the tests ------------------------------------------------------------------------------

/// The tests measure time and CPU, so they run one at a time even when the harness runs tests in
/// parallel: another test's Xvfb and threads would otherwise be part of every number.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Generous bounds: they catch a return to the old behaviour (a 33 ms pacing floor, a 250 ms idle
/// poll) on a loaded debug build without flaking on a slow machine. See docs/desktop/computers/latency-pixels.md.
fn guard(name: &str, s: &Stats, p50_ms: f64, p99_ms: f64) {
    assert!(
        s.p50 < p50_ms,
        "{name}: median {:.2} ms is over the {p50_ms} ms guard",
        s.p50
    );
    assert!(
        s.p99 < p99_ms,
        "{name}: p99 {:.2} ms is over the {p99_ms} ms guard",
        s.p99
    );
}

/// The regression guards that run with the ordinary test suite: 60 samples of a person typing, and
/// 60 small draws with no input path. The bounds are generous (a debug build on a loaded shared VM
/// must pass) and are meant to catch a return of the old behaviour, which polled for damage behind
/// a 33 ms spacing and showed a small draw after a median of 14 ms even on an idle machine, against
/// about 1 ms now. (`computer-display`'s own tests pin the mechanism: wake-ups instead of polling, and
/// the burst allowance, independent of build profile and machine load.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn guard_key_to_pixels_latency() {
    let _one = ONE_AT_A_TIME.lock().await;
    let s = human_key(&[16, 0], TYPING_GAP_MS, 60).await;
    guard("human key, typing", &s, 40.0, 400.0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn guard_a_small_draw_is_shown_without_waiting_for_a_poll() {
    let _one = ONE_AT_A_TIME.lock().await;
    let s = draw(16, 16, &[16, 0], 60).await;
    guard("16x16 draw", &s, 6.0, 100.0);
}

/// The full tables. Slow, so ignored by default: `-- --ignored --nocapture --test-threads=1`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "measurement; run with --ignored"]
async fn table_human_key_to_pixels() {
    let _one = ONE_AT_A_TIME.lock().await;
    let s = human_key(&[16, 0], TYPING_GAP_MS, samples()).await;
    guard("human key (ZRLE)", &s, GUARD_P50_MS, GUARD_P99_MS);
    let s = human_key(&[0], TYPING_GAP_MS, samples()).await;
    guard("human key (Raw)", &s, GUARD_P50_MS, GUARD_P99_MS);
}

/// Keys faster than the frame cap: the burst allowance, then the sustained cap, decide the latency.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "measurement; run with --ignored"]
async fn table_human_key_to_pixels_back_to_back() {
    let _one = ONE_AT_A_TIME.lock().await;
    let s = human_key(&[16, 0], (0, 4), samples()).await;
    guard("human key, back to back", &s, GUARD_P50_MS, GUARD_P99_MS);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "measurement; run with --ignored"]
async fn table_agent_key_to_pixels() {
    let _one = ONE_AT_A_TIME.lock().await;
    let s = agent_key(samples()).await;
    guard("agent key", &s, GUARD_P50_MS, GUARD_P99_MS);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "measurement; run with --ignored"]
async fn table_draws_to_pixels() {
    let _one = ONE_AT_A_TIME.lock().await;
    let s = draw(16, 16, &[16, 0], samples()).await;
    guard("16x16 draw", &s, GUARD_P50_MS, GUARD_P99_MS);
    let s = draw(300, 200, &[16, 0], samples()).await;
    guard("300x200 draw", &s, GUARD_P50_MS, GUARD_P99_MS);
}

/// A viewer that waits for a change that never comes must cost next to nothing: the connection
/// sleeps on the X socket instead of polling.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "measurement; run with --ignored"]
async fn table_idle_viewer_cpu() {
    let _one = ONE_AT_A_TIME.lock().await;
    header("one viewer with a request pending and a static screen, 4 s");
    let (f, id, view) = start().await;
    let mut c = framing_client(&f, &id, &view).await;
    c.set_encodings(&[16, 0]).await;
    c.request(false, 640, 480).await;
    let _ = c.update().await;
    c.request(true, 640, 480).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let me = std::process::id();
    let c0 = cpu_ticks(me);
    tokio::time::sleep(Duration::from_secs(4)).await;
    let ms = c1_minus(cpu_ticks(me), c0) * 10.0 / 4.0;
    eprintln!(
        "   process CPU while idle: {ms:.1} ms per second (gateway, one viewer, probe workload)"
    );
    assert!(
        ms < 40.0,
        "an idle viewer costs {ms:.1} ms of CPU per second"
    );
}

fn c1_minus(a: u64, b: u64) -> f64 {
    a.saturating_sub(b) as f64
}

/// What one input event costs the gateway end to end (parse, gate, audit counters, XTEST).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "measurement; run with --ignored"]
async fn table_input_event_cost() {
    let _one = ONE_AT_A_TIME.lock().await;
    header("cost of one pointer event through the gate (rate limit raised so none are dropped)");
    let f = Fixture::start_with(|c| {
        c.rate_input = computer_gateway::config::Bucket {
            per_second: 1.0e6,
            burst: 1.0e6,
        };
    })
    .await;
    let id = f.create_probe().await;
    let ctl = take_over(&f, &id).await;
    let mut human = Human::connect(&f, &id, &ctl).await;
    let n = 4000u64;
    let computer = f.computer(&id);
    let before = computer
        .metrics()
        .human_input_accepted
        .load(std::sync::atomic::Ordering::Relaxed);
    let t0 = Instant::now();
    for i in 0..n {
        let mut m = vec![5, 0];
        m.extend(((i % 600) as u16).to_be_bytes());
        m.extend(((i % 400) as u16).to_be_bytes());
        human.send_raw(m).await;
    }
    loop {
        let got = computer
            .metrics()
            .human_input_accepted
            .load(std::sync::atomic::Ordering::Relaxed)
            - before;
        if got >= n {
            break;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(20),
            "only {got} of {n} arrived"
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    let per = t0.elapsed().as_secs_f64() * 1e6 / n as f64;
    eprintln!(
        "   {n} pointer events in {:.1} ms: {per:.1} microseconds each",
        ms(t0.elapsed())
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "measurement; run with --ignored"]
async fn table_throughput_and_cpu_per_frame() {
    let _one = ONE_AT_A_TIME.lock().await;
    header("full-screen 640x480 throughput and CPU per frame (3 s per row, after 0.5 s warm-up)");
    eprintln!("   gateway column = this test process (server plus a framing-only client); Xvfb = the X server");
    let mut rows = Vec::new();
    for (name, enc, noise, forced) in [
        ("raw, solid, forced full requests", 0, false, true),
        ("zrle, solid, forced full requests", 16, false, true),
        ("raw, noise, forced full requests", 0, true, true),
        ("zrle, noise, forced full requests", 16, true, true),
        ("zrle, solid, whole-screen repaint stream", 16, false, false),
        ("zrle, noise, whole-screen repaint stream", 16, true, false),
    ] {
        let t = throughput(enc, noise, forced, 1000).await;
        rows.push((name, t));
    }
    print_throughput(&rows);
    for (name, t) in &rows {
        assert!(t.fps > 0.5, "{name}: only {:.1} frames/s", t.fps);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_default_frame_cap_still_holds() {
    let _one = ONE_AT_A_TIME.lock().await;
    // The configured cap must stay a cap: lowering latency is not a licence to exceed it for a
    // sustained stream. A cap of 5/s binds on any machine that can make 5 frames a second.
    let t = throughput(16, false, true, 5).await;
    eprintln!(
        "   cap 5/s, zrle, solid, forced full requests: {:.1} frames/s",
        t.fps
    );
    assert!(t.fps < 5.6, "{:.1} frames/s is over the 5/s cap", t.fps);
    assert!(
        t.fps > 2.5,
        "{:.1} frames/s: the cap is starving the stream",
        t.fps
    );
}

/// Gaps between inputs for a person typing (about 10 to 25 keys a second): under the frame cap.
const TYPING_GAP_MS: (u64, u64) = (40, 90);
const GUARD_P50_MS: f64 = 400.0;
const GUARD_P99_MS: f64 = 1500.0;
