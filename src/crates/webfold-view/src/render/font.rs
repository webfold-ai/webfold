// Copyright 2026 TWN Group Pty Ltd
//! A small, safe TrueType reader and a deterministic glyph rasteriser.
//!
//! This module never touches the host: it parses a `&'static [u8]` it is handed (the
//! bundled fonts, see [`super::fontbook`]) and rasterises outlines with plain IEEE-754
//! `+ - * /`, `floor`, `ceil`, `min`, `max` and `sqrt`, all of which are exactly specified, so
//! the same bytes in give the same mask out on any host. No `sin`/`cos`/`pow`/`exp` (libm
//! results may differ in the last ulp between libc versions) is used anywhere on the paint path.
//!
//! Supported: `head`, `hhea`, `maxp`, `hmtx`, `cmap` (formats 4 and 12), `loca`, `glyf` (simple
//! and composite glyphs, offset arguments only), pair kerning from the legacy `kern` table
//! (format 0, horizontal) and from GPOS `kern`-feature PairPos lookups (formats 1 and 2, plain
//! and extension-wrapped). `GSUB` ligatures and `GPOS` mark attachment are read by the shaper
//! ([`super::shape`]), from the tables this reader locates. Not supported, by design: hinting,
//! bidi, vertical metrics, colour glyphs, variable fonts, CFF outlines. A parse failure is a typed
//! [`FontError`], never a panic; malformed optional kerning data is ignored (no kerning).

use super::shape::ShapePlan;
use std::sync::OnceLock;

/// Why a font could not be parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FontError {
    /// The data is too short or a table points outside it.
    Truncated(&'static str),
    /// A required table is missing.
    MissingTable(&'static str),
    /// The font uses a layout this reader does not implement (e.g. CFF outlines).
    Unsupported(&'static str),
}

impl std::fmt::Display for FontError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FontError::Truncated(w) => write!(f, "font data truncated in {w}"),
            FontError::MissingTable(t) => write!(f, "font is missing required table {t}"),
            FontError::Unsupported(w) => write!(f, "unsupported font feature: {w}"),
        }
    }
}

impl std::error::Error for FontError {}

/// One outline point in font units (y up).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutlinePoint {
    pub x: f32,
    pub y: f32,
    pub on_curve: bool,
}

/// A glyph outline: closed contours of points.
pub type Outline = Vec<Vec<OutlinePoint>>;

/// A parsed TrueType font.
#[derive(Debug, Clone)]
pub struct Font {
    data: &'static [u8],
    units_per_em: u16,
    ascent: i16,
    descent: i16,
    line_gap: i16,
    num_glyphs: u16,
    num_hmetrics: u16,
    loca_long: bool,
    hmtx: usize,
    loca: usize,
    glyf: usize,
    glyf_len: usize,
    cmap_sub: usize,
    cmap_format: u16,
    /// The legacy `kern` table, when present.
    kern: Option<&'static [u8]>,
    /// The GPOS table, when present.
    gpos: Option<&'static [u8]>,
    /// The GSUB table, when present.
    gsub: Option<&'static [u8]>,
    /// The GDEF table, when present.
    gdef: Option<&'static [u8]>,
    /// Lookup-table offsets (relative to the GPOS table) of the `kern` feature's lookups.
    gpos_kern_lookups: Vec<usize>,
    /// The shaper's lookups, read on first use: index 0 at non-zero letter-spacing, 1 at zero.
    shape_plans: [OnceLock<ShapePlan>; 2],
}

pub(super) fn be16(d: &[u8], o: usize) -> Option<u16> {
    let b = d.get(o..o.checked_add(2)?)?;
    Some(u16::from_be_bytes([b[0], b[1]]))
}

pub(super) fn be16s(d: &[u8], o: usize) -> Option<i16> {
    be16(d, o).map(|v| v as i16)
}

