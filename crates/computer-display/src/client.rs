//! A small in-process RFB client: handshake, requests, input, and update decoding into a local
//! framebuffer. It exists so tests can prove that pixels and input round-trip through a real
//! server over a real stream; it is not a general viewer and trusts nothing it reads (every length
//! is bounded by the framebuffer size).

use crate::pixel::PixelFormat;
use crate::types::{Rect, RfbError};
use crate::zrle::decode_tiles;
use flate2::{Decompress, FlushDecompress};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// A connected client with its own copy of the remote framebuffer.
pub struct RfbClient<S> {
    s: S,
    /// Remote framebuffer width.
    pub width: u16,
    /// Remote framebuffer height.
    pub height: u16,
    /// Desktop name from ServerInit.
    pub name: String,
    /// The pixel format the client asked for (the server's native one until changed).
    pub fmt: PixelFormat,
    /// Local copy of the remote framebuffer as `B, G, R, 0` rows.
    pub fb: Vec<u8>,
    z: Decompress,
    /// Rectangles of the most recent update.
    pub last_rects: Vec<(Rect, i32)>,
    /// Every ExtendedDesktopSize received so far: `(reason, status, width, height)`.
    pub size_events: Vec<(u16, u16, u16, u16)>,
    /// How many EndOfContinuousUpdates messages have arrived.
    pub end_of_continuous: u32,
}

async fn rd<S: AsyncRead + Unpin>(s: &mut S, n: usize) -> Result<Vec<u8>, RfbError> {
    let mut v = vec![0u8; n];
    s.read_exact(&mut v).await?;
    Ok(v)
}

impl<S: AsyncRead + AsyncWrite + Unpin> RfbClient<S> {
    /// Performs the handshake as `version` (for example `"RFB 003.008\n"`) and reads ServerInit.
    pub async fn connect(mut s: S, version: &str) -> Result<Self, RfbError> {
        let server = rd(&mut s, 12).await?;
        if !server.starts_with(b"RFB 003.") {
            return Err(RfbError::Protocol(
                "server did not send an RFB version".into(),
            ));
        }
        s.write_all(version.as_bytes()).await?;
        let minor: u32 = version.get(8..11).and_then(|m| m.parse().ok()).unwrap_or(8);
        if minor <= 6 {
            let t = rd(&mut s, 4).await?;
            if t != 1u32.to_be_bytes() {
                return Err(RfbError::Protocol(
                    "server security type is not None".into(),
                ));
            }
        } else {
            let n = rd(&mut s, 1).await?[0] as usize;
            let types = rd(&mut s, n).await?;
            if !types.contains(&1) {
                return Err(RfbError::Protocol("server does not offer None".into()));
            }
            s.write_all(&[1]).await?;
            if minor >= 8 {
                let r = rd(&mut s, 4).await?;
                if r != 0u32.to_be_bytes() {
                    return Err(RfbError::Protocol("security result is not OK".into()));
                }
            }
        }
        s.write_all(&[1]).await?; // shared
        let head = rd(&mut s, 24).await?;
        let width = u16::from_be_bytes([head[0], head[1]]);
        let height = u16::from_be_bytes([head[2], head[3]]);
        let raw: [u8; 16] = head[4..20]
            .try_into()
            .map_err(|_| RfbError::Protocol("short pixel format".into()))?;
        let fmt = PixelFormat::from_bytes(&raw);
        let name_len = u32::from_be_bytes([head[20], head[21], head[22], head[23]]) as usize;
        if name_len > 4096 {
            return Err(RfbError::Protocol("desktop name too long".into()));
        }
        let name = String::from_utf8_lossy(&rd(&mut s, name_len).await?).into_owned();
        Ok(Self {
            s,
            width,
            height,
            name,
            fmt,
            fb: vec![0; usize::from(width) * usize::from(height) * 4],
            z: Decompress::new(true),
            last_rects: Vec::new(),
            size_events: Vec::new(),
            end_of_continuous: 0,
        })
    }

    /// Sends SetPixelFormat.
    pub async fn set_pixel_format(&mut self, fmt: PixelFormat) -> Result<(), RfbError> {
        let mut m = vec![0, 0, 0, 0];
        m.extend(fmt.to_bytes());
        self.s.write_all(&m).await?;
        self.fmt = fmt;
        Ok(())
    }

    /// Sends SetEncodings.
    pub async fn set_encodings(&mut self, encs: &[i32]) -> Result<(), RfbError> {
        let mut m = vec![2, 0];
        m.extend((encs.len() as u16).to_be_bytes());
        for e in encs {
            m.extend(e.to_be_bytes());
        }
        self.s.write_all(&m).await?;
        Ok(())
    }

