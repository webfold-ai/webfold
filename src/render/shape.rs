// Copyright 2024 — Ptyktos Holdings
//! Text shaping: one shaped run per text run, shared by measurement
//! ([`super::FontBook::advance_spaced`]), painting (`paint.rs`) and PDF output (`pdf_out.rs`),
//! so the pen that measures a run is the pen that draws it.
//!
//! Every length is in 1/64 CSS px and every font-unit value is scaled by the verified kernel
//! `font_scale` (`proof/extract_algebra.rs`, proved against `MoliSpec.Shaping.scaleN`). The
//! pipeline follows `MoliSpec.Shaping`:
//!
//! 1. one glyph per drawn character (`FontBook::glyph_chars`), id from the `cmap`; each U+200C
//!    ZERO WIDTH NON-JOINER is a boundary glyph through GSUB (no ligature forms across it) and
//!    is then dropped, so it has no advance and is not painted. U+200D ZERO WIDTH JOINER is
//!    dropped before GSUB, so it never blocks a ligature (as HarfBuzz ignores it in matching);
//! 2. GSUB type 4 (ligature) lookups of the enabled features, in LookupList order, each over the
//!    whole run once; an Extension subtable is read as its type (`font_lookup_type`);
//! 3. GPOS pair adjustment (`kern`), paired with the next glyph the lookup does not skip;
//! 4. GPOS type 4 (MarkBasePos, `mark`): each mark the lookup does not skip attached to its
//!    nearest preceding base candidate (found for every glyph in one forward pass), its anchor
//!    placed on the base anchor;
//! 5. letter-spacing once per cluster: a combining mark continues the cluster of its base.
//!
//! Which optional features apply is decided by `font_feature_on`: `ccmp`, `locl`, `rlig`,
//! `kern`, `mark` and `mkmk` are on; `liga` and `clig` only at zero letter-spacing; `dlig`,
//! `hlig` and unknown tags never. A language system's required feature always applies. Lookup
//! types the shaper does not apply (contextual, cursive, mark-to-ligature, mark-to-mark) are
//! skipped, never misread. So an enabled `mkmk` feature positions nothing: its lookups are
//! MarkToMark (GPOS 6). The only bundled faces that have them (the four Sans styles) class every
//! combining mark as a base in GDEF (class 1), and a MarkToMark lookup only attaches to a
//! preceding GDEF mark, so they never fire there; HarfBuzz shapes Sans Regular the same with
//! `mkmk` on or off.

use super::font::{be16, be16s, be32, class_of, coverage_index, pair_pos_value, Font};
use super::fontbook::FontBook;
use crate::html_extract::algebra as kernels;
use std::collections::BTreeSet;

/// The largest size the kernels take (`font_scale` bounds `size64 < 2^32`), in 1/64 px.
const MAX_SIZE64: u64 = (1 << 32) - 1;

/// The glyph id of a U+200C boundary during GSUB. A face has at most 65535 glyphs (ids 0 to
/// 65534), so no coverage of a well-formed table names it: it is never a ligature component
/// and, with no GDEF class, never skipped, so a ligature cannot match across it.
const BOUNDARY: u16 = u16::MAX;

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

/// The lookups a face applies at one letter-spacing state, read once per face
/// ([`Font::shape_plan`]) instead of once per shaped run: the enabled GSUB lookups that hold a
/// ligature subtable, and every readable enabled GPOS lookup, each in LookupList order.
#[derive(Debug, Clone, Default)]
pub(crate) struct ShapePlan {
    ligatures: Vec<Lookup>,
    positioning: Vec<Lookup>,
}

