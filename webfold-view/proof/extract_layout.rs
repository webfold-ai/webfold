//! L1 layout fold's combining operation, extracted for Charon+Aeneas
//! (PLAN.md M2.4).
//!
//! Mirrors `proof/WebfoldViewLayout.lean`'s `combine`, decomposed into its
//! two independent scalar components (width, height) so each extracts and
//! proves as a plain scalar operation, matching webfold's own
//! `extract_algebra.rs` style. `src/l1_layout.rs` (M2.4) implements the
//! real fold using these exact functions.

#![no_std]

/// The width component of `combine`: the wider of the two extents.
#[inline]
pub fn combine_width(a_width: u32, b_width: u32) -> u32 {
    if a_width >= b_width {
        a_width
    } else {
        b_width
    }
}

/// The height component of `combine`: the two extents stacked.
#[inline]
pub fn combine_height(a_height: u32, b_height: u32) -> u32 {
    a_height.wrapping_add(b_height)
}
