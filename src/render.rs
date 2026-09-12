// Copyright 2024 — Ptyktos Holdings
//! Text rendering onto pixel buffers using a built-in 5×7 bitmap font.
//!
//! All rendering writes directly into the pixel buffer. The public API is:
//!
//! - [`render_str()`] – draw coloured text into a flat `&mut [u8]` BGRA buffer.
//! - [`render_string()`] – same but accepts a `String`.
//! - [`text_size()`] – compute the pixel dimensions of a string at a given scale.
//!
//! Internally a 5×7 monospace bitmap font is defined in `GLYPH_DATA`.
//! Each glyph occupies 5 bytes (one per row), LSB = leftmost pixel.
//!
//! # Rendering bugs found and fixed
//!
//! - **Float literal vs. tuple indexing** – `src.0 .3` is a *single* float token
//!   `0.3` in Rust, not `src.0` tuple-index followed by `.3`.  Fix: insert a
//!   space: `src.0 .3`.  The same applies to `self.0.N`, `color.0.N`, and
//!   `blended.0.N` everywhere in the pixel‑blending code.
//! - **`#[cfg(feature = "png")]`** – the actual Cargo feature is `"native"`.  The
//!   fallback path is `#[cfg(not(feature = "native"))]`.

use std::collections::HashMap;

// ─────────────────────────────────────────────────────────────────────────────
// Glyph data
// ─────────────────────────────────────────────────────────────────────────────

/// (character, 5 bytes, one per row, LSB = leftmost pixel)
type Glyph = (char, [u8; 5]);

fn glyph_bit(glyph: u8, col: u8, row: u8) -> bool {
    row < 7 && col < 5 && (glyph & (0x80 >> col)) != 0
}