impl ShapePlan {
    /// Read the plan of a face's GSUB and GPOS tables (`MoliSpec.Shaping.lookupOrder`).
    pub(crate) fn read(gsub: Option<&[u8]>, gpos: Option<&[u8]>, spacing_zero: bool) -> Self {
        let ligatures = gsub.map_or_else(Vec::new, |t| {
            enabled_lookups(t, spacing_zero)
                .into_iter()
                .filter_map(|idx| read_lookup(t, false, idx))
                .filter(|lk| lk.subtables.iter().any(|s| s.0 == 4))
                .collect()
        });
        let positioning = gpos.map_or_else(Vec::new, |t| {
            enabled_lookups(t, spacing_zero)
                .into_iter()
                .filter_map(|idx| read_lookup(t, true, idx))
                .collect()
        });
        ShapePlan {
            ligatures,
            positioning,
        }
    }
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
    #[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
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
    let mut gl: Vec<Glyph> = Vec::new();
    for (k, piece) in text.split('\u{200C}').enumerate() {
        if k > 0 {
            gl.push(Glyph {
                gid: BOUNDARY,
                src: Vec::new(),
            });
        }
        gl.extend(FontBook::glyph_chars(piece).map(|c| Glyph {
            gid: font.glyph_index(c),
            src: vec![c],
        }));
    }

    // 2. Ligatures, GSUB type 4.
    let plan = font.shape_plan(spacing_zero);
    if let Some(t) = font.gsub_table() {
        for lk in &plan.ligatures {
            gl = cx.apply_ligatures(t, lk, gl);
        }
    }
    gl.retain(|g| g.gid != BOUNDARY);

