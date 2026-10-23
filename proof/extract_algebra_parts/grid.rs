// Kernel fragment `grid` of proof/extract_algebra.rs: included by `include!` so the
// kernels stay in the `algebra` module with unchanged paths (Charon names, WebfoldMath.lean).
/// Grid length (`MoliSpec.Grid.lenFields`, CSS Grid 7.2.1): a length is itself; a percentage
/// (`pct`, in millionths of its basis) of a definite basis is that part of it, rounded down to a
/// unit; a percentage of an indefinite basis is unresolved (`false`). Production keeps `basis` and
/// `value` below 2^32, so the product fits `u64`.
#[inline]
pub fn grid_len(pct: bool, value: u64, definite: bool, basis: u64) -> (bool, u64) {
    if pct {
        if definite {
            (true, basis * value / 1_000_000)
        } else {
            (false, 0)
        }
    } else {
        (true, value)
    }
}

/// Initial sizes of a track (`MoliSpec.Grid.initFields`, CSS Grid 12.4). A breadth code is `0`
/// fixed, `1` auto, `2` min-content, `3` max-content, `4` flexible (any other reads as auto). A
/// fixed minimum gives the base size; a fixed maximum gives a finite growth limit, raised to the
/// base size if below it; any other maximum gives an infinite one `(base, false, 0)`.
#[inline]
pub fn grid_track_init(min_kind: u8, min_val: u64, max_kind: u8, max_val: u64) -> (u64, bool, u64) {
    let base = if min_kind == 0 { min_val } else { 0 };
    if max_kind == 0 {
        let limit = if base <= max_val { max_val } else { base };
        (base, true, limit)
    } else {
        (base, false, 0)
    }
}

/// One item's contributions applied to a track (`MoliSpec.Grid.contributeFields`, CSS Grid 12.5
/// steps 2 and 4). The base size takes the minimum contribution (min-content or max-content for
/// those minimums, the minimum contribution for `auto` and flexible minimums), and the growth limit
/// takes the min-content (`min-content` maximum) or max-content contribution (`auto` and
/// `max-content` maximums), with an infinite limit becoming finite; the limit is then raised to the
/// base size. Fixed and flexible maximums leave the limit unchanged.
#[inline]
pub fn grid_track_contribute(
    min_kind: u8,
    max_kind: u8,
    base: u64,
    has_limit: bool,
    limit: u64,
    minimum: u64,
    min_c: u64,
    max_c: u64,
) -> (u64, bool, u64) {
    let b = if min_kind == 0 {
        base
    } else if min_kind == 2 {
        grid_max(base, min_c)
    } else if min_kind == 3 {
        grid_max(base, max_c)
    } else {
        grid_max(base, minimum)
    };
    let (lim_has, lim) = if max_kind == 0 || max_kind == 4 {
        (has_limit, limit)
    } else {
        let c = if max_kind == 2 { min_c } else { max_c };
        if has_limit {
            (true, grid_max(limit, c))
        } else {
            (true, c)
        }
    };
    if lim_has {
        (b, true, grid_max(b, lim))
    } else {
        (b, false, 0)
    }
}

/// Growth limit after 12.5 step 5 (`MoliSpec.Grid.limitFields`): a finite limit, or the base size
/// when the limit is infinite.
#[inline]
pub fn grid_track_limit(base: u64, has_limit: bool, limit: u64) -> u64 {
    if has_limit {
        limit
    } else {
        base
    }
}

/// Free space left for the flexible tracks (`MoliSpec.Grid.leftoverOf`, CSS Grid 12.7.1 step 1):
/// the space to fill less the used space, floored at zero.
#[inline]
pub fn grid_fr_leftover(space: u64, used: u64) -> u64 {
    if used <= space {
        space - used
    } else {
        0
    }
}

/// Divisor of the hypothetical fr size (`MoliSpec.Grid.frTotal`, CSS Grid 12.7.1): the flex
/// factor sum, floored at one `1fr` (`1_000_000` millionths).
#[inline]
pub fn grid_fr_total(flex_sum: u64) -> u64 {
    if flex_sum < 1_000_000 {
        1_000_000
    } else {
        flex_sum
    }
}

/// Whether a flexible track violates 12.7.1 step 4 (`MoliSpec.Grid.violatesOf`): an unfrozen
/// track whose share at the hypothetical fr size, `leftover * flex / total`, is below its base
/// size.
#[inline]
pub fn grid_fr_violates(leftover: u32, total: u32, base: u32, flex: u32, frozen: bool) -> bool {
    if frozen {
        false
    } else {
        (leftover as u64) * (flex as u64) < (base as u64) * (total as u64)
    }
}

