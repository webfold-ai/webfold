//! The RFB server connection: handshake, then the update/input loop.
//!
//! # Authentication
//!
//! The only security type offered is **None**. That is acceptable ONLY because the transport is
//! already authenticated and authorised before it is handed to [`serve`]: the Computer gateway
//! checks the capability token and its scope, then bridges the WebSocket to this function. Never
//! expose [`serve`] on a raw socket.
//!
//! # How an update is made
//!
//! One task per connection reads client messages, applies input at once, and decides when an update
//! is due. Everything that touches the frame source and costs CPU (reading the damage, capturing the
//! damaged rectangles, diffing tiles, encoding) runs as one blocking step on a worker thread and
//! comes back as a finished message, so input is still read and applied while a large update is
//! being built or written.
//!
//! A step starts as soon as three things hold: the client has a request pending, something it asked
//! about is known to have changed, and the frame-rate cap ([`RfbConfig::max_fps`] and
//! [`RfbConfig::burst`]) has a token. A source that offers [`FrameSource::wake_fd`] wakes the task
//! the moment its connection has news; otherwise the source is polled every few milliseconds, and
//! one that gives no hints at all is captured and diffed once per frame interval.

use crate::diff::diff_region;
use crate::pace::Pacer;
use crate::pixel::PixelFormat;
use crate::proto::{ClientMsg, ClientParser};
use crate::region::Region;
use crate::trace::{mark, Hop};
use crate::types::{Damage, FrameSource, InputSink, Rect, RfbError, SinkError, SourceError};
use crate::zrle::ZrleEncoder;
use std::time::{Duration, Instant};
use tokio::io::unix::AsyncFd;
use tokio::io::{
    split, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, Interest, ReadHalf, WriteHalf,
};
use tokio::task::JoinHandle;
use tokio::time::{sleep_until, timeout};

/// How often damage hints are drained when nothing else would, so a viewer that stops asking for
/// updates cannot make the source accumulate events without bound. It is also the backstop for a
/// missed wake-up. It is not on the path of any update.
const IDLE_DRAIN_EVERY: Duration = Duration::from_millis(250);

/// How often a source that has damage hints but no wake descriptor is asked for them while the
/// client waits. A hint-less source is captured once per frame interval instead.
const POLL_EVERY: Duration = Duration::from_millis(8);

/// A write must have moved at least this much for its duration to say anything about the link:
/// smaller ones land in pipe and socket buffers.
const LINK_SAMPLE_MIN: usize = 512 * 1024;
/// At or above this many bytes per second the link is treated as fast (about 800 Mbit/s).
const LINK_FAST_BPS: f64 = 100e6;
/// Only updates covering at least this many pixels are candidates for Raw instead of ZRLE.
const RAW_MIN_PIXELS: usize = 16 * 1024;

const ENC_RAW: i32 = 0;
const ENC_ZRLE: i32 = 16;
const ENC_DESKTOP_SIZE: i32 = -223;

/// Per-connection limits and options.
#[derive(Clone, Debug)]
pub struct RfbConfig {
    /// Desktop name sent in ServerInit (truncated to 255 bytes).
    pub name: String,
    /// The whole handshake must finish within this.
    pub handshake_timeout: Duration,
    /// An update to the client that takes longer than this to write ends the connection (slow
    /// reader).
    pub write_timeout: Duration,
    /// The connection ends when the client sends no byte for this long.
    pub idle_timeout: Duration,
    /// Upper bound on framebuffer updates per second, sustained.
    pub max_fps: u32,
    /// How many updates may go out back to back after a quiet moment before `max_fps` applies
    /// (a token bucket of this size). With 1 a change always waits for the interval since the
    /// previous update; with a few, an isolated keystroke is shown at once.
    pub burst: u32,
    /// `ClientCutText` longer than this ends the connection; shorter text is read and dropped.
    pub max_cut_text: u32,
    /// Refuse a framebuffer with more pixels than this.
    pub max_pixels: usize,
}

impl Default for RfbConfig {
    fn default() -> Self {
        Self {
            name: "Computer".into(),
            handshake_timeout: Duration::from_secs(10),
            write_timeout: Duration::from_secs(15),
            idle_timeout: Duration::from_secs(300),
            max_fps: 30,
            burst: 3,
            max_cut_text: 256 * 1024,
            max_pixels: 8192 * 4320,
        }
    }
}

