//! ZRLE (RFC 6143 section 7.7.6): 64x64 tiles, each raw / solid / packed palette / plain RLE /
//! palette RLE, all inside ONE zlib stream that lives for the whole connection.

use crate::pixel::PixelFormat;
use crate::types::RfbError;
use flate2::{Compress, Compression, FlushCompress};

/// ZRLE tile edge.
pub const TILE: usize = 64;
/// Palette sizes above this are not attempted (they would not pay for themselves per tile).
const MAX_PALETTE: usize = 16;

/// A ZRLE encoder. Holds the connection-long zlib compressor and the buffers it reuses.
pub struct ZrleEncoder {
    z: Compress,
    scratch: Vec<u8>,
    tile: Vec<u32>,
}

impl ZrleEncoder {
    /// A fresh encoder (one per connection; the zlib dictionary carries across rectangles).
    pub fn new() -> Self {
        Self {
            z: Compress::new(Compression::new(1), true),
            scratch: Vec::new(),
            tile: Vec::with_capacity(TILE * TILE),
        }
    }

    /// Encodes the `w` x `h` region whose `B, G, R, X` pixels are `src` (row-major, tight) and
    /// appends `u32 length || zlib data` to `out`.
    pub fn encode_rect(
        &mut self,
        fmt: &PixelFormat,
        src: &[u8],
        w: usize,
        h: usize,
        out: &mut Vec<u8>,
    ) -> Result<(), RfbError> {
        if src.len() != w * h * 4 {
            return Err(RfbError::Protocol("ZRLE region size mismatch".into()));
        }
        self.encode_rect_strided(fmt, src, w * 4, 0, 0, w, h, out)
    }

    /// Like [`ZrleEncoder::encode_rect`] for the `w` x `h` rectangle at `(x, y)` inside a larger
    /// buffer whose rows are `stride` bytes apart, so a caller need not copy the rectangle out.
    #[allow(clippy::too_many_arguments)]
    pub fn encode_rect_strided(
        &mut self,
        fmt: &PixelFormat,
        src: &[u8],
        stride: usize,
        x: usize,
        y: usize,
        w: usize,
        h: usize,
        out: &mut Vec<u8>,
    ) -> Result<(), RfbError> {
        if w == 0 || h == 0 || src.len() < (y + h - 1) * stride + (x + w) * 4 {
            return Err(RfbError::Protocol("ZRLE region outside the buffer".into()));
        }
        self.scratch.clear();
        let mut ty = 0;
        while ty < h {
            let th = (h - ty).min(TILE);
            let mut tx = 0;
            while tx < w {
                let tw = (w - tx).min(TILE);
                self.tile.clear();
                for row in 0..th {
                    let o = (y + ty + row) * stride + (x + tx) * 4;
                    let line = src
                        .get(o..o + tw * 4)
                        .ok_or_else(|| RfbError::Protocol("ZRLE tile outside the buffer".into()))?;
                    self.tile.extend(
                        line.chunks_exact(4)
                            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], 0])),
                    );
                }
                encode_tile(fmt, &self.tile, tw, th, &mut self.scratch);
                tx += TILE;
            }
            ty += TILE;
        }
        let len_at = out.len();
        out.extend_from_slice(&[0, 0, 0, 0]);
        deflate_sync(&mut self.z, &self.scratch, out)?;
        let n = out.len() - len_at - 4;
        let n =
            u32::try_from(n).map_err(|_| RfbError::Protocol("ZRLE rectangle too large".into()))?;
        out[len_at..len_at + 4].copy_from_slice(&n.to_be_bytes());
        Ok(())
    }
}

impl Default for ZrleEncoder {
    fn default() -> Self {
        Self::new()
    }
}

