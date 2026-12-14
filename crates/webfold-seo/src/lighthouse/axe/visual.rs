//! Accessibility rules, group `visual`. See `axe/mod.rs`.
//!
//! Colour contrast, links set apart from text only by colour, target size, video captions, and
//! the media, image-map and obsolete-element rules.

mod common;
mod contrast;
mod link_text;
mod maps;
mod media;
mod obsolete;
mod orientation;
mod spacing;
mod target;
#[cfg(test)]
mod tests;
mod video;

use super::RuleDef;

/// The rules of this group.
pub const RULES: &[RuleDef] = &[
    contrast::COLOR_CONTRAST,
    contrast::COLOR_CONTRAST_ENHANCED,
    link_text::LINK_IN_TEXT_BLOCK,
    target::TARGET_SIZE,
    video::VIDEO_CAPTION,
    maps::AREA_ALT,
    maps::SERVER_SIDE_IMAGE_MAP,
    media::AUDIO_CAPTION,
    media::NO_AUTOPLAY_AUDIO,
    obsolete::BLINK,
    obsolete::MARQUEE,
    orientation::CSS_ORIENTATION_LOCK,
    spacing::AVOID_INLINE_SPACING,
];
