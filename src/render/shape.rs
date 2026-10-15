// Copyright 2024 — Ptyktos Holdings
//! Text shaping: one shaped run per text run, shared by measurement
//! ([`super::FontBook::advance_spaced`]), painting (`paint.rs`) and PDF output (`pdf_out.rs`),
//! so the pen that measures a run is the pen that draws it.
//!
//! Every length is in 1/64 CSS px and every font-unit value is scaled by the verified kernel
//! `font_scale` (`proof/extract_algebra.rs`, proved against `MoliSpec.Shaping.scaleN`). The
//! pipeline follows `MoliSpec.Shaping`:
//!
//! 1. one glyph per drawn character (`FontBook::glyph_chars`), id from the `cmap`;
//! 2. GSUB type 4 (ligature) lookups of the enabled features, in LookupList order, each over the
//!    whole run once; an Extension subtable is read as its type (`font_lookup_type`);
//! 3. GPOS pair adjustment (`kern`), paired with the next glyph the lookup does not skip;
//! 4. GPOS type 4 (MarkBasePos, `mark`): each mark attached to its nearest preceding base
//!    candidate, its anchor placed on the base anchor;
//! 5. letter-spacing once per cluster: a combining mark continues the cluster of its base.
//!
//! Which features apply is decided by `font_feature_on`: `ccmp`, `locl`, `rlig`, `kern`, `mark`
//! and `mkmk` are on; `liga` and `clig` only at zero letter-spacing; `dlig`, `hlig` and unknown
//! tags never. Lookup types the shaper does not apply (contextual, cursive, mark-to-ligature)
//! are skipped, never misread.

use super::font::{be16, be16s, be32, class_of, coverage_index, pair_pos_value, Font};
use super::fontbook::FontBook;
use crate::html_extract::algebra as kernels;
use std::collections::BTreeSet;

/// The largest size the kernels take (`font_scale` bounds `size64 < 2^32`), in 1/64 px.
const MAX_SIZE64: u64 = (1 << 32) - 1;

/// One glyph of a shaped run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapedGlyph {
    /// Glyph id in the face.
    pub gid: u16,
    /// Pen position of the glyph origin, in 1/64 px from the run origin (kerning and mark
    /// attachment included, letter-spacing of earlier glyphs included).
    pub x: i64,
    /// Height of the glyph origin above the baseline, in 1/64 px (mark attachment).
    pub rise: i64,
    /// Natural advance of the glyph, in 1/64 px.
    pub adv: i64,
    /// The characters the glyph draws: several for a ligature.
    pub chars: Vec<char>,
}

/// A shaped run. `width` is the pen after the last glyph, in 1/64 px: the measured advance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapedRun {
    pub glyphs: Vec<ShapedGlyph>,
    pub width: i64,
}

/// The shaper's working glyph: its id and the characters it draws.
#[derive(Debug, Clone)]
struct Glyph {
    gid: u16,
    src: Vec<char>,
}

/// One lookup of a GSUB or GPOS table: its flag, its mark filtering set, and its subtables as
/// `(effective lookup type, subtable offset)`, offsets absolute in the table.
#[derive(Debug, Clone)]
struct Lookup {
    flag: u16,
    set: Option<u16>,
    subtables: Vec<(u16, usize)>,
}

/// A mark attached to a base: the base's index and the anchors, in 1/64 px.
#[derive(Debug, Clone, Copy)]
struct Attach {
    base: usize,
    bax: i64,
    bay: i64,
    max: i64,
    may: i64,
}

/// The font, the size and the classes the shaper reads.
struct Cx<'a> {
    font: &'a Font,
    gdef: Option<&'a [u8]>,
    size64: u64,
    upem: u64,
}