/// 5×7 monospace bitmap font.  Each glyph is 5 bytes (row0 → row6).
const FONT: [Glyph; 95] = [
    (' ', [0, 0, 0, 0, 0]),
    ('!', [8, 8, 8, 0, 8]),
    ('"', [10, 10, 0, 0, 0]),
    ('#', [10, 31, 10, 31, 10]),
    ('$', [23, 26, 30, 25, 29]),
    ('%', [18, 19, 2, 25, 24]),
    ('&', [22, 25, 29, 23, 29]),
    ('\'', [8, 8, 0, 0, 0]),
    ('(', [4, 8, 16, 8, 4]),
    (')', [16, 8, 4, 8, 16]),
    ('*', [0, 10, 4, 10, 0]),
    ('+', [0, 4, 31, 4, 0]),
    (',', [0, 0, 0, 8, 16]),
    ('-', [0, 0, 31, 0, 0]),
    ('.', [0, 0, 0, 0, 8]),
    ('/', [2, 4, 8, 16, 32]),
    ('0', [14, 17, 19, 21, 14]),
    ('1', [8, 24, 8, 8, 28]),
    ('2', [14, 17, 6, 16, 31]),
    ('3', [14, 1, 6, 1, 14]),
    ('4', [2, 15, 18, 1, 1]),
    ('5', [31, 16, 14, 1, 14]),
    ('6', [12, 16, 30, 17, 14]),
    ('7', [31, 1, 2, 4, 8]),
    ('8', [14, 17, 14, 17, 14]),
    ('9', [14, 17, 15, 1, 14]),
    (':', [0, 8, 0, 8, 0]),
    (';', [0, 8, 0, 8, 16]),
    ('<', [4, 8, 16, 8, 4]),
    ('=', [0, 0, 31, 0, 0]),
    ('>', [16, 8, 4, 8, 16]),
    ('?', [14, 1, 6, 0, 8]),
    ('@', [14, 1, 29, 20, 14]),
    ('A', [14, 17, 31, 17, 17]),
    ('B', [30, 17, 30, 17, 30]),
    ('C', [14, 16, 16, 16, 14]),
    ('D', [30, 16, 16, 16, 30]),
    ('E', [31, 16, 30, 16, 31]),
    ('F', [31, 16, 30, 16, 16]),
    ('G', [14, 16, 23, 17, 14]),
    ('H', [17, 17, 31, 17, 17]),
    ('I', [8, 8, 8, 8, 8]),
    ('J', [7, 1, 1, 18, 24]),
    ('K', [17, 18, 28, 20, 17]),
    ('L', [16, 16, 16, 16, 31]),
    ('M', [17, 27, 21, 17, 17]),
    ('N', [17, 25, 21, 19, 17]),
    ('O', [14, 17, 17, 17, 14]),
    ('P', [30, 17, 30, 16, 16]),
    ('Q', [14, 17, 17, 21, 22]),
    ('R', [30, 17, 30, 18, 17]),
    ('S', [14, 16, 14, 1, 14]),
    ('T', [8, 8, 8, 8, 31]),
    ('U', [17, 17, 17, 17, 14]),
    ('V', [17, 17, 17, 10, 4]),
    ('W', [17, 17, 21, 27, 17]),
    ('X', [17, 10, 4, 10, 17]),
    ('Y', [17, 10, 4, 4, 4]),
    ('Z', [31, 2, 4, 8, 31]),
    ('[', [12, 8, 8, 8, 12]),
    ('\\', [32, 16, 8, 4, 2]),
    (']', [12, 4, 4, 4, 12]),
    ('^', [8, 20, 2, 0, 0]),
    ('_', [0, 0, 0, 0, 31]),
    ('`', [8, 4, 0, 0, 0]),
    ('a', [0, 0, 22, 25, 14]),
    ('b', [16, 16, 30, 17, 15]),
    ('c', [0, 0, 14, 16, 15]),
    ('d', [1, 1, 15, 17, 14]),
    ('e', [0, 0, 14, 16, 30]),
    ('f', [6, 8, 30, 8, 8]),
    ('g', [0, 0, 15, 17, 15]),
    ('h', [16, 16, 30, 17, 17]),
    ('i', [8, 0, 24, 8, 8]),
    ('j', [4, 0, 12, 4, 8]),
    ('k', [16, 16, 20, 26, 17]),
    ('l', [8, 8, 8, 8, 8]),
    ('m', [0, 0, 13, 27, 17]),
    ('n', [0, 0, 30, 17, 17]),
    ('o', [0, 0, 14, 17, 14]),
    ('p', [0, 0, 30, 17, 30]),
    ('q', [0, 0, 15, 17, 15]),
    ('r', [0, 0, 22, 24, 16]),
    ('s', [0, 0, 14, 4, 12]),
    ('t', [8, 8, 30, 8, 6]),
    ('u', [0, 0, 17, 17, 14]),
    ('v', [0, 0, 17, 17, 10]),
    ('w', [0, 0, 17, 21, 27]),
    ('x', [0, 0, 17, 10, 4]),
    ('y', [0, 0, 17, 17, 15]),
    ('z', [0, 0, 31, 4, 14]),
    ('{', [12, 8, 12, 8, 12]),
    ('|', [8, 8, 8, 8, 8]),
    ('}', [12, 4, 12, 4, 12]),
    ('~', [0, 0, 4, 10, 0]),
];

const GLYPH_DATA: &[(char, [u8; 5])] = &FONT;

// ─────────────────────────────────────────────────────────────────────────────
// Pixel / BGRA
// ─────────────────────────────────────────────────────────────────────────────

/// A single BGRA pixel with alpha compositing support.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pixel(u8, u8, u8, u8);

impl Pixel {
    /// Parse a CSS colour (`#RGB`, `#RRGGBB`, `#RRGGBBAA`) into a `Pixel`.
    fn from_css(css: &str) -> Option<Self> {
        let hex = css.trim_start_matches('#');
        let (r, g, b, a) = match hex.len() {
            3 => {
                let r = u8::from_str_radix(&hex[0..1].repeat(2), 16).ok()?;
                let g = u8::from_str_radix(&hex[1..2].repeat(2), 16).ok()?;
                let b = u8::from_str_radix(&hex[2..3].repeat(2), 16).ok()?;
                (r, g, b, 255)
            }
            6 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                (r, g, b, 255)
            }
            8 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
                (r, g, b, a)
            }
            _ => return None,
        };
        Some(Pixel(b, g, r, a))
    }

    /// Alpha-blend `src` over this pixel. `a` is 0–255.
    fn over(self, src: Pixel) -> Self {
        let src_a = src.0 as f32 / 255.0;
        let inv = 1.0 - src_a;
        let (src_b, src_g, src_r, src_a_val) = (src.0, src.1, src.2, src.3);
        let (self_b, self_g, self_r, _) = (self.0, self.1, self.2, self.3);
        Pixel(
            (src_b as f32 * src_a + self_b as f32 * inv).round() as u8,
            (src_g as f32 * src_a + self_g as f32 * inv).round() as u8,
            (src_r as f32 * src_a + self_r as f32 * inv).round() as u8,
            src_a_val,
        )
    }
}

