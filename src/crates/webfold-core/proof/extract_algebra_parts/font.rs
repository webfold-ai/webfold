// Kernel fragment `font` of proof/extract_algebra.rs: included by `include!` so the
// kernels stay in the `algebra` module with unchanged paths (Charon names, WebfoldMath.lean).
/// Lookup type after Extension resolution (`MoliSpec.Shaping.effType`, OpenType GSUB type 7
/// and GPOS type 9). An Extension subtable is read as its `extensionLookupType`; an Extension
/// that names the Extension type again is invalid and reads as `0`, which is never applied.
#[inline]
pub fn font_lookup_type(gpos: bool, lookup_type: u16, ext_type: u16) -> u16 {
    let ext: u16 = if gpos { 9 } else { 7 };
    if lookup_type == ext {
        if ext_type == ext {
            0
        } else {
            ext_type
        }
    } else {
        lookup_type
    }
}

/// Whether a lookup flag skips a glyph of GDEF class `class` (`MoliSpec.Shaping.skipped`):
/// bit 1 skips bases (class 1), bit 2 ligatures (class 2), and marks (class 3) follow bit 3
/// (`IGNORE_MARKS`), else the mark filtering set (bit 4) or the mark attachment class in the
/// high byte. Class 0 and class 4 glyphs are never skipped.
#[inline]
pub fn font_glyph_skipped(flag: u16, class: u8, mark_class: u8, in_set: bool) -> bool {
    if class == 1 {
        (flag / 2) % 2 == 1
    } else if class == 2 {
        (flag / 4) % 2 == 1
    } else if class == 3 {
        let mark_filter = if (flag / 16) % 2 == 1 {
            if in_set {
                false
            } else {
                true
            }
        } else {
            flag / 256 != 0 && flag / 256 != mark_class as u16
        };
        (flag / 8) % 2 == 1 || mark_filter
    } else {
        false
    }
}

/// One step of the ligature component walk (`MoliSpec.Shaping.ligStep`): `0` the input has
/// ended (fail, nothing is read), `1` a skipped glyph (keep it and move on), `2` the next
/// component (take it), `3` a glyph that is neither (fail).
#[inline]
pub fn font_lig_step(in_bounds: bool, skipped: bool, equal: bool) -> u8 {
    if in_bounds {
        if skipped {
            1
        } else if equal {
            2
        } else {
            3
        }
    } else {
        0
    }
}

/// Whether a feature code is on (`MoliSpec.Shaping.featureOn` of `Feat.ofCode`): codes `0`
/// ccmp, `1` locl, `2` rlig, `5` calt, `8` kern, `9` mark, `10` mkmk are always on; `3` liga
/// and `4` clig follow the zero letter-spacing flag; `6` dlig, `7` hlig and any other code
/// are off.
#[inline]
pub fn font_feature_on(code: u8, spacing_zero: bool) -> bool {
    if code == 3 || code == 4 {
        spacing_zero
    } else {
        code == 0 || code == 1 || code == 2 || code == 5 || code == 8 || code == 9 || code == 10
    }
}

/// A font-unit magnitude scaled to 1/64 px (`MoliSpec.Shaping.scaleN`): `mag * size64 / upem`
/// rounded to nearest with ties up, where `size64` is the size in 1/64 px. The sign is applied
/// by the caller. Callers keep `mag < 2^20`, `size64 < 2^32` and `upem < 2^16`, so the
/// product fits `u64`.
#[inline]
pub fn font_scale(mag: u64, size64: u64, upem: u64) -> u64 {
    if upem == 0 {
        0
    } else {
        (2 * mag * size64 + upem) / (2 * upem)
    }
}

/// A glyph can carry a mark attached to it (`MoliSpec.Shaping.baseCand`): every class but
/// mark (class 3) can be a base.
#[inline]
pub fn font_mark_base_candidate(class: u8) -> bool {
    class != 3
}

/// Whether a mark attaches to a base (`MoliSpec.Shaping.attaches`): both are covered by the
/// lookup, a base exists, and both anchors are present.
#[inline]
pub fn font_mark_attach(mark_cov: bool, has_base: bool, base_cov: bool, anchor: bool) -> bool {
    mark_cov && has_base && base_cov && anchor
}

/// Whether letter-spacing follows a glyph (`MoliSpec.Shaping.spAfter`): spacing goes after the
/// last glyph of a run and after each glyph whose successor starts a new cluster.
#[inline]
pub fn font_spacing_after(last: bool, next_cont: bool) -> bool {
    if last {
        true
    } else if next_cont {
        false
    } else {
        true
    }
}