/// Shape `text` in `font` at `size64` (1/64 px) with letter-spacing `ls64` (1/64 px).
pub fn shape(font: &Font, text: &str, size64: u64, ls64: i64) -> ShapedRun {
    let cx = Cx {
        font,
        gdef: font.gdef_table(),
        size64: size64.min(MAX_SIZE64),
        upem: u64::from(font.units_per_em()).max(1),
    };
    let spacing_zero = ls64 == 0;
    let mut gl: Vec<Glyph> = FontBook::glyph_chars(text)
        .map(|c| Glyph {
            gid: font.glyph_index(c),
            src: vec![c],
        })
        .collect();

    // 2. Ligatures, GSUB type 4.
    if let Some(t) = font.gsub_table() {
        for idx in enabled_lookups(t, spacing_zero) {
            if let Some(lk) = read_lookup(t, false, idx) {
                if lk.subtables.iter().any(|s| s.0 == 4) {
                    gl = cx.apply_ligatures(t, &lk, gl);
                }
            }
        }
    }

    let n = gl.len();
    let mut kern = vec![0i64; n];
    let mut attach: Vec<Option<Attach>> = vec![None; n];
    match font.gpos_table() {
        Some(t) => {
            let lookups: Vec<Lookup> = enabled_lookups(t, spacing_zero)
                .into_iter()
                .filter_map(|idx| read_lookup(t, true, idx))
                .collect();
            let kerning: Vec<&Lookup> = lookups
                .iter()
                .filter(|lk| lk.subtables.iter().any(|s| s.0 == 2))
                .collect();
            if kerning.is_empty() {
                legacy_kern(font, &mut kern, &gl, &cx);
            } else {
                cx.kern_gpos(t, &kerning, &gl, &mut kern);
            }
            // 4. Mark attachment, GPOS type 4.
            for (i, slot) in attach.iter_mut().enumerate() {
                *slot = lookups
                    .iter()
                    .filter(|lk| lk.subtables.iter().any(|s| s.0 == 4))
                    .find_map(|lk| cx.attach_mark(t, &lk.subtables, &gl, i));
            }
        }
        None => legacy_kern(font, &mut kern, &gl, &cx),
    }

    // 5. Advances, letter-spacing once per cluster, then the pen.
    let adv: Vec<i64> = gl
        .iter()
        .map(|g| cx.scale(i64::from(font.advance_units(g.gid))))
        .collect();
    let cont: Vec<bool> = gl
        .iter()
        .map(|g| g.src.first().is_some_and(|&c| is_combining(c)))
        .collect();
    let mut x = vec![0i64; n];
    let mut pen = 0i64;
    for i in 0..n {
        let next_cont = cont.get(i + 1).copied().unwrap_or(false);
        let sp = if kernels::font_spacing_after(i + 1 == n, next_cont) {
            ls64
        } else {
            0
        };
        x[i] = pen + kern[i];
        pen += kern[i] + adv[i] + sp;
    }
    let mut rise = vec![0i64; n];
    for i in 0..n {
        if let Some(a) = attach[i] {
            // The mark's anchor meets the base's anchor (`MoliSpec.Shaping.attachDx/attachDy`).
            x[i] = x[a.base] + a.bax - a.max;
            rise[i] = rise[a.base] + a.bay - a.may;
        }
    }
    ShapedRun {
        glyphs: gl
            .into_iter()
            .enumerate()
            .map(|(i, g)| ShapedGlyph {
                gid: g.gid,
                x: x[i],
                rise: rise[i],
                adv: adv[i],
                chars: g.src,
            })
            .collect(),
        width: pen,
    }
}

/// Pair kerning from the legacy `kern` table (or none), on adjacent glyphs: the fallback for a
/// font without GPOS kerning.
fn legacy_kern(font: &Font, kern: &mut [i64], gl: &[Glyph], cx: &Cx<'_>) {
    for j in 1..gl.len() {
        kern[j] = cx.scale(i64::from(font.pair_adjust_units(gl[j - 1].gid, gl[j].gid)));
    }
}