pub(super) fn be32(d: &[u8], o: usize) -> Option<u32> {
    let b = d.get(o..o.checked_add(4)?)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

impl Font {
    /// Parse `data`. Only the table directory and the small fixed tables are read here; glyph
    /// outlines are read on demand.
    pub fn parse(data: &'static [u8]) -> Result<Font, FontError> {
        let sfnt = be32(data, 0).ok_or(FontError::Truncated("header"))?;
        if sfnt == 0x4F54_544F {
            return Err(FontError::Unsupported("CFF/OpenType outlines"));
        }
        if sfnt != 0x0001_0000 && sfnt != 0x7472_7565 {
            return Err(FontError::Unsupported("sfnt version"));
        }
        let num_tables = be16(data, 4).ok_or(FontError::Truncated("table directory"))? as usize;
        let find = |tag: &[u8; 4], name: &'static str| -> Result<(usize, usize), FontError> {
            for i in 0..num_tables {
                let rec = 12 + i * 16;
                let t = data
                    .get(rec..rec + 4)
                    .ok_or(FontError::Truncated("table directory"))?;
                if t == tag {
                    let off = be32(data, rec + 8).ok_or(FontError::Truncated(name))? as usize;
                    let len = be32(data, rec + 12).ok_or(FontError::Truncated(name))? as usize;
                    if off.checked_add(len).is_none_or(|e| e > data.len()) {
                        return Err(FontError::Truncated(name));
                    }
                    return Ok((off, len));
                }
            }
            Err(FontError::MissingTable(name))
        };
        let (head, _) = find(b"head", "head")?;
        let (hhea, _) = find(b"hhea", "hhea")?;
        let (maxp, _) = find(b"maxp", "maxp")?;
        let (hmtx, _) = find(b"hmtx", "hmtx")?;
        let (cmap, cmap_len) = find(b"cmap", "cmap")?;
        let (loca, _) = find(b"loca", "loca")?;
        let (glyf, glyf_len) = find(b"glyf", "glyf")?;
        let units_per_em = be16(data, head + 18).ok_or(FontError::Truncated("head"))?;
        if units_per_em == 0 {
            return Err(FontError::Unsupported("unitsPerEm 0"));
        }
        let loca_long = be16s(data, head + 50).ok_or(FontError::Truncated("head"))? != 0;
        let ascent = be16s(data, hhea + 4).ok_or(FontError::Truncated("hhea"))?;
        let descent = be16s(data, hhea + 6).ok_or(FontError::Truncated("hhea"))?;
        let line_gap = be16s(data, hhea + 8).ok_or(FontError::Truncated("hhea"))?;
        let num_hmetrics = be16(data, hhea + 34).ok_or(FontError::Truncated("hhea"))?;
        let num_glyphs = be16(data, maxp + 4).ok_or(FontError::Truncated("maxp"))?;

        // Pick the best Unicode cmap subtable: (3,10) format 12, else (3,1)/(0,*) format 4.
        let n_sub = be16(data, cmap + 2).ok_or(FontError::Truncated("cmap"))? as usize;
        let mut best: Option<(u8, usize, u16)> = None;
        for i in 0..n_sub {
            let rec = cmap + 4 + i * 8;
            let pid = be16(data, rec).ok_or(FontError::Truncated("cmap"))?;
            let eid = be16(data, rec + 2).ok_or(FontError::Truncated("cmap"))?;
            let off = be32(data, rec + 4).ok_or(FontError::Truncated("cmap"))? as usize;
            if off >= cmap_len {
                continue;
            }
            let sub = cmap + off;
            let fmt = be16(data, sub).ok_or(FontError::Truncated("cmap"))?;
            let rank = match (pid, eid, fmt) {
                (3, 10, 12) => 3,
                (3, 1, 4) => 2,
                (0, _, 12) => 3,
                (0, _, 4) => 1,
                _ => continue,
            };
            if best.is_none_or(|(r, _, _)| rank > r) {
                best = Some((rank, sub, fmt));
            }
        }
        let (_, cmap_sub, cmap_format) = best.ok_or(FontError::Unsupported("no Unicode cmap"))?;
        // Kerning tables are optional; a missing or corrupt one simply means no kerning.
        let kern = find(b"kern", "kern")
            .ok()
            .and_then(|(o, l)| data.get(o..o + l));
        let gpos = find(b"GPOS", "GPOS")
            .ok()
            .and_then(|(o, l)| data.get(o..o + l));
        let gsub = find(b"GSUB", "GSUB")
            .ok()
            .and_then(|(o, l)| data.get(o..o + l));
        let gdef = find(b"GDEF", "GDEF")
            .ok()
            .and_then(|(o, l)| data.get(o..o + l));
        let gpos_kern_lookups = gpos.map_or_else(Vec::new, gpos_kern_lookup_tables);
        Ok(Font {
            kern,
            gpos,
            gsub,
            gdef,
            gpos_kern_lookups,
            shape_plans: [OnceLock::new(), OnceLock::new()],
            data,
            units_per_em,
            ascent,
            descent,
            line_gap,
            num_glyphs,
            num_hmetrics,
            loca_long,
            hmtx,
            loca,
            glyf,
            glyf_len,
            cmap_sub,
            cmap_format,
        })
    }

    /// The whole TrueType file this font was parsed from (embedded verbatim by the PDF writer).
    pub fn data(&self) -> &'static [u8] {
        self.data
    }

    pub fn units_per_em(&self) -> u16 {
        self.units_per_em
    }

    /// The GSUB table, for the shaper (`super::shape`).
    pub(super) fn gsub_table(&self) -> Option<&'static [u8]> {
        self.gsub
    }

    /// The GPOS table, for the shaper (`super::shape`).
    pub(super) fn gpos_table(&self) -> Option<&'static [u8]> {
        self.gpos
    }

    /// The shaper's lookups at the letter-spacing state `spacing_zero`, read from GSUB and GPOS
    /// the first time a run of this face is shaped in that state.
    pub(super) fn shape_plan(&self, spacing_zero: bool) -> &ShapePlan {
        self.shape_plans[usize::from(spacing_zero)]
            .get_or_init(|| ShapePlan::read(self.gsub, self.gpos, spacing_zero))
    }

    /// The GDEF table, for the shaper (`super::shape`).
    pub(super) fn gdef_table(&self) -> Option<&'static [u8]> {
        self.gdef
    }

    /// `(ascent, descent, line_gap)` in font units; `descent` is negative.
    pub fn vertical_metrics(&self) -> (i16, i16, i16) {
        (self.ascent, self.descent, self.line_gap)
    }

    pub fn num_glyphs(&self) -> u16 {
        self.num_glyphs
    }

    /// Glyph index for `ch`; `0` (`.notdef`) when the font has no glyph for it.
    pub fn glyph_index(&self, ch: char) -> u16 {
        let cp = ch as u32;
        let d = self.data;
        let s = self.cmap_sub;
        let found = match self.cmap_format {
            4 => (|| {
                if cp > 0xFFFF {
                    return None;
                }
                let seg_x2 = be16(d, s + 6)? as usize;
                let seg = seg_x2 / 2;
                let end = s + 14;
                let start = end + seg_x2 + 2;
                let delta = start + seg_x2;
                let range = delta + seg_x2;
                let (mut lo, mut hi) = (0usize, seg);
                while lo < hi {
                    let mid = (lo + hi) / 2;
                    if (be16(d, end + mid * 2)? as u32) < cp {
                        lo = mid + 1;
                    } else {
                        hi = mid;
                    }
                }
                if lo >= seg {
                    return None;
                }
                let st = be16(d, start + lo * 2)? as u32;
                if cp < st {
                    return None;
                }
                let dl = be16(d, delta + lo * 2)?;
                let ro = be16(d, range + lo * 2)? as usize;
                if ro == 0 {
                    Some((cp as u16).wrapping_add(dl))
                } else {
                    let g = be16(d, range + lo * 2 + ro + (cp - st) as usize * 2)?;
                    if g == 0 {
                        Some(0)
                    } else {
                        Some(g.wrapping_add(dl))
                    }
                }
            })(),
            12 => (|| {
                let n = be32(d, s + 12)? as usize;
                let (mut lo, mut hi) = (0usize, n);
                while lo < hi {
                    let mid = (lo + hi) / 2;
                    let g = s + 16 + mid * 12;
                    let end = be32(d, g + 4)?;
                    if end < cp {
                        lo = mid + 1;
                    } else {
                        hi = mid;
                    }
                }
                if lo >= n {
                    return None;
                }
                let g = s + 16 + lo * 12;
                let st = be32(d, g)?;
                if cp < st {
                    return None;
                }
                let gid = be32(d, g + 8)?.checked_add(cp - st)?;
                u16::try_from(gid).ok()
            })(),
            _ => None,
        };
        match found {
            Some(g) if g < self.num_glyphs => g,
            _ => 0,
        }
    }

    /// Horizontal advance of `gid` in font units.
    pub fn advance_units(&self, gid: u16) -> u16 {
        if self.num_hmetrics == 0 {
            return 0;
        }
        let i = gid.min(self.num_hmetrics - 1) as usize;
        be16(self.data, self.hmtx + i * 4).unwrap_or(0)
    }

    /// Kerning adjustment in font units for the adjacent pair `left`, `right` (glyph ids, in
    /// text order): negative tightens the pair. `0` when the font has no pair for them.
    ///
    /// When the font has GPOS `kern` lookups they are the only source (as in HarfBuzz and
    /// browsers); otherwise the legacy `kern` table is used.
    pub fn pair_adjust_units(&self, left: u16, right: u16) -> i16 {
        if !self.gpos_kern_lookups.is_empty() {
            if let Some(g) = self.gpos {
                return gpos_pair_value(g, &self.gpos_kern_lookups, left, right).unwrap_or(0);
            }
        }
        match self.kern {
            Some(t) => legacy_kern_value(t, left, right).unwrap_or(0),
            None => 0,
        }
    }

    fn glyph_slice(&self, gid: u16) -> Option<&'static [u8]> {
        if gid >= self.num_glyphs {
            return None;
        }
        let g = gid as usize;
        let (a, b) = if self.loca_long {
            (
                be32(self.data, self.loca + g * 4)? as usize,
                be32(self.data, self.loca + g * 4 + 4)? as usize,
            )
        } else {
            (
                be16(self.data, self.loca + g * 2)? as usize * 2,
                be16(self.data, self.loca + g * 2 + 2)? as usize * 2,
            )
        };
        if b <= a || b > self.glyf_len {
            return None; // empty glyph (e.g. space) or corrupt range
        }
        self.data.get(self.glyf + a..self.glyf + b)
    }

    /// The outline of `gid` in font units, or `None` for an empty glyph / corrupt data.
    pub fn outline(&self, gid: u16) -> Option<Outline> {
        let mut out = Vec::new();
        self.append_outline(gid, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], 0, &mut out)?;
        Some(out)
    }

    fn append_outline(&self, gid: u16, m: [f32; 6], depth: u8, out: &mut Outline) -> Option<()> {
        if depth > 4 {
            return None;
        }
        let g = self.glyph_slice(gid)?;
        let nc = be16s(g, 0)?;
        if nc >= 0 {
            let nc = nc as usize;
            let mut p = 10usize;
            let mut ends = Vec::with_capacity(nc);
            for _ in 0..nc {
                ends.push(be16(g, p)? as usize);
                p += 2;
            }
            let npts = ends.last().map_or(0, |e| e + 1);
            let ilen = be16(g, p)? as usize;
            p = p.checked_add(2 + ilen)?;
            let mut flags = Vec::with_capacity(npts);
            while flags.len() < npts {
                let f = *g.get(p)?;
                p += 1;
                flags.push(f);
                if f & 8 != 0 {
                    let rep = *g.get(p)? as usize;
                    p += 1;
                    for _ in 0..rep {
                        if flags.len() >= npts {
                            break;
                        }
                        flags.push(f);
                    }
                }
            }
            let mut xs = Vec::with_capacity(npts);
            let mut v = 0i32;
            for &f in &flags {
                if f & 2 != 0 {
                    let b = *g.get(p)? as i32;
                    p += 1;
                    v += if f & 16 != 0 { b } else { -b };
                } else if f & 16 == 0 {
                    v += be16s(g, p)? as i32;
                    p += 2;
                }
                xs.push(v);
            }
            let mut ys = Vec::with_capacity(npts);
            v = 0;
            for &f in &flags {
                if f & 4 != 0 {
                    let b = *g.get(p)? as i32;
                    p += 1;
                    v += if f & 32 != 0 { b } else { -b };
                } else if f & 32 == 0 {
                    v += be16s(g, p)? as i32;
                    p += 2;
                }
                ys.push(v);
            }
            let mut start = 0usize;
            for e in ends {
                if e < start || e >= npts {
                    return None;
                }
                let mut c = Vec::with_capacity(e + 1 - start);
                for i in start..=e {
                    let (x, y) = (xs[i] as f32, ys[i] as f32);
                    c.push(OutlinePoint {
                        x: m[0] * x + m[2] * y + m[4],
                        y: m[1] * x + m[3] * y + m[5],
                        on_curve: flags[i] & 1 != 0,
                    });
                }
                out.push(c);
                start = e + 1;
            }
            Some(())
        } else {
            let mut p = 10usize;
            loop {
                let fl = be16(g, p)?;
                let sub = be16(g, p + 2)?;
                p += 4;
                let (dx, dy) = if fl & 1 != 0 {
                    let a = be16s(g, p)? as f32;
                    let b = be16s(g, p + 2)? as f32;
                    p += 4;
                    (a, b)
                } else {
                    let a = *g.get(p)? as i8 as f32;
                    let b = *g.get(p + 1)? as i8 as f32;
                    p += 2;
                    (a, b)
                };
                let (dx, dy) = if fl & 2 != 0 { (dx, dy) } else { (0.0, 0.0) };
                let f2 = |o: usize| be16s(g, o).map(|v| v as f32 / 16384.0);
                let (a, b, c, d) = if fl & 8 != 0 {
                    let s = f2(p)?;
                    p += 2;
                    (s, 0.0, 0.0, s)
                } else if fl & 0x40 != 0 {
                    let sx = f2(p)?;
                    let sy = f2(p + 2)?;
                    p += 4;
                    (sx, 0.0, 0.0, sy)
                } else if fl & 0x80 != 0 {
                    let a = f2(p)?;
                    let b = f2(p + 2)?;
                    let c = f2(p + 4)?;
                    let d = f2(p + 6)?;
                    p += 8;
                    (a, b, c, d)
                } else {
                    (1.0, 0.0, 0.0, 1.0)
                };
                // child' = child * [a b; c d] + (dx, dy), then the parent matrix `m`.
                let cm = [
                    m[0] * a + m[2] * b,
                    m[1] * a + m[3] * b,
                    m[0] * c + m[2] * d,
                    m[1] * c + m[3] * d,
                    m[0] * dx + m[2] * dy + m[4],
                    m[1] * dx + m[3] * dy + m[5],
                ];
                // An empty component (a space) is legal; a corrupt one aborts the glyph.
                if self.glyph_slice(sub).is_some() {
                    self.append_outline(sub, cm, depth + 1, out)?;
                }
                if fl & 0x20 == 0 {
                    break;
                }
            }
            Some(())
        }
    }

    /// Rasterise `gid` at `px_per_em` device pixels per em, with the origin shifted right by
    /// `subpixel_x` (`0.0..1.0`) of a pixel. Returns `None` for glyphs with no outline.
    pub fn raster_glyph(&self, gid: u16, px_per_em: f32, subpixel_x: f32) -> Option<GlyphMask> {
        let outline = self.outline(gid)?;
        let s = px_per_em / self.units_per_em as f32;
        if !(s > 0.0) || !s.is_finite() {
            return None;
        }
        // Bounding box in device space (y flipped so +y is down).
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for c in &outline {
            for p in c {
                let (x, y) = (p.x * s + subpixel_x, -p.y * s);
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
        if x0 > x1 {
            return None;
        }
        let left = x0.floor() as i32 - 1;
        let top = y0.floor() as i32 - 1;
        let w = (x1.ceil() as i32 + 1 - left).max(1) as usize;
        let h = (y1.ceil() as i32 + 1 - top).max(1) as usize;
        if w > 4096 || h > 4096 {
            return None;
        }
        let mut acc = Accum::new(w, h);
        let ox = -(left as f32);
        let oy = -(top as f32);
        for c in &outline {
            let dev: Vec<OutlinePoint> = c
                .iter()
                .map(|p| OutlinePoint {
                    x: p.x * s + subpixel_x + ox,
                    y: -p.y * s + oy,
                    on_curve: p.on_curve,
                })
                .collect();
            flatten_contour(&dev, |a, b| acc.line(a, b));
        }
        Some(GlyphMask {
            left,
            top,
            w: w as u32,
            h: h as u32,
            alpha: acc.finish(),
        })
    }
}

/// Legacy `kern` table (Microsoft layout): `version u16 = 0, nTables u16`, then subtables with
/// `version, length, coverage` headers. Only horizontal, non-cross-stream format 0 subtables are
/// read; the first subtable holding the pair decides it.
fn legacy_kern_value(t: &[u8], left: u16, right: u16) -> Option<i16> {
    if be16(t, 0)? != 0 {
        return None;
    }
    let n = be16(t, 2)? as usize;
    let mut p = 4usize;
    for _ in 0..n {
        let len = be16(t, p + 2)? as usize;
        if len < 6 {
            return None;
        }
        let coverage = be16(t, p + 4)?;
        let sub = t.get(p..p.checked_add(len)?)?;
        if coverage >> 8 == 0 && coverage & 1 != 0 && coverage & 4 == 0 {
            if let Some(v) = kern_format0_pair(sub, left, right) {
                return Some(v);
            }
        }
        p += len;
    }
    None
}

/// Format 0 subtable body: `nPairs, searchRange, entrySelector, rangeShift`, then sorted
/// `(left, right, value)` triples at byte 14. Binary search on `(left << 16) | right`.
fn kern_format0_pair(sub: &[u8], left: u16, right: u16) -> Option<i16> {
    let n = be16(sub, 6)? as usize;
    let key = (left as u32) << 16 | right as u32;
    let (mut lo, mut hi) = (0usize, n);
    while lo < hi {
        let mid = (lo + hi) / 2;
        let o = 14 + mid * 6;
        let k = (be16(sub, o)? as u32) << 16 | be16(sub, o + 2)? as u32;
        match k.cmp(&key) {
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
            std::cmp::Ordering::Equal => return be16s(sub, o + 4),
        }
    }
    None
}

/// Lookup-table offsets (relative to the GPOS table) of every lookup the `kern` feature names.
/// A malformed header yields no lookups (no GPOS kerning), never a panic.
fn gpos_kern_lookup_tables(g: &[u8]) -> Vec<usize> {
    gpos_kern_lookups_checked(g).unwrap_or_default()
}

fn gpos_kern_lookups_checked(g: &[u8]) -> Option<Vec<usize>> {
    let fl = be16(g, 6)? as usize;
    let ll = be16(g, 8)? as usize;
    let mut indices: Vec<usize> = Vec::new();
    for i in 0..be16(g, fl)? as usize {
        let rec = fl + 2 + i * 6;
        if g.get(rec..rec + 4)? == b"kern" {
            let ft = fl + be16(g, rec + 4)? as usize;
            for j in 0..be16(g, ft + 2)? as usize {
                let idx = be16(g, ft + 4 + j * 2)? as usize;
                if !indices.contains(&idx) {
                    indices.push(idx);
                }
            }
        }
    }
    let mut out = Vec::with_capacity(indices.len());
    for idx in indices {
        out.push(ll + be16(g, ll + 2 + idx * 2)? as usize);
    }
    Some(out)
}

/// The first PairPos adjustment for `(left, right)` across the given GPOS lookups, in order.
fn gpos_pair_value(g: &[u8], lookups: &[usize], left: u16, right: u16) -> Option<i16> {
    for &lk in lookups {
        let ltype = be16(g, lk)?;
        let count = be16(g, lk + 4)? as usize;
        for s in 0..count {
            let mut so = lk + be16(g, lk + 6 + s * 2)? as usize;
            let mut ty = ltype;
            if ltype == 9 {
                // Extension subtable: the real type and a 32-bit offset from the extension.
                ty = be16(g, so + 2)?;
                so += be32(g, so + 4)? as usize;
            }
            if ty != 2 {
                continue;
            }
            if let Some(v) = pair_pos_value(g, so, left, right) {
                return Some(v);
            }
        }
    }
    None
}

/// Bytes used by a value record for `format` (one `u16` per set bit).
fn value_record_size(format: u16) -> usize {
    2 * format.count_ones() as usize
}

/// The XAdvance of a value record at `o` (only the advance is used for kerning).
fn value_x_advance(g: &[u8], o: usize, format: u16) -> Option<i16> {
    if format & 4 == 0 {
        return Some(0);
    }
    // XPlacement and YPlacement, when present, come before XAdvance.
    be16s(g, o + 2 * (format & 3).count_ones() as usize)
}

/// Index of `gid` in a Coverage table, `None` when it is not covered.
pub(super) fn coverage_index(g: &[u8], cov: usize, gid: u16) -> Option<usize> {
    let n = be16(g, cov + 2)? as usize;
    match be16(g, cov)? {
        1 => {
            let (mut lo, mut hi) = (0usize, n);
            while lo < hi {
                let mid = (lo + hi) / 2;
                let v = be16(g, cov + 4 + mid * 2)?;
                match v.cmp(&gid) {
                    std::cmp::Ordering::Less => lo = mid + 1,
                    std::cmp::Ordering::Greater => hi = mid,
                    std::cmp::Ordering::Equal => return Some(mid),
                }
            }
            None
        }
        2 => {
            let (mut lo, mut hi) = (0usize, n);
            while lo < hi {
                let mid = (lo + hi) / 2;
                let r = cov + 4 + mid * 6;
                let (start, end) = (be16(g, r)?, be16(g, r + 2)?);
                if gid < start {
                    hi = mid;
                } else if gid > end {
                    lo = mid + 1;
                } else {
                    return Some(be16(g, r + 4)? as usize + (gid - start) as usize);
                }
            }
            None
        }
        _ => None,
    }
}

/// The class of `gid` in a ClassDef table; glyphs not listed are class 0.
pub(super) fn class_of(g: &[u8], cd: usize, gid: u16) -> usize {
    let class = || -> Option<usize> {
        match be16(g, cd)? {
            1 => {
                let start = be16(g, cd + 2)?;
                let count = be16(g, cd + 4)?;
                if gid < start || gid - start >= count {
                    return Some(0);
                }
                Some(be16(g, cd + 6 + (gid - start) as usize * 2)? as usize)
            }
            2 => {
                let n = be16(g, cd + 2)? as usize;
                let (mut lo, mut hi) = (0usize, n);
                while lo < hi {
                    let mid = (lo + hi) / 2;
                    let r = cd + 4 + mid * 6;
                    let (start, end) = (be16(g, r)?, be16(g, r + 2)?);
                    if gid < start {
                        hi = mid;
                    } else if gid > end {
                        lo = mid + 1;
                    } else {
                        return Some(be16(g, r + 4)? as usize);
                    }
                }
                Some(0)
            }
            _ => None,
        }
    };
    class().unwrap_or(0)
}

/// One PairPos subtable (format 1: explicit pair sets; format 2: class pairs). `Some` when the
/// first glyph is covered and the subtable holds a record for the pair (value may be 0).
pub(super) fn pair_pos_value(g: &[u8], so: usize, left: u16, right: u16) -> Option<i16> {
    let format = be16(g, so)?;
    let cov = so + be16(g, so + 2)? as usize;
    let vf1 = be16(g, so + 4)?;
    let vf2 = be16(g, so + 6)?;
    let (s1, s2) = (value_record_size(vf1), value_record_size(vf2));
    let idx = coverage_index(g, cov, left)?;
    match format {
        1 => {
            if idx >= be16(g, so + 8)? as usize {
                return None;
            }
            let ps = so + be16(g, so + 10 + idx * 2)? as usize;
            let n = be16(g, ps)? as usize;
            let rec = 2 + s1 + s2;
            let (mut lo, mut hi) = (0usize, n);
            while lo < hi {
                let mid = (lo + hi) / 2;
                let r = ps + 2 + mid * rec;
                match be16(g, r)?.cmp(&right) {
                    std::cmp::Ordering::Less => lo = mid + 1,
                    std::cmp::Ordering::Greater => hi = mid,
                    std::cmp::Ordering::Equal => return value_x_advance(g, r + 2, vf1),
                }
            }
            None
        }
        2 => {
            let cd1 = so + be16(g, so + 8)? as usize;
            let cd2 = so + be16(g, so + 10)? as usize;
            let c1_count = be16(g, so + 12)? as usize;
            let c2_count = be16(g, so + 14)? as usize;
            let c1 = class_of(g, cd1, left);
            let c2 = class_of(g, cd2, right);
            if c1 >= c1_count || c2 >= c2_count {
                return None;
            }
            let rec = so + 16 + (c1 * c2_count + c2) * (s1 + s2);
            value_x_advance(g, rec, vf1)
        }
        _ => None,
    }
}

/// An 8-bit coverage mask positioned relative to the glyph origin (baseline, pen x).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlyphMask {
    /// Offset of the mask's left edge from the pen position, in device pixels.
    pub left: i32,
    /// Offset of the mask's top edge from the baseline (negative = above), in device pixels.
    pub top: i32,
    pub w: u32,
    pub h: u32,
    pub alpha: Vec<u8>,
}

