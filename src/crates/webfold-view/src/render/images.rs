// Copyright 2026 TWN Group Pty Ltd
//! Image sources, decoding and sampling.
//!
//! Webfold's `Document` carries no image bytes, so the caller hands the renderer an
//! [`ImageSource`]: given an absolute URL (already resolved against the document base) it
//! returns the encoded bytes, or `None`. `data:` URLs are decoded in-process and never reach
//! the source. Decoding is pure Rust: PNG and JPEG via the `transcode` crate, GIF (first frame)
//! and WebP lossless (VP8L) here, and an SVG subset in [`super::svg`]. Anything else is a typed
//! [`ImageError`] and the painter draws a deterministic placeholder instead.

use super::canvas::Rgba;
use crate::layout::ImageSizer;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

/// Largest accepted decoded image (width * height).
pub const MAX_IMAGE_PIXELS: u64 = 64 * 1024 * 1024;
/// Largest accepted encoded image / `data:` URL payload in bytes.
pub const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;

/// Supplies encoded image bytes for absolute URLs.
pub trait ImageSource {
    fn fetch(&self, url: &str) -> Option<Vec<u8>>;
}

/// An [`ImageSource`] with no images.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoImages;

impl ImageSource for NoImages {
    fn fetch(&self, _url: &str) -> Option<Vec<u8>> {
        None
    }
}

/// An in-memory [`ImageSource`] keyed by absolute URL (handy for fixtures and for a caller that
/// has already pre-fetched a page's images).
#[derive(Debug, Default, Clone)]
pub struct MemoryImages(pub BTreeMap<String, Vec<u8>>);

impl MemoryImages {
    pub fn insert(&mut self, url: &str, bytes: Vec<u8>) {
        self.0.insert(url.to_string(), bytes);
    }
}

impl ImageSource for MemoryImages {
    fn fetch(&self, url: &str) -> Option<Vec<u8>> {
        self.0.get(url).cloned()
    }
}

/// Why an image could not be decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageError {
    UnsupportedFormat(&'static str),
    Corrupt(String),
    TooLarge,
}

impl std::fmt::Display for ImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImageError::UnsupportedFormat(w) => write!(f, "unsupported image format: {w}"),
            ImageError::Corrupt(w) => write!(f, "corrupt image: {w}"),
            ImageError::TooLarge => write!(f, "image exceeds the size limit"),
        }
    }
}

impl std::error::Error for ImageError {}

/// A decoded raster: straight-alpha RGBA8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bitmap {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

impl Bitmap {
    pub fn new(w: u32, h: u32, rgba: Vec<u8>) -> Result<Bitmap, ImageError> {
        if (w as u64) * (h as u64) > MAX_IMAGE_PIXELS {
            return Err(ImageError::TooLarge);
        }
        if rgba.len() != w as usize * h as usize * 4 {
            return Err(ImageError::Corrupt("pixel buffer size".into()));
        }
        Ok(Bitmap { w, h, rgba })
    }
}

/// A decoded image: pixels or a parsed vector drawing.
#[derive(Debug)]
pub enum Decoded {
    Raster(Bitmap),
    Svg(super::svg::Svg),
}

