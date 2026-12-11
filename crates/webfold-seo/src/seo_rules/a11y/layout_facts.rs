//! Findings from layout facts the engine does not judge: the focus outline a stylesheet removes,
//! reduced motion, small mobile tap targets, and link colour inside running text.

use super::wcag::capped;
use crate::seo::SignalSeverity;
use crate::seo_audit::{CrawledPage, Finding};
use crate::seo_probe::layoutfacts::{ElementFact, LayoutFacts, Rect};
use crate::seo_rules::finding;
use std::collections::{HashMap, HashSet};

pub(super) fn findings(l: &LayoutFacts, page: &CrawledPage) -> Vec<Finding> {
    let mut out = Vec::new();
    out.extend(focus_outline(l, page));
    out.extend(reduced_motion(l, page));
    out.extend(target_size(l, page));
    out.extend(tap_targets(l, page));
    out.extend(link_in_text(l, page));
    out
}

/// WCAG 2.5.8 target size, decided from the modelled mobile layout's element boxes. A link or
/// control under 24x24 CSS px passes when a 24 px circle centred on it meets no other target (the
/// spacing exception). The engine's own desktop reading of the same rule is not used: its boxes do
/// not match the layout the page renders at. The finding is advisory (`penalized: false`).
fn target_size(l: &LayoutFacts, page: &CrawledPage) -> Vec<Finding> {
    let found = sized_targets(l)
        .into_iter()
        .map(|(sel, r)| {
            finding(
                "accessibility",
                "A11Y_WCAG_TARGET_SIZE_MINIMUM",
                SignalSeverity::Warn,
                format!("WCAG 2.5.8 target size (modelled mobile layout at 390px): target `{sel}` is {}x{} CSS px and another target lies within its 24 px spacing circle. Source: webfold's layout model.", r.w, r.h),
                Some(&page.url),
                false,
            )
        })
        .collect();
    capped(found)
}

/// Minimum WCAG 2.5.8 target edge, in CSS px.
const TARGET_MIN: i64 = 24;

/// The targets that fail 2.5.8 in the mobile layout, as (selector, box).
fn sized_targets(l: &LayoutFacts) -> Vec<(String, Rect)> {
    let targets: Vec<(&str, Rect)> = l
        .elements
        .iter()
        .filter(|e| e.is_link || e.is_control)
        .filter_map(|e| {
            e.mobile
                .filter(|r| r.w > 0 && r.h > 0)
                .map(|r| (e.selector.as_str(), r))
        })
        .collect();
    let mut out = Vec::new();
    for (i, &(sel, r)) in targets.iter().enumerate() {
        if r.w >= TARGET_MIN && r.h >= TARGET_MIN {
            continue;
        }
        let cx = r.x as f64 + r.w as f64 / 2.0;
        let cy = r.y as f64 + r.h as f64 / 2.0;
        let crowded = targets
            .iter()
            .enumerate()
            .any(|(k, &(_, o))| k != i && circle_meets(cx, cy, TARGET_MIN as f64 / 2.0, o));
        if crowded {
            out.push((sel.to_string(), r));
        }
    }
    out
}

/// Whether a circle of `radius` around (cx, cy) meets the box `r`.
fn circle_meets(cx: f64, cy: f64, radius: f64, r: Rect) -> bool {
    let (x0, y0) = (r.x as f64, r.y as f64);
    let (x1, y1) = (x0 + r.w as f64, y0 + r.h as f64);
    let dx = (x0 - cx).max(0.0).max(cx - x1);
    let dy = (y0 - cy).max(0.0).max(cy - y1);
    dx * dx + dy * dy < radius * radius
}

/// The stylesheet removes the focus outline and adds no replacement, and the engine's
/// focus-visible rule raised nothing on the page. Advisory: a script may restore a focus style.
fn focus_outline(l: &LayoutFacts, page: &CrawledPage) -> Vec<Finding> {
    if l.a11y.iter().any(|f| f.rule == "focus-visible") {
        return Vec::new();
    }
    let found = l
        .css
        .focus_outline_removed
        .iter()
        .map(|sel| {
            finding(
                "accessibility",
                "A11Y_FOCUS_OUTLINE_REMOVED",
                SignalSeverity::Warn,
                format!("Stylesheet removes the focus outline on `{sel}` with no replacement focus style (WCAG 2.4.7). Advisory: a script may add one."),
                Some(&page.url),
                false,
            )
        })
        .collect();
    capped(found)
}

/// Animations or transitions with no `prefers-reduced-motion` query anywhere in the stylesheets.
fn reduced_motion(l: &LayoutFacts, page: &CrawledPage) -> Vec<Finding> {
    if !l.css.has_animation_or_transition || l.css.has_reduced_motion_query {
        return Vec::new();
    }
    vec![finding(
        "accessibility",
        "A11Y_REDUCED_MOTION",
        SignalSeverity::Warn,
        "Stylesheets declare animations or transitions but no prefers-reduced-motion query (WCAG 2.3.3, advisory: the facts cannot show which motion is essential).",
        Some(&page.url),
        false,
    )]
}

