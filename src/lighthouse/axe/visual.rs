//! Accessibility rules, group `visual`. See `axe/mod.rs`.
//!
//! Colour contrast, links set apart from text only by colour, target size and video captions.

mod contrast;
mod link_text;
mod target;
#[cfg(test)]
mod tests;
mod video;

use super::RuleDef;

/// The rules of this group.
pub const RULES: &[RuleDef] = &[
    contrast::COLOR_CONTRAST,
    link_text::LINK_IN_TEXT_BLOCK,
    target::TARGET_SIZE,
    video::VIDEO_CAPTION,
];
