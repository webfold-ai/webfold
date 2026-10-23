// Kernel fragment `float` of proof/extract_algebra.rs: included by `include!` so the kernels stay
// in the `algebra` module with unchanged paths (Charon names, WebfoldMath.lean). Each kernel is
// the field function of `MoliSpec.Floats` named in its doc comment; `MoliProofs.lean` proves the
// generated code equal to it. Lengths are `u64` units of at most `2^32 - 1` (`Flex.freeCap`),
// so every sum of two or three of them fits `u64`; codes are `u8`.

/// Maximum of two lengths (`MoliSpec.Grid.maxN`; `topMax`, `bottomMax`, `clearTop`).
#[inline]
pub fn float_max(a: u64, b: u64) -> u64 {
    if a <= b {
        b
    } else {
        a
    }
}

/// `MoliSpec.Floats.meetsF`: whether a box with outer top `top` and outer bottom `bottom` is in
/// the band `[y, y + h)`: the extents overlap, and a band of height zero is met only by a float
/// that spans `y`. Touching edges do not overlap (CSS 2.1 9.5.1 rule 2).
#[inline]
pub fn float_meets(y: u64, h: u64, top: u64, bottom: u64) -> bool {
    y < bottom && (top <= y || top < y + h)
}

/// `MoliSpec.Floats.onSide`: whether a float floats on side `left` (`float_left` is the float's
/// own side).
#[inline]
pub fn float_on_side(left: bool, float_left: bool) -> bool {
    if left {
        float_left
    } else {
        !float_left
    }
}

/// `MoliSpec.Floats.edgeStep`: one step of the band edge search: a float on the selected side
/// that is in the band pushes the edge out to its inner outer edge `inset + w`.
#[inline]
pub fn float_edge(sel: bool, meets: bool, acc: u64, inset: u64, w: u64) -> u64 {
    if sel && meets {
        float_max(acc, inset + w)
    } else {
        acc
    }
}

/// `MoliSpec.Floats.sideBase`: a containing block's inset on side `left`.
#[inline]
pub fn float_side_base(left: bool, a: u64, b: u64) -> u64 {
    if left {
        a
    } else {
        b
    }
}

/// `MoliSpec.Floats.fitsF`: whether a box of width `need` fits between the band's edges `l` and
/// `r` in a BFC of width `bfc_w`.
#[inline]
pub fn float_fits(l: u64, need: u64, r: u64, bfc_w: u64) -> bool {
    l + need + r <= bfc_w
}

/// `MoliSpec.Floats.okF`: a band takes the box when no float is in it, or the box fits
/// (CSS 2.1 9.5.1 rules 2, 3 and 7; 9.5 for line boxes).
#[inline]
pub fn float_band_ok(any: bool, fits: bool) -> bool {
    !any || fits
}

/// `MoliSpec.Floats.lowerStep`: one step of `lowerOf`, the lowest float bottom in a band. Returns
/// whether the band has a float and the lowest bottom so far.
#[inline]
pub fn float_lower(has: bool, acc: u64, meets: bool, bottom: u64) -> (bool, u64) {
    if meets {
        if has {
            if acc <= bottom {
                (true, acc)
            } else {
                (true, bottom)
            }
        } else {
            (true, bottom)
        }
    } else {
        (has, acc)
    }
}

/// `MoliSpec.Floats.clears`: whether `clear` code `code` (0 none, 1 left, 2 right, 3 both)
/// clears floats on side `left` (CSS 2.1 9.5.2).
#[inline]
pub fn float_clears(code: u8, left: bool) -> bool {
    code == 3 || (if left { code == 1 } else { code == 2 })
}

/// `MoliSpec.Floats.clearStep`: one step of `clearY`, the lowest bottom of the earlier floats
/// that `code` clears.
#[inline]
pub fn float_clear_step(code: u8, left: bool, acc: u64, bottom: u64) -> u64 {
    if float_clears(code, left) {
        float_max(acc, bottom)
    } else {
        acc
    }
}