/// What happened on a connection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionStats {
    /// FramebufferUpdate messages sent.
    pub updates: u64,
    /// Rectangles sent.
    pub rects: u64,
    /// Bytes written to the client.
    pub bytes_out: u64,
    /// Key events received.
    pub keys: u64,
    /// Pointer events received.
    pub pointers: u64,
    /// Input events the sink refused.
    pub inputs_refused: u64,
    /// Cut-text messages read and dropped.
    pub cut_text_dropped: u64,
    /// Encoding in use at the end ("raw" or "zrle").
    pub encoding: &'static str,
}

struct Pending {
    rect: Rect,
    force: bool,
}

/// An estimate of how fast the client's link drains, from how long large writes took.
#[derive(Debug, Default)]
struct Link {
    bytes_per_s: Option<f64>,
}

impl Link {
    fn observe(&mut self, bytes: usize, took: Duration) {
        if bytes < LINK_SAMPLE_MIN {
            return;
        }
        let rate = bytes as f64 / took.as_secs_f64().max(1e-6);
        self.bytes_per_s = Some(match self.bytes_per_s {
            None => rate,
            Some(old) => 0.7 * old + 0.3 * rate,
        });
    }

    /// Fast enough that sending more bytes is cheaper than compressing them.
    fn fast(&self) -> bool {
        self.bytes_per_s.is_some_and(|b| b >= LINK_FAST_BPS)
    }
}

/// True when a sample of the pixels of `r` (inside `px`, rows of `stride` bytes) says that
/// neighbouring pixels almost never match: photographs, video and noise, which ZRLE barely shrinks.
fn looks_incompressible(px: &[u8], stride: usize, r: &Rect, ox: usize, oy: usize) -> bool {
    const SAMPLES: usize = 512;
    let (w, h) = (usize::from(r.w), usize::from(r.h));
    if w < 2 {
        return false;
    }
    let total = w * h;
    let step = (total / SAMPLES).max(1);
    let (mut seen, mut equal) = (0usize, 0usize);
    let mut i = 0;
    while i < total {
        let (x, y) = (i % w, i / w);
        if x + 1 < w {
            let o = (oy + y) * stride + (ox + x) * 4;
            if let (Some(a), Some(b)) = (px.get(o..o + 3), px.get(o + 4..o + 7)) {
                seen += 1;
                equal += usize::from(a == b);
            }
        }
        i += step;
    }
    seen >= SAMPLES / 4 && equal * 4 < seen
}

enum StepOut {
    /// Nothing to send (no change found, or the request area is quiet).
    Nothing,
    /// The desktop has this size now.
    Resized(u16, u16),
    /// `Pipeline::msg` holds a FramebufferUpdate of this many rectangles.
    Update(usize),
}

/// Everything the blocking side owns: the source, the shadow framebuffer of what the client has,
/// and the buffers and encoder that turn changes into a message. It moves into a worker thread for
/// a step and back, so none of it is ever shared.
struct Pipeline<F> {
    source: F,
    size: (u16, u16),
    /// What the client has, `B, G, R, X` rows.
    shadow: Vec<u8>,
    primed: bool,
    /// Damage reported by the source and not yet captured.
    dirty: Region,
    /// Damage arrived since the last capture (so a quiet `dirty` is not captured again).
    fresh: bool,
    /// The source gave a real answer (not "unknown") the last time it was asked.
    hinted: bool,
    fmt: PixelFormat,
    use_zrle: bool,
    zrle: ZrleEncoder,
    /// Set from the link estimate before each step.
    raw_when_incompressible: bool,
    grabbed: Vec<u8>,
    msg: Vec<u8>,
    changed: Vec<(Rect, usize)>,
}

impl<F: FrameSource> Pipeline<F> {
    fn new(source: F, w: u16, h: u16) -> Self {
        Self {
            source,
            size: (w, h),
            shadow: vec![0; usize::from(w) * usize::from(h) * 4],
            primed: false,
            dirty: Region::default(),
            fresh: false,
            hinted: false,
            fmt: PixelFormat::NATIVE,
            use_zrle: false,
            zrle: ZrleEncoder::new(),
            raw_when_incompressible: false,
            grabbed: Vec::new(),
            msg: Vec::new(),
            changed: Vec::new(),
        }
    }

    fn resize(&mut self, w: u16, h: u16) {
        self.size = (w, h);
        self.shadow = vec![0; usize::from(w) * usize::from(h) * 4];
        self.primed = false;
        self.dirty.clear();
        self.fresh = false;
    }