    /// Sends FramebufferUpdateRequest.
    pub async fn request(&mut self, incremental: bool, r: Rect) -> Result<(), RfbError> {
        let mut m = vec![3, u8::from(incremental)];
        for v in [r.x, r.y, r.w, r.h] {
            m.extend(v.to_be_bytes());
        }
        self.s.write_all(&m).await?;
        Ok(())
    }

    /// Requests the whole screen, non-incrementally.
    pub async fn request_full(&mut self) -> Result<(), RfbError> {
        self.request(false, Rect::full(self.width, self.height))
            .await
    }

    /// Sends a KeyEvent.
    pub async fn key(&mut self, down: bool, keysym: u32) -> Result<(), RfbError> {
        let mut m = vec![4, u8::from(down), 0, 0];
        m.extend(keysym.to_be_bytes());
        self.s.write_all(&m).await?;
        Ok(())
    }

    /// Sends a PointerEvent.
    pub async fn pointer(&mut self, buttons: u8, x: u16, y: u16) -> Result<(), RfbError> {
        let mut m = vec![5, buttons];
        m.extend(x.to_be_bytes());
        m.extend(y.to_be_bytes());
        self.s.write_all(&m).await?;
        Ok(())
    }

    /// Sends ClientCutText.
    pub async fn cut_text(&mut self, text: &[u8]) -> Result<(), RfbError> {
        let mut m = vec![6, 0, 0, 0];
        m.extend((text.len() as u32).to_be_bytes());
        m.extend_from_slice(text);
        self.s.write_all(&m).await?;
        Ok(())
    }

    /// Sends SetDesktopSize with one screen of the given size.
    pub async fn set_desktop_size(&mut self, w: u16, h: u16) -> Result<(), RfbError> {
        self.set_desktop_size_layout(w, h, &[(1, 0, 0, w, h)]).await
    }

    /// Sends SetDesktopSize with an arbitrary layout of `(id, x, y, w, h)` screens.
    pub async fn set_desktop_size_layout(
        &mut self,
        w: u16,
        h: u16,
        screens: &[(u32, u16, u16, u16, u16)],
    ) -> Result<(), RfbError> {
        let mut m = vec![251, 0];
        m.extend(w.to_be_bytes());
        m.extend(h.to_be_bytes());
        m.push(screens.len() as u8);
        m.push(0);
        for (id, x, y, sw, sh) in screens {
            m.extend(id.to_be_bytes());
            for v in [x, y, sw, sh] {
                m.extend(v.to_be_bytes());
            }
            m.extend(0u32.to_be_bytes());
        }
        self.s.write_all(&m).await?;
        Ok(())
    }

    /// Sends EnableContinuousUpdates.
    pub async fn enable_continuous(&mut self, enable: bool, r: Rect) -> Result<(), RfbError> {
        let mut m = vec![150, u8::from(enable)];
        for v in [r.x, r.y, r.w, r.h] {
            m.extend(v.to_be_bytes());
        }
        self.s.write_all(&m).await?;
        Ok(())
    }

    /// Sends the extension's ViewRequest.
    pub async fn view_request(&mut self, v: &crate::ViewSpec) -> Result<(), RfbError> {
        self.s
            .write_all(&crate::ext::encode_view_request(v))
            .await?;
        Ok(())
    }

    /// Sends the extension's Pointer message.
    pub async fn touch(&mut self, ev: &crate::TouchEvent) -> Result<(), RfbError> {
        self.s.write_all(&crate::ext::encode_pointer(ev)).await?;
        Ok(())
    }

    /// Writes raw bytes (for hostile-input tests).
    pub async fn send_raw(&mut self, bytes: &[u8]) -> Result<(), RfbError> {
        self.s.write_all(bytes).await?;
        Ok(())
    }

    /// Gives back the stream.
    pub fn into_inner(self) -> S {
        self.s
    }

