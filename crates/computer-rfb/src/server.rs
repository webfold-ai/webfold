//! The RFB server connection: handshake, then the update/input loop.
//!
//! # Authentication
//!
//! The only security type offered is **None**. That is acceptable ONLY because the transport is
//! already authenticated and authorised before it is handed to [`serve`]: the Computer gateway
//! checks the capability token and its scope, then bridges the WebSocket to this function. Never
//! expose [`serve`] on a raw socket.

use crate::pixel::PixelFormat;
use crate::proto::{ClientMsg, ClientParser};
use crate::trace::{mark, Hop};
use crate::types::{Damage, FrameSource, InputSink, Rect, RfbError, SinkError, SourceError};
use crate::zrle::{ZrleEncoder, TILE};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::{timeout, Instant};

/// How often damage hints are drained while the client has no request pending, so a viewer that
/// stops asking for updates cannot make the source accumulate events without bound.
const IDLE_DRAIN_EVERY: Duration = Duration::from_millis(250);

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
    /// A single write to the client that takes longer than this ends the connection (slow reader).
    pub write_timeout: Duration,
    /// The connection ends when the client sends no byte for this long.
    pub idle_timeout: Duration,
    /// Upper bound on framebuffer updates per second.
    pub max_fps: u32,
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

struct Probe {
    size_changed: Option<(u16, u16)>,
    dirty_after: Option<Rect>,
    region: Option<(Rect, Vec<u8>)>,
}

struct Conn<F> {
    source: Option<F>,
    size: (u16, u16),
    shadow: Vec<u8>,
    primed: bool,
    dirty: Option<Rect>,
    fmt: PixelFormat,
    use_zrle: bool,
    desktop_size: bool,
    zrle: ZrleEncoder,
    pending: Option<Pending>,
    last_update: Option<Instant>,
    min_interval: Duration,
    stats: SessionStats,
}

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
    let (source, size) = tokio::task::spawn_blocking(move || {
        let mut source = source;
        let size = source.size();
        (source, size)
    })
    .await
    .map_err(|e| RfbError::Source(SourceError(format!("frame source task failed: {e}"))))?;
    let (w, h) = size?;
    let result = run(&mut stream, source, w, h, &mut sink, &cfg).await;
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
        source: Some(source),
        size: (w, h),
        shadow: vec![0; usize::from(w) * usize::from(h) * 4],
        primed: false,
        dirty: None,
        fmt: PixelFormat::NATIVE,
        use_zrle: false,
        desktop_size: false,
        zrle: ZrleEncoder::new(),
        pending: None,
        last_update: None,
        min_interval: Duration::from_millis(u64::from(1000 / cfg.max_fps.clamp(1, 1000))),
        stats: SessionStats {
            encoding: "raw",
            ..SessionStats::default()
        },
    };
    conn.main_loop(stream, sink, cfg).await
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

impl<F: FrameSource> Conn<F> {
    async fn main_loop<S, I>(
        &mut self,
        stream: &mut S,
        sink: &mut I,
        cfg: &RfbConfig,
    ) -> Result<SessionStats, RfbError>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send,
        I: InputSink,
    {
        let mut parser = ClientParser::new(cfg.max_cut_text);
        let mut buf = vec![0u8; 4096];
        let mut last_rx = Instant::now();
        loop {
            let idle_left = cfg.idle_timeout.saturating_sub(last_rx.elapsed());
            if idle_left.is_zero() {
                return Err(RfbError::Timeout("idle"));
            }
            let tick = match (&self.pending, self.last_update) {
                (Some(_), Some(t)) => self
                    .min_interval
                    .saturating_sub(t.elapsed())
                    .max(Duration::from_millis(2)),
                (Some(_), None) => Duration::from_millis(1),
                // Nothing requested: wake up often enough to keep draining damage hints (below).
                (None, _) => idle_left.min(IDLE_DRAIN_EVERY),
            };
            tokio::select! {
                read = stream.read(&mut buf) => {
                    let n = read?;
                    if n == 0 {
                        return Ok(self.finish());
                    }
                    last_rx = Instant::now();
                    mark(Hop::RfbRead);
                    parser.push(&buf[..n])?;
                    while let Some(msg) = parser.next_message()? {
                        self.handle(msg, sink)?;
                    }
                    self.try_update(stream, cfg).await?;
                }
                () = tokio::time::sleep(tick.min(idle_left)) => {
                    if self.pending.is_none() {
                        self.drain_damage().await?;
                    }
                    self.try_update(stream, cfg).await?;
                }
            }
        }
    }