/// Links and controls under 48x48 CSS px in the mobile layout (a modelled layout). A selector that
/// already fails the 24 px target-size finding (`target_size`) is not repeated here.
fn tap_targets(l: &LayoutFacts, page: &CrawledPage) -> Vec<Finding> {
    let sized: HashSet<String> = sized_targets(l).into_iter().map(|(sel, _)| sel).collect();
    // A target that sits off the left edge of the mobile viewport (a skip link parked at
    // left:-999px until it takes focus) is not a tap target while it is hidden.
    let off_screen: HashSet<&str> = l
        .elements
        .iter()
        .filter(|e| e.mobile.is_some_and(|r| r.x + r.w <= 0))
        .map(|e| e.selector.as_str())
        .collect();
    let found = l
        .tap_targets_small_mobile
        .iter()
        .map(|entry| entry.rsplit_once(" (").map_or(entry.as_str(), |(sel, _)| sel))
        .filter(|sel| !sized.contains(*sel) && !off_screen.contains(sel))
        .map(|sel| {
            finding(
                "accessibility",
                "A11Y_TAP_TARGETS_SMALL",
                SignalSeverity::Warn,
                format!("Target `{sel}` is under 48x48 CSS px at the 390px mobile layout (modelled; advisory, WCAG 2.5.8 asks for 24x24)."),
                Some(&page.url),
                false,
            )
        })
        .collect();
    capped(found)
}

/// A link whose text colour is under 3:1 against the nearest text around it, on a page where a
/// stylesheet removes link underlines. Underline removal is recorded per page, not per link.
fn link_in_text(l: &LayoutFacts, page: &CrawledPage) -> Vec<Finding> {
    if !l.css.link_decoration_removed {
        return Vec::new();
    }
    let text: HashMap<&str, &ElementFact> = l
        .elements
        .iter()
        .filter(|e| !e.is_link && e.color.is_some())
        .map(|e| (e.selector.as_str(), e))
        .collect();
    let mut found = Vec::new();
    for link in l.elements.iter().filter(|e| e.is_link) {
        let Some(link_hex) = link.color.as_deref() else {
            continue;
        };
        let Some(around_hex) = surrounding_colour(&link.selector, &text) else {
            continue;
        };
        let (Some(a), Some(b)) = (parse_hex(link_hex), parse_hex(around_hex)) else {
            continue;
        };
        let ratio = contrast(a, b);
        if ratio < 3.0 {
            found.push(finding(
                "accessibility",
                "A11Y_LINK_IN_TEXT_BLOCK",
                SignalSeverity::Warn,
                format!(
                    "Link `{}` is {ratio:.2}:1 against the surrounding text colour {around_hex} (below 3:1) while a stylesheet removes link underlines, so the link is not distinguishable without colour (WCAG 1.4.1, advisory).",
                    link.selector
                ),
                Some(&page.url),
                false,
            ));
        }
    }
    capped(found)
}

/// Colour of the nearest ancestor (by selector path) that has its own non-link text.
fn surrounding_colour<'a>(
    selector: &str,
    text: &HashMap<&str, &'a ElementFact>,
) -> Option<&'a str> {
    let mut sel = selector;
    while let Some((parent, _)) = sel.rsplit_once(" > ") {
        if let Some(f) = text.get(parent) {
            return f.color.as_deref();
        }
        sel = parent;
    }
    None
}

/// `#rrggbb` as written by the layout facts.
/// A colour written as `#rgb`, `#rrggbb`, `rgb(r, g, b)` or one of a few named colours.
pub(super) fn parse_colour(s: &str) -> Option<[u8; 3]> {
    let s = s.trim().to_ascii_lowercase();
    if let Some(h) = s.strip_prefix('#') {
        if h.len() == 3 {
            let d = |i: usize| {
                u8::from_str_radix(h.get(i..i + 1)?, 16)
                    .ok()
                    .map(|v| v * 17)
            };
            return Some([d(0)?, d(1)?, d(2)?]);
        }
        return parse_hex(&s);
    }
    if let Some(args) = s.strip_prefix("rgb(").and_then(|r| r.strip_suffix(')')) {
        let parts: Vec<u8> = args
            .split(',')
            .filter_map(|p| p.trim().parse::<u8>().ok())
            .collect();
        return (parts.len() == 3).then(|| [parts[0], parts[1], parts[2]]);
    }
    Some(match s.as_str() {
        "white" => [255, 255, 255],
        "black" => [0, 0, 0],
        "red" => [255, 0, 0],
        "green" => [0, 128, 0],
        "blue" => [0, 0, 255],
        "gray" | "grey" => [128, 128, 128],
        "silver" => [192, 192, 192],
        "lightgray" | "lightgrey" => [211, 211, 211],
        "whitesmoke" => [245, 245, 245],
        _ => return None,
    })
}

fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let part = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    Some([part(0)?, part(2)?, part(4)?])
}

fn luminance(c: [u8; 3]) -> f64 {
    let ch = |v: u8| {
        let x = f64::from(v) / 255.0;
        if x <= 0.03928 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * ch(c[0]) + 0.7152 * ch(c[1]) + 0.0722 * ch(c[2])
}

/// WCAG contrast ratio of two colours.
pub(super) fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}
