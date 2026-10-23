//! ZRLE (RFC 6143 section 7.7.6): 64x64 tiles, each raw / solid / packed palette / plain RLE /
//! palette RLE, all inside ONE zlib stream that lives for the whole connection.

use crate::pixel::PixelFormat;
use crate::types::RfbError;
use flate2::{Compress, Compression, FlushCompress};

/// ZRLE tile edge.
pub const TILE: usize = 64;
/// Palette sizes above this are not attempted (they would not pay for themselves per tile).
const MAX_PALETTE: usize = 16;

/// A ZRLE encoder. Holds the connection-long zlib compressor.
pub struct ZrleEncoder {
    z: Compress,
    scratch: Vec<u8>,
}

impl ZrleEncoder {
    /// A fresh encoder (one per connection; the zlib dictionary carries across rectangles).
    pub fn new() -> Self {
        Self {
            z: Compress::new(Compression::new(1), true),
            scratch: Vec::new(),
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
        self.scratch.clear();
        let mut ty = 0;
        while ty < h {
            let th = (h - ty).min(TILE);
            let mut tx = 0;
            while tx < w {
                let tw = (w - tx).min(TILE);
                encode_tile(fmt, src, w, tx, ty, tw, th, &mut self.scratch);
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

fn pixel_at(src: &[u8], w: usize, x: usize, y: usize) -> [u8; 3] {
    let i = (y * w + x) * 4;
    [src[i], src[i + 1], src[i + 2]]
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

#[allow(clippy::too_many_arguments)]
fn encode_tile(
    fmt: &PixelFormat,
    src: &[u8],
    stride_px: usize,
    tx: usize,
    ty: usize,
    tw: usize,
    th: usize,
    out: &mut Vec<u8>,
) {
    // Gather the tile's pixels, its palette (capped) and its runs.
    let mut px: Vec<[u8; 3]> = Vec::with_capacity(tw * th);
    for y in 0..th {
        for x in 0..tw {
            px.push(pixel_at(src, stride_px, tx + x, ty + y));
        }
    }
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut too_many = false;
    for p in &px {
        if !palette.contains(p) {
            if palette.len() == MAX_PALETTE {
                too_many = true;
                break;
            }
            palette.push(*p);
        }
    }
    let n = px.len();
    let cp = 3usize;

    if !too_many && palette.len() == 1 {
        out.push(1);
        fmt.push_cpixel(out, palette[0][0], palette[0][1], palette[0][2]);
        return;
    }

    // Runs of equal pixels over the tile in row-major order.
    let mut runs: Vec<(usize, usize)> = Vec::new(); // (start index, length)
    let mut i = 0;
    while i < n {
        let mut j = i + 1;
        while j < n && px[j] == px[i] {
            j += 1;
        }
        runs.push((i, j - i));
        i = j;
    }

    let raw_size = 1 + n * cp;
    let plain_rle_size = 1 + runs
        .iter()
        .map(|&(_, l)| cp + run_len_bytes(l))
        .sum::<usize>();
    let (packed_size, palette_rle_size, bits) = if too_many {
        (usize::MAX, usize::MAX, 0)
    } else {
        let k = palette.len();
        let bits = match k {
            2 => 1,
            3..=4 => 2,
            _ => 4,
        };
        let row_bytes = (tw * bits).div_ceil(8);
        let packed = 1 + k * cp + row_bytes * th;
        let prle = 1
            + k * cp
            + runs
                .iter()
                .map(|&(_, l)| if l == 1 { 1 } else { 1 + run_len_bytes(l) })
                .sum::<usize>();
        (packed, prle, bits)
    };

    let best = raw_size
        .min(plain_rle_size)
        .min(packed_size)
        .min(palette_rle_size);
    if best == packed_size {
        let k = palette.len();
        out.push(k as u8);
        for c in &palette {
            fmt.push_cpixel(out, c[0], c[1], c[2]);
        }
        for y in 0..th {
            let mut acc = 0u8;
            let mut nbits = 0usize;
            for x in 0..tw {
                let p = px[y * tw + x];
                let idx = palette.iter().position(|c| *c == p).unwrap_or(0) as u8;
                acc = (acc << bits) | idx;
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
        out.push(128 + palette.len() as u8);
        for c in &palette {
            fmt.push_cpixel(out, c[0], c[1], c[2]);
        }
        for &(start, len) in &runs {
            let idx = palette.iter().position(|c| *c == px[start]).unwrap_or(0) as u8;
            if len == 1 {
                out.push(idx);
            } else {
                out.push(idx | 0x80);
                push_run_len(out, len);
            }
        }
    } else if best == plain_rle_size {
        out.push(128);
        for &(start, len) in &runs {
            let c = px[start];
            fmt.push_cpixel(out, c[0], c[1], c[2]);
            push_run_len(out, len);
        }
    } else {
        out.push(0);
        for c in &px {
            fmt.push_cpixel(out, c[0], c[1], c[2]);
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