    fn finish(&mut self) -> SessionStats {
        let mut s = self.stats.clone();
        s.encoding = if self.use_zrle { "zrle" } else { "raw" };
        s
    }

    fn handle<I: InputSink>(&mut self, msg: ClientMsg, sink: &mut I) -> Result<(), RfbError> {
        match msg {
            ClientMsg::SetPixelFormat(pf) => {
                self.fmt = pf;
                // Pixels already shown to the client are in the old format: resend everything.
                self.primed = false;
            }
            ClientMsg::SetEncodings(encs) => {
                // The client's order is its preference; ZRLE wins when offered, Raw is the
                // mandatory fallback.
                self.use_zrle = encs.contains(&ENC_ZRLE);
                self.desktop_size = encs.contains(&ENC_DESKTOP_SIZE);
                self.stats.encoding = if self.use_zrle { "zrle" } else { "raw" };
            }
            ClientMsg::UpdateRequest { incremental, rect } => {
                let rect = rect.intersect(&Rect::full(self.size.0, self.size.1));
                if rect.is_empty() {
                    return Ok(());
                }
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

    /// Reads the source's damage hints into `dirty` without grabbing pixels.
    async fn drain_damage(&mut self) -> Result<(), RfbError> {
        let Some(mut src) = self.source.take() else {
            return Err(RfbError::Source(SourceError("frame source lost".into())));
        };
        let (src, res) = tokio::task::spawn_blocking(move || {
            let r = src.damage();
            (src, r)
        })
        .await
        .map_err(|e| RfbError::Source(SourceError(format!("frame source task failed: {e}"))))?;
        self.source = Some(src);
        if let Damage::Rects(rs) = res? {
            let full = Rect::full(self.size.0, self.size.1);
            let mut u = self.dirty.unwrap_or_default();
            for r in rs {
                u = u.union(&r.intersect(&full));
            }
            self.dirty = Some(u).filter(|r| !r.is_empty());
        }
        Ok(())
    }

    async fn probe(&mut self, rect: Rect, force: bool) -> Result<Probe, RfbError> {
        let mut src = self
            .source
            .take()
            .ok_or_else(|| RfbError::Source(SourceError("frame source lost".into())))?;
        let known = self.size;
        let dirty = self.dirty;
        let (src, res) = tokio::task::spawn_blocking(move || {
            let res = (|| -> Result<Probe, SourceError> {
                let size = src.size()?;
                if size != known {
                    return Ok(Probe {
                        size_changed: Some(size),
                        dirty_after: None,
                        region: None,
                    });
                }
                let full = Rect::full(size.0, size.1);
                let damage = src.damage()?;
                if matches!(damage, Damage::Rects(_)) {
                    mark(Hop::Damage);
                }
                let (candidate, dirty_after) = if force {
                    (rect, dirty)
                } else {
                    match damage {
                        Damage::None => (dirty.unwrap_or_default(), dirty),
                        Damage::Unknown => (rect, None),
                        Damage::Rects(rs) => {
                            let mut u = dirty.unwrap_or_default();
                            for r in rs {
                                u = u.union(&r.intersect(&full));
                            }
                            (u, Some(u))
                        }
                    }
                };
                let region = candidate.intersect(&rect).intersect(&full);
                if region.is_empty() {
                    return Ok(Probe {
                        size_changed: None,
                        dirty_after,
                        region: None,
                    });
                }
                let px = src.grab(region)?;
                mark(Hop::Grabbed);
                if px.len() != region.area() * 4 {
                    return Err(SourceError(
                        "frame source returned a wrong-sized grab".into(),
                    ));
                }
                // Dirty area covered by this grab is now accounted for.
                let dirty_after = match dirty_after {
                    Some(d) if d.intersect(&region) == d => None,
                    other => other,
                };
                Ok(Probe {
                    size_changed: None,
                    dirty_after,
                    region: Some((region, px)),
                })
            })();
            (src, res)
        })
        .await
        .map_err(|e| RfbError::Source(SourceError(format!("frame source task failed: {e}"))))?;
        self.source = Some(src);
        let probe = res?;
        self.dirty = probe.dirty_after;
        Ok(probe)
    }

    async fn try_update<S: AsyncWrite + Unpin>(
        &mut self,
        stream: &mut S,
        cfg: &RfbConfig,
    ) -> Result<(), RfbError> {
        let Some(p) = self.pending.as_ref() else {
            return Ok(());
        };
        if let Some(t) = self.last_update {
            if t.elapsed() < self.min_interval {
                return Ok(());
            }
        }
        let (rect, force) = (p.rect, p.force || !self.primed);
        let probe = self.probe(rect, force).await?;
        self.last_update = Some(Instant::now());

        if let Some((w, h)) = probe.size_changed {
            check_size(cfg, w, h)?;
            if !self.desktop_size {
                return Err(RfbError::Unsupported(
                    "the desktop was resized and the client does not support DesktopSize".into(),
                ));
            }
            self.size = (w, h);
            self.shadow = vec![0; usize::from(w) * usize::from(h) * 4];
            self.primed = false;
            self.dirty = None;
            let mut msg = vec![0, 0, 0, 1];
            msg.extend(0u16.to_be_bytes());
            msg.extend(0u16.to_be_bytes());
            msg.extend(w.to_be_bytes());
            msg.extend(h.to_be_bytes());
            msg.extend(ENC_DESKTOP_SIZE.to_be_bytes());
            self.pending = None;
            self.stats.updates += 1;
            self.stats.rects += 1;
            return self.send(stream, &msg, cfg).await;
        }
        let Some((region, pixels)) = probe.region else {
            return Ok(()); // nothing to report yet; keep the request pending
        };
        let rects = self.diff_tiles(region, &pixels, force);
        mark(Hop::Diffed);
        self.primed = true;
        if rects.is_empty() {
            return Ok(());
        }
        let mut msg = vec![0u8, 0];
        msg.extend((rects.len() as u16).to_be_bytes());
        for r in &rects {
            let (data, encoding) = self.encode(&r.1, &pixels, region)?;
            msg.extend(r.0.x.to_be_bytes());
            msg.extend(r.0.y.to_be_bytes());
            msg.extend(r.0.w.to_be_bytes());
            msg.extend(r.0.h.to_be_bytes());
            msg.extend(encoding.to_be_bytes());
            msg.extend(data);
        }
        mark(Hop::Encoded);
        self.pending = None;
        self.stats.updates += 1;
        self.stats.rects += rects.len() as u64;
        self.send(stream, &msg, cfg).await
    }

    async fn send<S: AsyncWrite + Unpin>(
        &mut self,
        stream: &mut S,
        msg: &[u8],
        cfg: &RfbConfig,
    ) -> Result<(), RfbError> {
        timeout(cfg.write_timeout, async {
            stream.write_all(msg).await?;
            stream.flush().await
        })
        .await
        .map_err(|_| RfbError::Timeout("write to client"))??;
        mark(Hop::Written);
        self.stats.bytes_out += msg.len() as u64;
        Ok(())
    }

    /// Finds the changed tiles in `region` (or all of them when `force`), updates the shadow, and
    /// returns rectangles: horizontal runs of adjacent changed tiles. The second element is the
    /// same rectangle again (kept for `encode`).
    fn diff_tiles(&mut self, region: Rect, pixels: &[u8], force: bool) -> Vec<(Rect, Rect)> {
        let stride = usize::from(self.size.0) * 4;
        let rstride = usize::from(region.w) * 4;
        let mut out = Vec::new();
        let first_row = usize::from(region.y) / TILE;
        let last_row = (region.bottom() as usize).div_ceil(TILE);
        let first_col = usize::from(region.x) / TILE;
        let last_col = (region.right() as usize).div_ceil(TILE);
        for ty in first_row..last_row {
            let mut run: Option<Rect> = None;
            for tx in first_col..last_col {
                let tile = Rect {
                    x: (tx * TILE) as u16,
                    y: (ty * TILE) as u16,
                    w: TILE as u16,
                    h: TILE as u16,
                }
                .intersect(&region);
                if tile.is_empty() {
                    continue;
                }
                let mut changed = force;
                let row_span = |row: usize| {
                    let sy = usize::from(tile.y) + row;
                    let s0 = sy * stride + usize::from(tile.x) * 4;
                    let r0 = (sy - usize::from(region.y)) * rstride
                        + (usize::from(tile.x) - usize::from(region.x)) * 4;
                    (s0, r0, usize::from(tile.w) * 4)
                };
                if !changed {
                    for row in 0..usize::from(tile.h) {
                        let (s0, r0, n) = row_span(row);
                        if let (Some(new), Some(old)) =
                            (pixels.get(r0..r0 + n), self.shadow.get(s0..s0 + n))
                        {
                            if !same_pixels(new, old) {
                                changed = true;
                                break;
                            }
                        }
                    }
                }
                if changed {
                    for row in 0..usize::from(tile.h) {
                        let (s0, r0, n) = row_span(row);
                        if let (Some(new), Some(old)) =
                            (pixels.get(r0..r0 + n), self.shadow.get_mut(s0..s0 + n))
                        {
                            copy_pixels(old, new);
                        }
                    }
                }
                if changed {
                    run = Some(match run {
                        Some(r) => r.union(&tile),
                        None => tile,
                    });
                } else if let Some(r) = run.take() {
                    out.push((r, r));
                }
            }
            if let Some(r) = run.take() {
                out.push((r, r));
            }
        }
        out
    }

    /// Encodes the rectangle `r` (taken from `region`'s pixels) in the negotiated encoding.
    fn encode(
        &mut self,
        r: &Rect,
        pixels: &[u8],
        region: Rect,
    ) -> Result<(Vec<u8>, i32), RfbError> {
        let rstride = usize::from(region.w) * 4;
        let mut tight = Vec::with_capacity(r.area() * 4);
        for row in 0..usize::from(r.h) {
            let y = usize::from(r.y) + row - usize::from(region.y);
            let o = y * rstride + (usize::from(r.x) - usize::from(region.x)) * 4;
            let line = pixels
                .get(o..o + usize::from(r.w) * 4)
                .ok_or_else(|| RfbError::Protocol("tile outside the grab".into()))?;
            tight.extend_from_slice(line);
        }
        let mut data = Vec::new();
        if self.use_zrle {
            self.zrle.encode_rect(
                &self.fmt,
                &tight,
                usize::from(r.w),
                usize::from(r.h),
                &mut data,
            )?;
            Ok((data, ENC_ZRLE))
        } else {
            self.fmt.convert(&tight, &mut data);
            Ok((data, ENC_RAW))
        }
    }
}

fn same_pixels(a: &[u8], b: &[u8]) -> bool {
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .all(|(x, y)| x[..3] == y[..3])
}

fn copy_pixels(dst: &mut [u8], src: &[u8]) {
    for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
        d[..3].copy_from_slice(&s[..3]);
        d[3] = 0;
    }
}