    /// Asks the source for damage and folds the answer into `dirty`.
    fn absorb_damage(&mut self) -> Result<(), SourceError> {
        let full = Rect::full(self.size.0, self.size.1);
        match self.source.damage()? {
            Damage::Unknown => {
                self.hinted = false;
                self.dirty.clear();
            }
            Damage::None => self.hinted = true,
            Damage::Rects(rs) => {
                self.hinted = true;
                let mut added = false;
                for r in rs {
                    let r = r.intersect(&full);
                    if !r.is_empty() {
                        self.dirty.add(r);
                        added = true;
                    }
                }
                if added {
                    self.fresh = true;
                    mark(Hop::Damage);
                }
            }
        }
        Ok(())
    }

    /// Whether a step for `rect` has anything to do, from what is already known.
    fn wants_step(&self, rect: &Rect, force: bool) -> bool {
        force
            || !self.primed
            || !self.hinted
            || (self.fresh
                && self
                    .dirty
                    .rects()
                    .iter()
                    .any(|d| !d.intersect(rect).is_empty()))
    }

    /// Reads the damage, captures what changed inside `rect`, diffs it against the shadow and, if
    /// anything differs, leaves a finished FramebufferUpdate in `msg`.
    fn step(&mut self, rect: Rect, force_request: bool) -> Result<StepOut, RfbError> {
        mark(Hop::StepStart);
        let size = self.source.size()?;
        if size != self.size {
            return Ok(StepOut::Resized(size.0, size.1));
        }
        let full = Rect::full(size.0, size.1);
        let area = rect.intersect(&full);
        let force = force_request || !self.primed;
        self.absorb_damage()?;
        let regions: Vec<Rect> = if force || !self.hinted {
            vec![area]
        } else {
            self.dirty.clipped(&area)
        }
        .into_iter()
        .filter(|r| !r.is_empty())
        .collect();
        // Whatever lies inside the request is captured below (or was empty); what sticks out of it
        // stays for a request that asks for it, and does not wake this one again.
        self.dirty.remove_inside(&area);
        self.fresh = false;
        if regions.is_empty() {
            return Ok(StepOut::Nothing);
        }

        self.source.grab_regions(&regions, &mut self.grabbed)?;
        mark(Hop::Grabbed);
        let want: usize = regions.iter().map(|r| r.area() * 4).sum();
        if self.grabbed.len() != want {
            return Err(RfbError::Source(SourceError(
                "frame source returned a wrong-sized grab".into(),
            )));
        }

        // Diff every region against the shadow.
        let stride = usize::from(size.0) * 4;
        self.changed.clear();
        let mut offset = 0usize;
        let mut rects = Vec::new();
        for (i, region) in regions.iter().enumerate() {
            let n = region.area() * 4;
            let Some(px) = self.grabbed.get(offset..offset + n) else {
                break;
            };
            rects.clear();
            diff_region(&mut self.shadow, stride, *region, px, force, &mut rects);
            self.changed.extend(rects.iter().map(|r| (*r, i)));
            offset += n;
        }
        self.primed = true;
        mark(Hop::Diffed);
        if self.changed.is_empty() {
            return Ok(StepOut::Nothing);
        }

        // Encode the changed rectangles straight out of the capture.
        let count = u16::try_from(self.changed.len())
            .map_err(|_| RfbError::Protocol("too many rectangles in one update".into()))?;
        self.msg.clear();
        self.msg.extend_from_slice(&[0, 0]);
        self.msg.extend_from_slice(&count.to_be_bytes());
        let mut starts = Vec::with_capacity(regions.len());
        let mut o = 0usize;
        for r in &regions {
            starts.push(o);
            o += r.area() * 4;
        }
        for (r, i) in &self.changed {
            let (Some(region), Some(&start)) = (regions.get(*i), starts.get(*i)) else {
                return Err(RfbError::Protocol("rectangle without a capture".into()));
            };
            let rstride = usize::from(region.w) * 4;
            let end = start + region.area() * 4;
            let px = self
                .grabbed
                .get(start..end)
                .ok_or_else(|| RfbError::Protocol("rectangle outside the capture".into()))?;
            let (ox, oy) = (usize::from(r.x - region.x), usize::from(r.y - region.y));
            let zrle = self.use_zrle
                && !(self.raw_when_incompressible
                    && r.area() >= RAW_MIN_PIXELS
                    && looks_incompressible(px, rstride, r, ox, oy));
            self.msg.extend_from_slice(&r.x.to_be_bytes());
            self.msg.extend_from_slice(&r.y.to_be_bytes());
            self.msg.extend_from_slice(&r.w.to_be_bytes());
            self.msg.extend_from_slice(&r.h.to_be_bytes());
            if zrle {
                self.msg.extend_from_slice(&ENC_ZRLE.to_be_bytes());
                self.zrle.encode_rect_strided(
                    &self.fmt,
                    px,
                    rstride,
                    ox,
                    oy,
                    usize::from(r.w),
                    usize::from(r.h),
                    &mut self.msg,
                )?;
            } else {
                self.msg.extend_from_slice(&ENC_RAW.to_be_bytes());
                self.fmt.convert_rect(
                    px,
                    rstride,
                    ox,
                    oy,
                    usize::from(r.w),
                    usize::from(r.h),
                    &mut self.msg,
                )?;
            }
        }
        mark(Hop::Encoded);
        Ok(StepOut::Update(self.changed.len()))
    }
}