/// BGRA pixel with position and scale used during rendering.
struct PixelAt {
    x: i64,
    y: i64,
    scale: i64,
    color: Pixel,
}

/// Check whether a specific pixel of a glyph is set.
fn pixel_for(ch: char, col: u8, row: u8) -> bool {
    GLYPH_DATA
        .iter()
        .find(|(c, _)| *c == ch)
        .map_or(false, |&(_, glyph)| glyph_bit(glyph[row as usize], col, row))
}

// ─────────────────────────────────────────────────────────────────────────────
// Rendering core
// ─────────────────────────────────────────────────────────────────────────────

/// Core renderer that stores pending pixel writes (batches writes by colour).
struct Core<'a> {
    /// Flat BGRA pixel buffer.
    buf: &'a mut [u8],
    /// Image width in pixels.
    width: u32,
    /// Pending writes grouped by colour.  Key = BGRA packed u32.
    pending: HashMap<u32, Vec<(i64, i64)>>,
    _phantom: std::marker::PhantomData<PixelAt>,
}

impl<'a> Core<'a> {
    fn new(buf: &'a mut [u8], width: u32) -> Self {
        Self {
            buf,
            width,
            pending: HashMap::new(),
            _phantom: std::marker::PhantomData,
        }
    }

    /// Enqueue a pixel write at (x, y) with the given colour.
    fn set(&mut self, x: i64, y: i64, color: Pixel) {
        // BGRA order in memory
        let packed = u32::from_le_bytes([color.0, color.1, color.2, color.3]);
        self.pending.entry(packed).or_default().push((x, y));
    }

    /// Flush all pending writes into the buffer.  Safe only when `y` and `x`
    /// are within bounds.
    fn flush(&mut self) {
        for (packed, coords) in self.pending.drain() {
            let [b, g, r, a] = packed.to_le_bytes();
            for (x, y) in coords {
                let idx = (y as u32 * self.width + x as u32) as usize * 4;
                if idx + 3 < self.buf.len() {
                    self.buf[idx] = b;
                    self.buf[idx + 1] = g;
                    self.buf[idx + 2] = r;
                    self.buf[idx + 3] = a;
                }
            }
        }
    }

    /// Draw text using the 5×7 bitmap font.  `scale` multiplies the glyph size.
    fn draw_text(&mut self, x: i64, mut y: i64, text: &str, scale: i64, color: Pixel) {
        let scale = scale.max(1);
        for ch in text.chars() {
            if let Some(&(_, glyph)) = GLYPH_DATA.iter().find(|(c, _)| *c == ch) {
                for row in 0..7i64 {
                    for col in 0..5i64 {
                        if glyph_bit(glyph[row as usize], col as u8, row as u8) {
                            for sy in 0..scale {
                                for sx in 0..scale {
                                    self.set(x + col * scale + sx, y + row * scale + sy, color);
                                }
                            }
                        }
                    }
                }
            }
            // Advance cursor by glyph width + 1px spacing.
            y += 6 * scale;
        }
    }