/// Compresses `input` and flushes so a decoder can read everything so far, appending to `out`.
fn deflate_sync(z: &mut Compress, input: &[u8], out: &mut Vec<u8>) -> Result<(), RfbError> {
    let start_in = z.total_in();
    loop {
        out.reserve(input.len() / 2 + 1024);
        let consumed = usize::try_from(z.total_in() - start_in)
            .map_err(|_| RfbError::Protocol("zlib counter".into()))?;
        let rest = input.get(consumed..).unwrap_or(&[]);
        z.compress_vec(rest, out, FlushCompress::Sync)
            .map_err(|e| RfbError::Protocol(format!("zlib: {e}")))?;
        let consumed = usize::try_from(z.total_in() - start_in)
            .map_err(|_| RfbError::Protocol("zlib counter".into()))?;
        // Done when all input is consumed and the flush did not run out of room.
        if consumed >= input.len() && out.len() < out.capacity() {
            return Ok(());
        }
    }
}

fn run_len_bytes(len: usize) -> usize {
    (len - 1) / 255 + 1
}

fn push_run_len(out: &mut Vec<u8>, len: usize) {
    let mut rest = len - 1;
    while rest >= 255 {
        out.push(255);
        rest -= 255;
    }
    out.push(rest as u8);
}

#[inline]
fn push_px(fmt: &PixelFormat, out: &mut Vec<u8>, p: u32) {
    fmt.push_cpixel(out, p as u8, (p >> 8) as u8, (p >> 16) as u8);
}

/// Calls `f(start, length)` for each run of equal pixels in `px`, in order.
#[inline]
fn for_each_run(px: &[u32], mut f: impl FnMut(usize, usize)) {
    let n = px.len();
    let mut i = 0;
    while i < n {
        let first = px[i];
        let mut j = i + 1;
        while j < n && px[j] == first {
            j += 1;
        }
        f(i, j - i);
        i = j;
    }
}

/// Encodes one tile whose pixels (`0x00RRGGBB`-style, `B` in the low byte) are `px`, row-major,
/// `tw` x `th`. The choice among raw, solid, packed palette, plain RLE and palette RLE is the
/// smallest encoding, as before; only the work to find it changed (no allocation, one pass for the
/// palette and one for the run sizes).
fn encode_tile(fmt: &PixelFormat, px: &[u32], tw: usize, th: usize, out: &mut Vec<u8>) {
    let mut palette = [0u32; MAX_PALETTE];
    let mut k = 0usize;
    let mut too_many = false;
    'scan: for &p in px {
        for c in &palette[..k] {
            if *c == p {
                continue 'scan;
            }
        }
        if k == MAX_PALETTE {
            too_many = true;
            break;
        }
        palette[k] = p;
        k += 1;
    }
    let n = px.len();
    let cp = 3usize;

    if !too_many && k == 1 {
        out.push(1);
        push_px(fmt, out, palette[0]);
        return;
    }

    let mut plain_rle_size = 1usize;
    let mut palette_rle_size = 1 + k * cp;
    for_each_run(px, |_, l| {
        plain_rle_size += cp + run_len_bytes(l);
        palette_rle_size += if l == 1 { 1 } else { 1 + run_len_bytes(l) };
    });
    let raw_size = 1 + n * cp;
    let (packed_size, palette_rle_size, bits) = if too_many {
        (usize::MAX, usize::MAX, 0)
    } else {
        let bits = match k {
            2 => 1,
            3..=4 => 2,
            _ => 4,
        };
        let row_bytes = (tw * bits).div_ceil(8);
        (1 + k * cp + row_bytes * th, palette_rle_size, bits)
    };

    let best = raw_size
        .min(plain_rle_size)
        .min(packed_size)
        .min(palette_rle_size);
    let index_of = |p: u32| palette[..k].iter().position(|c| *c == p).unwrap_or(0) as u8;
    if best == packed_size {
        out.push(k as u8);
        for c in &palette[..k] {
            push_px(fmt, out, *c);
        }
        for y in 0..th {
            let mut acc = 0u8;
            let mut nbits = 0usize;
            for x in 0..tw {
                acc = (acc << bits) | index_of(px[y * tw + x]);
                nbits += bits;
                if nbits == 8 {
                    out.push(acc);
                    acc = 0;
                    nbits = 0;
                }
            }
            if nbits > 0 {
                out.push(acc << (8 - nbits));
            }
        }
    } else if best == palette_rle_size {
        out.push(128 + k as u8);
        for c in &palette[..k] {
            push_px(fmt, out, *c);
        }
        for_each_run(px, |start, len| {
            let idx = index_of(px[start]);
            if len == 1 {
                out.push(idx);
            } else {
                out.push(idx | 0x80);
                push_run_len(out, len);
            }
        });
    } else if best == plain_rle_size {
        out.push(128);
        for_each_run(px, |start, len| {
            push_px(fmt, out, px[start]);
            push_run_len(out, len);
        });
    } else {
        out.push(0);
        for &p in px {
            push_px(fmt, out, p);
        }
    }
}