/// Walk a TrueType contour (already in device space), calling `seg(from, to)` for every
/// flattened line segment. Quadratic curves are subdivided into `1..=32` segments, a pure
/// function of the control-polygon deviation (error bound `dev / (4 n^2) <= 0.05 px`).
pub(crate) fn flatten_contour<F: FnMut((f32, f32), (f32, f32))>(c: &[OutlinePoint], mut seg: F) {
    let n = c.len();
    if n < 2 {
        return;
    }
    let mut pts: Vec<(f32, f32, bool)> = Vec::with_capacity(n * 2);
    for i in 0..n {
        let (p, q) = (c[i], c[(i + 1) % n]);
        pts.push((p.x, p.y, p.on_curve));
        if !p.on_curve && !q.on_curve {
            pts.push(((p.x + q.x) * 0.5, (p.y + q.y) * 0.5, true));
        }
    }
    let Some(s) = pts.iter().position(|p| p.2) else {
        return;
    };
    pts.rotate_left(s);
    let m = pts.len();
    let mut cur = (pts[0].0, pts[0].1);
    let mut i = 1;
    while i <= m {
        let p = pts[i % m];
        if p.2 {
            seg(cur, (p.0, p.1));
            cur = (p.0, p.1);
            i += 1;
        } else {
            let next = pts[(i + 1) % m];
            quad(cur, (p.0, p.1), (next.0, next.1), &mut seg);
            cur = (next.0, next.1);
            i += 2;
        }
    }
}