impl Cx<'_> {
    /// A font-unit value scaled to 1/64 px, the sign applied outside the kernel.
    fn scale(&self, units: i64) -> i64 {
        let v = kernels::font_scale(units.unsigned_abs(), self.size64, self.upem) as i64;
        if units < 0 {
            -v
        } else {
            v
        }
    }

    /// The GDEF class of `gid` (base 1, ligature 2, mark 3, none 0).
    fn glyph_class(&self, gid: u16) -> u8 {
        self.gdef.map_or(0, |g| class_table(g, 4, gid))
    }

    /// The GDEF mark attachment class of `gid`.
    fn mark_attach_class(&self, gid: u16) -> u8 {
        self.gdef.map_or(0, |g| class_table(g, 10, gid))
    }

    /// Whether `gid` lies in the mark filtering set `set` (GDEF `MarkGlyphSetsDef`, version 1.2).
    fn in_mark_set(&self, set: Option<u16>, gid: u16) -> bool {
        let (Some(g), Some(s)) = (self.gdef, set) else {
            return false;
        };
        if be32(g, 0).unwrap_or(0) < 0x0001_0002 {
            return false;
        }
        let Some(base) = be16(g, 12).filter(|&o| o != 0).map(usize::from) else {
            return false;
        };
        let Some(off) = be32(g, base + 4 + 4 * usize::from(s)) else {
            return false;
        };
        coverage_index(g, base + off as usize, gid).is_some()
    }

    /// Whether lookup `lk` skips `gid` (`MoliSpec.Shaping.skipped`).
    fn skips(&self, lk: &Lookup, gid: u16) -> bool {
        kernels::font_glyph_skipped(
            lk.flag,
            self.glyph_class(gid),
            self.mark_attach_class(gid),
            self.in_mark_set(lk.set, gid),
        )
    }

    /// Ligature substitution (`MoliSpec.Shaping.applyN`): each glyph the lookup does not skip
    /// takes the first ligature of its set whose components follow, skipped glyphs passed on
    /// the way staying after the ligature.
    fn apply_ligatures(&self, t: &[u8], lk: &Lookup, gl: Vec<Glyph>) -> Vec<Glyph> {
        let mut out = Vec::with_capacity(gl.len());
        let mut i = 0;
        while i < gl.len() {
            let g = &gl[i];
            if self.skips(lk, g.gid) {
                out.push(g.clone());
                i += 1;
                continue;
            }
            let mut matched = None;
            'subtables: for &(ty, st) in &lk.subtables {
                if ty != 4 {
                    continue;
                }
                let Some(cov) = be16(t, st + 2).map(|o| st + usize::from(o)) else {
                    continue;
                };
                let Some(ci) = coverage_index(t, cov, g.gid) else {
                    continue;
                };
                let Some(set) = be16(t, st + 6 + 2 * ci).map(|o| st + usize::from(o)) else {
                    continue;
                };
                let count = usize::from(be16(t, set).unwrap_or(0));
                for li in 0..count {
                    let Some(lig) = be16(t, set + 2 + 2 * li).map(|o| set + usize::from(o)) else {
                        continue;
                    };
                    let Some(lig_glyph) = be16(t, lig) else {
                        continue;
                    };
                    // A ligature with no readable component count, a count of 0 or an unreadable
                    // component is malformed and never matches (`MoliSpec.Shaping`, componentCount 0).
                    let Some(comp_count) = be16(t, lig + 2).filter(|&c| c != 0).map(usize::from)
                    else {
                        continue;
                    };
                    let Some(comps) = (1..comp_count)
                        .map(|c| be16(t, lig + 2 + 2 * c))
                        .collect::<Option<Vec<u16>>>()
                    else {
                        continue;
                    };
                    if let Some((kept, used)) = self.match_components(lk, &gl, i + 1, &comps) {
                        matched = Some((lig_glyph, kept, used));
                        break 'subtables;
                    }
                }
            }
            match matched {
                Some((lig_glyph, kept, used)) => {
                    let mut src = gl[i].src.clone();
                    for &u in &used {
                        src.extend_from_slice(&gl[u].src);
                    }
                    out.push(Glyph {
                        gid: lig_glyph,
                        src,
                    });
                    out.extend(kept.iter().map(|&k| gl[k].clone()));
                    i = used.last().map_or(i + 1, |&u| u + 1);
                }
                None => {
                    out.push(gl[i].clone());
                    i += 1;
                }
            }
        }
        out
    }

    /// The component walk of `MoliSpec.Shaping.matchComps` from glyph `start`: `Some((kept,
    /// used))`, the skipped glyphs passed and the glyphs taken as components, in string order.
    fn match_components(
        &self,
        lk: &Lookup,
        gl: &[Glyph],
        start: usize,
        comps: &[u16],
    ) -> Option<(Vec<usize>, Vec<usize>)> {
        let mut kept = Vec::new();
        let mut used = Vec::new();
        let (mut k, mut j) = (0usize, start);
        while k < comps.len() {
            let in_bounds = j < gl.len();
            let (skip, equal) = if in_bounds {
                (self.skips(lk, gl[j].gid), gl[j].gid == comps[k])
            } else {
                (false, false)
            };
            match kernels::font_lig_step(in_bounds, skip, equal) {
                1 => kept.push(j),
                2 => {
                    used.push(j);
                    k += 1;
                }
                _ => return None,
            }
            j += 1;
        }
        Some((kept, used))
    }

    /// Pair kerning (`kern`): for each glyph, the first kerning lookup whose pair with the next
    /// glyph it does not skip has a value adjusts that next glyph. HarfBuzz instead applies every
    /// such lookup, so two lookups that both cover one pair add up there but not here; the
    /// bundled faces' pair tests do not exercise that case.
    fn kern_gpos(&self, t: &[u8], kerning: &[&Lookup], gl: &[Glyph], kern: &mut [i64]) {
        let n = gl.len();
        for i in 0..n {
            for lk in kerning {
                if self.skips(lk, gl[i].gid) {
                    continue;
                }
                let Some(j) = (i + 1..n).find(|&j| !self.skips(lk, gl[j].gid)) else {
                    continue;
                };
                let value = lk
                    .subtables
                    .iter()
                    .filter(|s| s.0 == 2)
                    .find_map(|s| pair_pos_value(t, s.1, gl[i].gid, gl[j].gid));
                if let Some(v) = value {
                    kern[j] += self.scale(i64::from(v));
                    break;
                }
            }
        }
    }

    /// MarkBasePos (format 1) for the mark at `i`: its base is the nearest preceding glyph that
    /// is a base candidate (`font_mark_base_candidate`); the anchors of the mark's class meet.
    fn attach_mark(
        &self,
        t: &[u8],
        subtables: &[(u16, usize)],
        gl: &[Glyph],
        i: usize,
    ) -> Option<Attach> {
        for &(ty, st) in subtables {
            if ty != 4 {
                continue;
            }
            let mark_gid = gl[i].gid;
            let mark_cov =
                be16(t, st + 2).and_then(|o| coverage_index(t, st + usize::from(o), mark_gid));
            let base = (0..i)
                .rev()
                .find(|&b| kernels::font_mark_base_candidate(self.glyph_class(gl[b].gid)));
            let base_cov = base.and_then(|b| {
                be16(t, st + 4).and_then(|o| coverage_index(t, st + usize::from(o), gl[b].gid))
            });
            let mcc = usize::from(be16(t, st + 6).unwrap_or(0));
            let ma = be16(t, st + 8).map(|o| st + usize::from(o));
            let ba = be16(t, st + 10).map(|o| st + usize::from(o));
            let mut mark_anchor = None;
            let mut base_anchor = None;
            let mut class = 0usize;
            if let (Some(mi), Some(ma)) = (mark_cov, ma) {
                // MarkRecord: class, then the offset of the mark's anchor from the MarkArray.
                let rec = ma + 2 + 4 * mi;
                class = usize::from(be16(t, rec).unwrap_or(0));
                mark_anchor = be16(t, rec + 2).and_then(|o| anchor(t, ma + usize::from(o)));
            }
            if let (Some(bi), Some(ba), true) = (base_cov, ba, class < mcc) {
                if let Some(off) = be16(t, ba + 2 + 2 * (bi * mcc + class)).filter(|&o| o != 0) {
                    base_anchor = anchor(t, ba + usize::from(off));
                }
            }
            let ok = kernels::font_mark_attach(
                mark_cov.is_some(),
                base.is_some(),
                base_cov.is_some(),
                mark_anchor.is_some() && base_anchor.is_some(),
            );
            if ok {
                if let (Some(b), Some((bx, by)), Some((mx, my))) = (base, base_anchor, mark_anchor)
                {
                    return Some(Attach {
                        base: b,
                        bax: self.scale(bx),
                        bay: self.scale(by),
                        max: self.scale(mx),
                        may: self.scale(my),
                    });
                }
            }
        }
        None
    }
}

