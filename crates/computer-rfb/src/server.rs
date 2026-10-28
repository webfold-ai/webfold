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
use crate::ext::{DesktopControl, ResizeDenied, ServeOptions, StreamTuning, TouchEvent, ENC_EXT};
use crate::pace::Pacer;
use crate::pixel::PixelFormat;
use crate::proto::{ClientMsg, ClientParser};
use crate::region::Region;
use crate::trace::{mark, Hop};
use crate::types::{Damage, FrameSource, InputSink, Rect, RfbError, SinkError, SourceError};
use crate::view::{ViewSpec, ViewTransform};
use crate::zrle::ZrleEncoder;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::unix::AsyncFd;
use tokio::io::{
    split, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, Interest, ReadHalf, WriteHalf,
};
use tokio::sync::watch;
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
const ENC_EXTENDED_DESKTOP_SIZE: i32 = -308;
const ENC_CONTINUOUS_UPDATES: i32 = -313;
/// Server message type: EndOfContinuousUpdates.
const MSG_END_OF_CONTINUOUS_UPDATES: u8 = 150;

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
    /// The viewer's framebuffer has this size now (the screen was resized, or the view changed).
    Resized(u16, u16),
    /// `Pipeline::msg` holds a FramebufferUpdate of this many rectangles.
    Update(usize),
}

/// Resolves a view against a screen: `None` when the viewer sees the screen itself. A view that
/// cannot be resolved (its crop no longer overlaps a shrunken screen) loses its crop; one that
/// still cannot be resolved is the screen itself.
fn resolve_view(spec: &ViewSpec, w: u16, h: u16) -> Option<ViewTransform> {
    let t = ViewTransform::new(spec, w, h)
        .or_else(|_| {
            ViewTransform::new(
                &ViewSpec {
                    crop: None,
                    ..*spec
                },
                w,
                h,
            )
        })
        .ok()?;
    (!t.is_identity()).then_some(t)
}

/// Everything the blocking side owns: the source, the shadow framebuffer of what the client has,
/// and the buffers and encoder that turn changes into a message. It moves into a worker thread for
/// a step and back, so none of it is ever shared.
struct Pipeline<F> {
    source: F,
    /// The screen's size.
    screen: (u16, u16),
    /// The size of the viewer's framebuffer: the screen's, or the view's.
    size: (u16, u16),
    /// What the viewer asked to see.
    spec: ViewSpec,
    /// `None`: the viewer sees the screen itself.
    xf: Option<ViewTransform>,
    /// What the client has, `B, G, R, X` rows of the viewer's framebuffer.
    shadow: Vec<u8>,
    primed: bool,
    /// Damage reported by the source and not yet captured, in the viewer's coordinates.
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
    /// The viewer's pixels of the captured regions, for a transformed view.
    rendered: Vec<u8>,
    /// The screen rectangles captured for a transformed view, one per region.
    src_rects: Vec<Rect>,
    msg: Vec<u8>,
    changed: Vec<(Rect, usize)>,
}

impl<F: FrameSource> Pipeline<F> {
    fn new(source: F, w: u16, h: u16, spec: ViewSpec) -> Self {
        let xf = resolve_view(&spec, w, h);
        let size = xf.map_or((w, h), |t| t.out);
        Self {
            source,
            screen: (w, h),
            size,
            spec,
            xf,
            shadow: vec![0; usize::from(size.0) * usize::from(size.1) * 4],
            primed: false,
            dirty: Region::default(),
            fresh: false,
            hinted: false,
            fmt: PixelFormat::NATIVE,
            use_zrle: false,
            zrle: ZrleEncoder::new(),
            raw_when_incompressible: false,
            grabbed: Vec::new(),
            rendered: Vec::new(),
            src_rects: Vec::new(),
            msg: Vec::new(),
            changed: Vec::new(),
        }
    }

    /// Starts again from nothing at the current screen size and view; returns the viewer's size.
    fn rebuild(&mut self) -> (u16, u16) {
        self.xf = resolve_view(&self.spec, self.screen.0, self.screen.1);
        self.size = self.xf.map_or(self.screen, |t| t.out);
        self.shadow = vec![0; usize::from(self.size.0) * usize::from(self.size.1) * 4];
        self.primed = false;
        self.dirty.clear();
        self.fresh = false;
        if self.xf.is_none() {
            // The scratch buffers of a view are not kept for a viewer that has none.
            self.rendered = Vec::new();
        }
        self.size
    }

