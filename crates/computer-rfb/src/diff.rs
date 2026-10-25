//! Finding the changed 64x64 tiles of a captured region.
//!
//! The captured pixels are compared with the shadow copy of what the client already has, a row at
//! a time and eight bytes (two pixels) per step, ignoring the unused fourth byte of each pixel.
//! A tile stops being compared at its first differing row. Changed tiles are copied into the shadow
//! with plain row copies, and horizontally adjacent changed tiles are returned as one rectangle.

use crate::types::Rect;
use crate::zrle::TILE;

/// Two pixels of `B, G, R, X`: the mask drops both `X` bytes.
const TWO_PIXELS: u64 = 0x00ff_ffff_00ff_ffff;
/// One pixel.
const ONE_PIXEL: u32 = 0x00ff_ffff;

#[inline]
fn le64(c: &[u8]) -> u64 {
    u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]])
}

#[inline]
fn le32(c: &[u8]) -> u32 {
    u32::from_le_bytes([c[0], c[1], c[2], c[3]])
}

/// True when two rows of `B, G, R, X` pixels are equal in `B, G, R`. Both must be the same length,
/// a multiple of four.
pub(crate) fn rows_equal(a: &[u8], b: &[u8]) -> bool {
    let mut x = a.chunks_exact(8);
    let mut y = b.chunks_exact(8);
    let mut acc = 0u64;
    for (p, q) in x.by_ref().zip(y.by_ref()) {
        acc |= (le64(p) ^ le64(q)) & TWO_PIXELS;
    }
    if acc != 0 {
        return false;
    }
    let (p, q) = (x.remainder(), y.remainder());
    p.len() < 4 || q.len() < 4 || (le32(p) ^ le32(q)) & ONE_PIXEL == 0
}