fn quad<F: FnMut((f32, f32), (f32, f32))>(
    p0: (f32, f32),
    p1: (f32, f32),
    p2: (f32, f32),
    seg: &mut F,
) {
    let dx = p0.0 - 2.0 * p1.0 + p2.0;
    let dy = p0.1 - 2.0 * p1.1 + p2.1;
    let dev = (dx * dx + dy * dy).sqrt();
    let n = ((5.0 * dev).sqrt().ceil() as i32).clamp(1, 32);
    let mut prev = p0;
    for k in 1..=n {
        let t = k as f32 / n as f32;
        let u = 1.0 - t;
        let x = u * u * p0.0 + 2.0 * u * t * p1.0 + t * t * p2.0;
        let y = u * u * p0.1 + 2.0 * u * t * p1.1 + t * t * p2.1;
        seg(prev, (x, y));
        prev = (x, y);
    }
}

/// Signed-area accumulation buffer (the "font-rs" scheme): lines deposit exact area coverage
/// into a float grid; a running sum per row turns it into per-pixel coverage.
pub(crate) struct Accum {
    w: usize,
    h: usize,
    stride: usize,
    a: Vec<f32>,
}

impl Accum {
    pub(crate) fn new(w: usize, h: usize) -> Accum {
        let stride = w + 2;
        Accum {
            w,
            h,
            stride,
            a: vec![0.0; stride * h],
        }
    }