    /// The screen has a new size.
    fn resize_screen(&mut self, screen: (u16, u16)) -> (u16, u16) {
        self.screen = screen;
        self.rebuild()
    }

    /// The viewer has a new view.
    fn set_view(&mut self, spec: ViewSpec) -> (u16, u16) {
        self.spec = spec;
        self.rebuild()
    }

    /// Asks the source for damage and folds the answer into `dirty`.
    fn absorb_damage(&mut self) -> Result<(), SourceError> {
        let full = Rect::full(self.screen.0, self.screen.1);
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
                    // A transformed view shows the damage where its pixels are.
                    let r = match &self.xf {
                        Some(t) => t.out_rect_for(&r),
                        None => r,
                    };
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

    /// Reads the damage, captures what changed inside `rect` (the viewer's coordinates), diffs it
    /// against the shadow and, if anything differs, leaves a finished FramebufferUpdate in `msg`.
    fn step(&mut self, rect: Rect, force_request: bool) -> Result<StepOut, RfbError> {
        mark(Hop::StepStart);
        let screen = self.source.size()?;
        if screen != self.screen {
            let (w, h) = self.resize_screen(screen);
            return Ok(StepOut::Resized(w, h));
        }
        // If the geometry changes while this step captures, what it captured may belong to either
        // geometry: it is dropped (before it touches the shadow) and the step is tried again.
        let epoch = self.source.epoch();
        let full = Rect::full(self.size.0, self.size.1);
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

        let captured = match &self.xf {
            None => self.source.grab_regions(&regions, &mut self.grabbed),
            Some(t) => {
                self.src_rects.clear();
                self.src_rects
                    .extend(regions.iter().map(|r| t.source_rect_for(r)));
                self.source.grab_regions(&self.src_rects, &mut self.grabbed)
            }
        };
        if let Err(e) = captured {
            let moved = self.source.epoch() != epoch || self.source.size() != Ok(self.screen);
            if moved {
                // The grab failed because the screen changed under it: not an error.
                self.hinted = false;
                return Ok(StepOut::Nothing);
            }
            return Err(e.into());
        }
        mark(Hop::Grabbed);
        if self.source.epoch() != epoch {
            self.hinted = false;
            return Ok(StepOut::Nothing);
        }
        let want: usize = match &self.xf {
            None => regions.iter().map(|r| r.area() * 4).sum(),
            Some(_) => self.src_rects.iter().map(|r| r.area() * 4).sum(),
        };
        if self.grabbed.len() != want {
            return Err(RfbError::Source(SourceError(
                "frame source returned a wrong-sized grab".into(),
            )));
        }
        if let Some(t) = &self.xf {
            // Build the viewer's pixels of every region from what was captured.
            self.rendered.clear();
            let mut at = 0usize;
            for (region, src_rect) in regions.iter().zip(self.src_rects.iter()) {
                let n = src_rect.area() * 4;
                let px = self
                    .grabbed
                    .get(at..at + n)
                    .ok_or_else(|| RfbError::Protocol("capture shorter than asked".into()))?;
                t.render(px, src_rect, region, &mut self.rendered);
                at += n;
            }
        }
        let pixels: &[u8] = if self.xf.is_some() {
            &self.rendered
        } else {
            &self.grabbed
        };

        // Diff every region against the shadow.
        let stride = usize::from(self.size.0) * 4;
        self.changed.clear();
        let mut offset = 0usize;
        let mut rects = Vec::new();
        for (i, region) in regions.iter().enumerate() {
            let n = region.area() * 4;
            let Some(px) = pixels.get(offset..offset + n) else {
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
            let px = pixels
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
    /// The size of the viewer's framebuffer (what the client believes).
    size: (u16, u16),
    /// The viewer's view, for mapping its input back to the screen (`None`: the screen itself).
    xf: Option<ViewTransform>,
    desktop_size: bool,
    ext_desktop_size: bool,
    /// The client listed [`ENC_EXT`].
    ext: bool,
    /// The server said (with EndOfContinuousUpdates) that it can do continuous updates.
    cont_advertised: bool,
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
    /// The client offered ZRLE.
    client_zrle: bool,
    tuning: StreamTuning,
    stats: SessionStats,
    // ---- what the connection may steer ----
    viewer: u64,
    control: Option<Arc<dyn DesktopControl>>,
    allow_view_requests: bool,
    on_view: Option<Arc<dyn Fn(ViewSpec) + Send + Sync>>,
    tuning_rx: Option<watch::Receiver<StreamTuning>>,
    view_rx: Option<watch::Receiver<ViewSpec>>,
    /// The client asked for continuous updates of this area.
    continuous: Option<Rect>,
    /// ExtendedDesktopSize (reason, status) to send with the next update the client has asked for.
    announce: Option<(u16, u16)>,
    /// Standalone server messages to write when the stream is free.
    ctl_out: VecDeque<Vec<u8>>,
    /// The newest resize request, waiting for the one in flight to finish (newest wins).
    next_resize: Option<(u16, u16)>,
    /// What size the client last asked for, to answer a request that changes nothing.
    asked_size: Option<(u16, u16)>,
    /// The resize counter this connection has accounted for.
    seen_resize: u64,
    /// A view waiting for the pipeline to be back from a worker thread.
    want_view: Option<ViewSpec>,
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
    stream: S,
    source: F,
    sink: I,
    cfg: RfbConfig,
) -> Result<SessionStats, RfbError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
    F: FrameSource,
    I: InputSink,
{
    serve_with(stream, source, sink, cfg, ServeOptions::default()).await
}

/// Like [`serve`], with a view, live settings and a hook for resizing the desktop
/// ([`ServeOptions`]).
pub async fn serve_with<S, F, I>(
    mut stream: S,
    source: F,
    mut sink: I,
    cfg: RfbConfig,
    opts: ServeOptions,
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
    let result = run(&mut stream, source, wake, w, h, &mut sink, &cfg, opts).await;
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

#[allow(clippy::too_many_arguments)]
async fn run<S, F, I>(
    stream: &mut S,
    source: F,
    wake: Option<std::os::fd::OwnedFd>,
    w: u16,
    h: u16,
    sink: &mut I,
    cfg: &RfbConfig,
    opts: ServeOptions,
) -> Result<SessionStats, RfbError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
    F: FrameSource,
    I: InputSink,
{
    check_size(cfg, w, h)?;
    let pipe = Box::new(Pipeline::new(source, w, h, opts.view));
    let (vw, vh) = pipe.size;
    check_size(cfg, vw, vh)?;
    timeout(cfg.handshake_timeout, handshake(stream, cfg, vw, vh))
        .await
        .map_err(|_| RfbError::Timeout("handshake"))??;
    let mut tuning = StreamTuning {
        max_fps: cfg.max_fps,
        burst: cfg.burst,
        ..StreamTuning::default()
    };
    let mut tuning_rx = opts.tuning;
    if let Some(rx) = tuning_rx.as_mut() {
        tuning = *rx.borrow_and_update();
    }
    let seen_resize = opts.control.as_ref().map_or(0, |c| c.last_resize().0);
    let mut conn = Conn {
        xf: pipe.xf,
        pipe: Some(pipe),
        wake: wake.and_then(register_wake),
        size: (vw, vh),
        desktop_size: false,
        ext_desktop_size: false,
        ext: false,
        cont_advertised: false,
        pending: None,
        rerequested: false,
        queued: Vec::new(),
        pacer: Pacer::new(tuning.max_fps, tuning.burst, Instant::now()),
        link: Link::default(),
        last_probe: None,
        out: Vec::new(),
        out_pos: 0,
        send_started: None,
        client_zrle: false,
        tuning,
        stats: SessionStats {
            encoding: "raw",
            ..SessionStats::default()
        },
        viewer: opts.viewer,
        control: opts.control,
        allow_view_requests: opts.allow_view_requests,
        on_view: opts.on_view,
        tuning_rx,
        view_rx: opts.view_updates,
        continuous: None,
        announce: None,
        ctl_out: VecDeque::new(),
        next_resize: None,
        asked_size: None,
        seen_resize,
        want_view: None,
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

async fn join_resize(
    h: &mut Option<JoinHandle<Result<(), ResizeDenied>>>,
) -> Result<Result<(), ResizeDenied>, tokio::task::JoinError> {
    match h {
        Some(h) => h.await,
        None => std::future::pending().await,
    }
}

async fn changed_or_never<T>(
    rx: &mut Option<watch::Receiver<T>>,
) -> Result<(), watch::error::RecvError> {
    match rx {
        Some(rx) => rx.changed().await,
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

    /// The encoding actually used for the client now.
    fn zrle_now(&self) -> bool {
        self.client_zrle && self.tuning.allow_zrle
    }

    fn apply_config(&mut self, msg: ClientMsg) {
        let Some(pipe) = self.pipe.as_mut() else {
            self.queued.push(msg);
            return;
        };
        if let ClientMsg::SetPixelFormat(pf) = msg {
            pipe.fmt = pf;
            // Pixels already shown to the client are in the old format: resend everything.
            pipe.primed = false;
        }
    }

    /// What the client says it understands. The client's order is its preference; ZRLE wins when
    /// offered (and allowed), Raw is the mandatory fallback.
    fn set_encodings(&mut self, encs: &[i32]) {
        self.client_zrle = encs.contains(&ENC_ZRLE);
        self.desktop_size = encs.contains(&ENC_DESKTOP_SIZE);
        let ext_size = encs.contains(&ENC_EXTENDED_DESKTOP_SIZE);
        if ext_size && !self.ext_desktop_size {
            // Tell the client, with its first update, that it may ask for another size.
            self.announce = Some((0, 0));
        }
        self.ext_desktop_size = ext_size;
        self.ext = encs.contains(&ENC_EXT);
        if encs.contains(&ENC_CONTINUOUS_UPDATES) && !self.cont_advertised {
            self.cont_advertised = true;
            self.ctl_out.push_back(vec![MSG_END_OF_CONTINUOUS_UPDATES]);
        }
        self.stats.encoding = if self.zrle_now() { "zrle" } else { "raw" };
    }

    /// With continuous updates on, the client's request never runs out.
    fn refill_pending(&mut self) {
        if self.pending.is_some() {
            return;
        }
        if let Some(r) = self.continuous {
            let rect = r.intersect(&Rect::full(self.size.0, self.size.1));
            if !rect.is_empty() {
                self.pending = Some(Pending { rect, force: false });
            }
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
        let mut resizing: Option<JoinHandle<Result<(), ResizeDenied>>> = None;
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
            self.apply_view(cfg)?;
            self.start_resize(&mut resizing);
            self.refill_pending();
            self.flush_control();
            let plan = self.plan(now);
            if let Some((rect, force)) = plan.start {
                if let Some(mut pipe) = self.pipe.take() {
                    self.last_probe = Some(now);
                    pipe.raw_when_incompressible = self.link.fast() && self.tuning.adaptive_raw;
                    pipe.use_zrle = self.zrle_now();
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
                done = join_resize(&mut resizing), if resizing.is_some() => {
                    resizing = None;
                    self.resize_done(done);
                }
                changed = changed_or_never(&mut self.tuning_rx), if self.tuning_rx.is_some() => {
                    match changed {
                        Ok(()) => {
                            if let Some(rx) = self.tuning_rx.as_mut() {
                                self.tuning = *rx.borrow_and_update();
                            }
                            self.pacer.reconfigure(self.tuning.max_fps, self.tuning.burst);
                            self.stats.encoding = if self.zrle_now() { "zrle" } else { "raw" };
                        }
                        Err(_) => self.tuning_rx = None,
                    }
                }
                changed = changed_or_never(&mut self.view_rx), if self.view_rx.is_some() => {
                    match changed {
                        Ok(()) => {
                            if let Some(rx) = self.view_rx.as_mut() {
                                self.want_view = Some(*rx.borrow_and_update());
                            }
                        }
                        Err(_) => self.view_rx = None,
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
        s.encoding = if self.zrle_now() { "zrle" } else { "raw" };
        s
    }

    /// A viewer coordinate as a screen coordinate.
    fn to_screen(&self, x: u16, y: u16) -> (u16, u16) {
        match &self.xf {
            Some(t) => t.to_source(x, y),
            None => (
                x.min(self.size.0.saturating_sub(1)),
                y.min(self.size.1.saturating_sub(1)),
            ),
        }
    }

    fn handle<I: InputSink>(&mut self, msg: ClientMsg, sink: &mut I) -> Result<(), RfbError> {
        match msg {
            ClientMsg::SetPixelFormat(_) => self.apply_config(msg),
            ClientMsg::SetEncodings(encs) => self.set_encodings(&encs),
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
                let (x, y) = self.to_screen(x, y);
                let r = sink.pointer(buttons, x, y);
                mark(Hop::Injected);
                self.sink_result(r)?;
            }
            ClientMsg::CutText { .. } => self.stats.cut_text_dropped += 1,
            ClientMsg::SetDesktopSize {
                width,
                height,
                screens,
            } => {
                if !self.ext_desktop_size {
                    // A client that did not ask for ExtendedDesktopSize has no way to be answered.
                    return Err(RfbError::Protocol(
                        "SetDesktopSize without the ExtendedDesktopSize pseudo-encoding".into(),
                    ));
                }
                let one = match screens.as_slice() {
                    [s] => Some(*s),
                    _ => None,
                };
                let layout_ok = width > 0
                    && height > 0
                    && one.is_some_and(|s| s.x == 0 && s.y == 0 && s.w == width && s.h == height);
                if !layout_ok {
                    self.announce = Some((1, ResizeDenied::InvalidLayout.status()));
                } else if self.xf.is_some() {
                    // This viewer sees a part, a shrunk copy or a turned copy of the screen: its
                    // framebuffer size is not the screen's, so it cannot be used to resize it.
                    self.announce = Some((1, ResizeDenied::Prohibited.status()));
                } else {
                    self.next_resize = Some((width, height));
                }
            }
            ClientMsg::EnableContinuousUpdates { enable, rect } => {
                if !self.cont_advertised {
                    return Err(RfbError::Protocol(
                        "EnableContinuousUpdates without the pseudo-encoding".into(),
                    ));
                }
                if enable {
                    self.continuous = Some(rect);
                    let r = rect.intersect(&Rect::full(self.size.0, self.size.1));
                    if !r.is_empty() {
                        // Everything in the area is due once, as after a non-incremental request.
                        self.rerequested = true;
                        self.pending = Some(Pending {
                            rect: r,
                            force: true,
                        });
                    }
                } else {
                    self.continuous = None;
                    self.ctl_out.push_back(vec![MSG_END_OF_CONTINUOUS_UPDATES]);
                }
            }
            ClientMsg::ViewRequest(spec) => {
                if !self.ext {
                    return Err(RfbError::Protocol(
                        "extension message without the pseudo-encoding".into(),
                    ));
                }
                if !(self.allow_view_requests && self.tuning.allow_view_requests)
                    || spec.validate().is_err()
                {
                    self.stats.inputs_refused += 1;
                } else {
                    if let Some(f) = &self.on_view {
                        f(spec);
                    }
                    self.want_view = Some(spec);
                }
            }
            ClientMsg::Touch(ev) => {
                if !self.ext {
                    return Err(RfbError::Protocol(
                        "extension message without the pseudo-encoding".into(),
                    ));
                }
                self.stats.pointers += 1;
                let (x, y) = self.to_screen(ev.x, ev.y);
                let r = sink.touch(TouchEvent { x, y, ..ev });
                mark(Hop::Injected);
                self.sink_result(r)?;
            }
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

    /// Starts the newest queued resize request unless one is already running.
    fn start_resize(&mut self, task: &mut Option<JoinHandle<Result<(), ResizeDenied>>>) {
        if task.is_some() {
            return;
        }
        let Some((w, h)) = self.next_resize.take() else {
            return;
        };
        let Some(control) = self.control.clone() else {
            self.announce = Some((1, ResizeDenied::Prohibited.status()));
            return;
        };
        self.asked_size = Some((w, h));
        let viewer = self.viewer;
        *task = Some(tokio::task::spawn_blocking(move || {
            control.resize(viewer, w, h)
        }));
    }

    /// A resize request finished. On success the new size reaches the client when the pipeline
    /// notices the screen has changed (the answer then carries "this client requested it"); a
    /// request that changed nothing is answered here.
    fn resize_done(&mut self, done: Result<Result<(), ResizeDenied>, tokio::task::JoinError>) {
        match done {
            Ok(Ok(())) => {
                if self.asked_size == Some(self.size) {
                    self.announce = Some((1, 0));
                }
            }
            Ok(Err(d)) => self.announce = Some((1, d.status())),
            Err(_) => self.announce = Some((1, ResizeDenied::OutOfResources.status())),
        }
    }

    /// Puts a view that is waiting into effect, when the pipeline is here to take it.
    fn apply_view(&mut self, cfg: &RfbConfig) -> Result<(), RfbError> {
        let Some(spec) = self.want_view else {
            return Ok(());
        };
        let Some(pipe) = self.pipe.as_mut() else {
            return Ok(()); // a step has it; try again when it is back
        };
        self.want_view = None;
        let before = self.size;
        let after = pipe.set_view(spec);
        self.xf = pipe.xf;
        if after != before {
            check_size(cfg, after.0, after.1)?;
            if !self.desktop_size && !self.ext_desktop_size {
                return Err(RfbError::Unsupported(
                    "the view changed size and the client does not support DesktopSize".into(),
                ));
            }
            self.size = after;
            self.fit_continuous(before);
            self.announce = Some((0, 0));
        }
        Ok(())
    }

    /// After a size change, keeps a continuous-updates area meaningful: an area that covered the
    /// whole old framebuffer covers the whole new one, any other is cut to it.
    fn fit_continuous(&mut self, old: (u16, u16)) {
        if let Some(c) = self.continuous {
            self.continuous = Some(if c == Rect::full(old.0, old.1) {
                Rect::full(self.size.0, self.size.1)
            } else {
                c.intersect(&Rect::full(self.size.0, self.size.1))
            });
        }
    }

    /// Why the size just changed, as ExtendedDesktopSize says it: 1 this client asked, 2 another
    /// client asked, 0 anything else.
    fn resize_reason(&mut self) -> u16 {
        let Some(c) = &self.control else {
            return 0;
        };
        let (generation, who) = c.last_resize();
        if generation == self.seen_resize {
            return 0;
        }
        self.seen_resize = generation;
        match who {
            Some(v) if v == self.viewer => 1,
            Some(_) => 2,
            None => 0,
        }
    }

    /// The message that tells the client the framebuffer size (`status` is ExtendedDesktopSize's),
    /// or `None` when this client cannot be told.
    fn size_message(&self, reason: u16, status: u16) -> Option<Vec<u8>> {
        let (w, h) = self.size;
        let mut msg = vec![0, 0, 0, 1];
        if self.ext_desktop_size {
            msg.extend(reason.to_be_bytes());
            msg.extend(status.to_be_bytes());
            msg.extend(w.to_be_bytes());
            msg.extend(h.to_be_bytes());
            msg.extend(ENC_EXTENDED_DESKTOP_SIZE.to_be_bytes());
            msg.extend([1, 0, 0, 0]); // one screen
            msg.extend(1u32.to_be_bytes()); // its id
            msg.extend(0u16.to_be_bytes());
            msg.extend(0u16.to_be_bytes());
            msg.extend(w.to_be_bytes());
            msg.extend(h.to_be_bytes());
            msg.extend(0u32.to_be_bytes()); // flags
            Some(msg)
        } else if status == 0 && self.desktop_size {
            msg.extend(0u16.to_be_bytes());
            msg.extend(0u16.to_be_bytes());
            msg.extend(w.to_be_bytes());
            msg.extend(h.to_be_bytes());
            msg.extend(ENC_DESKTOP_SIZE.to_be_bytes());
            Some(msg)
        } else {
            None
        }
    }

    /// Writes whatever the client is owed that is not pixels, when the stream is free: standalone
    /// messages at once, and a size announcement with the update the client has asked for.
    fn flush_control(&mut self) {
        if self.writing() {
            return;
        }
        if let Some(m) = self.ctl_out.pop_front() {
            self.out = m;
            self.out_pos = 0;
            self.send_started = Some(Instant::now());
            return;
        }
        let (Some((reason, status)), true) = (self.announce, self.pending.is_some()) else {
            return;
        };
        self.announce = None;
        if let Some(msg) = self.size_message(reason, status) {
            // The announcement is the answer to the client's request.
            self.pending = None;
            self.stats.updates += 1;
            self.stats.rects += 1;
            self.begin_send(msg);
        }
    }

    /// Takes a finished step: queues the message for writing, or handles a resize.
    fn finish_step(&mut self, out: StepOut, cfg: &RfbConfig) -> Result<(), RfbError> {
        match out {
            StepOut::Nothing => Ok(()),
            StepOut::Resized(w, h) => {
                check_size(cfg, w, h)?;
                if !self.desktop_size && !self.ext_desktop_size {
                    return Err(RfbError::Unsupported(
                        "the desktop was resized and the client does not support DesktopSize"
                            .into(),
                    ));
                }
                let before = self.size;
                self.size = (w, h);
                if let Some(pipe) = self.pipe.as_ref() {
                    self.xf = pipe.xf;
                }
                self.fit_continuous(before);
                let reason = self.resize_reason();
                self.announce = Some((reason, 0));
                // A request is pending (the step ran for it): the announcement answers it.
                self.flush_control();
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