/// Compares `pixels` (the tight pixels of `region`) with `shadow` (the whole framebuffer, rows of
/// `fb_stride` bytes), updates the shadow where they differ, and appends the changed rectangles to
/// `out`. With `force` every tile of the region counts as changed.
pub(crate) fn diff_region(
    shadow: &mut [u8],
    fb_stride: usize,
    region: Rect,
    pixels: &[u8],
    force: bool,
    out: &mut Vec<Rect>,
) {
    let rstride = usize::from(region.w) * 4;
    let first_row = usize::from(region.y) / TILE;
    let last_row = (region.bottom() as usize).div_ceil(TILE);
    let first_col = usize::from(region.x) / TILE;
    let last_col = (region.right() as usize).div_ceil(TILE);
    for ty in first_row..last_row {
        let mut run: Option<Rect> = None;
        for tx in first_col..last_col {
            let tile = Rect {
                x: (tx * TILE) as u16,
                y: (ty * TILE) as u16,
                w: TILE as u16,
                h: TILE as u16,
            }
            .intersect(&region);
            if tile.is_empty() {
                continue;
            }
            let n = usize::from(tile.w) * 4;
            let spans = |row: usize| {
                let sy = usize::from(tile.y) + row;
                let s0 = sy * fb_stride + usize::from(tile.x) * 4;
                let r0 = (sy - usize::from(region.y)) * rstride
                    + (usize::from(tile.x) - usize::from(region.x)) * 4;
                (s0, r0)
            };
            let mut changed = force;
            if !changed {
                for row in 0..usize::from(tile.h) {
                    let (s0, r0) = spans(row);
                    if let (Some(new), Some(old)) = (pixels.get(r0..r0 + n), shadow.get(s0..s0 + n))
                    {
                        if !rows_equal(new, old) {
                            changed = true;
                            break;
                        }
                    }
                }
            }
            if changed {
                for row in 0..usize::from(tile.h) {
                    let (s0, r0) = spans(row);
                    if let (Some(new), Some(old)) =
                        (pixels.get(r0..r0 + n), shadow.get_mut(s0..s0 + n))
                    {
                        old.copy_from_slice(new);
                    }
                }
                run = Some(match run {
                    Some(r) => r.union(&tile),
                    None => tile,
                });
            } else if let Some(r) = run.take() {
                out.push(r);
            }
        }
        if let Some(r) = run.take() {
            out.push(r);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn xorshift(s: &mut u64) -> u64 {
        *s ^= *s << 13;
        *s ^= *s >> 7;
        *s ^= *s << 17;
        *s
    }

    #[test]
    fn rows_equal_ignores_only_the_fourth_byte() {
        let mut s = 99u64;
        for len_px in [0usize, 1, 2, 3, 4, 5, 7, 8, 63, 64] {
            let a: Vec<u8> = (0..len_px * 4).map(|_| xorshift(&mut s) as u8).collect();
            assert!(rows_equal(&a, &a));
            // Different padding bytes: still equal.
            let mut b = a.clone();
            for p in b.chunks_exact_mut(4) {
                p[3] = !p[3];
            }
            assert!(rows_equal(&a, &b), "padding must be ignored ({len_px} px)");
            // A change in any colour byte of any pixel: not equal.
            for i in 0..len_px * 4 {
                if i % 4 == 3 {
                    continue;
                }
                let mut c = a.clone();
                c[i] ^= 1;
                assert!(!rows_equal(&a, &c), "byte {i} of {len_px} px");
            }
        }
    }

    /// The obvious per-pixel version of `diff_region`, as the oracle.
    fn naive(
        shadow: &mut [u8],
        fb_stride: usize,
        region: Rect,
        pixels: &[u8],
        force: bool,
    ) -> Vec<Rect> {
        let rstride = usize::from(region.w) * 4;
        let mut out = Vec::new();
        for ty in usize::from(region.y) / TILE..(region.bottom() as usize).div_ceil(TILE) {
            let mut run: Option<Rect> = None;
            for tx in usize::from(region.x) / TILE..(region.right() as usize).div_ceil(TILE) {
                let tile = Rect {
                    x: (tx * TILE) as u16,
                    y: (ty * TILE) as u16,
                    w: TILE as u16,
                    h: TILE as u16,
                }
                .intersect(&region);
                if tile.is_empty() {
                    continue;
                }
                let mut changed = force;
                for y in 0..usize::from(tile.h) {
                    for x in 0..usize::from(tile.w) {
                        let sy = usize::from(tile.y) + y;
                        let sx = usize::from(tile.x) + x;
                        let s = sy * fb_stride + sx * 4;
                        let r = (sy - usize::from(region.y)) * rstride
                            + (sx - usize::from(region.x)) * 4;
                        if pixels[r..r + 3] != shadow[s..s + 3] {
                            changed = true;
                        }
                    }
                }
                if changed {
                    for y in 0..usize::from(tile.h) {
                        for x in 0..usize::from(tile.w) {
                            let sy = usize::from(tile.y) + y;
                            let sx = usize::from(tile.x) + x;
                            let s = sy * fb_stride + sx * 4;
                            let r = (sy - usize::from(region.y)) * rstride
                                + (sx - usize::from(region.x)) * 4;
                            shadow[s..s + 4].copy_from_slice(&pixels[r..r + 4]);
                        }
                    }
                    run = Some(run.map_or(tile, |r| r.union(&tile)));
                } else if let Some(r) = run.take() {
                    out.push(r);
                }
            }
            if let Some(r) = run.take() {
                out.push(r);
            }
        }
        out
    }

    #[test]
    fn matches_the_per_pixel_oracle_on_random_changes() {
        let (w, h) = (200u16, 150u16);
        let stride = usize::from(w) * 4;
        let mut s = 7u64;
        for round in 0..60usize {
            let base: Vec<u8> = (0..usize::from(w) * usize::from(h) * 4)
                .map(|_| xorshift(&mut s) as u8)
                .collect();
            let mut sh_a = base.clone();
            let mut sh_b = base.clone();
            // A random region, and pixels that equal the shadow except for a few edits.
            let rx = (xorshift(&mut s) % 150) as u16;
            let ry = (xorshift(&mut s) % 100) as u16;
            let region = Rect {
                x: rx,
                y: ry,
                w: (xorshift(&mut s) % u64::from(w - rx - 1) + 1) as u16,
                h: (xorshift(&mut s) % u64::from(h - ry - 1) + 1) as u16,
            };
            let mut px = Vec::new();
            for y in region.y..region.y + region.h {
                let o = usize::from(y) * stride + usize::from(region.x) * 4;
                px.extend_from_slice(&base[o..o + usize::from(region.w) * 4]);
            }
            for _ in 0..(round % 7) {
                let i = (xorshift(&mut s) as usize) % px.len();
                px[i] ^= 0x10;
            }
            for p in px.chunks_exact_mut(4) {
                p[3] = xorshift(&mut s) as u8; // noisy padding
            }
            let force = round.is_multiple_of(11);
            let mut got = Vec::new();
            diff_region(&mut sh_a, stride, region, &px, force, &mut got);
            let want = naive(&mut sh_b, stride, region, &px, force);
            assert_eq!(got, want, "round {round}, region {region:?}");
            // The shadows agree on every colour byte.
            for (a, b) in sh_a.chunks_exact(4).zip(sh_b.chunks_exact(4)) {
                assert_eq!(a[..3], b[..3]);
            }
        }
    }
}