    fn add(&mut self, idx: usize, v: f32) {
        if let Some(c) = self.a.get_mut(idx) {
            *c += v;
        }
    }

    pub(crate) fn line(&mut self, p0: (f32, f32), p1: (f32, f32)) {
        if p0.1 == p1.1 || !p0.0.is_finite() || !p1.0.is_finite() {
            return;
        }
        let (dir, p0, p1) = if p0.1 < p1.1 {
            (1.0f32, p0, p1)
        } else {
            (-1.0f32, p1, p0)
        };
        if p1.1 <= 0.0 || p0.1 >= self.h as f32 {
            return;
        }
        let dxdy = (p1.0 - p0.0) / (p1.1 - p0.1);
        let mut x = p0.0;
        let mut ystart = p0.1;
        if ystart < 0.0 {
            x -= ystart * dxdy;
            ystart = 0.0;
        }
        let wmax = self.w as f32;
        let y_first = ystart as usize;
        let y_last = (p1.1.ceil() as usize).min(self.h);
        for y in y_first..y_last {
            let row = y * self.stride;
            let dy = ((y + 1) as f32).min(p1.1) - (y as f32).max(ystart);
            let xnext = x + dxdy * dy;
            let d = dy * dir;
            let (mut xa, mut xb) = if x < xnext { (x, xnext) } else { (xnext, x) };
            xa = xa.clamp(0.0, wmax);
            xb = xb.clamp(0.0, wmax);
            let x0floor = xa.floor();
            let x0i = x0floor as usize;
            let x1ceil = xb.ceil();
            let x1i = x1ceil as usize;
            if x1i <= x0i + 1 {
                let xmf = 0.5 * (xa + xb) - x0floor;
                self.add(row + x0i, d - d * xmf);
                self.add(row + x0i + 1, d * xmf);
            } else {
                let s = 1.0 / (xb - xa);
                let x0f = xa - x0floor;
                let a0 = 0.5 * s * (1.0 - x0f) * (1.0 - x0f);
                let x1f = xb - x1ceil + 1.0;
                let am = 0.5 * s * x1f * x1f;
                self.add(row + x0i, d * a0);
                if x1i == x0i + 2 {
                    self.add(row + x0i + 1, d * (1.0 - a0 - am));
                } else {
                    let a1 = s * (1.5 - x0f);
                    self.add(row + x0i + 1, d * (a1 - a0));
                    for xi in x0i + 2..x1i - 1 {
                        self.add(row + xi, d * s);
                    }
                    let a2 = a1 + (x1i - x0i - 3) as f32 * s;
                    self.add(row + x1i - 1, d * (1.0 - a2 - am));
                }
                self.add(row + x1i, d * am);
            }
            x = xnext;
        }
    }