impl Decoded {
    pub fn size(&self) -> (u32, u32) {
        match self {
            Decoded::Raster(b) => (b.w, b.h),
            Decoded::Svg(s) => s.intrinsic_size(),
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Encodings
// ─────────────────────────────────────────────────────────────────────────────

fn b64_val(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    }
}

/// Lenient base64 (standard and URL-safe alphabets, ignores whitespace and padding).
pub fn base64_decode(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    for &c in s.as_bytes() {
        let Some(v) = b64_val(c) else { continue };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    out
}

fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// Decode a `data:` URL payload; `None` if `url` is not a `data:` URL.
pub fn decode_data_url(url: &str) -> Option<Vec<u8>> {
    let rest = url.strip_prefix("data:").or_else(|| {
        url.get(..5)
            .filter(|p| p.eq_ignore_ascii_case("data:"))
            .and_then(|_| url.get(5..))
    })?;
    let (meta, data) = rest.split_once(',')?;
    if data.len() > MAX_IMAGE_BYTES * 2 {
        return Some(Vec::new());
    }
    if meta.to_ascii_lowercase().contains(";base64") {
        Some(base64_decode(data))
    } else {
        Some(percent_decode(data))
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Decoding
// ─────────────────────────────────────────────────────────────────────────────

fn catch<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, ImageError> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(ImageError::Corrupt(e)),
        Err(_) => Err(ImageError::Corrupt("decoder panicked".into())),
    }
}

/// Decode encoded image bytes by sniffing the format.
pub fn decode(bytes: &[u8]) -> Result<Decoded, ImageError> {
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(ImageError::TooLarge);
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        let img = catch(|| transcode::png::decode(bytes))?;
        return Ok(Decoded::Raster(Bitmap::new(
            img.width, img.height, img.pixels,
        )?));
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        let img = catch(|| transcode::jpeg::decode(bytes))?;
        return Ok(Decoded::Raster(Bitmap::new(
            img.width, img.height, img.pixels,
        )?));
    }
    if bytes.starts_with(b"GIF8") {
        return decode_gif(bytes).map(Decoded::Raster);
    }
    if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return super::webp::decode(bytes).map(Decoded::Raster);
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).to_ascii_lowercase();
    if head.contains("<svg") {
        let text = String::from_utf8_lossy(bytes);
        return super::svg::Svg::parse(&text).map(Decoded::Svg);
    }
    Err(ImageError::UnsupportedFormat("unrecognised signature"))
}

fn decode_gif(d: &[u8]) -> Result<Bitmap, ImageError> {
    let bad = |m: &str| ImageError::Corrupt(format!("gif: {m}"));
    let u16le = |o: usize| -> Option<usize> {
        Some(u16::from_le_bytes([*d.get(o)?, *d.get(o + 1)?]) as usize)
    };
    let (sw, sh) = (
        u16le(6).ok_or_else(|| bad("header"))?,
        u16le(8).ok_or_else(|| bad("header"))?,
    );
    if sw == 0 || sh == 0 || (sw as u64) * (sh as u64) > MAX_IMAGE_PIXELS {
        return Err(ImageError::TooLarge);
    }
    let flags = *d.get(10).ok_or_else(|| bad("header"))?;
    let mut p = 13usize;
    let mut gct: Vec<[u8; 3]> = Vec::new();
    if flags & 0x80 != 0 {
        let n = 1usize << ((flags & 7) + 1);
        for i in 0..n {
            let o = p + i * 3;
            gct.push([
                *d.get(o).ok_or_else(|| bad("palette"))?,
                *d.get(o + 1).ok_or_else(|| bad("palette"))?,
                *d.get(o + 2).ok_or_else(|| bad("palette"))?,
            ]);
        }
        p += n * 3;
    }
    let mut transparent: Option<u8> = None;
    let mut canvas = vec![0u8; sw * sh * 4];
    loop {
        match *d.get(p).ok_or_else(|| bad("truncated"))? {
            0x21 => {
                let label = *d.get(p + 1).ok_or_else(|| bad("extension"))?;
                p += 2;
                if label == 0xF9 {
                    let f = *d.get(p + 1).ok_or_else(|| bad("gce"))?;
                    if f & 1 != 0 {
                        transparent = Some(*d.get(p + 4).ok_or_else(|| bad("gce"))?);
                    }
                }
                loop {
                    let n = *d.get(p).ok_or_else(|| bad("sub-block"))? as usize;
                    p += 1 + n;
                    if n == 0 {
                        break;
                    }
                }
            }
            0x2C => {
                let (l, t, w, h) = (
                    u16le(p + 1).ok_or_else(|| bad("descriptor"))?,
                    u16le(p + 3).ok_or_else(|| bad("descriptor"))?,
                    u16le(p + 5).ok_or_else(|| bad("descriptor"))?,
                    u16le(p + 7).ok_or_else(|| bad("descriptor"))?,
                );
                let pk = *d.get(p + 9).ok_or_else(|| bad("descriptor"))?;
                p += 10;
                let mut pal = gct.clone();
                if pk & 0x80 != 0 {
                    let n = 1usize << ((pk & 7) + 1);
                    pal.clear();
                    for i in 0..n {
                        let o = p + i * 3;
                        pal.push([
                            *d.get(o).ok_or_else(|| bad("palette"))?,
                            *d.get(o + 1).ok_or_else(|| bad("palette"))?,
                            *d.get(o + 2).ok_or_else(|| bad("palette"))?,
                        ]);
                    }
                    p += n * 3;
                }
                let min_code = *d.get(p).ok_or_else(|| bad("lzw"))? as u32;
                p += 1;
                let mut data = Vec::new();
                loop {
                    let n = *d.get(p).ok_or_else(|| bad("data"))? as usize;
                    p += 1;
                    if n == 0 {
                        break;
                    }
                    data.extend_from_slice(d.get(p..p + n).ok_or_else(|| bad("data"))?);
                    p += n;
                }
                let idx = lzw_decode(&data, min_code, w * h).ok_or_else(|| bad("lzw data"))?;
                let interlaced = pk & 0x40 != 0;
                let rows: Vec<usize> = if interlaced {
                    let mut r = Vec::with_capacity(h);
                    for (start, step) in [(0, 8), (4, 8), (2, 4), (1, 2)] {
                        let mut y = start;
                        while y < h {
                            r.push(y);
                            y += step;
                        }
                    }
                    r
                } else {
                    (0..h).collect()
                };
                for (src_row, dst_row) in rows.iter().enumerate() {
                    for x in 0..w {
                        let ci = *idx.get(src_row * w + x).unwrap_or(&0);
                        let (cx, cy) = (l + x, t + dst_row);
                        if cx >= sw || cy >= sh || Some(ci) == transparent {
                            continue;
                        }
                        let rgb = pal.get(ci as usize).copied().unwrap_or([0, 0, 0]);
                        let o = (cy * sw + cx) * 4;
                        canvas[o..o + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                    }
                }
                return Bitmap::new(sw as u32, sh as u32, canvas);
            }
            0x3B => return Err(bad("no image")),
            _ => return Err(bad("unknown block")),
        }
    }
}

fn lzw_decode(data: &[u8], min_code: u32, want: usize) -> Option<Vec<u8>> {
    if !(1..=11).contains(&min_code) {
        return None;
    }
    let clear = 1u32 << min_code;
    let eoi = clear + 1;
    let mut size = min_code + 1;
    let mut next = eoi + 1;
    // table[code] = (prefix, byte); expand by walking prefixes.
    let mut prefix = vec![0u16; 4096];
    let mut suffix = vec![0u8; 4096];
    for i in 0..clear {
        suffix[i as usize] = i as u8;
    }
    let mut out: Vec<u8> = Vec::with_capacity(want);
    let (mut acc, mut nbits) = (0u32, 0u32);
    let mut prev: Option<u32> = None;
    let mut stack: Vec<u8> = Vec::new();
    let mut bytes = data.iter();
    loop {
        while nbits < size {
            match bytes.next() {
                Some(b) => {
                    acc |= (*b as u32) << nbits;
                    nbits += 8;
                }
                None => return Some(pad(out, want)),
            }
        }
        let code = acc & ((1 << size) - 1);
        acc >>= size;
        nbits -= size;
        if code == clear {
            size = min_code + 1;
            next = eoi + 1;
            prev = None;
            continue;
        }
        if code == eoi {
            break;
        }
        let first_byte;
        match prev {
            None => {
                if code >= clear {
                    return None;
                }
                out.push(code as u8);
                first_byte = code as u8;
            }
            Some(p) => {
                let mut cur = if code < next { code } else { p };
                stack.clear();
                while cur >= clear {
                    stack.push(suffix[cur as usize]);
                    cur = prefix[cur as usize] as u32;
                    if stack.len() > 4096 {
                        return None;
                    }
                }
                stack.push(cur as u8);
                first_byte = cur as u8;
                if code >= next {
                    if code != next {
                        return None;
                    }
                    stack.reverse();
                    out.extend_from_slice(&stack);
                    out.push(first_byte);
                } else {
                    stack.reverse();
                    out.extend_from_slice(&stack);
                }
                if next < 4096 {
                    prefix[next as usize] = p as u16;
                    suffix[next as usize] = first_byte;
                    next += 1;
                    if next == (1 << size) && size < 12 {
                        size += 1;
                    }
                }
            }
        }
        prev = Some(code);
        let _ = first_byte;
        if out.len() >= want {
            break;
        }
    }
    Some(pad(out, want))
}

fn pad(mut v: Vec<u8>, want: usize) -> Vec<u8> {
    v.resize(want, 0);
    v
}

// ─────────────────────────────────────────────────────────────────────────────
// Store
// ─────────────────────────────────────────────────────────────────────────────

/// Per-render image cache: fetches, decodes once, and reports intrinsic sizes to layout.
pub struct ImageStore<'a> {
    source: &'a dyn ImageSource,
    cache: RefCell<BTreeMap<String, Option<Rc<Decoded>>>>,
    svg_cache: RefCell<BTreeMap<(String, u32, u32), Rc<Bitmap>>>,
    /// Number of distinct URLs requested (for diagnostics).
    errors: RefCell<Vec<(String, ImageError)>>,
}

impl<'a> ImageStore<'a> {
    pub fn new(source: &'a dyn ImageSource) -> ImageStore<'a> {
        ImageStore {
            source,
            cache: RefCell::new(BTreeMap::new()),
            svg_cache: RefCell::new(BTreeMap::new()),
            errors: RefCell::new(Vec::new()),
        }
    }

    /// The decoded image for `url`, fetching and decoding on first use.
    pub fn get(&self, url: &str) -> Option<Rc<Decoded>> {
        if let Some(hit) = self.cache.borrow().get(url) {
            return hit.clone();
        }
        let bytes = decode_data_url(url).or_else(|| self.source.fetch(url));
        let decoded = match bytes {
            Some(b) => match decode(&b) {
                Ok(d) => Some(Rc::new(d)),
                Err(e) => {
                    self.errors.borrow_mut().push((url_label(url), e));
                    None
                }
            },
            None => {
                self.errors
                    .borrow_mut()
                    .push((url_label(url), ImageError::Corrupt("not available".into())));
                None
            }
        };
        self.cache
            .borrow_mut()
            .insert(url.to_string(), decoded.clone());
        decoded
    }

    /// A raster of `url` at `w` x `h` device pixels (vector images are rasterised at that
    /// size; raster images are returned as decoded).
    pub fn raster_at(&self, url: &str, w: u32, h: u32) -> Option<Rc<Bitmap>> {
        let d = self.get(url)?;
        match &*d {
            Decoded::Raster(b) => Some(Rc::new(b.clone())),
            Decoded::Svg(s) => {
                let key = (url.to_string(), w, h);
                if let Some(hit) = self.svg_cache.borrow().get(&key) {
                    return Some(hit.clone());
                }
                let bmp = Rc::new(s.render(w.max(1), h.max(1)));
                self.svg_cache.borrow_mut().insert(key, bmp.clone());
                Some(bmp)
            }
        }
    }

    /// Images that failed to load or decode (URL labels truncated), in request order.
    pub fn errors(&self) -> Vec<(String, ImageError)> {
        self.errors.borrow().clone()
    }
}

fn url_label(url: &str) -> String {
    url.chars().take(80).collect()
}

impl ImageSizer for ImageStore<'_> {
    fn intrinsic_size(&self, url: &str) -> Option<(u32, u32)> {
        self.get(url).map(|d| d.size())
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Sampling
// ─────────────────────────────────────────────────────────────────────────────

/// Sample `bmp` over the source footprint centred at `(u, v)` (texel units) of size
/// `(su, sv)`: bilinear when magnifying, area-weighted when minifying. Returns straight RGBA.
pub fn sample(bmp: &Bitmap, u: f32, v: f32, su: f32, sv: f32) -> Rgba {
    let (w, h) = (bmp.w as i32, bmp.h as i32);
    let texel = |x: i32, y: i32| -> [f32; 4] {
        let x = x.clamp(0, w - 1) as usize;
        let y = y.clamp(0, h - 1) as usize;
        let o = (y * w as usize + x) * 4;
        let a = bmp.rgba[o + 3] as f32;
        let k = a / 255.0;
        [
            bmp.rgba[o] as f32 * k,
            bmp.rgba[o + 1] as f32 * k,
            bmp.rgba[o + 2] as f32 * k,
            a,
        ]
    };
    let mut acc = [0.0f32; 4];
    if su <= 1.0 && sv <= 1.0 {
        let (fu, fv) = (u - 0.5, v - 0.5);
        let (x0, y0) = (fu.floor(), fv.floor());
        let (tx, ty) = (fu - x0, fv - y0);
        let (x0, y0) = (x0 as i32, y0 as i32);
        for (dy, wy) in [(0, 1.0 - ty), (1, ty)] {
            for (dx, wx) in [(0, 1.0 - tx), (1, tx)] {
                let t = texel(x0 + dx, y0 + dy);
                let wgt = wx * wy;
                for i in 0..4 {
                    acc[i] += t[i] * wgt;
                }
            }
        }
    } else {
        let (hu, hv) = (su.max(1.0) * 0.5, sv.max(1.0) * 0.5);
        let (x0, x1) = (u - hu, u + hu);
        let (y0, y1) = (v - hv, v + hv);
        let mut total = 0.0f32;
        let mut y = y0.floor() as i32;
        while (y as f32) < y1 {
            let wy = (y as f32 + 1.0).min(y1) - (y as f32).max(y0);
            let mut x = x0.floor() as i32;
            while (x as f32) < x1 {
                let wx = (x as f32 + 1.0).min(x1) - (x as f32).max(x0);
                let wgt = wx * wy;
                if wgt > 0.0 {
                    let t = texel(x, y);
                    for i in 0..4 {
                        acc[i] += t[i] * wgt;
                    }
                    total += wgt;
                }
                x += 1;
            }
            y += 1;
        }
        if total > 0.0 {
            for a in &mut acc {
                *a /= total;
            }
        }
    }
    let al = acc[3];
    if al <= 0.0 {
        return Rgba::TRANSPARENT;
    }
    let un = |c: f32| ((c * 255.0 / al) + 0.5).clamp(0.0, 255.0) as u8;
    Rgba(
        un(acc[0]),
        un(acc[1]),
        un(acc[2]),
        (al + 0.5).clamp(0.0, 255.0) as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::cell::Cell;

    macro_rules! fx {
        ($n:literal) => {
            include_bytes!(concat!("../../../../../examples/fixtures/render/img/", $n))
        };
    }

    /// Hash with fully transparent pixels normalised to 0,0,0,0 (what the fixtures' expected
    /// hashes were computed from libwebp/Pillow decodes with).
    fn norm_hash(b: &Bitmap) -> String {
        let mut px = b.rgba.clone();
        for p in px.chunks_exact_mut(4) {
            if p[3] == 0 {
                p[..3].fill(0);
            }
        }
        Sha256::digest(&px)
            .iter()
            .map(|v| format!("{v:02x}"))
            .collect()
    }

    fn expect(name: &str, data: &[u8], sha_file: &str) {
        let want = sha_file.trim();
        let (size, hash) = want.split_once(' ').expect("size hash");
        let Decoded::Raster(b) = decode(data).unwrap_or_else(|e| panic!("{name}: {e}")) else {
            panic!("{name}: not a raster");
        };
        assert_eq!(format!("{}x{}", b.w, b.h), size, "{name} size");
        assert_eq!(
            norm_hash(&b),
            hash,
            "{name} pixels differ from libwebp/Pillow"
        );
    }

    #[test]
    fn webp_lossless_decodes_bit_exactly_like_libwebp() {
        expect(
            "palette.webp",
            fx!("palette.webp"),
            include_str!("../../../../../examples/fixtures/render/img/palette.webp.sha256"),
        );
        expect(
            "gradient.webp",
            fx!("gradient.webp"),
            include_str!("../../../../../examples/fixtures/render/img/gradient.webp.sha256"),
        );
        expect(
            "noise.webp",
            fx!("noise.webp"),
            include_str!("../../../../../examples/fixtures/render/img/noise.webp.sha256"),
        );
        expect(
            "gradient-q0.webp",
            fx!("gradient-q0.webp"),
            include_str!("../../../../../examples/fixtures/render/img/gradient-q0.webp.sha256"),
        );
    }

    #[test]
    fn gif_decodes_like_pillow_including_transparency_and_interlace() {
        expect(
            "palette.gif",
            fx!("palette.gif"),
            include_str!("../../../../../examples/fixtures/render/img/palette.gif.sha256"),
        );
        expect(
            "alpha.gif",
            fx!("alpha.gif"),
            include_str!("../../../../../examples/fixtures/render/img/alpha.gif.sha256"),
        );
        expect(
            "interlaced.gif",
            fx!("interlaced.gif"),
            include_str!("../../../../../examples/fixtures/render/img/interlaced.gif.sha256"),
        );
        let Decoded::Raster(b) = decode(fx!("alpha.gif")).unwrap() else {
            panic!()
        };
        assert!(
            b.rgba.chunks_exact(4).any(|p| p[3] == 0),
            "transparent index becomes alpha 0"
        );
    }

    #[test]
    fn a_corrupted_fixture_no_longer_matches_its_hash() {
        // Mutation control for the two tests above: flipping one payload bit must change the
        // decoded pixels (or fail), proving the hash comparison can go red.
        let want = include_str!("../../../../../examples/fixtures/render/img/gradient.webp.sha256");
        let mut bad = fx!("gradient.webp").to_vec();
        let mid = bad.len() / 2;
        bad[mid] ^= 0x10;
        match decode(&bad) {
            Err(_) => {}
            Ok(Decoded::Raster(b)) => {
                assert_ne!(norm_hash(&b), want.split_once(' ').unwrap().1.trim())
            }
            Ok(_) => panic!("unexpected vector"),
        }
    }

    #[test]
    fn lossy_and_animated_webp_are_typed_unsupported() {
        let lossy = include_bytes!("../../../../../examples/fixtures/render/img/lossy.webp");
        assert!(matches!(
            decode(lossy),
            Err(ImageError::UnsupportedFormat(m)) if m.contains("lossy")
        ));
    }

    #[test]
    fn truncated_and_mutated_inputs_never_panic() {
        for data in [
            &fx!("palette.webp")[..],
            &fx!("gradient.webp")[..],
            &fx!("noise.webp")[..],
            &fx!("interlaced.gif")[..],
            &fx!("alpha.gif")[..],
        ] {
            for cut in (0..data.len()).step_by(7) {
                let _ = decode(&data[..cut]);
            }
            for i in (0..data.len()).step_by(11) {
                let mut m = data.to_vec();
                m[i] = m[i].wrapping_add(0x5b);
                let _ = decode(&m);
            }
        }
    }

    #[test]
    fn png_roundtrips_and_garbage_is_unsupported() {
        let px = vec![255, 0, 0, 255, 0, 255, 0, 128];
        let png = transcode::png::encode(2, 1, &px, true).unwrap();
        let Decoded::Raster(b) = decode(&png).unwrap() else {
            panic!()
        };
        assert_eq!((b.w, b.h, b.rgba), (2, 1, px));
        assert!(matches!(
            decode(b"definitely not an image"),
            Err(ImageError::UnsupportedFormat(_))
        ));
        assert!(decode(&[]).is_err());
        // A PNG signature with a broken body is Corrupt, not a panic.
        assert!(matches!(
            decode(&[0x89, b'P', b'N', b'G', 1, 2, 3]),
            Err(ImageError::Corrupt(_))
        ));
    }

    #[test]
    fn oversized_gif_dimensions_are_refused_before_allocating() {
        // 65535 x 65535 logical screen.
        let mut g = b"GIF89a".to_vec();
        g.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0, 0]);
        g.push(0x3B);
        assert_eq!(decode(&g).unwrap_err(), ImageError::TooLarge);
    }

    #[test]
    fn base64_and_data_urls() {
        assert_eq!(base64_decode("aGVsbG8="), b"hello");
        assert_eq!(
            base64_decode("aGVs\nbG8"),
            b"hello",
            "whitespace and missing padding tolerated"
        );
        assert_eq!(
            decode_data_url("data:text/plain;base64,aGk=").unwrap(),
            b"hi"
        );
        assert_eq!(decode_data_url("data:text/plain,a%20b").unwrap(), b"a b");
        assert_eq!(decode_data_url("DATA:text/plain,x").unwrap(), b"x");
        assert!(decode_data_url("http://x/y.png").is_none());
        assert!(decode_data_url("data:nocomma").is_none());
    }

    #[test]
    fn store_fetches_each_url_once_and_reports_failures() {
        struct Counting(Cell<usize>, Vec<u8>);
        impl ImageSource for Counting {
            fn fetch(&self, url: &str) -> Option<Vec<u8>> {
                self.0.set(self.0.get() + 1);
                (url == "http://h/a.png").then(|| self.1.clone())
            }
        }
        let png = transcode::png::encode(1, 1, &[1, 2, 3, 255], true).unwrap();
        let src = Counting(Cell::new(0), png);
        let store = ImageStore::new(&src);
        assert_eq!(store.intrinsic_size("http://h/a.png"), Some((1, 1)));
        assert_eq!(store.intrinsic_size("http://h/a.png"), Some((1, 1)));
        assert_eq!(src.0.get(), 1, "second lookup is cached");
        assert_eq!(store.intrinsic_size("http://h/missing.png"), None);
        assert_eq!(store.intrinsic_size("http://h/missing.png"), None);
        assert_eq!(src.0.get(), 2, "failures are cached too");
        assert_eq!(store.errors().len(), 1);
        // data: URLs never reach the source.
        let data = format!(
            "data:image/png;base64,{}",
            super::tests::b64(&transcode::png::encode(1, 1, &[9, 9, 9, 255], true).unwrap())
        );
        assert_eq!(store.intrinsic_size(&data), Some((1, 1)));
        assert_eq!(src.0.get(), 2);
    }

    pub(super) fn b64(d: &[u8]) -> String {
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::new();
        for c in d.chunks(3) {
            let n = (c[0] as u32) << 16
                | (*c.get(1).unwrap_or(&0) as u32) << 8
                | *c.get(2).unwrap_or(&0) as u32;
            s.push(T[(n >> 18) as usize & 63] as char);
            s.push(T[(n >> 12) as usize & 63] as char);
            s.push(if c.len() > 1 {
                T[(n >> 6) as usize & 63] as char
            } else {
                '='
            });
            s.push(if c.len() > 2 {
                T[n as usize & 63] as char
            } else {
                '='
            });
        }
        s
    }

    #[test]
    fn sampling_is_bilinear_up_and_area_averaged_down() {
        let b = Bitmap::new(2, 1, vec![0, 0, 0, 255, 255, 255, 255, 255]).unwrap();
        // Centre of the left texel: pure black; midpoint between texels: mid grey.
        assert_eq!(sample(&b, 0.5, 0.5, 0.5, 0.5), Rgba(0, 0, 0, 255));
        let mid = sample(&b, 1.0, 0.5, 0.5, 0.5);
        assert!(mid.0.abs_diff(128) <= 1);
        // Minifying both texels into one pixel averages them.
        let avg = sample(&b, 1.0, 0.5, 2.0, 1.0);
        assert!(avg.0.abs_diff(128) <= 1 && avg.3 == 255);
        // Transparent texels contribute no colour (premultiplied averaging).
        let t = Bitmap::new(2, 1, vec![255, 0, 0, 0, 0, 0, 255, 255]).unwrap();
        let m = sample(&t, 1.0, 0.5, 2.0, 1.0);
        assert_eq!((m.0, m.1, m.2), (0, 0, 255));
        assert!(m.3.abs_diff(128) <= 1);
    }
}