struct Conn<F> {
    pipe: Option<Box<Pipeline<F>>>,
    wake: Option<AsyncFd<std::os::fd::OwnedFd>>,
    size: (u16, u16),
    desktop_size: bool,
    pending: Option<Pending>,
    /// A request arrived since the pipeline last looked (it must look again).
    rerequested: bool,
    /// SetPixelFormat/SetEncodings received while the pipeline was on a worker thread.
    queued: Vec<ClientMsg>,
    pacer: Pacer,
    link: Link,
    last_probe: Option<Instant>,
    /// The message being written, and how much of it is out.
    out: Vec<u8>,
    out_pos: usize,
    send_started: Option<Instant>,
    use_zrle: bool,
    stats: SessionStats,
}

/// Registers the source's wake descriptor with the runtime. The `AsyncFd` owns the descriptor, so
/// it stays open and refers to the same file for as long as it is registered, which is all the
/// (deprecated, safe) constructor asks for; the unsafe replacement would need `unsafe_code`.
#[allow(deprecated)]
fn register_wake(fd: std::os::fd::OwnedFd) -> Option<AsyncFd<std::os::fd::OwnedFd>> {
    AsyncFd::with_interest(fd, Interest::READABLE).ok()
}

type StepResult<F> = (Box<Pipeline<F>>, Result<StepOut, RfbError>);

/// Serves one already-authenticated RFB connection until it ends.
///
/// Calls `sink.release_all()` before returning, whatever the outcome, so no key or button stays
/// down when a connection drops. A clean client disconnect is `Ok`.
pub async fn serve<S, F, I>(
    mut stream: S,
    source: F,
    mut sink: I,
    cfg: RfbConfig,
) -> Result<SessionStats, RfbError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
    F: FrameSource,
    I: InputSink,
{
    // The display may be slow or wedged: ask for its size on a blocking thread, not a worker.
    let (source, size, wake) = tokio::task::spawn_blocking(move || {
        let mut source = source;
        let size = source.size();
        let wake = source.wake_fd();
        (source, size, wake)
    })
    .await
    .map_err(|e| RfbError::Source(SourceError(format!("frame source task failed: {e}"))))?;
    let (w, h) = size?;
    let result = run(&mut stream, source, wake, w, h, &mut sink, &cfg).await;
    sink.release_all();
    result
}

fn check_size(cfg: &RfbConfig, w: u16, h: u16) -> Result<(), RfbError> {
    if w == 0 || h == 0 {
        return Err(RfbError::Source(SourceError(
            "framebuffer has no area".into(),
        )));
    }
    if usize::from(w) * usize::from(h) > cfg.max_pixels {
        return Err(RfbError::Unsupported(format!(
            "framebuffer {w}x{h} exceeds the pixel limit"
        )));
    }
    Ok(())
}