/// Decodes one ZRLE rectangle's *inflated* tile data into `dst` (a tight `w * h * 4` B, G, R, X
/// buffer). Used by the test client; bounded by the declared rectangle.
pub fn decode_tiles(
    fmt: &PixelFormat,
    data: &[u8],
    w: usize,
    h: usize,
    dst: &mut [u8],
) -> Result<(), RfbError> {
    let bad = |m: &str| RfbError::Protocol(format!("ZRLE: {m}"));
    if dst.len() != w * h * 4 {
        return Err(bad("destination size mismatch"));
    }
    let mut pos = 0usize;
    let take = |pos: &mut usize, n: usize| -> Result<&[u8], RfbError> {
        let s = data.get(*pos..*pos + n).ok_or_else(|| bad("truncated"))?;
        *pos += n;
        Ok(s)
    };
    let cpix = |bytes: &[u8]| fmt.decode_cpixel(bytes).ok_or_else(|| bad("bad cpixel"));
    let mut ty = 0;
    while ty < h {
        let th = (h - ty).min(TILE);
        let mut tx = 0;
        while tx < w {
            let tw = (w - tx).min(TILE);
            let sub = take(&mut pos, 1)?[0];
            let n = tw * th;
            let mut tile: Vec<[u8; 4]> = Vec::with_capacity(n);
            let rle = sub & 0x80 != 0;
            let psize = usize::from(sub & 0x7f);
            match (rle, psize) {
                (false, 0) => {
                    for _ in 0..n {
                        tile.push(cpix(take(&mut pos, 3)?)?);
                    }
                }
                (false, 1) => {
                    let c = cpix(take(&mut pos, 3)?)?;
                    tile.resize(n, c);
                }
                (false, 2..=16) => {
                    let mut pal = Vec::new();
                    for _ in 0..psize {
                        pal.push(cpix(take(&mut pos, 3)?)?);
                    }
                    let bits = match psize {
                        2 => 1,
                        3..=4 => 2,
                        _ => 4,
                    };
                    for _y in 0..th {
                        let row = take(&mut pos, (tw * bits).div_ceil(8))?;
                        for x in 0..tw {
                            let bitpos = x * bits;
                            let byte = *row.get(bitpos / 8).ok_or_else(|| bad("row"))?;
                            let shift = 8 - bits - (bitpos % 8);
                            let idx = usize::from((byte >> shift) & ((1u8 << bits) - 1));
                            tile.push(*pal.get(idx).ok_or_else(|| bad("palette index"))?);
                        }
                    }
                }
                (true, 0) => {
                    while tile.len() < n {
                        let c = cpix(take(&mut pos, 3)?)?;
                        let len = read_run(data, &mut pos)?;
                        if tile.len() + len > n {
                            return Err(bad("run overflows tile"));
                        }
                        tile.resize(tile.len() + len, c);
                    }
                }
                (true, 2..=127) => {
                    let mut pal = Vec::new();
                    for _ in 0..psize {
                        pal.push(cpix(take(&mut pos, 3)?)?);
                    }
                    while tile.len() < n {
                        let b = take(&mut pos, 1)?[0];
                        let c = *pal
                            .get(usize::from(b & 0x7f))
                            .ok_or_else(|| bad("palette index"))?;
                        let len = if b & 0x80 != 0 {
                            read_run(data, &mut pos)?
                        } else {
                            1
                        };
                        if tile.len() + len > n {
                            return Err(bad("run overflows tile"));
                        }
                        tile.resize(tile.len() + len, c);
                    }
                }
                _ => return Err(bad("invalid subencoding")),
            }
            for y in 0..th {
                for x in 0..tw {
                    let o = ((ty + y) * w + tx + x) * 4;
                    dst[o..o + 4].copy_from_slice(&tile[y * tw + x]);
                }
            }
            tx += TILE;
        }
        ty += TILE;
    }
    if pos != data.len() {
        return Err(bad("trailing bytes"));
    }
    Ok(())
}

