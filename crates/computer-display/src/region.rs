//! A small set of disjoint damage rectangles.
//!
//! The server used to keep one bounding box of everything that changed, so a blinking cursor and a
//! clock at opposite corners made it capture the whole screen. A [`Region`] keeps a few separate
//! rectangles instead, merging only those that overlap, touch, or are close enough that capturing
//! the gap costs less than a second capture. It is capped, and past the cap collapses to the
//! bounding box, so a hostile damage flood cannot make it grow.

use crate::types::Rect;

/// Most rectangles kept before the region collapses to its bounding box.
pub(crate) const MAX_RECTS: usize = 16;

/// Disjoint rectangles, in no particular order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Region {
    rects: Vec<Rect>,
}

/// True when `a` and `b` share a pixel or an edge.
fn touches(a: &Rect, b: &Rect) -> bool {
    u32::from(a.x) <= b.right()
        && u32::from(b.x) <= a.right()
        && u32::from(a.y) <= b.bottom()
        && u32::from(b.y) <= a.bottom()
}

/// Merge when they touch, or when the union is not much bigger than the two parts.
fn should_merge(a: &Rect, b: &Rect) -> bool {
    if touches(a, b) {
        return true;
    }
    let parts = a.area() + b.area();
    a.union(b).area() <= parts + parts / 2 + 256
}

impl Region {
    /// The rectangles.
    pub(crate) fn rects(&self) -> &[Rect] {
        &self.rects
    }

    /// Forgets everything.
    pub(crate) fn clear(&mut self) {
        self.rects.clear();
    }

    /// Adds `r` (empty rectangles are ignored), merging it with whatever it should merge with.
    pub(crate) fn add(&mut self, r: Rect) {
        if r.is_empty() {
            return;
        }
        let mut cur = r;
        // Absorbing a neighbour can make `cur` reach another one, so repeat until stable.
        while let Some(i) = self.rects.iter().position(|o| should_merge(&cur, o)) {
            cur = cur.union(&self.rects.swap_remove(i));
        }
        self.rects.push(cur);
        if self.rects.len() > MAX_RECTS {
            let all = self
                .rects
                .iter()
                .fold(Rect::default(), |acc, r| acc.union(r));
            self.rects.clear();
            self.rects.push(all);
        }
    }

    /// Forgets the rectangles that lie entirely inside `covered`.
    pub(crate) fn remove_inside(&mut self, covered: &Rect) {
        self.rects.retain(|r| r.intersect(covered) != *r);
    }

    /// The parts of the region inside `limit`, as rectangles (empty ones left out).
    pub(crate) fn clipped(&self, limit: &Rect) -> Vec<Rect> {
        self.rects
            .iter()
            .map(|r| r.intersect(limit))
            .filter(|r| !r.is_empty())
            .collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn r(x: u16, y: u16, w: u16, h: u16) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn far_apart_rectangles_stay_separate() {
        let mut g = Region::default();
        g.add(r(0, 0, 10, 10));
        g.add(r(600, 400, 10, 10));
        assert_eq!(g.rects().len(), 2);
    }

    #[test]
    fn overlapping_and_touching_rectangles_merge() {
        let mut g = Region::default();
        g.add(r(0, 0, 10, 10));
        g.add(r(5, 5, 10, 10));
        g.add(r(15, 0, 5, 5));
        assert_eq!(g.rects(), &[r(0, 0, 20, 15)]);
    }

    #[test]
    fn a_bridging_rectangle_merges_all_it_reaches() {
        let mut g = Region::default();
        g.add(r(0, 0, 10, 10));
        g.add(r(100, 0, 10, 10));
        g.add(r(0, 0, 110, 10));
        assert_eq!(g.rects(), &[r(0, 0, 110, 10)]);
    }

    #[test]
    fn rectangles_are_never_lost_or_overlapping() {
        // Pseudo-random rectangles: whatever the merging does, every added pixel stays covered and
        // the kept rectangles are pairwise disjoint (or collapsed to one box).
        let mut s = 0x1234_5678_9abc_def1u64;
        let mut next = move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        };
        for _ in 0..200 {
            let mut g = Region::default();
            let mut added = Vec::new();
            for _ in 0..(next() % 40) {
                let x = (next() % 600) as u16;
                let y = (next() % 400) as u16;
                let w = (next() % 40 + 1) as u16;
                let h = (next() % 40 + 1) as u16;
                let rect = r(x, y, w, h);
                added.push(rect);
                g.add(rect);
            }
            assert!(g.rects().len() <= MAX_RECTS);
            for a in &added {
                assert!(
                    g.rects().iter().any(|k| k.intersect(a) == *a),
                    "{a:?} is not covered by {:?}",
                    g.rects()
                );
            }
            for (i, a) in g.rects().iter().enumerate() {
                for b in &g.rects()[i + 1..] {
                    assert!(a.intersect(b).is_empty(), "{a:?} overlaps {b:?}");
                }
            }
        }
    }

    #[test]
    fn a_flood_collapses_to_the_bounding_box() {
        let mut g = Region::default();
        for i in 0..100u16 {
            g.add(r(i * 6, (i % 2) * 300, 2, 2));
        }
        assert!(g.rects().len() <= MAX_RECTS);
    }

    #[test]
    fn remove_inside_keeps_what_sticks_out() {
        let mut g = Region::default();
        g.add(r(0, 0, 10, 10));
        g.add(r(300, 300, 50, 50));
        g.remove_inside(&r(0, 0, 320, 320));
        assert_eq!(g.rects(), &[r(300, 300, 50, 50)]);
        assert_eq!(g.clipped(&r(0, 0, 320, 320)), vec![r(300, 300, 20, 20)]);
    }
}