async fn run<S, F, I>(
    stream: &mut S,
    source: F,
    wake: Option<std::os::fd::OwnedFd>,
    w: u16,
    h: u16,
    sink: &mut I,
    cfg: &RfbConfig,
) -> Result<SessionStats, RfbError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
    F: FrameSource,
    I: InputSink,
{
    check_size(cfg, w, h)?;
    timeout(cfg.handshake_timeout, handshake(stream, cfg, w, h))
        .await
        .map_err(|_| RfbError::Timeout("handshake"))??;
    let mut conn = Conn {
        pipe: Some(Box::new(Pipeline::new(source, w, h))),
        wake: wake.and_then(register_wake),
        size: (w, h),
        desktop_size: false,
        pending: None,
        rerequested: false,
        queued: Vec::new(),
        pacer: Pacer::new(cfg.max_fps, cfg.burst, Instant::now()),
        link: Link::default(),
        last_probe: None,
        out: Vec::new(),
        out_pos: 0,
        send_started: None,
        use_zrle: false,
        stats: SessionStats {
            encoding: "raw",
            ..SessionStats::default()
        },
    };
    let (rd, wr) = split(stream);
    conn.main_loop(rd, wr, sink, cfg).await
}

async fn read_exact<S: AsyncRead + Unpin>(s: &mut S, buf: &mut [u8]) -> Result<(), RfbError> {
    s.read_exact(buf).await.map(|_| ()).map_err(RfbError::Io)
}

async fn handshake<S: AsyncRead + AsyncWrite + Unpin>(
    s: &mut S,
    cfg: &RfbConfig,
    w: u16,
    h: u16,
) -> Result<(), RfbError> {
    s.write_all(b"RFB 003.008\n").await?;
    let mut ver = [0u8; 12];
    read_exact(s, &mut ver).await?;
    let minor = parse_version(&ver)?;
    // 3.3: the server dictates the security type as a u32; 3.7+: a list, the client picks.
    if minor == 3 {
        s.write_all(&1u32.to_be_bytes()).await?;
    } else {
        s.write_all(&[1, 1]).await?; // one type offered: None
        let mut sel = [0u8; 1];
        read_exact(s, &mut sel).await?;
        if sel[0] != 1 {
            if minor >= 8 {
                let reason = b"only security type None is offered";
                let mut m = 1u32.to_be_bytes().to_vec();
                m.extend((reason.len() as u32).to_be_bytes());
                m.extend_from_slice(reason);
                s.write_all(&m).await?;
            }
            return Err(RfbError::Protocol(format!(
                "client selected security type {}",
                sel[0]
            )));
        }
        if minor >= 8 {
            s.write_all(&0u32.to_be_bytes()).await?; // SecurityResult OK
        }
    }
    let mut shared = [0u8; 1]; // ClientInit; sessions are always shared, the value is ignored
    read_exact(s, &mut shared).await?;
    let mut init = Vec::with_capacity(24 + cfg.name.len());
    init.extend(w.to_be_bytes());
    init.extend(h.to_be_bytes());
    init.extend(PixelFormat::NATIVE.to_bytes());
    let mut name = cfg.name.as_bytes();
    if name.len() > 255 {
        let mut cut = 255;
        while cut > 0 && !cfg.name.is_char_boundary(cut) {
            cut -= 1;
        }
        name = cfg.name.as_bytes().get(..cut).unwrap_or(&[]);
    }
    init.extend((name.len() as u32).to_be_bytes());
    init.extend_from_slice(name);
    s.write_all(&init).await?;
    s.flush().await?;
    Ok(())
}

/// Returns the effective minor version: 3, 7 or 8.
fn parse_version(v: &[u8; 12]) -> Result<u8, RfbError> {
    let text =
        std::str::from_utf8(v).map_err(|_| RfbError::Protocol("bad version string".into()))?;
    let rest = text
        .strip_prefix("RFB ")
        .and_then(|r| r.strip_suffix('\n'))
        .ok_or_else(|| RfbError::Protocol("bad version string".into()))?;
    let (major, minor) = rest
        .split_once('.')
        .ok_or_else(|| RfbError::Protocol("bad version string".into()))?;
    let digits = |t: &str| t.len() == 3 && t.bytes().all(|b| b.is_ascii_digit());
    if !digits(major) || !digits(minor) {
        return Err(RfbError::Protocol("bad version string".into()));
    }
    match (
        major.parse::<u16>().unwrap_or(0),
        minor.parse::<u16>().unwrap_or(0),
    ) {
        (3, m) if m >= 8 => Ok(8),
        (3, 7) => Ok(7),
        (3, 3..=6) => Ok(3),
        _ => Err(RfbError::Unsupported("unsupported protocol version".into())),
    }
}