/// The `(x, y)` of an anchor table (formats 1 to 3 share the first coordinates).
fn anchor(t: &[u8], off: usize) -> Option<(i64, i64)> {
    let format = be16(t, off)?;
    if !(1..=3).contains(&format) {
        return None;
    }
    Some((i64::from(be16s(t, off + 2)?), i64::from(be16s(t, off + 4)?)))
}

/// The class of `gid` in the ClassDef table at header field `field` of GDEF (0 when absent).
fn class_table(g: &[u8], field: usize, gid: u16) -> u8 {
    match be16(g, field).map(usize::from) {
        Some(cd) if cd != 0 => class_of(g, cd, gid).min(255) as u8,
        _ => 0,
    }
}

/// The offset of the LookupList of a GSUB or GPOS table.
fn lookup_list(t: &[u8]) -> Option<usize> {
    be16(t, 8).map(usize::from).filter(|&o| o != 0)
}

/// Read lookup `idx` of a GSUB (`gpos` false) or GPOS table: its subtables with Extension
/// subtables resolved (`MoliSpec.Shaping.effType`).
fn read_lookup(t: &[u8], gpos: bool, idx: usize) -> Option<Lookup> {
    let list = lookup_list(t)?;
    let lk = list + usize::from(be16(t, list + 2 + 2 * idx)?);
    let ltype = be16(t, lk)?;
    let flag = be16(t, lk + 2)?;
    let count = usize::from(be16(t, lk + 4)?);
    let ext = if gpos { 9 } else { 7 };
    let mut subtables = Vec::with_capacity(count);
    for i in 0..count {
        let so = lk + usize::from(be16(t, lk + 6 + 2 * i)?);
        if ltype == ext {
            let et = be16(t, so + 2)?;
            let real = so + be32(t, so + 4)? as usize;
            subtables.push((kernels::font_lookup_type(gpos, ltype, et), real));
        } else {
            subtables.push((kernels::font_lookup_type(gpos, ltype, 0), so));
        }
    }
    let set = if flag & 0x0010 != 0 {
        be16(t, lk + 6 + 2 * count)
    } else {
        None
    };
    Some(Lookup {
        flag,
        set,
        subtables,
    })
}