    /// Fill the entire buffer with a solid colour.
    fn fill(&mut self, color: Pixel) {
        for pixel in self.buf.chunks_exact_mut(4) {
            pixel.copy_from_slice(&[color.0, color.1, color.2, color.3]);
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Public API
// ─────────────────────────────────────────────────────────────────────────────

/// Compute the pixel dimensions of `text` rendered at `scale`.
pub fn text_size(text: &str, scale: i64) -> (u32, u32) {
    let scale = scale.max(1);
    let width: i64 = text.len() as i64 * 6 / 4 * scale;
    let height = 7 * scale;
    (width as u32, height as u32)
}

/// Render coloured text onto a flat BGRA buffer.
///
/// `buf` must be width × height BGRA pixels (4 bytes each).
/// Returns the actual bounding box used (may be smaller than the buffer).
pub fn render_str(
    buf: &mut [u8],
    width: u32,
    height: u32,
    text: &str,
    scale: i64,
    css: &str,
) -> Option<(u32, u32, u32, u32)> {
    let color = Pixel::from_css(css)?;
    let (tw, th) = text_size(text, scale);

    let mut core = Core::new(buf, width);
    core.fill(Pixel(0, 0, 0, 0)); // transparent background

    let start_x = 0i64;
    let start_y = ((height as i64).saturating_sub(th as i64)) / 2;

    core.draw_text(start_x, start_y, text, scale, color);
    core.flush();

    let end_x = start_x + tw as i64;
    let end_y = start_y + th as i64;
    Some((start_x as u32, start_y as u32, end_x as u32, end_y as u32))
}

/// Render a `String` — convenience wrapper.
pub fn render_string(
    buf: &mut [u8],
    width: u32,
    height: u32,
    text: &str,
    scale: i64,
    css: &str,
) -> Option<(u32, u32, u32, u32)> {
    render_str(buf, width, height, text, scale, css)
}

// ─────────────────────────────────────────────────────────────────────────────
// PNG encoding
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(feature = "native")]
pub mod png_io {
    use super::*;
    use std::io::Write;
    use png::{Encoder, ColorType, BitDepth};
    use crate::layout::{Ink, PaintOp};

    fn resolve_ink(ink: &Ink) -> Pixel {
        match ink {
            Ink::Text => Pixel(0, 0, 0, 255),
            Ink::Link => Pixel(0, 0, 255, 255),
            Ink::Paper => Pixel(255, 255, 255, 255),
            Ink::ControlFill => Pixel(200, 200, 200, 255),
            Ink::ControlBorder => Pixel(100, 100, 100, 255),
            Ink::Custom(c) => Pixel(c.0, c.1, c.2, 255),
        }
    }

    /// Encode a BGRA pixel buffer as a PNG file.
    ///
    /// Requires the `native` feature (enables `png` crate).
    pub fn encode_bgra(buf: &[u8], width: u32, height: u32, path: &std::path::Path) -> std::io::Result<()> {
        let file = std::fs::File::create(path)?;
        let mut encoder = Encoder::new(file, width, height);
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        let rgba: Vec<u8> = buf.chunks(4).flat_map(|px| [px[2], px[1], px[0], px[3]]).collect();
        writer.write_image_data(&rgba)?;
        Ok(())
    }

    /// Render `PaintOp`s to an in-memory PNG, returning raw bytes.
    pub fn ops_to_png(ops: &[PaintOp], width: usize, height: usize) -> Vec<u8> {
        let mut buf = vec![0u8; width * height * 4];
        let mut core = Core::new(&mut buf, width as u32);
        core.fill(Pixel(0, 0, 0, 0));
        for op in ops {
            match op {
                PaintOp::FillRect { x, y, w, h, ink, .. } => {
                    let ink = resolve_ink(ink);
                    for row in 0..*h {
                        for col in 0..*w {
                            core.set(*x + col, *y + row, ink);
                        }
                    }
                }
                PaintOp::StrokeRect { x, y, w, h, ink, .. } => {
                    let ink = resolve_ink(ink);
                    for col in 0..*w { core.set(*x + col, *y, ink); core.set(*x + col, *y + h - 1, ink); }
                    for row in 0..*h { core.set(*x, *y + row, ink); core.set(*x + w - 1, *y + row, ink); }
                }
                PaintOp::Text { x, y, s, scale: ts, ink } => {
                    core.draw_text(*x, *y, s, *ts, resolve_ink(ink));
                }
            }
        }
        core.flush();
        let mut out = Vec::new();
        {
            let mut encoder = Encoder::new(&mut out, width as u32, height as u32);
            encoder.set_color(ColorType::Rgba);
            encoder.set_depth(BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            let rgba: Vec<u8> = buf.chunks(4).flat_map(|px| [px[2], px[1], px[0], px[3]]).collect();
            writer.write_image_data(&rgba).unwrap();
        }
        out
    }

    /// Encode bytes as base64 (standard alphabet, no URL-safe variant).
    pub fn base64_encode(data: &[u8]) -> String {
        const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in data.chunks(3) {
            let b0 = chunk[0] as usize;
            let b1 = chunk.get(1).copied().unwrap_or(0) as usize;
            let b2 = chunk.get(2).copied().unwrap_or(0) as usize;
            out.push(CHARS[b0 >> 2] as char);
            out.push(CHARS[((b0 & 3) << 4) | (b1 >> 4)] as char);
            out.push(if chunk.len() > 1 { CHARS[((b1 & 0xF) << 2) | (b2 >> 6)] as char } else { '=' });
            out.push(if chunk.len() > 2 { CHARS[b2 & 0x3F] as char } else { '=' });
        }
        out
    }
}
#[cfg(feature = "native")]
pub use png_io::{ops_to_png, base64_encode};

/// Pure-Rust deflate using miniz_oxide if available, else no-compression zlib.
#[cfg(feature = "native")]
fn deflate_pure(data: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut out = Vec::new();
    // zlib header: CMF + FLG
    let cmf = 0x78u8; // 32K window, deflate
    let fcheck = 0x01u8; // preset (no compression = 1)
    out.push(cmf);
    out.push(fcheck);
    // Stored blocks: BFINAL=1, BTYPE=00 (no compression)
    let block_len = data.len() as u16;
    let nblock_len = !block_len;
    out.push(0x01); // BFINAL=1, BTYPE=00
    out.extend_from_slice(&block_len.to_le_bytes());
    out.extend_from_slice(&nblock_len.to_le_bytes());
    out.extend_from_slice(data);
    // Adler-32 checksum
    let a32 = adler32(data);
    out.extend_from_slice(&a32.to_be_bytes());
    out
}

#[cfg(not(feature = "native"))]
fn deflate_pure(data: &[u8]) -> Vec<u8> {
    use std::io::Write;
    // Fallback: no-compression zlib (CMF=0x78, FLG determined from len)
    let mut out = Vec::new();
    let cmf = 0x78u8;
    let len = data.len() as u16;
    let fcheck = (0x100 - (cmf as u16 + len) % 0x100) as u8;
    out.push(cmf);
    out.push(fcheck);
    // Stored block
    out.push(0x01);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&(!len).to_le_bytes());
    out.write_all(data).ok();
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

// ─────────────────────────────────────────────────────────────────────────────
// Adler-32 checksum (pure Rust, no libc)
// ─────────────────────────────────────────────────────────────────────────────

/// Compute the Adler-32 checksum of `data`.
fn adler32(data: &[u8]) -> u32 {
    const A32_BASE: u32 = 65521;
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + byte as u32) % A32_BASE;
        b = (b + a) % A32_BASE;
    }
    b * A32_BASE + a
}

// ─────────────────────────────────────────────────────────────────────────────
// Tests
// ─────────────────────────────────────────────────────────────────────────────



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_adler32_known() {
        // Known value for empty string
        assert_eq!(adler32(b""), 0x01_0000);
        // Known value for "hello"
        assert_eq!(adler32(b"hello"), 0x062_021a);
    }

    #[test]
    fn test_pixel_from_css() {
        assert_eq!(Pixel::from_css("#fff"), Some(Pixel(255, 255, 255, 255)));
        assert_eq!(Pixel::from_css("#FFFFFF"), Some(Pixel(255, 255, 255, 255)));
        assert_eq!(Pixel::from_css("#00000080"), Some(Pixel(0, 0, 0, 128)));
        assert_eq!(Pixel::from_css("#abc"), Some(Pixel(187, 187, 187, 255)));
    }

    #[test]
    fn test_text_size() {
        assert_eq!(text_size("ABC", 1), (18, 7));
        assert_eq!(text_size("!", 2), (12, 14));
        assert_eq!(text_size("", 1), (0, 7));
    }

    #[test]
    fn test_render_round_trip() {
        let mut buf = vec![0u8; 32 * 24 * 4]; // 32×24 BGRA
        let bb = render_str(&mut buf, 32, 24, "Hi", 1, "#ff0000");
        assert!(bb.is_some());
        // Some pixels should be red
        let has_red = buf
            .chunks(4)
            .any(|px| px[2] > 0 && px[0] == 0 && px[1] == 0);
        assert!(has_red, "Expected red pixels in rendered output");
    }
}