async fn join_step<F>(
    h: &mut Option<JoinHandle<StepResult<F>>>,
) -> Result<StepResult<F>, tokio::task::JoinError> {
    match h {
        Some(h) => h.await,
        None => std::future::pending().await,
    }
}

async fn wake_ready(w: &Option<AsyncFd<std::os::fd::OwnedFd>>, armed: bool) -> std::io::Result<()> {
    match w {
        Some(fd) if armed => {
            let mut guard = fd.readable().await?;
            // Cleared before the socket is drained, so news that lands in between sets it again.
            guard.clear_ready();
            Ok(())
        }
        _ => std::future::pending().await,
    }
}

async fn write_some<W: AsyncWrite + Unpin>(
    w: &mut W,
    out: &[u8],
    pos: usize,
) -> std::io::Result<usize> {
    match out.get(pos..) {
        Some(rest) if !rest.is_empty() => w.write(rest).await,
        _ => std::future::pending().await,
    }
}

async fn sleep_to(at: Option<Instant>) {
    match at {
        Some(t) => sleep_until(tokio::time::Instant::from_std(t)).await,
        None => std::future::pending().await,
    }
}

/// What the loop should do next.
struct Plan {
    start: Option<(Rect, bool)>,
    arm_fd: bool,
    wake_at: Option<Instant>,
}

fn earliest(a: Option<Instant>, b: Instant) -> Option<Instant> {
    Some(a.map_or(b, |a| a.min(b)))
}

impl<F: FrameSource> Conn<F> {
    fn writing(&self) -> bool {
        self.out_pos < self.out.len()
    }

    fn apply_config(&mut self, msg: ClientMsg) {
        let Some(pipe) = self.pipe.as_mut() else {
            self.queued.push(msg);
            return;
        };
        match msg {
            ClientMsg::SetPixelFormat(pf) => {
                pipe.fmt = pf;
                // Pixels already shown to the client are in the old format: resend everything.
                pipe.primed = false;
            }
            ClientMsg::SetEncodings(encs) => {
                // The client's order is its preference; ZRLE wins when offered, Raw is the
                // mandatory fallback.
                pipe.use_zrle = encs.contains(&ENC_ZRLE);
                self.use_zrle = pipe.use_zrle;
                self.desktop_size = encs.contains(&ENC_DESKTOP_SIZE);
                self.stats.encoding = if pipe.use_zrle { "zrle" } else { "raw" };
            }
            _ => {}
        }
    }

    /// Decides whether to start a step now, and otherwise when and what to wait for.
    fn plan(&mut self, now: Instant) -> Plan {
        let idle = Plan {
            start: None,
            arm_fd: false,
            wake_at: None,
        };
        let writing = self.writing();
        let queued = std::mem::take(&mut self.queued);
        if self.pipe.is_some() {
            for m in queued {
                self.apply_config(m);
            }
        } else {
            self.queued = queued;
        }
        let Some(pipe) = self.pipe.as_mut() else {
            return idle; // a step is on its way back
        };
        if self.rerequested {
            pipe.fresh = true;
            self.rerequested = false;
        }
        if writing {
            return idle;
        }
        let Some(p) = self.pending.as_ref() else {
            return idle;
        };
        let (rect, force) = (p.rect, p.force);
        let token_at = now + self.pacer.wait(now);
        let wanted = pipe.wants_step(&rect, force);
        let due = if wanted {
            // A source without hints is captured and diffed whole each time: once per interval.
            let spaced = match (pipe.hinted, self.last_probe) {
                (false, Some(t)) => t + self.pacer.interval(),
                _ => now,
            };
            token_at.max(spaced)
        } else if self.wake.is_some() {
            return Plan {
                start: None,
                arm_fd: token_at <= now,
                wake_at: (token_at > now).then_some(token_at),
            };
        } else {
            let next_poll = self.last_probe.map_or(now, |t| t + POLL_EVERY);
            token_at.max(next_poll)
        };
        if due <= now {
            Plan {
                start: Some((rect, force)),
                arm_fd: false,
                wake_at: None,
            }
        } else {
            Plan {
                start: None,
                arm_fd: false,
                wake_at: Some(due),
            }
        }
    }