/// Used size of one track in 12.7 (`MoliSpec.Grid.frSizeOf`): an inflexible (frozen) track keeps
/// its base size; a flexible one takes the larger of its base size and its share `share`.
#[inline]
pub fn grid_fr_size(frozen: bool, base: u64, share: u64) -> u64 {
    if frozen {
        base
    } else if base <= share {
        share
    } else {
        base
    }
}

/// Comparison of two ratios `n1 / d1 <= n2 / d2` (`MoliSpec.Grid.ratioLe`), by cross products
/// (used by the indefinite free space of 12.7). Both denominators are positive in production.
#[inline]
pub fn grid_ratio_le(n1: u32, d1: u32, n2: u32, d2: u32) -> bool {
    (n1 as u64) * (d2 as u64) <= (n2 as u64) * (d1 as u64)
}

/// Used size of a flexible track at the flex fraction `n / d` (`MoliSpec.Grid.frApply`, CSS Grid
/// 12.7 with an indefinite free space): its share `(n * flex + d / 2) / d` rounded to the nearest
/// unit, or its base size if that is larger. `d` is positive.
#[inline]
pub fn grid_fr_apply(base: u64, n: u32, d: u32, flex: u32) -> u64 {
    let share = ((n as u64) * (flex as u64) + (d as u64) / 2) / (d as u64);
    if base <= share {
        share
    } else {
        base
    }
}

/// Start of the next track (`MoliSpec.Grid.nextStart`, CSS Grid 11.1): one track size and one
/// gutter after the start of the track before.
#[inline]
pub fn grid_next_start(start: u64, size: u64, gap: u64) -> u64 {
    start + size + gap
}

/// Size of a grid area spanning `n` tracks whose sizes sum to `sum` (`MoliSpec.Grid.spanSizeOf`,
/// CSS Grid 12.1): the sizes and the `n - 1` gutters between them; a span below one is read as one.
#[inline]
pub fn grid_span_size(sum: u64, n: u32, gap: u64) -> u64 {
    let m = if n == 0 { 0 } else { (n - 1) as u64 };
    sum + m * gap
}

/// Number of repetitions of an `auto-fill` or `auto-fit` track list (`MoliSpec.Grid.autoRepeat`,
/// CSS Grid 7.2.3.2): the largest `k` with `base + k * unit <= avail + gap`, and one when none
/// fits or the unit is empty.
#[inline]
pub fn grid_auto_repeat(avail: u64, gap: u64, base: u64, unit: u64) -> u64 {
    if unit == 0 {
        1
    } else {
        let room = if base <= avail + gap {
            avail + gap - base
        } else {
            0
        };
        let k = room / unit;
        if k == 0 {
            1
        } else {
            k
        }
    }
}

/// A resolved grid line (`MoliSpec.Grid.lineFields`, CSS Grid 8.3): `k` counts from the explicit
/// grid's start edge (`neg` false) or its end edge (`neg` true), with `origin` implicit lines
/// before the explicit grid and `lines` explicit lines. Returns whether the line resolves, and its
/// index. Line `0` never resolves.
#[inline]
pub fn grid_line(origin: u32, lines: u32, neg: bool, k: u32) -> (bool, u32) {
    if k == 0 {
        (false, 0)
    } else if neg {
        if k <= origin + lines {
            (true, origin + lines - k)
        } else {
            (false, 0)
        }
    } else {
        (true, origin + (k - 1))
    }
}

/// Placement of one item in one axis (`MoliSpec.Grid.placeFields`, CSS Grid 8.3.1). An edge code
/// is `1` a line (resolved index), `2` a span, and `0` (or any other) auto. Returns whether the
/// placement is definite, its start line and its span: two lines in the wrong order swap, equal
/// lines give a single track, a lone line spans one track, and a span takes the start from the
/// other line.
#[inline]
pub fn grid_axis_place(
    start_kind: u8,
    start_val: u32,
    end_kind: u8,
    end_val: u32,
) -> (bool, u32, u32) {
    if start_kind == 1 {
        if end_kind == 1 {
            if start_val < end_val {
                (true, start_val, end_val - start_val)
            } else if end_val < start_val {
                (true, end_val, start_val - end_val)
            } else {
                (true, start_val, 1)
            }
        } else if end_kind == 2 {
            let n = if end_val == 0 { 1 } else { end_val };
            (true, start_val, n)
        } else {
            (true, start_val, 1)
        }
    } else if start_kind == 2 {
        let n = if start_val == 0 { 1 } else { start_val };
        if end_kind == 1 {
            let st = if end_val > n { end_val - n } else { 0 };
            (true, st, n)
        } else {
            (false, 0, n)
        }
    } else if end_kind == 1 {
        let st = if end_val > 0 { end_val - 1 } else { 0 };
        (true, st, 1)
    } else if end_kind == 2 {
        let n = if end_val == 0 { 1 } else { end_val };
        (false, 0, n)
    } else {
        (false, 0, 1)
    }
}