    /// Resolve to 8-bit coverage (non-zero-ish: `min(|sum|, 1)`).
    pub(crate) fn finish(self) -> Vec<u8> {
        let mut out = vec![0u8; self.w * self.h];
        for y in 0..self.h {
            let mut acc = 0.0f32;
            for x in 0..self.w {
                acc += self.a.get(y * self.stride + x).copied().unwrap_or(0.0);
                let c = acc.abs().min(1.0);
                out[y * self.w + x] = (c * 255.0 + 0.5) as u8;
            }
        }
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn garbage_is_a_typed_error_never_a_panic() {
        assert_eq!(
            Font::parse(&[]).unwrap_err(),
            FontError::Truncated("header")
        );
        assert!(matches!(
            Font::parse(b"OTTO\0\0\0\0\0\0\0\0").unwrap_err(),
            FontError::Unsupported(_)
        ));
        assert!(matches!(
            Font::parse(b"\0\x01\0\0\0\0\0\0\0\0\0\0").unwrap_err(),
            FontError::MissingTable("head")
        ));
        assert!(matches!(
            Font::parse(b"wOFF\0\0\0\0\0\0\0\0").unwrap_err(),
            FontError::Unsupported(_)
        ));
        // Truncating a real font anywhere yields an error or a font, never a panic.
        let real: &'static [u8] =
            include_bytes!("../../../../../assets/fonts/webfold-sans-regular.ttf");
        for cut in (0..real.len()).step_by(997) {
            let leaked: &'static [u8] = Box::leak(real[..cut].to_vec().into_boxed_slice());
            if let Ok(f) = Font::parse(leaked) {
                for ch in "AaOg\u{e9}".chars() {
                    let _ = f.raster_glyph(f.glyph_index(ch), 20.0, 0.0);
                }
            }
        }
    }

    #[test]
    fn accumulation_rasteriser_gives_exact_area_coverage() {
        // A 2x2 axis-aligned square at integer coordinates covers exactly those pixels.
        let mut acc = Accum::new(4, 4);
        let sq = [(1.0, 1.0), (3.0, 1.0), (3.0, 3.0), (1.0, 3.0), (1.0, 1.0)];
        for w in sq.windows(2) {
            acc.line(w[0], w[1]);
        }
        let m = acc.finish();
        for y in 0..4 {
            for x in 0..4 {
                let inside = (1..3).contains(&x) && (1..3).contains(&y);
                assert_eq!(m[y * 4 + x], if inside { 255 } else { 0 }, "({x},{y})");
            }
        }
        // A half-pixel offset gives half coverage on the boundary column.
        let mut acc = Accum::new(4, 2);
        let r = [(0.5, 0.0), (2.0, 0.0), (2.0, 2.0), (0.5, 2.0), (0.5, 0.0)];
        for w in r.windows(2) {
            acc.line(w[0], w[1]);
        }
        let m = acc.finish();
        assert_eq!(m[0], 128);
        assert_eq!(m[1], 255);
        assert_eq!(m[2], 0);
    }

    fn sans() -> Font {
        let data: &'static [u8] =
            include_bytes!("../../../../../assets/fonts/webfold-sans-regular.ttf");
        Font::parse(data).expect("bundled sans parses")
    }

    #[test]
    fn bundled_sans_kerns_from_its_gpos_table() {
        let f = sans();
        let (a, v) = (f.glyph_index('A'), f.glyph_index('V'));
        assert!(f.gpos.is_some() && !f.gpos_kern_lookups.is_empty());
        // Liberation Sans 2.1.5: AV -152 and To -227 units of 2048.
        assert_eq!(f.pair_adjust_units(a, v), -152);
        assert_eq!(
            f.pair_adjust_units(f.glyph_index('T'), f.glyph_index('o')),
            -227
        );
        assert_eq!(f.pair_adjust_units(a, a), 0);
    }

    #[test]
    fn legacy_kern_format0_pairs_are_read_and_others_are_zero() {
        let base = sans();
        let (a, v, t, o) = (
            base.glyph_index('A'),
            base.glyph_index('V'),
            base.glyph_index('T'),
            base.glyph_index('o'),
        );
        let kern = kern_table(&[(a, v, -152), (t, o, -120)]);
        let f = Font::parse(with_table(unkerned_sans_bytes(), b"kern", &kern)).unwrap();
        assert_eq!(f.pair_adjust_units(a, v), -152, "AV is kerned");
        assert_eq!(f.pair_adjust_units(t, o), -120, "To is kerned");
        assert_eq!(f.pair_adjust_units(v, a), 0, "pairs are ordered");
        assert_eq!(f.pair_adjust_units(a, o), 0, "unlisted pair is zero");
        assert_eq!(f.pair_adjust_units(a, a), 0);
    }

    #[test]
    fn gpos_pair_pos_format1_is_read() {
        let base = sans();
        let (a, v) = (base.glyph_index('A'), base.glyph_index('V'));
        let gpos = gpos_kern(2, &pairpos1(a, v, -150));
        let f = Font::parse(with_table(unkerned_sans_bytes(), b"GPOS", &gpos)).unwrap();
        assert_eq!(f.pair_adjust_units(a, v), -150);
        assert_eq!(f.pair_adjust_units(a, a), 0);
        assert_eq!(f.pair_adjust_units(v, a), 0);
    }

    #[test]
    fn gpos_pair_pos_format2_class_pairs_are_read() {
        let base = sans();
        let (a, v, w) = (
            base.glyph_index('A'),
            base.glyph_index('V'),
            base.glyph_index('W'),
        );
        let gpos = gpos_kern(2, &pairpos2(a, v, -150));
        let f = Font::parse(with_table(unkerned_sans_bytes(), b"GPOS", &gpos)).unwrap();
        assert_eq!(f.pair_adjust_units(a, v), -150);
        assert_eq!(f.pair_adjust_units(a, w), 0, "W is in class 0");
        assert_eq!(f.pair_adjust_units(v, a), 0);
    }

    #[test]
    fn gpos_extension_lookup_is_unwrapped() {
        let base = sans();
        let (a, v) = (base.glyph_index('A'), base.glyph_index('V'));
        let gpos = gpos_kern(9, &extension(&pairpos1(a, v, -90)));
        let f = Font::parse(with_table(unkerned_sans_bytes(), b"GPOS", &gpos)).unwrap();
        assert_eq!(f.pair_adjust_units(a, v), -90);
    }

    #[test]
    fn gpos_takes_precedence_over_legacy_kern() {
        let base = sans();
        let (a, v) = (base.glyph_index('A'), base.glyph_index('V'));
        let with_kern = with_table(unkerned_sans_bytes(), b"kern", &kern_table(&[(a, v, -10)]));
        let gpos = gpos_kern(2, &pairpos1(a, v, -150));
        let f = Font::parse(with_table(with_kern, b"GPOS", &gpos)).unwrap();
        assert_eq!(f.pair_adjust_units(a, v), -150);
    }

    #[test]
    fn corrupt_kerning_data_is_ignored_never_a_panic() {
        let base = sans();
        let (a, v) = (base.glyph_index('A'), base.glyph_index('V'));
        let good = gpos_kern(2, &pairpos2(a, v, -150));
        for cut in 0..good.len() {
            let mut bad = good[..cut].to_vec();
            bad.extend(std::iter::repeat_n(0xFFu8, 8));
            let f = Font::parse(with_table(unkerned_sans_bytes(), b"GPOS", &bad)).unwrap();
            let _ = f.pair_adjust_units(a, v);
        }
        let k = kern_table(&[(a, v, -152)]);
        for cut in 0..k.len() {
            let f = Font::parse(with_table(unkerned_sans_bytes(), b"kern", &k[..cut])).unwrap();
            let _ = f.pair_adjust_units(a, v);
        }
    }

    pub(crate) fn bundled_sans_bytes() -> &'static [u8] {
        include_bytes!("../../../../../assets/fonts/webfold-sans-regular.ttf")
    }