/// The feature code of a tag, as `MoliSpec.Shaping.Feat.code` numbers the features.
fn tag_code(tag: &[u8]) -> u8 {
    match tag {
        b"ccmp" => 0,
        b"locl" => 1,
        b"rlig" => 2,
        b"liga" => 3,
        b"clig" => 4,
        b"calt" => 5,
        b"dlig" => 6,
        b"hlig" => 7,
        b"kern" => 8,
        b"mark" => 9,
        b"mkmk" => 10,
        _ => 11,
    }
}

/// The default LangSys offset (absolute) of the `latn` script, else of `DFLT`.
fn default_langsys(t: &[u8]) -> Option<usize> {
    let sl = be16(t, 4).map(usize::from).filter(|&o| o != 0)?;
    let count = usize::from(be16(t, sl)?);
    let find = |tag: &[u8]| -> Option<usize> {
        (0..count).find_map(|i| {
            let rec = sl + 2 + 6 * i;
            (t.get(rec..rec + 4)? == tag)
                .then(|| be16(t, rec + 4).map(|o| sl + usize::from(o)))
                .flatten()
        })
    };
    let script = find(b"latn").or_else(|| find(b"DFLT"))?;
    let lang = be16(t, script)
        .map(usize::from)
        .filter(|&o| o != 0)
        .map(|o| script + o)?;
    Some(lang)
}