    let n = gl.len();
    let mut kern = vec![0i64; n];
    let mut attach: Vec<Option<Attach>> = vec![None; n];
    match font.gpos_table() {
        Some(t) => {
            let lookups = &plan.positioning;
            let kerning: Vec<&Lookup> = lookups
                .iter()
                .filter(|lk| lk.subtables.iter().any(|s| s.0 == 2))
                .collect();
            if kerning.is_empty() {
                legacy_kern(font, &mut kern, &gl, &cx);
            } else {
                cx.kern_gpos(t, &kerning, &gl, &mut kern);
            }
            // 4. Mark attachment, GPOS type 4. The base of each glyph is found in one forward
            // pass (`MoliSpec.Shaping.baseOf`): the last base candidate seen before it.
            let mut bases = Vec::with_capacity(n);
            let mut last = None;
            for (i, g) in gl.iter().enumerate() {
                bases.push(last);
                if kernels::font_mark_base_candidate(cx.glyph_class(g.gid)) {
                    last = Some(i);
                }
            }
            for (i, slot) in attach.iter_mut().enumerate() {
                *slot = lookups
                    .iter()
                    .filter(|lk| lk.subtables.iter().any(|s| s.0 == 4))
                    .find_map(|lk| cx.attach_mark(t, lk, &gl, i, bases[i]));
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

    /// Pair kerning (`kern`), as HarfBuzz applies it: every kerning lookup in turn pairs each
    /// glyph it does not skip with the next glyph it does not skip, and the pair's value (from the
    /// lookup's first subtable that covers the pair) is added to the first glyph's advance. In pen
    /// terms that shifts glyph `i + 1` and everything after it, so glyphs the lookup skipped
    /// between the pair move with the second glyph; values of several lookups add up.
    fn kern_gpos(&self, t: &[u8], kerning: &[&Lookup], gl: &[Glyph], kern: &mut [i64]) {
        let n = gl.len();
        for lk in kerning {
            for i in 0..n {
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
                    kern[i + 1] += self.scale(i64::from(v));
                }
            }
        }
    }

    /// MarkBasePos (format 1) of lookup `lk` for the glyph at `i`, whose base is `base`: the
    /// nearest preceding glyph that is a base candidate (`font_mark_base_candidate`). A glyph the
    /// lookup skips (its flag and mark filtering set, `font_glyph_skipped`) is not acted on, as
    /// for every lookup; otherwise the anchors of the mark's class meet.
    fn attach_mark(
        &self,
        t: &[u8],
        lk: &Lookup,
        gl: &[Glyph],
        i: usize,
        base: Option<usize>,
    ) -> Option<Attach> {
        let mark_gid = gl[i].gid;
        if self.skips(lk, mark_gid) {
            return None;
        }
        for &(ty, st) in &lk.subtables {
            if ty != 4 {
                continue;
            }
            let mark_cov =
                be16(t, st + 2).and_then(|o| coverage_index(t, st + usize::from(o), mark_gid));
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

/// Indices of the lookups of the default LangSys's required feature and of its optional
/// features admitted by `featureOn`, ascending and each once (`MoliSpec.Shaping.planOrder`).
fn enabled_lookups(t: &[u8], spacing_zero: bool) -> Vec<usize> {
    let mut out = BTreeSet::new();
    let (Some(fl), Some(lang)) = (
        be16(t, 6).map(usize::from).filter(|&o| o != 0),
        default_langsys(t),
    ) else {
        return Vec::new();
    };
    let feature_count = be16(t, fl).unwrap_or(0);
    // `(feature index, required)`: the required feature is applied whatever its tag; only the
    // optional features go through `featureOn` (`MoliSpec.Shaping.planOrder`).
    let mut features: Vec<(u16, bool)> = Vec::new();
    let required = be16(t, lang + 2).unwrap_or(0xFFFF);
    if required != 0xFFFF {
        features.push((required, true));
    }
    let count = usize::from(be16(t, lang + 4).unwrap_or(0));
    for j in 0..count {
        features.push((be16(t, lang + 6 + 2 * j).unwrap_or(0xFFFF), false));
    }
    for (fi, req) in features {
        if fi >= feature_count {
            continue;
        }
        let rec = fl + 2 + 6 * usize::from(fi);
        let (Some(tag), Some(off)) = (t.get(rec..rec + 4), be16(t, rec + 4)) else {
            continue;
        };
        if !req && !kernels::font_feature_on(tag_code(tag), spacing_zero) {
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

/// Whether a character is a combining mark (general category Mn, Mc or Me), which continues the
/// cluster of the character before it, so letter-spacing goes after the whole cluster.
fn is_combining(c: char) -> bool {
    let cp = c as u32;
    MARK_RANGES
        .binary_search_by(|&(lo, hi)| {
            if hi < cp {
                std::cmp::Ordering::Less
            } else if lo > cp {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// The code-point ranges of general category Mn, Mc and Me (Unicode 15.1), ascending, disjoint
/// and maximal. Generated with Python's `unicodedata` (`unidata_version` 15.1.0):
/// `[c for c in range(0x110000) if unicodedata.category(chr(c)) in ("Mn", "Mc", "Me")]`,
/// merged into inclusive runs.
#[rustfmt::skip]
const MARK_RANGES: &[(u32, u32)] = &[
    (0x0300, 0x036F), (0x0483, 0x0489), (0x0591, 0x05BD), (0x05BF, 0x05BF), (0x05C1, 0x05C2),
    (0x05C4, 0x05C5), (0x05C7, 0x05C7), (0x0610, 0x061A), (0x064B, 0x065F), (0x0670, 0x0670),
    (0x06D6, 0x06DC), (0x06DF, 0x06E4), (0x06E7, 0x06E8), (0x06EA, 0x06ED), (0x0711, 0x0711),
    (0x0730, 0x074A), (0x07A6, 0x07B0), (0x07EB, 0x07F3), (0x07FD, 0x07FD), (0x0816, 0x0819),
    (0x081B, 0x0823), (0x0825, 0x0827), (0x0829, 0x082D), (0x0859, 0x085B), (0x0898, 0x089F),
    (0x08CA, 0x08E1), (0x08E3, 0x0903), (0x093A, 0x093C), (0x093E, 0x094F), (0x0951, 0x0957),
    (0x0962, 0x0963), (0x0981, 0x0983), (0x09BC, 0x09BC), (0x09BE, 0x09C4), (0x09C7, 0x09C8),
    (0x09CB, 0x09CD), (0x09D7, 0x09D7), (0x09E2, 0x09E3), (0x09FE, 0x09FE), (0x0A01, 0x0A03),
    (0x0A3C, 0x0A3C), (0x0A3E, 0x0A42), (0x0A47, 0x0A48), (0x0A4B, 0x0A4D), (0x0A51, 0x0A51),
    (0x0A70, 0x0A71), (0x0A75, 0x0A75), (0x0A81, 0x0A83), (0x0ABC, 0x0ABC), (0x0ABE, 0x0AC5),
    (0x0AC7, 0x0AC9), (0x0ACB, 0x0ACD), (0x0AE2, 0x0AE3), (0x0AFA, 0x0AFF), (0x0B01, 0x0B03),
    (0x0B3C, 0x0B3C), (0x0B3E, 0x0B44), (0x0B47, 0x0B48), (0x0B4B, 0x0B4D), (0x0B55, 0x0B57),
    (0x0B62, 0x0B63), (0x0B82, 0x0B82), (0x0BBE, 0x0BC2), (0x0BC6, 0x0BC8), (0x0BCA, 0x0BCD),
    (0x0BD7, 0x0BD7), (0x0C00, 0x0C04), (0x0C3C, 0x0C3C), (0x0C3E, 0x0C44), (0x0C46, 0x0C48),
    (0x0C4A, 0x0C4D), (0x0C55, 0x0C56), (0x0C62, 0x0C63), (0x0C81, 0x0C83), (0x0CBC, 0x0CBC),
    (0x0CBE, 0x0CC4), (0x0CC6, 0x0CC8), (0x0CCA, 0x0CCD), (0x0CD5, 0x0CD6), (0x0CE2, 0x0CE3),
    (0x0CF3, 0x0CF3), (0x0D00, 0x0D03), (0x0D3B, 0x0D3C), (0x0D3E, 0x0D44), (0x0D46, 0x0D48),
    (0x0D4A, 0x0D4D), (0x0D57, 0x0D57), (0x0D62, 0x0D63), (0x0D81, 0x0D83), (0x0DCA, 0x0DCA),
    (0x0DCF, 0x0DD4), (0x0DD6, 0x0DD6), (0x0DD8, 0x0DDF), (0x0DF2, 0x0DF3), (0x0E31, 0x0E31),
    (0x0E34, 0x0E3A), (0x0E47, 0x0E4E), (0x0EB1, 0x0EB1), (0x0EB4, 0x0EBC), (0x0EC8, 0x0ECE),
    (0x0F18, 0x0F19), (0x0F35, 0x0F35), (0x0F37, 0x0F37), (0x0F39, 0x0F39), (0x0F3E, 0x0F3F),
    (0x0F71, 0x0F84), (0x0F86, 0x0F87), (0x0F8D, 0x0F97), (0x0F99, 0x0FBC), (0x0FC6, 0x0FC6),
    (0x102B, 0x103E), (0x1056, 0x1059), (0x105E, 0x1060), (0x1062, 0x1064), (0x1067, 0x106D),
    (0x1071, 0x1074), (0x1082, 0x108D), (0x108F, 0x108F), (0x109A, 0x109D), (0x135D, 0x135F),
    (0x1712, 0x1715), (0x1732, 0x1734), (0x1752, 0x1753), (0x1772, 0x1773), (0x17B4, 0x17D3),
    (0x17DD, 0x17DD), (0x180B, 0x180D), (0x180F, 0x180F), (0x1885, 0x1886), (0x18A9, 0x18A9),
    (0x1920, 0x192B), (0x1930, 0x193B), (0x1A17, 0x1A1B), (0x1A55, 0x1A5E), (0x1A60, 0x1A7C),
    (0x1A7F, 0x1A7F), (0x1AB0, 0x1ACE), (0x1B00, 0x1B04), (0x1B34, 0x1B44), (0x1B6B, 0x1B73),
    (0x1B80, 0x1B82), (0x1BA1, 0x1BAD), (0x1BE6, 0x1BF3), (0x1C24, 0x1C37), (0x1CD0, 0x1CD2),
    (0x1CD4, 0x1CE8), (0x1CED, 0x1CED), (0x1CF4, 0x1CF4), (0x1CF7, 0x1CF9), (0x1DC0, 0x1DFF),
    (0x20D0, 0x20F0), (0x2CEF, 0x2CF1), (0x2D7F, 0x2D7F), (0x2DE0, 0x2DFF), (0x302A, 0x302F),
    (0x3099, 0x309A), (0xA66F, 0xA672), (0xA674, 0xA67D), (0xA69E, 0xA69F), (0xA6F0, 0xA6F1),
    (0xA802, 0xA802), (0xA806, 0xA806), (0xA80B, 0xA80B), (0xA823, 0xA827), (0xA82C, 0xA82C),
    (0xA880, 0xA881), (0xA8B4, 0xA8C5), (0xA8E0, 0xA8F1), (0xA8FF, 0xA8FF), (0xA926, 0xA92D),
    (0xA947, 0xA953), (0xA980, 0xA983), (0xA9B3, 0xA9C0), (0xA9E5, 0xA9E5), (0xAA29, 0xAA36),
    (0xAA43, 0xAA43), (0xAA4C, 0xAA4D), (0xAA7B, 0xAA7D), (0xAAB0, 0xAAB0), (0xAAB2, 0xAAB4),
    (0xAAB7, 0xAAB8), (0xAABE, 0xAABF), (0xAAC1, 0xAAC1), (0xAAEB, 0xAAEF), (0xAAF5, 0xAAF6),
    (0xABE3, 0xABEA), (0xABEC, 0xABED), (0xFB1E, 0xFB1E), (0xFE00, 0xFE0F), (0xFE20, 0xFE2F),
    (0x101FD, 0x101FD), (0x102E0, 0x102E0), (0x10376, 0x1037A), (0x10A01, 0x10A03), (0x10A05, 0x10A06),
    (0x10A0C, 0x10A0F), (0x10A38, 0x10A3A), (0x10A3F, 0x10A3F), (0x10AE5, 0x10AE6), (0x10D24, 0x10D27),
    (0x10EAB, 0x10EAC), (0x10EFD, 0x10EFF), (0x10F46, 0x10F50), (0x10F82, 0x10F85), (0x11000, 0x11002),
    (0x11038, 0x11046), (0x11070, 0x11070), (0x11073, 0x11074), (0x1107F, 0x11082), (0x110B0, 0x110BA),
    (0x110C2, 0x110C2), (0x11100, 0x11102), (0x11127, 0x11134), (0x11145, 0x11146), (0x11173, 0x11173),
    (0x11180, 0x11182), (0x111B3, 0x111C0), (0x111C9, 0x111CC), (0x111CE, 0x111CF), (0x1122C, 0x11237),
    (0x1123E, 0x1123E), (0x11241, 0x11241), (0x112DF, 0x112EA), (0x11300, 0x11303), (0x1133B, 0x1133C),
    (0x1133E, 0x11344), (0x11347, 0x11348), (0x1134B, 0x1134D), (0x11357, 0x11357), (0x11362, 0x11363),
    (0x11366, 0x1136C), (0x11370, 0x11374), (0x11435, 0x11446), (0x1145E, 0x1145E), (0x114B0, 0x114C3),
    (0x115AF, 0x115B5), (0x115B8, 0x115C0), (0x115DC, 0x115DD), (0x11630, 0x11640), (0x116AB, 0x116B7),
    (0x1171D, 0x1172B), (0x1182C, 0x1183A), (0x11930, 0x11935), (0x11937, 0x11938), (0x1193B, 0x1193E),
    (0x11940, 0x11940), (0x11942, 0x11943), (0x119D1, 0x119D7), (0x119DA, 0x119E0), (0x119E4, 0x119E4),
    (0x11A01, 0x11A0A), (0x11A33, 0x11A39), (0x11A3B, 0x11A3E), (0x11A47, 0x11A47), (0x11A51, 0x11A5B),
    (0x11A8A, 0x11A99), (0x11C2F, 0x11C36), (0x11C38, 0x11C3F), (0x11C92, 0x11CA7), (0x11CA9, 0x11CB6),
    (0x11D31, 0x11D36), (0x11D3A, 0x11D3A), (0x11D3C, 0x11D3D), (0x11D3F, 0x11D45), (0x11D47, 0x11D47),
    (0x11D8A, 0x11D8E), (0x11D90, 0x11D91), (0x11D93, 0x11D97), (0x11EF3, 0x11EF6), (0x11F00, 0x11F01),
    (0x11F03, 0x11F03), (0x11F34, 0x11F3A), (0x11F3E, 0x11F42), (0x13440, 0x13440), (0x13447, 0x13455),
    (0x16AF0, 0x16AF4), (0x16B30, 0x16B36), (0x16F4F, 0x16F4F), (0x16F51, 0x16F87), (0x16F8F, 0x16F92),
    (0x16FE4, 0x16FE4), (0x16FF0, 0x16FF1), (0x1BC9D, 0x1BC9E), (0x1CF00, 0x1CF2D), (0x1CF30, 0x1CF46),
    (0x1D165, 0x1D169), (0x1D16D, 0x1D172), (0x1D17B, 0x1D182), (0x1D185, 0x1D18B), (0x1D1AA, 0x1D1AD),
    (0x1D242, 0x1D244), (0x1DA00, 0x1DA36), (0x1DA3B, 0x1DA6C), (0x1DA75, 0x1DA75), (0x1DA84, 0x1DA84),
    (0x1DA9B, 0x1DA9F), (0x1DAA1, 0x1DAAF), (0x1E000, 0x1E006), (0x1E008, 0x1E018), (0x1E01B, 0x1E021),
    (0x1E023, 0x1E024), (0x1E026, 0x1E02A), (0x1E08F, 0x1E08F), (0x1E130, 0x1E136), (0x1E2AE, 0x1E2AE),
    (0x1E2EC, 0x1E2EF), (0x1E4EC, 0x1E4EF), (0x1E8D0, 0x1E8D6), (0x1E944, 0x1E94A), (0xE0100, 0xE01EF),
];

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
    fn a_zero_width_non_joiner_blocks_the_tone_letter_ligature_and_draws_nothing() {
        let f = face(book(), "sans-serif");
        let run = shape(f, "\u{2E5}\u{200C}\u{2E9}\u{2E9}", SIZE16, 0);
        assert!(run.glyphs.len() >= 2, "no ligature across U+200C: {run:?}");
        assert_eq!(run.glyphs[0].gid, f.glyph_index('\u{2E5}'));
        assert_eq!(run.glyphs[0].chars, ['\u{2E5}']);
        assert!(run.glyphs.iter().all(|g| g.gid != BOUNDARY));
        let drawn: String = run.glyphs.iter().flat_map(|g| g.chars.iter()).collect();
        assert_eq!(drawn, "\u{2E5}\u{2E9}\u{2E9}", "U+200C draws nothing");
        assert_eq!(
            run.width,
            shape(f, "\u{2E5}", SIZE16, 0).width + shape(f, "\u{2E9}\u{2E9}", SIZE16, 0).width,
            "U+200C has no advance"
        );
        // U+200D does not block the ligature.
        assert_eq!(
            shape(f, "\u{2E5}\u{200D}\u{2E9}\u{2E9}", SIZE16, 0)
                .glyphs
                .len(),
            1
        );
    }

    /// A GSUB whose `latn` default LangSys holds feature 0 (`dlig`, lookup 3) as its required
    /// feature (`optional` false) or as its one optional feature (`optional` true).
    fn gsub_with_dlig(optional: bool) -> Vec<u8> {
        let mut t = vec![0, 1, 0, 0, 0, 10, 0, 30, 0, 44];
        t.extend([0, 1, b'l', b'a', b't', b'n', 0, 8]); // ScriptList: Script at +8
        t.extend([0, 4, 0, 0]); // Script: default LangSys at +4
        if optional {
            t.extend([0, 0, 0xFF, 0xFF, 0, 1, 0, 0]); // LangSys: no required, optional 0
        } else {
            t.extend([0, 0, 0, 0, 0, 0, 0, 0]); // LangSys: required 0, no optional
        }
        t.extend([0, 1, b'd', b'l', b'i', b'g', 0, 8]); // FeatureList: Feature at +8
        t.extend([0, 0, 0, 1, 0, 3]); // Feature: lookup 3
        t.extend([0, 0]); // LookupList: empty
        t
    }

    #[test]
    fn the_required_feature_is_applied_whatever_its_tag() {
        for z in [true, false] {
            assert_eq!(enabled_lookups(&gsub_with_dlig(false), z), [3]);
            assert!(enabled_lookups(&gsub_with_dlig(true), z).is_empty());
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
    fn every_mark_of_a_long_mark_run_attaches_to_its_own_base() {
        // Serif marks are GDEF class 3, so the base of every acute is the last letter before it:
        // `e` for the first 300, `a` for the next 300. Anchors (font units): acute (-410, 1340),
        // `e` (491, 963), `a` (464, 959).
        let f = face(book(), "serif");
        let marks = "\u{301}".repeat(300);
        let run = shape(f, &format!("e{marks}a{marks}"), SIZE16, 0);
        assert_eq!(run.glyphs.len(), 602);
        let s = |u| scaled(f, u, SIZE16);
        let (e, a) = (&run.glyphs[0], &run.glyphs[301]);
        for g in &run.glyphs[1..301] {
            assert_eq!((g.x - e.x, g.rise), (s(491) - s(-410), s(963) - s(1340)));
        }
        for g in &run.glyphs[302..] {
            assert_eq!((g.x - a.x, g.rise), (s(464) - s(-410), s(959) - s(1340)));
        }
    }

    #[test]
    fn a_mark_base_lookup_does_not_act_on_a_mark_its_flag_skips() {
        // The serif `mark` lookup (flag 0) attaches the acute to `e`. The same subtables under a
        // flag that skips the acute (GDEF class 3, no mark attachment class, GDEF 1.0 so no mark
        // glyph sets) leave it unattached; a flag that skips only bases does not.
        let f = face(book(), "serif");
        let gl: Vec<Glyph> = "e\u{301}"
            .chars()
            .map(|c| Glyph {
                gid: f.glyph_index(c),
                src: vec![c],
            })
            .collect();
        let cx = Cx {
            font: f,
            gdef: f.gdef_table(),
            size64: SIZE16,
            upem: u64::from(f.units_per_em()),
        };
        let t = f.gpos_table().expect("serif has GPOS");
        let mark = f
            .shape_plan(true)
            .positioning
            .iter()
            .find(|lk| lk.subtables.iter().any(|s| s.0 == 4))
            .expect("serif has a MarkBasePos lookup")
            .clone();
        assert_eq!(mark.flag, 0);
        let with = |flag: u16, set: Option<u16>| Lookup {
            flag,
            set,
            subtables: mark.subtables.clone(),
        };
        assert!(cx.attach_mark(t, &mark, &gl, 1, Some(0)).is_some());
        assert!(cx
            .attach_mark(t, &with(0x0002, None), &gl, 1, Some(0))
            .is_some());
        for (flag, set) in [(0x0008, None), (0x0100, None), (0x0010, Some(0))] {
            assert!(
                cx.attach_mark(t, &with(flag, set), &gl, 1, Some(0))
                    .is_none(),
                "flag {flag:#06x} skips the acute"
            );
        }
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

    #[test]
    fn marks_of_every_script_continue_the_cluster_of_their_base() {
        // Hebrew qamats (Mn), Devanagari vowel sign aa (Mc) and virama (Mn), Cyrillic titlo (Mn)
        // and the combining hundred thousands sign (Me), Arabic fatha (Mn), Thai mai han-akat and
        // sara i (Mn, line-break class SA): one spacing for the base and its marks.
        let f = face(book(), "sans-serif");
        let ls = 2 * 64;
        let extra = |s: &str| shape(f, s, SIZE16, ls).width - shape(f, s, SIZE16, 0).width;
        for s in [
            "\u{5D0}\u{5B8}",
            "\u{915}\u{93E}",
            "\u{915}\u{94D}",
            "\u{430}\u{483}",
            "\u{430}\u{488}",
            "\u{628}\u{64E}",
            "\u{E01}\u{E31}",
            "\u{E01}\u{E34}",
            "\u{915}\u{94D}\u{93E}",
        ] {
            assert_eq!(extra(s), ls, "{s:?} is one cluster: exactly one spacing");
        }
        // Two letters are two clusters.
        assert_eq!(extra("\u{5D0}\u{5D1}"), 2 * ls);
        assert_eq!(extra("\u{915}\u{916}"), 2 * ls);
        assert_eq!(extra("\u{5D0}\u{5B8}\u{5D1}"), 2 * ls);
    }

    #[test]
    fn a_kern_pair_across_a_skipped_mark_moves_the_mark_with_the_second_glyph() {
        // Serif kerns "AV" in a lookup that ignores marks, and U+030A is a GDEF mark with no
        // MarkBasePos anchor, so it stays unattached between the pair. As in HarfBuzz, the pair
        // value goes on A's advance: the ring and V both move by it.
        let f = face(book(), "serif");
        let pair = shape(f, "AV", SIZE16, 0);
        let adv_a = pair.glyphs[0].adv;
        let kern = pair.glyphs[1].x - adv_a;
        assert!(kern < 0, "AV is kerned in serif: {kern}");
        let run = shape(f, "A\u{30A}V", SIZE16, 0);
        assert_eq!(run.glyphs.len(), 3);
        let ring = &run.glyphs[1];
        assert_eq!(
            (ring.x, ring.rise),
            (adv_a + kern, 0),
            "the ring moves with the pair"
        );
        assert_eq!(run.glyphs[2].x, adv_a + kern + ring.adv);
        assert_eq!(run.width, pair.width + ring.adv);
    }

    #[test]
    fn the_mark_table_is_ascending_disjoint_and_covers_every_line_break_combining_mark() {
        use unicode_linebreak::{break_property, BreakClass};
        for w in MARK_RANGES.windows(2) {
            assert!(w[0].0 <= w[0].1 && w[0].1 + 1 < w[1].0, "{w:?}");
        }
        // Line-break class CM is the marks outside SA plus controls, format characters (Cf: bidi
        // controls, interlinear annotation, shorthand and musical format controls, tags) and the
        // modifier letter U+3035 (Lm); every other CM character is a mark here.
        let format = |c: u32| {
            c < 0x20
                || (0x7F..=0x9F).contains(&c)
                || matches!(
                    c,
                    0x061C
                        | 0x200C
                        | 0x200E
                        | 0x200F
                        | 0x202A..=0x202E
                        | 0x2066..=0x206F
                        | 0x3035
                        | 0xFFF9..=0xFFFB
                        | 0x1BCA0..=0x1BCA3
                        | 0x1D173..=0x1D17A
                        | 0xE0001
                        | 0xE0020..=0xE007F
                )
        };
        let missing: Vec<String> = (0..0x11_0000u32)
            .filter_map(char::from_u32)
            .filter(|&c| break_property(c as u32) == BreakClass::CombiningMark)
            .filter(|&c| !format(c as u32) && !is_combining(c))
            .map(|c| format!("U+{:04X}", c as u32))
            .collect();
        assert!(missing.is_empty(), "class CM but not a mark: {missing:?}");
        // Letters, spaces and non-CM format characters are not marks.
        for c in [
            'a', '\u{5D0}', '\u{915}', '\u{E01}', ' ', '\u{200D}', '\u{2E5}',
        ] {
            assert!(!is_combining(c), "U+{:04X}", c as u32);
        }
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