    /// The bundled sans with its own kerning tables (`GPOS`, `GDEF`, `kern`) removed, so a
    /// test can install synthetic kerning data as the only source.
    pub(crate) fn unkerned_sans_bytes() -> &'static [u8] {
        rebuild(bundled_sans_bytes(), |tables| {
            tables.retain(|(tag, _)| !matches!(tag, b"GPOS" | b"GDEF" | b"kern"));
        })
    }

    fn push16(out: &mut Vec<u8>, v: u16) {
        out.extend_from_slice(&v.to_be_bytes());
    }

    /// A legacy `kern` table with one horizontal format 0 subtable holding `pairs`.
    pub(crate) fn kern_table(pairs: &[(u16, u16, i16)]) -> Vec<u8> {
        let mut sorted = pairs.to_vec();
        sorted.sort_by_key(|p| ((p.0 as u32) << 16) | p.1 as u32);
        let mut out = Vec::new();
        push16(&mut out, 0); // version
        push16(&mut out, 1); // nTables
        let len = 14 + sorted.len() * 6;
        push16(&mut out, 0); // subtable version
        push16(&mut out, len as u16);
        push16(&mut out, 0x0001); // coverage: format 0, horizontal
        push16(&mut out, sorted.len() as u16);
        push16(&mut out, 0); // searchRange
        push16(&mut out, 0); // entrySelector
        push16(&mut out, 0); // rangeShift
        for (l, r, v) in sorted {
            push16(&mut out, l);
            push16(&mut out, r);
            push16(&mut out, v as u16);
        }
        out
    }

    /// A GPOS table: one `kern` feature, one lookup of `lookup_type` holding `sub`.
    pub(crate) fn gpos_kern(lookup_type: u16, sub: &[u8]) -> Vec<u8> {
        let mut g = Vec::new();
        g.extend_from_slice(&0x0001_0000u32.to_be_bytes()); // version
        push16(&mut g, 0); // scriptList (unused)
        push16(&mut g, 10); // featureList
        push16(&mut g, 24); // lookupList
                            // FeatureList at 10: one record, feature table 8 bytes further on.
        push16(&mut g, 1);
        g.extend_from_slice(b"kern");
        push16(&mut g, 8);
        // Feature table at 18: no params, lookup 0.
        push16(&mut g, 0);
        push16(&mut g, 1);
        push16(&mut g, 0);
        // LookupList at 24: one lookup, 4 bytes further on.
        push16(&mut g, 1);
        push16(&mut g, 4);
        // Lookup at 28: type, flag, one subtable 8 bytes further on.
        push16(&mut g, lookup_type);
        push16(&mut g, 0);
        push16(&mut g, 1);
        push16(&mut g, 8);
        assert_eq!(g.len(), 36);
        g.extend_from_slice(sub);
        g
    }

    /// PairPos format 1 with one pair set holding `(right, value)` for `left`.
    pub(crate) fn pairpos1(left: u16, right: u16, value: i16) -> Vec<u8> {
        let mut s = Vec::new();
        push16(&mut s, 1); // posFormat
        push16(&mut s, 12); // coverage offset
        push16(&mut s, 0x0004); // valueFormat1: XAdvance
        push16(&mut s, 0); // valueFormat2
        push16(&mut s, 1); // pairSetCount
        push16(&mut s, 18); // pairSetOffsets[0]
        push16(&mut s, 1); // coverage format 1 at 12
        push16(&mut s, 1);
        push16(&mut s, left);
        push16(&mut s, 1); // pair set at 18: pairValueCount, then (second glyph, value1)
        push16(&mut s, right);
        push16(&mut s, value as u16);
        s
    }

    /// PairPos format 2: `left` in class 1, `right` in class 1, all other glyphs class 0.
    fn pairpos2(left: u16, right: u16, value: i16) -> Vec<u8> {
        let mut s = Vec::new();
        push16(&mut s, 2); // posFormat
        push16(&mut s, 24); // coverage offset
        push16(&mut s, 0x0004); // valueFormat1: XAdvance
        push16(&mut s, 0); // valueFormat2
        push16(&mut s, 30); // classDef1 offset
        push16(&mut s, 38); // classDef2 offset
        push16(&mut s, 2); // class1Count
        push16(&mut s, 2); // class2Count
                           // Records [c1][c2] at 16: (0,0) (0,1) (1,0) (1,1).
        for v in [0, 0, 0, value] {
            push16(&mut s, v as u16);
        }
        push16(&mut s, 1); // coverage format 1 at 24
        push16(&mut s, 1);
        push16(&mut s, left);
        push16(&mut s, 1); // classDef1 format 1 at 30
        push16(&mut s, left);
        push16(&mut s, 1);
        push16(&mut s, 1);
        push16(&mut s, 1); // classDef2 format 1 at 38
        push16(&mut s, right);
        push16(&mut s, 1);
        push16(&mut s, 1);
        s
    }

    /// Wrap a subtable in an extension (type 9) subtable.
    fn extension(inner: &[u8]) -> Vec<u8> {
        let mut s = Vec::new();
        push16(&mut s, 1); // posFormat
        push16(&mut s, 2); // extensionLookupType: PairPos
        s.extend_from_slice(&8u32.to_be_bytes()); // offset from the extension subtable
        s.extend_from_slice(inner);
        s
    }

    /// A copy of the sfnt `base` with one more table `tag` = `body`, leaked as `'static`.
    /// `base` with `tag` added, replacing any table of the same tag.
    pub(crate) fn with_table(base: &[u8], tag: &[u8; 4], body: &[u8]) -> &'static [u8] {
        rebuild(base, |tables| {
            tables.retain(|(t, _)| t != tag);
            tables.push((*tag, body.to_vec()));
        })
    }

    /// Re-serialise `base`'s table directory after `edit` changes its tables.
    #[allow(clippy::type_complexity)]
    fn rebuild(base: &[u8], edit: impl FnOnce(&mut Vec<([u8; 4], Vec<u8>)>)) -> &'static [u8] {
        let n = be16(base, 4).unwrap() as usize;
        let mut tables: Vec<([u8; 4], Vec<u8>)> = Vec::new();
        for i in 0..n {
            let r = 12 + i * 16;
            let mut t = [0u8; 4];
            t.copy_from_slice(&base[r..r + 4]);
            let off = be32(base, r + 8).unwrap() as usize;
            let len = be32(base, r + 12).unwrap() as usize;
            tables.push((t, base[off..off + len].to_vec()));
        }
        edit(&mut tables);
        let mut out = base[..4].to_vec();
        push16(&mut out, tables.len() as u16);
        out.extend_from_slice(&[0u8; 6]);
        let dir_end = 12 + tables.len() * 16;
        let mut dir = Vec::new();
        let mut data = Vec::new();
        for (t, b) in &tables {
            dir.extend_from_slice(t);
            dir.extend_from_slice(&0u32.to_be_bytes());
            dir.extend_from_slice(&((dir_end + data.len()) as u32).to_be_bytes());
            dir.extend_from_slice(&(b.len() as u32).to_be_bytes());
            data.extend_from_slice(b);
            while data.len() % 4 != 0 {
                data.push(0);
            }
        }
        out.extend_from_slice(&dir);
        out.extend_from_slice(&data);
        Box::leak(out.into_boxed_slice())
    }
}
