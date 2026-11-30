//! Connected-component clustering of differing pixels into changed regions.

use serde::{Deserialize, Serialize};

/// A rectangular cluster of differing pixels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChangedRegion {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    /// Number of differing pixels inside the region (not the bounding-box area).
    pub pixels: usize,
    /// SSIM over the windows overlapping this region, when SSIM was requested.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssim: Option<f64>,
}

#[derive(Clone, Copy)]
struct Bbox {
    x0: u32,
    y0: u32,
    x1: u32, // inclusive
    y1: u32,
    pixels: usize,
}

impl Bbox {
    /// Chebyshev gap between two boxes: 0 when they touch or overlap-adjacent, i.e. the number
    /// of empty pixel columns/rows separating them (negative separations clamp to 0).
    fn gap(&self, o: &Bbox) -> u32 {
        let dx = if self.x1 < o.x0 {
            o.x0 - self.x1 - 1
        } else if o.x1 < self.x0 {
            self.x0 - o.x1 - 1
        } else {
            0
        };
        let dy = if self.y1 < o.y0 {
            o.y0 - self.y1 - 1
        } else if o.y1 < self.y0 {
            self.y0 - o.y1 - 1
        } else {
            0
        };
        dx.max(dy)
    }

    fn merge(&mut self, o: &Bbox) {
        self.x0 = self.x0.min(o.x0);
        self.y0 = self.y0.min(o.y0);
        self.x1 = self.x1.max(o.x1);
        self.y1 = self.y1.max(o.y1);
        self.pixels += o.pixels;
    }
}

/// Clusters the set pixels of `mask` (row-major, `w * h`) into regions.
///
/// Pixels are first grouped into 8-connected components. Components whose bounding boxes are
/// separated by at most `merge_distance` empty pixels are then merged, repeatedly, until
/// stable. `merge_distance = 0` therefore yields plain 8-connected components plus any
/// components whose boxes directly touch. The result is sorted by (y, x, h, w) so it is
/// deterministic.
pub fn cluster(mask: &[bool], w: u32, h: u32, merge_distance: u32) -> Vec<ChangedRegion> {
    let (wu, hu) = (w as usize, h as usize);
    debug_assert_eq!(mask.len(), wu * hu);
    let mut seen = vec![false; mask.len()];
    let mut boxes: Vec<Bbox> = Vec::new();
    let mut stack: Vec<(u32, u32)> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let i = y as usize * wu + x as usize;
            if !mask[i] || seen[i] {
                continue;
            }
            seen[i] = true;
            stack.push((x, y));
            let mut bb = Bbox {
                x0: x,
                y0: y,
                x1: x,
                y1: y,
                pixels: 0,
            };
            while let Some((cx, cy)) = stack.pop() {
                bb.pixels += 1;
                bb.x0 = bb.x0.min(cx);
                bb.x1 = bb.x1.max(cx);
                bb.y0 = bb.y0.min(cy);
                bb.y1 = bb.y1.max(cy);
                for ny in cy.saturating_sub(1)..=(cy + 1).min(h - 1) {
                    for nx in cx.saturating_sub(1)..=(cx + 1).min(w - 1) {
                        let ni = ny as usize * wu + nx as usize;
                        if mask[ni] && !seen[ni] {
                            seen[ni] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
            }
            boxes.push(bb);
        }
    }

    // Merge nearby boxes until stable. Boxes are kept sorted by x0 so the sweep can stop early.
    loop {
        boxes.sort_by_key(|b| (b.x0, b.y0, b.x1, b.y1));
        let mut merged_any = false;
        let mut out: Vec<Bbox> = Vec::with_capacity(boxes.len());
        let mut dead = vec![false; boxes.len()];
        for i in 0..boxes.len() {
            if dead[i] {
                continue;
            }
            let mut cur = boxes[i];
            let mut j = i + 1;
            while j < boxes.len() {
                // Sorted by x0: once a box starts further right than the merge reach, no later
                // box can be within the distance of `cur` along x.
                if boxes[j].x0 > cur.x1.saturating_add(merge_distance).saturating_add(1) {
                    break;
                }
                if !dead[j] && cur.gap(&boxes[j]) <= merge_distance {
                    cur.merge(&boxes[j]);
                    dead[j] = true;
                    merged_any = true;
                }
                j += 1;
            }
            out.push(cur);
        }
        boxes = out;
        if !merged_any {
            break;
        }
    }

    let mut regions: Vec<ChangedRegion> = boxes
        .into_iter()
        .map(|b| ChangedRegion {
            x: b.x0,
            y: b.y0,
            w: b.x1 - b.x0 + 1,
            h: b.y1 - b.y0 + 1,
            pixels: b.pixels,
            ssim: None,
        })
        .collect();
    regions.sort_by_key(|r| (r.y, r.x, r.h, r.w));
    regions
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mask_from(w: u32, h: u32, pts: &[(u32, u32)]) -> Vec<bool> {
        let mut m = vec![false; (w * h) as usize];
        for &(x, y) in pts {
            m[(y * w + x) as usize] = true;
        }
        m
    }

    #[test]
    fn empty_mask_has_no_regions() {
        assert!(cluster(&mask_from(5, 5, &[]), 5, 5, 3).is_empty());
    }

    #[test]
    fn separate_blobs_stay_separate_at_distance_zero() {
        let m = mask_from(20, 5, &[(1, 1), (2, 1), (10, 3)]);
        let r = cluster(&m, 20, 5, 0);
        assert_eq!(r.len(), 2);
        assert_eq!(
            (r[0].x, r[0].y, r[0].w, r[0].h, r[0].pixels),
            (1, 1, 2, 1, 2)
        );
        assert_eq!(
            (r[1].x, r[1].y, r[1].w, r[1].h, r[1].pixels),
            (10, 3, 1, 1, 1)
        );
    }

    #[test]
    fn diagonal_pixels_are_one_component() {
        let m = mask_from(5, 5, &[(1, 1), (2, 2), (3, 3)]);
        let r = cluster(&m, 5, 5, 0);
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].w, r[0].h, r[0].pixels), (3, 3, 3));
    }

    #[test]
    fn merge_distance_joins_blobs_exactly_at_the_gap() {
        // Two single pixels with 3 empty columns between them (x = 2 and x = 6).
        let m = mask_from(10, 3, &[(2, 1), (6, 1)]);
        assert_eq!(cluster(&m, 10, 3, 2).len(), 2, "gap 3 > distance 2");
        let joined = cluster(&m, 10, 3, 3);
        assert_eq!(joined.len(), 1, "gap 3 <= distance 3");
        assert_eq!((joined[0].x, joined[0].w, joined[0].pixels), (2, 5, 2));
    }

    #[test]
    fn merging_is_transitive_across_a_chain() {
        let m = mask_from(30, 1, &[(0, 0), (4, 0), (8, 0), (12, 0)]);
        let r = cluster(&m, 30, 1, 3);
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].x, r[0].w, r[0].pixels), (0, 13, 4));
    }

    #[test]
    fn output_is_deterministic_and_sorted() {
        let m = mask_from(30, 30, &[(25, 2), (3, 20), (4, 20), (12, 12)]);
        let a = cluster(&m, 30, 30, 0);
        let b = cluster(&m, 30, 30, 0);
        assert_eq!(a, b);
        let ys: Vec<u32> = a.iter().map(|r| r.y).collect();
        let mut sorted = ys.clone();
        sorted.sort();
        assert_eq!(ys, sorted);
    }
}
