//! Modelled Cumulative Layout Shift at the mobile viewport. The formula is in the module doc of
//! `crate::seo_probe::vitals`.

use crate::seo_probe::layoutfacts::{LayoutFacts, MOBILE_VIEWPORT};
use crate::seo_probe::linkscan::ImageFact;

/// Score added for each web-font family whose `font-display` gives no swap strategy.
pub(super) const FONT_SHIFT_CLS: f64 = 0.01;

/// The shift model's output for one page.
#[derive(Debug, Default)]
pub(super) struct Cls {
    pub score: f64,
    /// One line per contributor.
    pub sources: Vec<String>,
    /// Inputs that were missing, so their contribution is absent.
    pub notes: Vec<String>,
}

/// Score the images and web fonts of one page. `images` are the linkscan image facts of the crawl,
/// used for natural sizes.
pub(super) fn model(layout: &LayoutFacts, images: &[ImageFact]) -> Cls {
    let (vw, vh) = MOBILE_VIEWPORT;
    let vh_f = vh as f64;
    let mut out = Cls::default();
    for img in &layout.images {
        let Some(r) = img.mobile else {
            continue;
        };
        if r.y >= vh {
            continue;
        }
        // Reserved space: width and height attributes, or a laid-out height (only CSS can give one,
        // because the layout has no decoded image sizes).
        if img.has_width_height_attrs || r.h > 0 {
            continue;
        }
        let Some(src) = img.src.as_deref() else {
            out.notes.push(format!(
                "image at {} has no src: its shift is not modelled",
                img.selector
            ));
            continue;
        };
        let natural = images.iter().find(|i| i.url == src).and_then(|i| {
            match (i.natural_width, i.natural_height) {
                (Some(w), Some(h)) if w > 0 => Some((w, h)),
                _ => None,
            }
        });
        let Some((nat_w, nat_h)) = natural else {
            out.notes.push(format!(
                "{src}: natural size unknown, so its shift is not modelled"
            ));
            continue;
        };
        // The layout facts carry no container width, and an unsized image lays out 0 px wide (images
        // are not decoded there), so the rendered width is the mobile viewport width.
        let width = if r.w > 0 {
            r.w
        } else {
            out.notes.push(format!(
                "{src}: laid-out width is 0 px, so its natural size is scaled to the mobile viewport width of {vw} px"
            ));
            vw
        };
        let shift = f64::from(nat_h) * width as f64 / f64::from(nat_w);
        let top = r.y.max(0) as f64;
        let impact = ((vh_f - top) / vh_f).clamp(0.0, 1.0);
        let distance = (shift / vh_f).min(1.0);
        let score = impact * distance;
        out.score += score;
        out.sources.push(format!(
            "image {src} at y={} px, {width} px wide, no reserved space: content below moves {shift:.0} px (impact {impact:.3} x distance {distance:.3} = {score:.4})",
            r.y
        ));
    }
    // Content a script inserted after the served layout: one shift per inserted element, scored once.
    for shift in &layout.injected_shifts {
        out.score += shift.score;
        out.sources.push(format!(
            "injected content {} moves {} element(s) by up to {:.0} px (impact {:.3} x distance {:.3} = {:.4})",
            shift.inserted,
            shift.moved.len(),
            shift.max_move_px,
            shift.impact,
            shift.distance,
            shift.score
        ));
    }
    if let Some(note) = &layout.injected_note {
        out.notes.push(format!("script-inserted content: {note}"));
    }
    let mut families: Vec<&str> = Vec::new();
    for face in &layout.css.font_face {
        if face.src.is_none() {
            continue;
        }
        let swap = face.font_display.as_deref().is_some_and(|d| {
            matches!(
                d.trim().to_ascii_lowercase().as_str(),
                "swap" | "optional" | "fallback"
            )
        });
        if swap || families.contains(&face.family.as_str()) {
            continue;
        }
        families.push(&face.family);
    }
    for family in families {
        out.score += FONT_SHIFT_CLS;
        out.sources.push(format!(
            "web font \"{family}\" has no swap, optional or fallback font-display: +{FONT_SHIFT_CLS}"
        ));
    }
    out
}