/// `MoliSpec.Floats.startOf`: where the search for a float's position starts: no higher than its
/// containing block's or line's top `y0` (9.5.1 rules 4 and 6), than the highest earlier float
/// top (rule 5), or than the bottom of a float it clears (9.5.2 rule 10).
#[inline]
pub fn float_start(y0: u64, top_max: u64, clear_y: u64) -> u64 {
    float_max(float_max(y0, top_max), clear_y)
}

/// `MoliSpec.Floats.availOf`: the width between a band's edges `l` and `r` in a BFC of width
/// `bfc_w`, zero when they cross.
#[inline]
pub fn float_avail(bfc_w: u64, l: u64, r: u64) -> u64 {
    if l + r < bfc_w {
        bfc_w - l - r
    } else {
        0
    }
}

/// `MoliSpec.Floats.xOf`: the left outer edge of a float from the BFC's left content edge, as a
/// sign (`true` when non-negative) and a magnitude. A right float wider than its room overflows
/// to the left (CSS 2.1 9.5.1 rule 9).
#[inline]
pub fn float_x(left: bool, bfc_w: u64, inset: u64, w: u64) -> (bool, u64) {
    if left {
        (true, inset)
    } else if inset + w <= bfc_w {
        (true, bfc_w - (inset + w))
    } else {
        (false, inset + w - bfc_w)
    }
}

/// `MoliSpec.Floats.floatLineTop`: the top of a float met inside a line box. It goes at the line
/// box's top when the line is empty or the float fits beside the `used` width of its content,
/// else at the line box's bottom (CSS 2.1 9.5.1 rule 6; 9.5).
#[inline]
pub fn float_line_top(empty: bool, used: u64, avail: u64, w: u64, top: u64, bottom: u64) -> u64 {
    if empty || used + w <= avail {
        top
    } else {
        bottom
    }
}

/// `MoliSpec.Floats.shrinkFit`: the used width of a float with `width: auto`, as
/// `min(max(preferred minimum width, available width), preferred width)` (CSS 2.1 10.3.5).
#[inline]
pub fn float_shrink_fit(min_c: u64, avail: u64, pref: u64) -> u64 {
    let m = float_max(min_c, avail);
    if m <= pref {
        m
    } else {
        pref
    }
}

/// `MoliSpec.Floats.bfcRoot`: whether a box establishes a new block formatting context: the root,
/// a float, an absolutely positioned box, an inline-block, `display: flow-root`, a flex item, or
/// any box whose `overflow` is not `visible` on both axes (CSS 2.1 9.4.1; CSS Display 3).
#[inline]
pub fn float_bfc_root(
    root: bool,
    floated: bool,
    abs_pos: bool,
    inline_block: bool,
    flow_root: bool,
    flex_item: bool,
    overflow_visible: bool,
) -> bool {
    root || floated || abs_pos || inline_block || flow_root || flex_item || !overflow_visible
}

/// `MoliSpec.Floats.autoHeight`: the content height of a block with `height: auto`: its in-flow
/// content, raised to the lowest float bottom of its BFC when it is a BFC root (CSS 2.1 10.6.3,
/// 10.6.7).
#[inline]
pub fn float_auto_height(bfc_root: bool, content: u64, float_bottom: u64) -> u64 {
    if bfc_root {
        float_max(content, float_bottom)
    } else {
        content
    }
}

/// `MoliSpec.Floats.floatEff`: the computed `float` (0 none, 1 left, 2 right) of a box with
/// specified code `code`: `display: none` and absolute positioning compute to `none` (CSS 2.1
/// 9.7).
#[inline]
pub fn float_effective(code: u8, disp_none: bool, abs_pos: bool) -> u8 {
    if disp_none || abs_pos {
        0
    } else if code == 1 || code == 2 {
        code
    } else {
        0
    }
}

/// `MoliSpec.Floats.clearEff`: `clear` applies to block-level boxes only (CSS 2.1 9.5.2); the
/// codes are 0 to 3.
#[inline]
pub fn float_clear_effective(code: u8, block_level: bool) -> u8 {
    if block_level && code <= 3 {
        code
    } else {
        0
    }
}
