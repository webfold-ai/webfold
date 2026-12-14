//! L1 layout fold: a commutative, associative combine over block extents
//! (`SPEC.md` §3.2; PLAN.md M2.4, Charon+Aeneas-verified).
//!
//! `combine_width`/`combine_height` below are byte-identical to
//! `proof/extract_layout.rs`, Charon+Aeneas-extracted into
//! `proof/WebfoldViewLayoutMath.lean` and proved commutative/associative in
//! `proof/WebfoldViewLayoutProofs.lean`. Keep the two files in sync: a
//! change to this arithmetic without a matching change to
//! `proof/extract_layout.rs` invalidates the proof's coverage of the real
//! Rust path (TRACEABILITY.md).

/// The width component of `combine`: the wider of the two extents.
#[inline]
fn combine_width(a_width: u32, b_width: u32) -> u32 {
    if a_width >= b_width {
        a_width
    } else {
        b_width
    }
}

/// The height component of `combine`: the two extents stacked.
#[inline]
fn combine_height(a_height: u32, b_height: u32) -> u32 {
    a_height.wrapping_add(b_height)
}

/// A laid-out block's content extent (`proof/WebfoldViewLayout.lean`'s
/// `Extent`, mirrored here as the real Rust type).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Extent {
    pub width: u32,
    pub height: u32,
}

/// The layout fold's combining operation: as wide as the wider of the two
/// extents, as tall as their stacked heights. Commutative and associative
/// (`proof/WebfoldViewLayoutProofs.lean`'s `combine_width_comm`/
/// `combine_width_assoc`/`combine_height_comm`/`combine_height_assoc`), so
/// [`fold_blocks`] below is order-independent.
pub fn combine(a: Extent, b: Extent) -> Extent {
    Extent {
        width: combine_width(a.width, b.width),
        height: combine_height(a.height, b.height),
    }
}

/// The identity extent: an empty block stream contributes nothing.
pub const ZERO: Extent = Extent {
    width: 0,
    height: 0,
};

/// Fold a stream of blocks left-to-right into their accumulated content
/// extent. Order-independent by construction: `combine` is a commutative
/// monoid, so any permutation of `blocks` folds to the same result
/// (`proof/WebfoldViewLayout.lean`'s `foldBlocks_perm_invariant`).
pub fn fold_blocks(blocks: &[Extent]) -> Extent {
    blocks.iter().fold(ZERO, |acc, &b| combine(acc, b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combine_is_commutative() {
        let a = Extent {
            width: 10,
            height: 3,
        };
        let b = Extent {
            width: 4,
            height: 7,
        };
        assert_eq!(combine(a, b), combine(b, a));
    }

    #[test]
    fn combine_is_associative() {
        let a = Extent {
            width: 5,
            height: 1,
        };
        let b = Extent {
            width: 9,
            height: 2,
        };
        let c = Extent {
            width: 3,
            height: 4,
        };
        assert_eq!(combine(combine(a, b), c), combine(a, combine(b, c)));
    }

    #[test]
    fn zero_is_the_identity() {
        let a = Extent {
            width: 7,
            height: 2,
        };
        assert_eq!(combine(ZERO, a), a);
        assert_eq!(combine(a, ZERO), a);
    }

    #[test]
    fn fold_blocks_is_order_independent() {
        let blocks = [
            Extent {
                width: 3,
                height: 1,
            },
            Extent {
                width: 9,
                height: 2,
            },
            Extent {
                width: 2,
                height: 5,
            },
        ];
        let forward = fold_blocks(&blocks);
        let mut reversed = blocks;
        reversed.reverse();
        let backward = fold_blocks(&reversed);
        assert_eq!(forward, backward);
        assert_eq!(
            forward,
            Extent {
                width: 9,
                height: 8
            }
        );
    }

    #[test]
    fn empty_fold_is_zero() {
        assert_eq!(fold_blocks(&[]), ZERO);
    }
}