    async fn main_loop<R, I>(
        &mut self,
        mut rd: ReadHalf<R>,
        mut wr: WriteHalf<R>,
        sink: &mut I,
        cfg: &RfbConfig,
    ) -> Result<SessionStats, RfbError>
    where
        R: AsyncRead + AsyncWrite + Unpin + Send,
        I: InputSink,
    {
        let mut parser = ClientParser::new(cfg.max_cut_text);
        let mut buf = vec![0u8; 16 * 1024];
        let mut last_rx = Instant::now();
        let mut inflight: Option<JoinHandle<StepResult<F>>> = None;
        let mut next_drain = Instant::now() + IDLE_DRAIN_EVERY;
        loop {
            let now = Instant::now();
            let idle_at = last_rx + cfg.idle_timeout;
            if now >= idle_at {
                return Err(RfbError::Timeout("idle"));
            }
            if let (Some(t0), true) = (self.send_started, self.writing()) {
                if now >= t0 + cfg.write_timeout {
                    return Err(RfbError::Timeout("write to client"));
                }
            }
            if now >= next_drain {
                next_drain = now + IDLE_DRAIN_EVERY;
                self.housekeeping(&mut inflight)?;
            }
            let plan = self.plan(now);
            if let Some((rect, force)) = plan.start {
                if let Some(mut pipe) = self.pipe.take() {
                    self.last_probe = Some(now);
                    pipe.raw_when_incompressible = self.link.fast();
                    inflight = Some(tokio::task::spawn_blocking(move || {
                        let r = pipe.step(rect, force);
                        (pipe, r)
                    }));
                }
            }
            let mut wake_at = earliest(plan.wake_at, idle_at);
            wake_at = earliest(wake_at, next_drain);
            if let (Some(t0), true) = (self.send_started, self.writing()) {
                wake_at = earliest(wake_at, t0 + cfg.write_timeout);
            }

            tokio::select! {
                biased;
                read = rd.read(&mut buf) => {
                    let n = read?;
                    if n == 0 {
                        return Ok(self.finish());
                    }
                    last_rx = Instant::now();
                    mark(Hop::RfbRead);
                    parser.push(&buf[..n])?;
                    let mut batch = Vec::new();
                    while let Some(msg) = parser.next_message()? {
                        batch.push(msg);
                    }
                    self.handle_batch(batch, sink)?;
                }
                done = join_step(&mut inflight), if inflight.is_some() => {
                    inflight = None;
                    let (pipe, res) = done.map_err(|e| {
                        RfbError::Source(SourceError(format!("frame source task failed: {e}")))
                    })?;
                    self.pipe = Some(pipe);
                    self.finish_step(res?, cfg)?;
                }
                sent = write_some(&mut wr, &self.out, self.out_pos), if self.writing() => {
                    self.out_pos += sent?;
                    if !self.writing() {
                        timeout(cfg.write_timeout, wr.flush())
                            .await
                            .map_err(|_| RfbError::Timeout("write to client"))??;
                        self.sent();
                    }
                }
                woke = wake_ready(&self.wake, plan.arm_fd), if plan.arm_fd => {
                    if woke.is_err() {
                        self.wake = None; // fall back to polling
                    } else {
                        mark(Hop::XWake);
                        if let Some(pipe) = self.pipe.as_mut() {
                            pipe.absorb_damage()?;
                        }
                    }
                }
                () = sleep_to(Some(wake_at.unwrap_or(idle_at))) => {}
            }
        }
    }

    /// Drains damage hints when nothing has for a while (and as the backstop for a missed wake).
    fn housekeeping(
        &mut self,
        inflight: &mut Option<JoinHandle<StepResult<F>>>,
    ) -> Result<(), RfbError> {
        if self.writing() {
            return Ok(());
        }
        let Some(mut pipe) = self.pipe.take() else {
            return Ok(());
        };
        if self.wake.is_some() {
            // Non-blocking by the `wake_fd` contract: do it here.
            let r = pipe.absorb_damage();
            self.pipe = Some(pipe);
            r?;
        } else {
            *inflight = Some(tokio::task::spawn_blocking(move || {
                let r = pipe
                    .absorb_damage()
                    .map(|()| StepOut::Nothing)
                    .map_err(RfbError::from);
                (pipe, r)
            }));
        }
        Ok(())
    }

    /// Applies one read's worth of client messages, in order. Every key and pointer event reaches
    /// the sink: the gateway's gate counts, rate-limits and audits each one, so collapsing a run of
    /// pointer moves here (which would save only a few microseconds each) would change what it
    /// sees.
    fn handle_batch<I: InputSink>(
        &mut self,
        batch: Vec<ClientMsg>,
        sink: &mut I,
    ) -> Result<(), RfbError> {
        for msg in batch {
            self.handle(msg, sink)?;
        }
        Ok(())
    }

