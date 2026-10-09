// Copyright 2024 — Ptyktos Holdings
//! WebP **lossless** (VP8L) decoder.
//!
//! Follows the "WebP Lossless Bitstream" specification: prefix codes, LZ77 backward references,
//! colour cache, and the four inverse transforms (predictor, cross-colour, subtract-green,
//! colour indexing). Lossy WebP (VP8) and animated WebP are not decoded: they return
//! [`ImageError::UnsupportedFormat`] and the painter draws its placeholder.

use super::images::{Bitmap, ImageError, MAX_IMAGE_PIXELS};

fn bad(m: &str) -> ImageError {
    ImageError::Corrupt(format!("webp: {m}"))
}

/// Decode a RIFF/WebP file's lossless image.
pub fn decode(data: &[u8]) -> Result<Bitmap, ImageError> {
    let mut p = 12usize;
    while p + 8 <= data.len() {
        let tag = &data[p..p + 4];
        let len = u32::from_le_bytes([data[p + 4], data[p + 5], data[p + 6], data[p + 7]]) as usize;
        let body = data
            .get(p + 8..p + 8 + len)
            .ok_or_else(|| bad("chunk overruns file"))?;
        match tag {
            b"VP8L" => return decode_vp8l(body),
            b"VP8 " => return Err(ImageError::UnsupportedFormat("webp lossy (VP8)")),
            b"ANIM" | b"ANMF" => return Err(ImageError::UnsupportedFormat("animated webp")),
            _ => {}
        }
        p += 8 + len + (len & 1);
    }
    Err(bad("no VP8L chunk"))
}

struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
    acc: u64,
    n: u32,
    overrun: bool,
}

impl<'a> Bits<'a> {
    fn new(d: &'a [u8]) -> Bits<'a> {
        Bits {
            d,
            pos: 0,
            acc: 0,
            n: 0,
            overrun: false,
        }
    }

    fn read(&mut self, bits: u32) -> u32 {
        if bits == 0 {
            return 0;
        }
        while self.n < bits {
            match self.d.get(self.pos) {
                Some(b) => {
                    self.acc |= (*b as u64) << self.n;
                    self.pos += 1;
                }
                None => self.overrun = true,
            }
            self.n += 8;
        }
        let v = (self.acc & ((1u64 << bits) - 1)) as u32;
        self.acc >>= bits;
        self.n -= bits;
        v
    }
}

/// Canonical prefix code, decoded bit by bit (first bit read is the most significant).
struct Huff {
    /// Number of codes of each length.
    count: [u16; 16],
    /// Symbols sorted by (length, value).
    sorted: Vec<u16>,
    /// Single-symbol codes consume no bits.
    single: Option<u16>,
}

impl Huff {
    fn build(lengths: &[u8]) -> Result<Huff, ImageError> {
        let mut count = [0u16; 16];
        let mut used = 0usize;
        let mut last = 0u16;
        for (s, &l) in lengths.iter().enumerate() {
            if l > 0 {
                count[l as usize] += 1;
                used += 1;
                last = s as u16;
            }
        }
        if used == 0 {
            return Err(bad("empty prefix code"));
        }
        if used == 1 {
            return Ok(Huff {
                count,
                sorted: vec![last],
                single: Some(last),
            });
        }
        // Kraft check: a complete code is required.
        let mut left: i32 = 1;
        for l in 1..16 {
            left <<= 1;
            left -= count[l] as i32;
            if left < 0 {
                return Err(bad("oversubscribed prefix code"));
            }
        }
        if left != 0 {
            return Err(bad("incomplete prefix code"));
        }
        let mut offs = [0u16; 16];
        for l in 1..15 {
            offs[l + 1] = offs[l] + count[l];
        }
        let mut sorted = vec![0u16; used];
        for (s, &l) in lengths.iter().enumerate() {
            if l > 0 {
                sorted[offs[l as usize] as usize] = s as u16;
                offs[l as usize] += 1;
            }
        }
        Ok(Huff {
            count,
            sorted,
            single: None,
        })
    }