/// Indices of the lookups of the features admitted by `featureOn` for the default LangSys,
/// ascending and each once (`MoliSpec.Shaping.lookupOrder`).
fn enabled_lookups(t: &[u8], spacing_zero: bool) -> Vec<usize> {
    let mut out = BTreeSet::new();
    let (Some(fl), Some(lang)) = (
        be16(t, 6).map(usize::from).filter(|&o| o != 0),
        default_langsys(t),
    ) else {
        return Vec::new();
    };
    let feature_count = be16(t, fl).unwrap_or(0);
    let mut features: Vec<u16> = Vec::new();
    let required = be16(t, lang + 2).unwrap_or(0xFFFF);
    if required != 0xFFFF {
        features.push(required);
    }
    let count = usize::from(be16(t, lang + 4).unwrap_or(0));
    for j in 0..count {
        features.push(be16(t, lang + 6 + 2 * j).unwrap_or(0xFFFF));
    }
    for fi in features {
        if fi >= feature_count {
            continue;
        }
        let rec = fl + 2 + 6 * usize::from(fi);
        let (Some(tag), Some(off)) = (t.get(rec..rec + 4), be16(t, rec + 4)) else {
            continue;
        };
        if !kernels::font_feature_on(tag_code(tag), spacing_zero) {
            continue;
        }
        let ft = fl + usize::from(off);
        let n = usize::from(be16(t, ft + 2).unwrap_or(0));
        for k in 0..n {
            if let Some(idx) = be16(t, ft + 4 + 2 * k) {
                out.insert(usize::from(idx));
            }
        }
    }
    out.into_iter().collect()
}