    /// Reads one server message, which must be a FramebufferUpdate, and applies it to `fb`.
    pub async fn read_update(&mut self) -> Result<Vec<Rect>, RfbError> {
        let mut first = rd(&mut self.s, 1).await?;
        while first[0] == 150 {
            // EndOfContinuousUpdates: a standalone message.
            self.end_of_continuous += 1;
            first = rd(&mut self.s, 1).await?;
        }
        let mut head = first;
        head.extend(rd(&mut self.s, 3).await?);
        if head[0] != 0 {
            return Err(RfbError::Protocol(format!(
                "unexpected server message {}",
                head[0]
            )));
        }
        let n = usize::from(u16::from_be_bytes([head[2], head[3]]));
        let mut rects = Vec::new();
        self.last_rects.clear();
        for _ in 0..n {
            let h = rd(&mut self.s, 12).await?;
            let r = Rect {
                x: u16::from_be_bytes([h[0], h[1]]),
                y: u16::from_be_bytes([h[2], h[3]]),
                w: u16::from_be_bytes([h[4], h[5]]),
                h: u16::from_be_bytes([h[6], h[7]]),
            };
            let enc = i32::from_be_bytes([h[8], h[9], h[10], h[11]]);
            self.last_rects.push((r, enc));
            if enc == -308 {
                // ExtendedDesktopSize: x is the reason, y the status.
                let n = rd(&mut self.s, 4).await?[0] as usize;
                if n > 16 {
                    return Err(RfbError::Protocol("too many screens".into()));
                }
                let _screens = rd(&mut self.s, 16 * n).await?;
                self.size_events.push((r.x, r.y, r.w, r.h));
                if r.w != self.width || r.h != self.height {
                    self.width = r.w;
                    self.height = r.h;
                    self.fb = vec![0; usize::from(r.w) * usize::from(r.h) * 4];
                }
                rects.push(Rect {
                    x: 0,
                    y: 0,
                    w: r.w,
                    h: r.h,
                });
                continue;
            }
            if enc == -223 {
                self.width = r.w;
                self.height = r.h;
                self.fb = vec![0; usize::from(r.w) * usize::from(r.h) * 4];
                rects.push(r);
                continue;
            }
            if r.right() > u32::from(self.width) || r.bottom() > u32::from(self.height) {
                return Err(RfbError::Protocol(
                    "rectangle outside the framebuffer".into(),
                ));
            }
            let mut px = vec![0u8; r.area() * 4];
            match enc {
                0 => {
                    let data = rd(&mut self.s, r.area() * 4).await?;
                    for (i, c) in data.chunks_exact(4).enumerate() {
                        let p = self
                            .fmt
                            .decode_pixel(c)
                            .ok_or_else(|| RfbError::Protocol("bad pixel".into()))?;
                        px[i * 4..i * 4 + 4].copy_from_slice(&p);
                    }
                }
                16 => {
                    let len = u32::from_be_bytes(
                        rd(&mut self.s, 4)
                            .await?
                            .try_into()
                            .map_err(|_| RfbError::Protocol("length".into()))?,
                    ) as usize;
                    if len > r.area() * 8 + 1024 {
                        return Err(RfbError::Protocol("ZRLE chunk too large".into()));
                    }
                    let z = rd(&mut self.s, len).await?;
                    let tiles = self.inflate(&z, r.area() * 4 + 4096)?;
                    decode_tiles(
                        &self.fmt,
                        &tiles,
                        usize::from(r.w),
                        usize::from(r.h),
                        &mut px,
                    )?;
                }
                other => return Err(RfbError::Protocol(format!("unexpected encoding {other}"))),
            }
            let stride = usize::from(self.width) * 4;
            for row in 0..usize::from(r.h) {
                let d = (usize::from(r.y) + row) * stride + usize::from(r.x) * 4;
                let s = row * usize::from(r.w) * 4;
                self.fb[d..d + usize::from(r.w) * 4]
                    .copy_from_slice(&px[s..s + usize::from(r.w) * 4]);
            }
            rects.push(r);
        }
        Ok(rects)
    }

    fn inflate(&mut self, data: &[u8], cap: usize) -> Result<Vec<u8>, RfbError> {
        let mut out = Vec::with_capacity(cap.min(1 << 20));
        let start = self.z.total_in();
        loop {
            out.reserve(65536);
            let used = usize::try_from(self.z.total_in() - start).unwrap_or(usize::MAX);
            let rest = data.get(used..).unwrap_or(&[]);
            self.z
                .decompress_vec(rest, &mut out, FlushDecompress::Sync)
                .map_err(|e| RfbError::Protocol(format!("inflate: {e}")))?;
            if out.len() > cap {
                return Err(RfbError::Protocol("inflated data exceeds the bound".into()));
            }
            let used = usize::try_from(self.z.total_in() - start).unwrap_or(usize::MAX);
            if used >= data.len() && out.len() < out.capacity() {
                return Ok(out);
            }
        }
    }

    /// Reads the byte at `(x, y)` as `[B, G, R]`.
    pub fn pixel(&self, x: u16, y: u16) -> Option<[u8; 3]> {
        let o = (usize::from(y) * usize::from(self.width) + usize::from(x)) * 4;
        let p = self.fb.get(o..o + 3)?;
        Some([p[0], p[1], p[2]])
    }
}