    fn decode(&self, b: &mut Bits) -> u16 {
        if let Some(s) = self.single {
            return s;
        }
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for l in 1..16 {
            code |= b.read(1) as i32;
            let c = self.count[l] as i32;
            if code - c < first {
                return self
                    .sorted
                    .get((index + (code - first)) as usize)
                    .copied()
                    .unwrap_or(0);
            }
            index += c;
            first += c;
            first <<= 1;
            code <<= 1;
        }
        0
    }
}

const CL_ORDER: [usize; 19] = [
    17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
];

fn read_code(b: &mut Bits, alphabet: usize) -> Result<Huff, ImageError> {
    let mut lengths = vec![0u8; alphabet];
    if b.read(1) == 1 {
        let n = b.read(1) + 1;
        let first_bits = if b.read(1) == 0 { 1 } else { 8 };
        let s0 = b.read(first_bits) as usize;
        if s0 >= alphabet {
            return Err(bad("symbol out of range"));
        }
        lengths[s0] = 1;
        if n == 2 {
            let s1 = b.read(8) as usize;
            if s1 >= alphabet {
                return Err(bad("symbol out of range"));
            }
            lengths[s1] = 1;
        }
        // One symbol: zero-length code. Two: both length 1.
        return Huff::build(&lengths);
    }
    let ncl = 4 + b.read(4) as usize;
    let mut cl = [0u8; 19];
    for &o in CL_ORDER.iter().take(ncl.min(19)) {
        cl[o] = b.read(3) as u8;
    }
    let clh = Huff::build(&cl)?;
    let mut max_symbol = if b.read(1) == 1 {
        let nb = 2 + 2 * b.read(3);
        2 + b.read(nb) as usize
    } else {
        alphabet
    };
    let mut sym = 0usize;
    let mut prev = 8u8;
    while sym < alphabet {
        if max_symbol == 0 {
            break;
        }
        max_symbol -= 1;
        let c = clh.decode(b);
        if c < 16 {
            lengths[sym] = c as u8;
            sym += 1;
            if c != 0 {
                prev = c as u8;
            }
        } else {
            let (rep, val) = match c {
                16 => (3 + b.read(2) as usize, prev),
                17 => (3 + b.read(3) as usize, 0),
                _ => (11 + b.read(7) as usize, 0),
            };
            if sym + rep > alphabet {
                return Err(bad("repeat overruns alphabet"));
            }
            for _ in 0..rep {
                lengths[sym] = val;
                sym += 1;
            }
        }
        if b.overrun {
            return Err(bad("truncated"));
        }
    }
    Huff::build(&lengths)
}

fn div_round_up(a: usize, b: u32) -> usize {
    (a + (1usize << b) - 1) >> b
}

enum Transform {
    Predictor { bits: u32, data: Vec<u32> },
    Cross { bits: u32, data: Vec<u32> },
    SubGreen,
    Index { table: Vec<u32>, width_bits: u32 },
}

const PLANE: [u8; 120] = [
    0x18, 0x07, 0x17, 0x19, 0x28, 0x06, 0x27, 0x29, 0x16, 0x1a, 0x26, 0x2a, 0x38, 0x05, 0x37, 0x39,
    0x15, 0x1b, 0x36, 0x3a, 0x25, 0x2b, 0x48, 0x04, 0x47, 0x49, 0x14, 0x1c, 0x35, 0x3b, 0x46, 0x4a,
    0x24, 0x2c, 0x58, 0x45, 0x4b, 0x34, 0x3c, 0x03, 0x57, 0x59, 0x13, 0x1d, 0x56, 0x5a, 0x23, 0x2d,
    0x44, 0x4c, 0x55, 0x5b, 0x33, 0x3d, 0x68, 0x02, 0x67, 0x69, 0x12, 0x1e, 0x66, 0x6a, 0x22, 0x2e,
    0x54, 0x5c, 0x43, 0x4d, 0x65, 0x6b, 0x32, 0x3e, 0x78, 0x01, 0x77, 0x79, 0x53, 0x5d, 0x11, 0x1f,
    0x64, 0x6c, 0x42, 0x4e, 0x76, 0x7a, 0x21, 0x2f, 0x75, 0x7b, 0x31, 0x3f, 0x63, 0x6d, 0x52, 0x5e,
    0x00, 0x74, 0x7c, 0x41, 0x4f, 0x10, 0x20, 0x62, 0x6e, 0x30, 0x73, 0x7d, 0x51, 0x5f, 0x40, 0x72,
    0x7e, 0x61, 0x6f, 0x50, 0x71, 0x7f, 0x60, 0x70,
];

fn prefix_value(b: &mut Bits, prefix: u32) -> u32 {
    if prefix < 4 {
        return prefix + 1;
    }
    let extra = (prefix - 2) >> 1;
    let offset = (2 + (prefix & 1)) << extra;
    offset + b.read(extra) + 1
}

fn argb_parts(p: u32) -> [i32; 4] {
    [
        (p >> 24) as i32 & 0xff,
        (p >> 16) as i32 & 0xff,
        (p >> 8) as i32 & 0xff,
        p as i32 & 0xff,
    ]
}

fn pack(a: [i32; 4]) -> u32 {
    ((a[0] as u32 & 0xff) << 24)
        | ((a[1] as u32 & 0xff) << 16)
        | ((a[2] as u32 & 0xff) << 8)
        | (a[3] as u32 & 0xff)
}

fn avg2(a: u32, b: u32) -> u32 {
    let (x, y) = (argb_parts(a), argb_parts(b));
    pack([
        (x[0] + y[0]) / 2,
        (x[1] + y[1]) / 2,
        (x[2] + y[2]) / 2,
        (x[3] + y[3]) / 2,
    ])
}

fn clamp8(v: i32) -> i32 {
    v.clamp(0, 255)
}

fn select(l: u32, t: u32, tl: u32) -> u32 {
    let (a, b, c) = (argb_parts(l), argb_parts(t), argb_parts(tl));
    let (mut pl, mut pt) = (0, 0);
    for i in 0..4 {
        let p = a[i] + b[i] - c[i];
        pl += (p - a[i]).abs();
        pt += (p - b[i]).abs();
    }
    if pl < pt {
        l
    } else {
        t
    }
}

fn predict(mode: u32, l: u32, t: u32, tr: u32, tl: u32) -> u32 {
    match mode {
        0 => 0xff00_0000,
        1 => l,
        2 => t,
        3 => tr,
        4 => tl,
        5 => avg2(avg2(l, tr), t),
        6 => avg2(l, tl),
        7 => avg2(l, t),
        8 => avg2(tl, t),
        9 => avg2(t, tr),
        10 => avg2(avg2(l, tl), avg2(t, tr)),
        11 => select(l, t, tl),
        12 => {
            let (a, b, c) = (argb_parts(l), argb_parts(t), argb_parts(tl));
            pack([
                clamp8(a[0] + b[0] - c[0]),
                clamp8(a[1] + b[1] - c[1]),
                clamp8(a[2] + b[2] - c[2]),
                clamp8(a[3] + b[3] - c[3]),
            ])
        }
        13 => {
            let av = avg2(l, t);
            let (a, c) = (argb_parts(av), argb_parts(tl));
            pack([
                clamp8(a[0] + (a[0] - c[0]) / 2),
                clamp8(a[1] + (a[1] - c[1]) / 2),
                clamp8(a[2] + (a[2] - c[2]) / 2),
                clamp8(a[3] + (a[3] - c[3]) / 2),
            ])
        }
        _ => 0xff00_0000,
    }
}

fn add_px(a: u32, b: u32) -> u32 {
    let (x, y) = (argb_parts(a), argb_parts(b));
    pack([x[0] + y[0], x[1] + y[1], x[2] + y[2], x[3] + y[3]])
}

fn delta(t: i32, c: i32) -> i32 {
    ((t as i8 as i32) * (c as i8 as i32)) >> 5
}

fn inverse(
    transforms: Vec<Transform>,
    mut px: Vec<u32>,
    mut width: usize,
    full_width: &[usize],
    height: usize,
) -> Vec<u32> {
    // `full_width[i]` is the image width *before* transform i was applied (forward order).
    let n = transforms.len();
    for (i, t) in transforms.into_iter().enumerate().rev() {
        let w_before = full_width[i];
        match t {
            Transform::SubGreen => {
                for p in &mut px {
                    let a = argb_parts(*p);
                    *p = pack([a[0], a[1] + a[2], a[2], a[3] + a[2]]);
                }
            }
            Transform::Cross { bits, data } => {
                let bw = div_round_up(width, bits);
                for y in 0..height {
                    for x in 0..width {
                        let m = data
                            .get((y >> bits) * bw + (x >> bits))
                            .copied()
                            .unwrap_or(0);
                        let (g2r, g2b, r2b) = (
                            (m & 0xff) as i32,
                            ((m >> 8) & 0xff) as i32,
                            ((m >> 16) & 0xff) as i32,
                        );
                        let idx = y * width + x;
                        let a = argb_parts(px[idx]);
                        let (mut r, g, mut bl) = (a[1], a[2], a[3]);
                        r += delta(g2r, g);
                        bl += delta(g2b, g);
                        bl += delta(r2b, r & 0xff);
                        px[idx] = pack([a[0], r, g, bl]);
                    }
                }
            }
            Transform::Predictor { bits, data } => {
                let bw = div_round_up(width, bits);
                for y in 0..height {
                    for x in 0..width {
                        let idx = y * width + x;
                        let pred = if y == 0 {
                            if x == 0 {
                                0xff00_0000
                            } else {
                                px[idx - 1]
                            }
                        } else if x == 0 {
                            px[idx - width]
                        } else {
                            let m = data
                                .get((y >> bits) * bw + (x >> bits))
                                .copied()
                                .unwrap_or(0);
                            let mode = (m >> 8) & 0xf;
                            let (l, t) = (px[idx - 1], px[idx - width]);
                            let tr = px[idx - width + 1];
                            let tl = px[idx - width - 1];
                            predict(mode, l, t, tr, tl)
                        };
                        px[idx] = add_px(px[idx], pred);
                    }
                }
            }
            Transform::Index { table, width_bits } => {
                let mut out = vec![0u32; w_before * height];
                let per = 1usize << width_bits;
                let bits_per = 8 >> width_bits;
                let mask = (1u32 << bits_per) - 1;
                for y in 0..height {
                    for x in 0..w_before {
                        let src = px[y * width + (x >> width_bits)];
                        let g = (src >> 8) & 0xff;
                        let idx = if width_bits == 0 {
                            g
                        } else {
                            (g >> (bits_per * (x % per) as u32)) & mask
                        };
                        out[y * w_before + x] = table.get(idx as usize).copied().unwrap_or(0);
                    }
                }
                px = out;
                width = w_before;
            }
        }
        let _ = n;
    }
    px
}

struct Group {
    codes: [Huff; 5],
}

fn decode_pixels(
    b: &mut Bits,
    xsize: usize,
    ysize: usize,
    meta: Option<(u32, Vec<u32>, usize)>,
    cache_bits: u32,
    groups: &[Group],
) -> Result<Vec<u32>, ImageError> {
    let total = xsize * ysize;
    let mut out: Vec<u32> = Vec::with_capacity(total);
    let mut cache = vec![0u32; if cache_bits > 0 { 1 << cache_bits } else { 0 }];
    let hash = |p: u32| (0x1e35_a7bdu32.wrapping_mul(p)) >> (32 - cache_bits);
    let (mbits, mdata, mw) = match &meta {
        Some((bits, d, w)) => (*bits, d.as_slice(), *w),
        None => (0, &[][..], 0),
    };
    while out.len() < total {
        let (x, y) = (out.len() % xsize, out.len() / xsize);
        let gi = if meta.is_some() {
            ((mdata
                .get((y >> mbits) * mw + (x >> mbits))
                .copied()
                .unwrap_or(0)
                >> 8)
                & 0xffff) as usize
        } else {
            0
        };
        let g = groups.get(gi).ok_or_else(|| bad("bad meta group"))?;
        let s = g.codes[0].decode(b) as usize;
        if b.overrun {
            return Err(bad("truncated"));
        }
        if s < 256 {
            let r = g.codes[1].decode(b) as u32;
            let bl = g.codes[2].decode(b) as u32;
            let a = g.codes[3].decode(b) as u32;
            let p = (a << 24) | (r << 16) | ((s as u32) << 8) | bl;
            out.push(p);
            if cache_bits > 0 {
                cache[hash(p) as usize] = p;
            }
        } else if s < 280 {
            let len = prefix_value(b, (s - 256) as u32) as usize;
            let dsym = g.codes[4].decode(b) as u32;
            let dcode = prefix_value(b, dsym) as usize;
            let dist = if dcode > 120 {
                dcode - 120
            } else {
                let v = PLANE[dcode - 1] as usize;
                // `8 - (v & 0xf)` can be negative, so use signed math like libwebp.
                let signed = (v >> 4) as i64 * xsize as i64 + 8 - (v & 0xf) as i64;
                signed.max(1) as usize
            };
            if dist > out.len() {
                return Err(bad("distance before start"));
            }
            if out.len() + len > total {
                return Err(bad("copy overruns image"));
            }
            for _ in 0..len {
                let p = out[out.len() - dist];
                out.push(p);
                if cache_bits > 0 {
                    cache[hash(p) as usize] = p;
                }
            }
        } else {
            let idx = s - 280;
            let p = *cache.get(idx).ok_or_else(|| bad("bad cache index"))?;
            out.push(p);
            if cache_bits > 0 {
                cache[hash(p) as usize] = p;
            }
        }
    }
    Ok(out)
}

/// Decode one entropy-coded image (the main image, or a transform / meta sub-image).
fn read_image(
    b: &mut Bits,
    xsize: usize,
    ysize: usize,
    level0: bool,
) -> Result<(Vec<u32>, Vec<Transform>, Vec<usize>, usize), ImageError> {
    let mut transforms: Vec<Transform> = Vec::new();
    let mut widths: Vec<usize> = Vec::new();
    let mut xs = xsize;
    if level0 {
        while b.read(1) == 1 {
            if transforms.len() >= 4 {
                return Err(bad("too many transforms"));
            }
            let kind = b.read(2);
            widths.push(xs);
            match kind {
                0 | 1 => {
                    let bits = b.read(3) + 2;
                    let (data, ..) =
                        read_image(b, div_round_up(xs, bits), div_round_up(ysize, bits), false)?;
                    transforms.push(if kind == 0 {
                        Transform::Predictor { bits, data }
                    } else {
                        Transform::Cross { bits, data }
                    });
                }
                2 => transforms.push(Transform::SubGreen),
                _ => {
                    let n = b.read(8) as usize + 1;
                    let (mut table, ..) = read_image(b, n, 1, false)?;
                    for i in 1..table.len() {
                        table[i] = add_px(table[i], table[i - 1]);
                    }
                    let width_bits = if n <= 2 {
                        3
                    } else if n <= 4 {
                        2
                    } else if n <= 16 {
                        1
                    } else {
                        0
                    };
                    transforms.push(Transform::Index { table, width_bits });
                    xs = div_round_up(xs, width_bits);
                }
            }
        }
    }
    if (xs as u64) * (ysize as u64) > MAX_IMAGE_PIXELS {
        return Err(ImageError::TooLarge);
    }
    let cache_bits = if b.read(1) == 1 {
        let c = b.read(4);
        if !(1..=11).contains(&c) {
            return Err(bad("bad colour cache size"));
        }
        c
    } else {
        0
    };
    let mut meta = None;
    let mut ngroups = 1usize;
    if level0 && b.read(1) == 1 {
        let bits = b.read(3) + 2;
        let (mw, mh) = (div_round_up(xs, bits), div_round_up(ysize, bits));
        let (data, ..) = read_image(b, mw, mh, false)?;
        ngroups = data
            .iter()
            .map(|p| ((p >> 8) & 0xffff) as usize)
            .max()
            .unwrap_or(0)
            + 1;
        if ngroups > 4096 {
            return Err(bad("too many prefix groups"));
        }
        meta = Some((bits, data, mw));
    }
    let cache_size = if cache_bits > 0 {
        1usize << cache_bits
    } else {
        0
    };
    let mut groups = Vec::with_capacity(ngroups);
    for _ in 0..ngroups {
        let g = read_code(b, 256 + 24 + cache_size)?;
        let r = read_code(b, 256)?;
        let bl = read_code(b, 256)?;
        let a = read_code(b, 256)?;
        let d = read_code(b, 40)?;
        groups.push(Group {
            codes: [g, r, bl, a, d],
        });
    }
    let px = decode_pixels(b, xs, ysize, meta, cache_bits, &groups)?;
    Ok((px, transforms, widths, xs))
}

fn decode_vp8l(d: &[u8]) -> Result<Bitmap, ImageError> {
    if d.len() < 5 || d[0] != 0x2f {
        return Err(bad("bad VP8L signature"));
    }
    let mut b = Bits::new(&d[1..]);
    let w = b.read(14) as usize + 1;
    let h = b.read(14) as usize + 1;
    let _alpha = b.read(1);
    if b.read(3) != 0 {
        return Err(bad("unknown version"));
    }
    if (w as u64) * (h as u64) > MAX_IMAGE_PIXELS {
        return Err(ImageError::TooLarge);
    }
    let (px, transforms, widths, xs) = read_image(&mut b, w, h, true)?;
    let px = inverse(transforms, px, xs, &widths, h);
    let mut rgba = Vec::with_capacity(w * h * 4);
    for p in px.iter().take(w * h) {
        rgba.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8]);
    }
    Bitmap::new(w as u32, h as u32, rgba)
}