    fn finish(&mut self) -> SessionStats {
        let mut s = self.stats.clone();
        s.encoding = if self.use_zrle { "zrle" } else { "raw" };
        s
    }

    fn handle<I: InputSink>(&mut self, msg: ClientMsg, sink: &mut I) -> Result<(), RfbError> {
        match msg {
            ClientMsg::SetPixelFormat(_) | ClientMsg::SetEncodings(_) => self.apply_config(msg),
            ClientMsg::UpdateRequest { incremental, rect } => {
                let rect = rect.intersect(&Rect::full(self.size.0, self.size.1));
                if rect.is_empty() {
                    return Ok(());
                }
                self.rerequested = true;
                self.pending = Some(match self.pending.take() {
                    Some(p) => Pending {
                        rect: p.rect.union(&rect),
                        force: p.force || !incremental,
                    },
                    None => Pending {
                        rect,
                        force: !incremental,
                    },
                });
            }
            ClientMsg::Key { down, keysym } => {
                self.stats.keys += 1;
                let r = sink.key(down, keysym);
                mark(Hop::Injected);
                self.sink_result(r)?;
            }
            ClientMsg::Pointer { buttons, x, y } => {
                self.stats.pointers += 1;
                let x = x.min(self.size.0.saturating_sub(1));
                let y = y.min(self.size.1.saturating_sub(1));
                let r = sink.pointer(buttons, x, y);
                mark(Hop::Injected);
                self.sink_result(r)?;
            }
            ClientMsg::CutText { .. } => self.stats.cut_text_dropped += 1,
        }
        Ok(())
    }

    fn sink_result(&mut self, r: Result<(), SinkError>) -> Result<(), RfbError> {
        match r {
            Ok(()) => Ok(()),
            Err(SinkError::Refused) => {
                self.stats.inputs_refused += 1;
                Ok(())
            }
            Err(SinkError::Fatal(m)) => Err(RfbError::Sink(m)),
        }
    }

    /// Takes a finished step: queues the message for writing, or handles a resize.
    fn finish_step(&mut self, out: StepOut, cfg: &RfbConfig) -> Result<(), RfbError> {
        match out {
            StepOut::Nothing => Ok(()),
            StepOut::Resized(w, h) => {
                check_size(cfg, w, h)?;
                if !self.desktop_size {
                    return Err(RfbError::Unsupported(
                        "the desktop was resized and the client does not support DesktopSize"
                            .into(),
                    ));
                }
                self.size = (w, h);
                if let Some(pipe) = self.pipe.as_mut() {
                    pipe.resize(w, h);
                }
                let mut msg = vec![0, 0, 0, 1];
                msg.extend(0u16.to_be_bytes());
                msg.extend(0u16.to_be_bytes());
                msg.extend(w.to_be_bytes());
                msg.extend(h.to_be_bytes());
                msg.extend(ENC_DESKTOP_SIZE.to_be_bytes());
                self.pending = None;
                self.stats.updates += 1;
                self.stats.rects += 1;
                self.begin_send(msg);
                Ok(())
            }
            StepOut::Update(n) => {
                if let Some(pipe) = self.pipe.as_mut() {
                    // The message moves out; the spent buffer goes back to be reused.
                    std::mem::swap(&mut pipe.msg, &mut self.out);
                    pipe.msg.clear();
                }
                self.start_write();
                self.pending = None;
                self.stats.updates += 1;
                self.stats.rects += n as u64;
                Ok(())
            }
        }
    }

    fn begin_send(&mut self, msg: Vec<u8>) {
        self.out = msg;
        self.start_write();
    }

    /// `out` holds a whole message: write it from the start, and spend a token on it.
    fn start_write(&mut self) {
        self.out_pos = 0;
        let now = Instant::now();
        self.send_started = Some(now);
        self.pacer.spend(now);
    }

    /// The message in `out` has been written and flushed.
    fn sent(&mut self) {
        mark(Hop::Written);
        let n = self.out.len();
        if let Some(t0) = self.send_started.take() {
            self.link.observe(n, t0.elapsed());
        }
        self.stats.bytes_out += n as u64;
        // Keep the allocation for the next message.
        self.out.clear();
        self.out_pos = 0;
    }
}