/// Lines an item needs before line `0` (`MoliSpec.Grid.deficitFields`, CSS Grid 8.3.1): an
/// automatic start with an end line `b` needs `1 - b` lines when `b` is zero; a span with an end
/// line needs `span - b` when the span reaches before it. Other placements need none.
#[inline]
pub fn grid_axis_deficit(start_kind: u8, start_val: u32, end_kind: u8, end_val: u32) -> u32 {
    if start_kind == 1 {
        0
    } else if start_kind == 2 {
        if end_kind == 1 {
            let n = if start_val == 0 { 1 } else { start_val };
            if n > end_val {
                n - end_val
            } else {
                0
            }
        } else {
            0
        }
    } else if end_kind == 1 {
        if end_val == 0 {
            1
        } else {
            0
        }
    } else {
        0
    }
}

/// Whether two runs of lines share a track (`MoliSpec.Grid.meet`, CSS Grid 8.5): `[a, a + n)` and
/// `[b, b + m)` overlap.
#[inline]
pub fn grid_meet(a: u32, n: u32, b: u32, m: u32) -> bool {
    a < b + m && b < a + n
}

/// Whether a column span fits the implicit grid (`MoliSpec.Grid.fitsCols`, CSS Grid 8.5 step 4):
/// the span starting at `c` with `n` tracks ends at or before `cols`.
#[inline]
pub fn grid_fits(c: u32, n: u32, cols: u32) -> bool {
    c + n <= cols
}

/// Column where the search starts in row `r` (`MoliSpec.Grid.rowFrom`, CSS Grid 8.5 step 4): the
/// cursor's column in the cursor's row `r0`, and the start-most column line in every other row.
#[inline]
pub fn grid_row_from(r0: u32, c0: u32, r: u32) -> u32 {
    if r == r0 {
        c0
    } else {
        0
    }
}

/// Row an item locked to a column starts in (`MoliSpec.Grid.lockedStart`, CSS Grid 8.5 step 2):
/// the next row when the cursor's column `cs` is before the item's column `c`, else row `r`.
#[inline]
pub fn grid_locked_start(cs: u32, r: u32, c: u32) -> u32 {
    if cs < c {
        r + 1
    } else {
        r
    }
}

/// The larger of two sizes (`MoliSpec.Grid.maxN`).
#[inline]
pub fn grid_max(a: u64, b: u64) -> u64 {
    if a <= b {
        b
    } else {
        a
    }
}

/// Alignment mode of an item's `*-self` (`MoliSpec.Grid.selfMode`, CSS Box Alignment 6.1 and 6.2):
/// `auto` (`0`) takes the container's `*-items` mode, and `normal` (`1`) when that is `auto` too.
#[inline]
pub fn grid_self_mode(self_code: u8, items_code: u8) -> u8 {
    if self_code == 0 {
        if items_code == 0 {
            1
        } else {
            items_code
        }
    } else {
        self_code
    }
}

/// Whether an item is stretched to its area (`MoliSpec.Grid.stretches`, CSS Box Alignment 6.1 and
/// CSS Grid 6.6): its size is `auto` and the mode is `stretch` (`2`), or `normal` (`1`) on an item
/// without a preferred aspect ratio.
#[inline]
pub fn grid_stretches(mode: u8, auto_size: bool, ratio: bool) -> bool {
    if auto_size {
        mode == 2 || (mode == 1 && !ratio)
    } else {
        false
    }
}

/// Offset of an item in its area (`MoliSpec.Grid.alignOffset`, CSS Box Alignment 4.4, 6.1 to 6.3):
/// `(before, magnitude)` where `before` marks an offset toward the start. Zero for `start` (`3`),
/// `stretch` and `normal`; the free space for `end` (`4`); half of it, rounded toward zero, for
/// `center` (`5`). A safe alignment (`safe`) of an overflowing item is `start`.
#[inline]
pub fn grid_align_offset(mode: u8, safe: bool, area: u64, size: u64) -> (bool, u64) {
    let over = area < size;
    let d = if over { size - area } else { area - size };
    if safe && over {
        (false, 0)
    } else if mode == 4 {
        (over, d)
    } else if mode == 5 {
        (over, d / 2)
    } else {
        (false, 0)
    }
}