/// Whether a character is a combining mark of the combining-diacritics blocks listed here
/// (U+0300-U+036F and the extended, supplement, symbol and half-mark blocks), which continues the
/// cluster of the character before it. Marks outside these blocks (general category Mc, and the
/// marks of other scripts such as Hebrew points) are not listed yet, so each is a cluster of its
/// own.
fn is_combining(c: char) -> bool {
    matches!(
        c as u32,
        0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::FaceId;

    fn book() -> &'static FontBook {
        FontBook::bundled().expect("bundled fonts are compiled in by default")
    }

    fn face<'a>(book: &'a FontBook, family: &str) -> &'a Font {
        let id = book.resolve(family, 400, false);
        &book.face(id).expect("face").font
    }

    /// A font-unit value at `size64`, scaled the way the shaper scales it.
    fn scaled(font: &Font, units: i64, size64: u64) -> i64 {
        let upem = u64::from(font.units_per_em());
        let v = kernels::font_scale(units.unsigned_abs(), size64, upem) as i64;
        if units < 0 {
            -v
        } else {
            v
        }
    }

    const SIZE16: u64 = 16 * 64;

    #[test]
    fn tone_letters_form_one_ccmp_ligature_in_sans_and_serif() {
        let text = "\u{2E5}\u{2E9}\u{2E9}";
        let want: Vec<char> = text.chars().collect();
        for family in ["sans-serif", "serif"] {
            let f = face(book(), family);
            let run = shape(f, text, SIZE16, 0);
            assert_eq!(
                run.glyphs.len(),
                1,
                "{family}: three tone letters, one glyph"
            );
            let g = &run.glyphs[0];
            assert_eq!(
                g.chars, want,
                "{family}: the glyph keeps its three characters"
            );
            assert_eq!(
                f.advance_units(g.gid),
                1111,
                "{family}: 1111 units, not 3 x 784"
            );
            assert_eq!(g.adv, scaled(f, 1111, SIZE16));
            assert_eq!(run.width, g.adv);
        }
    }

    #[test]
    fn mono_forms_no_latin_ligature() {
        let run = shape(
            face(book(), "monospace"),
            "\u{2E5}\u{2E9}\u{2E9}",
            SIZE16,
            0,
        );
        assert_eq!(run.glyphs.len(), 3);
    }

    #[test]
    fn ccmp_ligature_survives_letter_spacing_but_optional_ones_do_not() {
        // `ccmp` is required, so the tone letters still form one glyph at non-zero spacing.
        let run = shape(
            face(book(), "sans-serif"),
            "\u{2E5}\u{2E9}\u{2E9}",
            SIZE16,
            128,
        );
        assert_eq!(run.glyphs.len(), 1);
        assert!(
            !kernels::font_feature_on(3, false),
            "liga is off at non-zero spacing"
        );
        assert!(
            !kernels::font_feature_on(4, false),
            "clig is off at non-zero spacing"
        );
        assert!(
            kernels::font_feature_on(3, true),
            "liga is on at zero spacing"
        );
        assert!(
            !kernels::font_feature_on(6, true),
            "dlig is never on by default"
        );
        assert!(
            !kernels::font_feature_on(7, true),
            "hlig is never on by default"
        );
        assert!(!kernels::font_feature_on(11, true), "unknown tags are off");
    }

    #[test]
    fn combining_acute_attaches_its_anchor_to_the_base_anchor_in_sans() {
        let f = face(book(), "sans-serif");
        let run = shape(f, "e\u{301}", SIZE16, 0);
        assert_eq!(run.glyphs.len(), 2, "the mark is a glyph of its own");
        let (base, mark) = (&run.glyphs[0], &run.glyphs[1]);
        // Base anchor (580, 1540) meets mark anchor (-275, 1540): the mark's origin lies
        // 580 - (-275) font units right of the base origin, at the same height.
        assert_eq!(
            mark.x - base.x,
            scaled(f, 580, SIZE16) - scaled(f, -275, SIZE16)
        );
        assert_eq!(mark.rise, base.rise, "1540 - 1540 = 0 font units of rise");
        assert_eq!(
            run.width,
            base.adv + mark.adv,
            "attachment does not move the pen"
        );
    }

    #[test]
    fn letter_spacing_is_once_per_cluster_and_a_soft_hyphen_draws_nothing() {
        let f = face(book(), "sans-serif");
        let ls = 2 * 64;
        // "e" + U+0301 is one cluster: one spacing after it.
        let cluster =
            shape(f, "e\u{301}", SIZE16, ls).width - shape(f, "e\u{301}", SIZE16, 0).width;
        assert_eq!(cluster, ls);
        // "a" U+00AD "b": two clusters, the soft hyphen is no glyph.
        let plain = shape(f, "a\u{AD}b", SIZE16, 0);
        let spaced = shape(f, "a\u{AD}b", SIZE16, ls);
        assert_eq!(plain.glyphs.len(), 2);
        assert_eq!(spaced.width - plain.width, 2 * ls);
    }

    /// The (first, last) column with any ink in rows `rows` of `ops` drawn on a `w` x `h`
    /// transparent canvas.
    fn ink_columns(
        ops: &[crate::layout::PaintOp],
        w: usize,
        h: usize,
        rows: std::ops::Range<usize>,
    ) -> Option<(i64, i64)> {
        let rgba = crate::render::png_io::paint(ops, w, h, crate::render::Rgba::TRANSPARENT);
        let mut span: Option<(i64, i64)> = None;
        for y in rows {
            for x in 0..w {
                if rgba[(y * w + x) * 4 + 3] != 0 {
                    let x = x as i64;
                    span = Some(match span {
                        None => (x, x),
                        Some((a, b)) => (a.min(x), b.max(x)),
                    });
                }
            }
        }
        span
    }

    /// One run of `s` in face `id` at 24 px, origin x 4, baseline 28.
    fn run24(id: FaceId, s: &str) -> crate::layout::PaintOp {
        use crate::layout::{Ink, PaintOp};
        PaintOp::Run {
            x: 4,
            baseline: 28,
            w: 160,
            s: s.into(),
            px: 24,
            face: id,
            ink: Ink::Text,
            letter_spacing: 0,
        }
    }

    #[test]
    fn the_run_width_is_its_clusters_advances_and_their_spacing() {
        // Independent of `advance_spaced`: the sum of the scaled glyph advances, the spacing
        // once after each cluster, and nothing for a soft hyphen or a kerning-free pair.
        let f = face(book(), "sans-serif");
        let ls = 2 * 64;
        let l = f.glyph_index('l');
        let adv_l = scaled(f, i64::from(f.advance_units(l)), SIZE16);
        assert_eq!(shape(f, "lll", SIZE16, 0).width, 3 * adv_l);
        assert_eq!(shape(f, "lll", SIZE16, ls).width, 3 * (adv_l + ls));
        let tone = shape(face(book(), "serif"), "\u{2E5}\u{2E9}\u{2E9}", SIZE16, ls);
        assert_eq!(tone.width, scaled(face(book(), "serif"), 1111, SIZE16) + ls);
        let e = f.glyph_index('e');
        let acute = f.glyph_index('\u{301}');
        let cluster = shape(f, "e\u{301}", SIZE16, ls);
        assert_eq!(
            cluster.width,
            scaled(f, i64::from(f.advance_units(e)), SIZE16)
                + scaled(f, i64::from(f.advance_units(acute)), SIZE16)
                + ls,
            "one spacing for the cluster of a base and its mark"
        );
        let a = f.glyph_index('a');
        let b = f.glyph_index('b');
        let hyphen = shape(f, "a\u{AD}b", SIZE16, ls);
        assert_eq!(
            hyphen.width,
            scaled(f, i64::from(f.advance_units(a)), SIZE16)
                + scaled(f, i64::from(f.advance_units(b)), SIZE16)
                + 2 * ls,
            "the soft hyphen draws nothing and has no cluster of its own"
        );
    }

    #[test]
    fn the_tone_letter_ligature_is_drawn_as_one_glyph_not_three() {
        // One glyph of 1111 units ends at 4 + 13.0 px; three tone letters would put the third
        // at 4 + 2 x 784 units (22.4 px) and ink past 18 px.
        let id = book().resolve("serif", 400, false);
        let f = face(book(), "serif");
        let lig_end = 4 + scaled(f, 1111, 24 * 64) / 64;
        let (lo, hi) = ink_columns(&[run24(id, "\u{2E5}\u{2E9}\u{2E9}")], 200, 40, 0..40)
            .expect("the ligature draws ink");
        assert!(lo >= 4 - 1, "ink starts at the run origin: {lo}");
        assert!(
            hi <= lig_end + 1,
            "ink ends within the ligature's 1111 units: {hi} > {lig_end} + 1"
        );
    }

    #[test]
    fn the_combining_acute_is_drawn_over_its_base_not_after_it() {
        // The acute's ink lies above `e`'s (rows 0 to 13 here; `e` starts at row 15). Attached,
        // its anchor meets the base's anchor, so the acute is centred over `e`; unattached, it
        // starts at the pen after `e` and sits right of centre (columns: `e` 5..=16, acute 9..=13
        // attached and 12..=16 unattached).
        let id = book().resolve("sans-serif", 400, false);
        let (lo, hi) = ink_columns(&[run24(id, "e")], 200, 40, 0..40).expect("e draws ink");
        let base_mid = (lo + hi) as f64 / 2.0;
        let (alo, ahi) = ink_columns(&[run24(id, "e\u{301}")], 200, 40, 0..14)
            .expect("the acute draws ink above the base");
        let acute_mid = (alo + ahi) as f64 / 2.0;
        assert!(
            (acute_mid - base_mid).abs() <= 2.0,
            "the acute is centred over its base: centre column {acute_mid} against the base's {base_mid}"
        );
    }
}