fn read_run(data: &[u8], pos: &mut usize) -> Result<usize, RfbError> {
    let mut len = 1usize;
    loop {
        let b = *data
            .get(*pos)
            .ok_or_else(|| RfbError::Protocol("ZRLE: truncated run".into()))?;
        *pos += 1;
        len += usize::from(b);
        if b != 255 {
            return Ok(len);
        }
        if len > 1 << 20 {
            return Err(RfbError::Protocol("ZRLE: run too long".into()));
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use flate2::{Decompress, FlushDecompress};

    fn inflate(z: &mut Decompress, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(data.len() * 8 + 4096);
        let start = z.total_in();
        loop {
            out.reserve(65536);
            let used = (z.total_in() - start) as usize;
            z.decompress_vec(&data[used..], &mut out, FlushDecompress::Sync)
                .unwrap();
            if (z.total_in() - start) as usize >= data.len() && out.len() < out.capacity() {
                return out;
            }
        }
    }

    fn roundtrip(fmt: &PixelFormat, src: &[u8], w: usize, h: usize) -> Vec<u8> {
        let mut enc = ZrleEncoder::new();
        let mut wire = Vec::new();
        enc.encode_rect(fmt, src, w, h, &mut wire).unwrap();
        let n = u32::from_be_bytes(wire[..4].try_into().unwrap()) as usize;
        assert_eq!(n, wire.len() - 4);
        let mut z = Decompress::new(true);
        let tiles = inflate(&mut z, &wire[4..]);
        let mut dst = vec![0u8; w * h * 4];
        decode_tiles(fmt, &tiles, w, h, &mut dst).unwrap();
        dst
    }

    fn norm(src: &[u8]) -> Vec<u8> {
        src.chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2], 0])
            .collect()
    }

    fn lcg(seed: &mut u64) -> u8 {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (*seed >> 33) as u8
    }

    #[test]
    fn solid_palette_rle_and_noise_tiles_all_round_trip() {
        let fmt = PixelFormat::NATIVE;
        for (w, h) in [(1, 1), (7, 3), (64, 64), (65, 65), (130, 70), (200, 5)] {
            let mut seed = 42u64;
            // solid
            let solid: Vec<u8> = (0..w * h).flat_map(|_| [10, 20, 30, 0]).collect();
            assert_eq!(roundtrip(&fmt, &solid, w, h), norm(&solid), "solid {w}x{h}");
            // two colours in stripes (packed palette 1 bit and RLE)
            let two: Vec<u8> = (0..w * h)
                .flat_map(|i| {
                    if (i / 3) % 2 == 0 {
                        [0, 0, 0, 0]
                    } else {
                        [255, 255, 255, 0]
                    }
                })
                .collect();
            assert_eq!(roundtrip(&fmt, &two, w, h), norm(&two), "two {w}x{h}");
            // up to 16 colours (packed 4 bit)
            let sixteen: Vec<u8> = (0..w * h)
                .flat_map(|i| {
                    let c = ((i * 7 + i / 5) % 16) as u8;
                    [c * 10, c * 3, c, 0]
                })
                .collect();
            assert_eq!(
                roundtrip(&fmt, &sixteen, w, h),
                norm(&sixteen),
                "sixteen {w}x{h}"
            );
            // long runs with a few colours (palette RLE) incl. runs > 255
            let runs: Vec<u8> = (0..w * h)
                .flat_map(|i| match (i / 300) % 3 {
                    0 => [1, 2, 3, 0],
                    1 => [4, 5, 6, 0],
                    _ => [7, 8, 9, 0],
                })
                .collect();
            assert_eq!(roundtrip(&fmt, &runs, w, h), norm(&runs), "runs {w}x{h}");
            // noise (raw)
            let noise: Vec<u8> = (0..w * h * 4).map(|_| lcg(&mut seed)).collect();
            assert_eq!(roundtrip(&fmt, &noise, w, h), norm(&noise), "noise {w}x{h}");
        }
    }

    #[test]
    fn long_single_runs_over_255_use_extension_bytes() {
        let fmt = PixelFormat::NATIVE;
        // 64x64 tile = 4096 pixels: a run of 1000 of colour A, then 3096 noise-free of colour B..C
        let mut src = Vec::new();
        for i in 0..4096usize {
            let c: [u8; 4] = if i < 1000 {
                [9, 9, 9, 0]
            } else if i % 2 == 0 {
                [1, 1, 1, 0]
            } else {
                [2, 2, 2, 0]
            };
            src.extend(c);
        }
        assert_eq!(roundtrip(&fmt, &src, 64, 64), src);
    }

    #[test]
    fn works_in_every_valid_client_pixel_format() {
        let mut seed = 7u64;
        let (w, h) = (70usize, 66usize);
        let src: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                if i % 11 < 5 {
                    [(i % 3) as u8 * 80, 40, 200, 0]
                } else {
                    [lcg(&mut seed), lcg(&mut seed), lcg(&mut seed), 0]
                }
            })
            .collect();
        for (r, g, b) in [(16, 8, 0), (0, 8, 16), (8, 16, 0), (0, 16, 8)] {
            for big_endian in [false, true] {
                let fmt = PixelFormat {
                    big_endian,
                    red_shift: r,
                    green_shift: g,
                    blue_shift: b,
                    ..PixelFormat::NATIVE
                };
                assert_eq!(roundtrip(&fmt, &src, w, h), src, "{fmt:?}");
            }
        }
    }

    #[test]
    fn the_zlib_stream_persists_across_rectangles() {
        let fmt = PixelFormat::NATIVE;
        let mut enc = ZrleEncoder::new();
        let mut z = Decompress::new(true);
        let a: Vec<u8> = (0..64 * 64)
            .flat_map(|i| [(i % 251) as u8, (i % 13) as u8, 1, 0])
            .collect();
        let b: Vec<u8> = a.iter().map(|v| v.wrapping_add(1)).collect();
        for src in [&a, &b, &a] {
            let mut wire = Vec::new();
            enc.encode_rect(&fmt, src, 64, 64, &mut wire).unwrap();
            let tiles = inflate(&mut z, &wire[4..]);
            let mut dst = vec![0u8; 64 * 64 * 4];
            decode_tiles(&fmt, &tiles, 64, 64, &mut dst).unwrap();
            assert_eq!(dst, norm(src));
        }
    }

    /// The faster tile encoder must emit exactly the bytes the original one did, for every kind
    /// of tile and every pixel format, including tiles cut short at the edge of a rectangle.
    #[test]
    fn the_tile_encoder_matches_the_original_byte_for_byte() {
        use crate::zrle_reference::reference_encode_tile;
        let mut seed = 0xfeed_u64;
        let formats = [
            PixelFormat::NATIVE,
            PixelFormat {
                big_endian: true,
                red_shift: 0,
                green_shift: 8,
                blue_shift: 16,
                ..PixelFormat::NATIVE
            },
        ];
        for round in 0..400usize {
            let tw = 1 + (lcg(&mut seed) as usize) % 64;
            let th = 1 + (lcg(&mut seed) as usize) % 64;
            let n = tw * th;
            // Kinds: noise, 2..=16 colours, few colours in long runs, near-solid, gradient.
            let colours = 1 + (lcg(&mut seed) as usize) % 20;
            let pal: Vec<[u8; 3]> = (0..colours)
                .map(|_| [lcg(&mut seed), lcg(&mut seed), lcg(&mut seed)])
                .collect();
            let src: Vec<u8> = (0..n)
                .flat_map(|i| {
                    let c = match round % 5 {
                        0 => [lcg(&mut seed), lcg(&mut seed), lcg(&mut seed)],
                        1 => pal[(lcg(&mut seed) as usize) % colours],
                        2 => pal[(i / (1 + (round % 97))) % colours],
                        3 => {
                            if lcg(&mut seed) < 3 {
                                pal[0]
                            } else {
                                pal[colours - 1]
                            }
                        }
                        _ => [(i % 256) as u8, (i / 256) as u8, 7],
                    };
                    [c[0], c[1], c[2], lcg(&mut seed)] // noisy padding byte
                })
                .collect();
            let px: Vec<u32> = src
                .chunks_exact(4)
                .map(|c| u32::from_le_bytes([c[0], c[1], c[2], 0]))
                .collect();
            for fmt in &formats {
                let mut want = Vec::new();
                reference_encode_tile(fmt, &src, tw, 0, 0, tw, th, &mut want);
                let mut got = Vec::new();
                encode_tile(fmt, &px, tw, th, &mut got);
                assert_eq!(got, want, "round {round}: {tw}x{th} kind {}", round % 5);
            }
        }
    }

    #[test]
    fn a_strided_rectangle_encodes_like_the_same_pixels_copied_out() {
        let fmt = PixelFormat::NATIVE;
        let mut seed = 5u64;
        let (bw, bh) = (150usize, 130usize);
        let buf: Vec<u8> = (0..bw * bh)
            .flat_map(|i| {
                if i % 7 < 4 {
                    [9, 9, 9, 0]
                } else {
                    [lcg(&mut seed), lcg(&mut seed), 3, 0]
                }
            })
            .collect();
        let (x, y, w, h) = (13usize, 9usize, 100usize, 90usize);
        let mut tight = Vec::new();
        for row in y..y + h {
            tight.extend_from_slice(&buf[(row * bw + x) * 4..(row * bw + x + w) * 4]);
        }
        let (mut a, mut b) = (ZrleEncoder::new(), ZrleEncoder::new());
        let (mut wa, mut wb) = (Vec::new(), Vec::new());
        a.encode_rect(&fmt, &tight, w, h, &mut wa).unwrap();
        b.encode_rect_strided(&fmt, &buf, bw * 4, x, y, w, h, &mut wb)
            .unwrap();
        assert_eq!(wa, wb);
        assert!(b
            .encode_rect_strided(&fmt, &buf, bw * 4, 100, 100, 100, 100, &mut wb)
            .is_err());
    }

    #[test]
    fn solid_tiles_are_tiny() {
        let fmt = PixelFormat::NATIVE;
        let src: Vec<u8> = (0..1280 * 64).flat_map(|_| [1, 2, 3, 0]).collect();
        let mut enc = ZrleEncoder::new();
        let mut wire = Vec::new();
        enc.encode_rect(&fmt, &src, 1280, 64, &mut wire).unwrap();
        assert!(wire.len() < 200, "{} bytes", wire.len());
    }

    #[test]
    fn decoder_rejects_garbage_without_panicking() {
        let fmt = PixelFormat::NATIVE;
        let mut seed = 99u64;
        for _ in 0..2000 {
            let n = (lcg(&mut seed) as usize) * 3;
            let data: Vec<u8> = (0..n).map(|_| lcg(&mut seed)).collect();
            let mut dst = vec![0u8; 20 * 20 * 4];
            let _ = decode_tiles(&fmt, &data, 20, 20, &mut dst);
        }
    }
}
