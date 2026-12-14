//! Facts derived from the element facts and the two viewports: tap targets, small text, fixed
//! overlays, hidden text, images, the LCP candidate, title and description widths, viewport meta.

use super::elements::{subtree_text_chars, Views};
use super::tree::{collapsed_text, descendants, is_link};
use super::{Dims, ElementFact, HiddenTextFact, ImageBoxFact, LargestFact, OverlayFact, Rect};
use crate::css::computed::ComputedStyle;
use crate::css::parse_length_px;
use crate::dom::Document;
use crate::render::FontBook;

/// Tap-target side length a touch target needs at mobile, in CSS px.
const TAP_MIN: i64 = 48;
/// Distance under which two targets count as crowded, in CSS px.
const TAP_GAP: f64 = 8.0;
/// Targets considered for the pair check.
const MAX_PAIR_TARGETS: usize = 500;
/// Elements of text under this many px at mobile are small.
const SMALL_TEXT_PX: f64 = 12.0;
/// Text indented this far to the left (or more) is off-screen.
const OFFSCREEN_INDENT_PX: f64 = -1000.0;
/// Hidden text kept per entry, in characters.
const HIDDEN_TEXT_CHARS: usize = 500;

/// `(small targets, close pairs)` at the mobile viewport. Links and controls with a box.
pub(super) fn tap_targets(facts: &[ElementFact]) -> (Vec<String>, Vec<String>) {
    let targets: Vec<(&ElementFact, Rect)> = facts
        .iter()
        .filter(|f| f.is_link || f.is_control)
        .filter_map(|f| f.mobile.filter(|r| r.w > 0 && r.h > 0).map(|r| (f, r)))
        .collect();
    let small = targets
        .iter()
        .filter(|(_, r)| r.w < TAP_MIN || r.h < TAP_MIN)
        .map(|(f, r)| format!("{} ({}x{})", f.selector, r.w, r.h))
        .collect();
    let mut close = Vec::new();
    let capped = &targets[..targets.len().min(MAX_PAIR_TARGETS)];
    for (i, (fa, ra)) in capped.iter().enumerate() {
        for (fb, rb) in &capped[i + 1..] {
            if contains(*ra, *rb) || contains(*rb, *ra) {
                continue;
            }
            let gx = gap(ra.x, ra.w, rb.x, rb.w);
            let gy = gap(ra.y, ra.h, rb.y, rb.h);
            let dist = ((gx * gx + gy * gy) as f64).sqrt();
            if dist < TAP_GAP {
                close.push(format!(
                    "{} ~ {} (gap {:.0}px)",
                    fa.selector, fb.selector, dist
                ));
            }
        }
    }
    (small, close)
}

/// Distance between two intervals on one axis, 0 when they overlap.
fn gap(a: i64, aw: i64, b: i64, bw: i64) -> i64 {
    (b - (a + aw)).max(a - (b + bw)).max(0)
}

fn contains(outer: Rect, inner: Rect) -> bool {
    outer.x <= inner.x
        && outer.y <= inner.y
        && outer.x + outer.w >= inner.x + inner.w
        && outer.y + outer.h >= inner.y + inner.h
}

/// Text under `SMALL_TEXT_PX` at mobile, as `"selector (Npx)"`.
pub(super) fn small_text(facts: &[ElementFact]) -> Vec<String> {
    facts
        .iter()
        .filter(|f| f.text_chars > 0)
        .filter_map(|f| {
            let px = f.font_px_mobile?;
            (px < SMALL_TEXT_PX).then(|| format!("{} ({}px)", f.selector, px))
        })
        .collect()
}

/// Area of `r` inside the viewport `[0, vw] x [0, vh]`.
pub(super) fn clipped_area(r: Rect, vw: i64, vh: i64) -> i64 {
    let x0 = r.x.max(0);
    let y0 = r.y.max(0);
    let x1 = (r.x + r.w).min(vw);
    let y1 = (r.y + r.h).min(vh);
    (x1 - x0).max(0) * (y1 - y0).max(0)
}

/// True when the box touches the viewport, edges included, so a zero-size box at the top counts.
fn touches(r: Rect, vw: i64, vh: i64) -> bool {
    r.x < vw && r.y < vh && r.x + r.w >= 0 && r.y + r.h >= 0
}

/// Fixed and sticky elements with a mobile box, with their coverage of the mobile viewport.
pub(super) fn overlays(facts: &[ElementFact], vw: i64, vh: i64) -> Vec<OverlayFact> {
    let total = (vw * vh).max(1) as f64;
    facts
        .iter()
        .filter(|f| {
            f.position_mobile.as_deref().is_some_and(|p| {
                p.eq_ignore_ascii_case("fixed") || p.eq_ignore_ascii_case("sticky")
            })
        })
        .filter_map(|f| {
            let r = f.mobile?;
            Some(OverlayFact {
                selector: f.selector.clone(),
                viewport_coverage: clipped_area(r, vw, vh) as f64 / total,
            })
        })
        .collect()
}

/// Elements whose text is not shown. Walks the whole tree; descendants of a reported element are
/// not repeated. `head`, `script`, `style`, `template`, `noscript`, `title` and `meta` are skipped.
pub(super) fn hidden_text(v: &Views<'_>) -> Vec<HiddenTextFact> {
    const SKIP: [&str; 7] = [
        "head", "script", "style", "template", "noscript", "title", "meta",
    ];
    let mut out = Vec::new();
    let Some(root) = v.doc.document_element else {
        return out;
    };
    let mut stack = vec![root];
    let mut visited = 0usize;
    while let Some(idx) = stack.pop() {
        visited += 1;
        if visited > super::elements::MAX_TREE {
            break;
        }
        let tag = v.doc.elements[idx].tag_name.to_ascii_lowercase();
        if SKIP.contains(&tag.as_str()) {
            continue;
        }
        let mut reported = false;
        if let Some(reason) = hidden_reason(v, idx) {
            let chars = subtree_text_chars(v.doc, idx);
            if chars > 0 {
                let link_count = std::iter::once(idx)
                    .chain(descendants(v.doc, idx))
                    .filter(|&i| is_link(&v.doc.elements[i]))
                    .count();
                out.push(HiddenTextFact {
                    selector: crate::a11y::css_path(v.doc, idx),
                    reason: reason.to_string(),
                    chars,
                    text: collapsed_text(v.doc, idx, HIDDEN_TEXT_CHARS),
                    link_count,
                });
                reported = true;
            }
        }
        if !reported {
            stack.extend(super::sheets::child_elements(v.doc, idx));
        }
    }
    out
}

/// Why an element hides its text, when it does. Checked in a fixed order.
fn hidden_reason(v: &Views<'_>, idx: usize) -> Option<&'static str> {
    let cs = v.desk.style(idx);
    if cs.display_none() {
        return Some("display:none");
    }
    if cs.visibility_hidden() {
        return Some("visibility:hidden");
    }
    if cs.opacity() == 0.0 {
        return Some("opacity:0");
    }
    let px = cs.font_size_px();
    if px == 0.0 {
        return Some("font-size:0");
    }
    if let Some(indent) = cs.get("text-indent") {
        if parse_length_px(indent, px).is_some_and(|n| n <= OFFSCREEN_INDENT_PX) {
            return Some("text-indent off-screen");
        }
    }
    if super::elements::own_text_chars(v.doc, idx) == 0 {
        return None;
    }
    if let Some(r) = v.desk_rects.get(&idx) {
        if r.w == 0 || r.h == 0 {
            return Some("zero-size box");
        }
    }
    let (fg, bg) = v.colors_of(idx);
    (fg == bg).then_some("foreground equals background")
}

/// Whether CSS fixes the box's size: a length for both `width` and `height`, or an `aspect-ratio` other
/// than `auto` with either one.
fn css_sized(cs: &ComputedStyle) -> bool {
    let fixed = |prop: &str| {
        cs.get(prop)
            .is_some_and(|v| parse_length_px(v, cs.font_size_px()).is_some())
    };
    let (w, h) = (fixed("width"), fixed("height"));
    let ratio = cs
        .get("aspect-ratio")
        .is_some_and(|v| !v.trim().eq_ignore_ascii_case("auto"));
    (w && h) || (ratio && (w || h))
}

/// One entry per `<img>` and one per element with a CSS `background-image` URL, in document order, plus
/// the entries that touch either first viewport. `parents` is `tree::parent_map`.
pub(super) fn images(
    facts: &[ElementFact],
    v: &Views<'_>,
    parents: &[Option<usize>],
    dims: Dims,
    lh_rects: &(
        std::collections::HashMap<usize, Rect>,
        std::collections::HashMap<usize, Rect>,
    ),
) -> (Vec<ImageBoxFact>, Vec<ImageBoxFact>) {
    let mut all = Vec::new();
    let mut above = Vec::new();
    for f in facts {
        let el = &v.doc.elements[f.el_idx];
        let style = v.desk.style(f.el_idx);
        let base = ImageBoxFact {
            selector: f.selector.clone(),
            desktop: f.desktop,
            mobile: f.mobile,
            css_sized: css_sized(&style),
            lighthouse_mobile: lh_rects.0.get(&f.el_idx).copied(),
            lighthouse_desktop: lh_rects.1.get(&f.el_idx).copied(),
            object_fit: style.get("object-fit").map(str::to_string),
            image_rendering: style.get("image-rendering").map(str::to_string),
            position: style.get("position").map(str::to_string),
            aspect_ratio: style.get("aspect-ratio").map(str::to_string),
            in_viewport_desktop: f.desktop.is_some_and(|r| touches(r, dims.dw, dims.dh)),
            in_viewport_mobile: f.mobile.is_some_and(|r| touches(r, dims.mw, dims.mh)),
            snippet: f.snippet.clone(),
            ..ImageBoxFact::default()
        };
        if f.tag == "img" {
            let in_picture = parents
                .get(f.el_idx)
                .copied()
                .flatten()
                .and_then(|p| v.doc.elements.get(p))
                .is_some_and(|p| p.tag_name.eq_ignore_ascii_case("picture"));
            let fact = ImageBoxFact {
                src: f.src.clone(),
                has_width_height_attrs: ["width", "height"]
                    .iter()
                    .all(|a| el.attr(a).is_some_and(|s| !s.trim().is_empty())),
                loading_attr: el.attr("loading").map(str::to_string),
                fetchpriority_attr: el.attr("fetchpriority").map(str::to_string),
                alt: el.attr("alt").map(str::to_string),
                has_srcset: el.attr("srcset").is_some(),
                in_picture,
                ..base.clone()
            };
            push_entry(&mut all, &mut above, fact);
        }
        if let Some(bg) = &f.background_image {
            let fact = ImageBoxFact {
                src: Some(bg.clone()),
                is_css_background: true,
                ..base
            };
            push_entry(&mut all, &mut above, fact);
        }
    }
    (all, above)
}

fn push_entry(all: &mut Vec<ImageBoxFact>, above: &mut Vec<ImageBoxFact>, fact: ImageBoxFact) {
    if fact.in_viewport_desktop || fact.in_viewport_mobile {
        above.push(fact.clone());
    }
    all.push(fact);
}

/// The largest image or text block touching the viewport, by clipped area.
pub(super) fn largest(
    facts: &[ElementFact],
    mobile: bool,
    vw: i64,
    vh: i64,
) -> Option<LargestFact> {
    let mut best: Option<LargestFact> = None;
    for f in facts {
        let rect = if mobile { f.mobile } else { f.desktop };
        let Some(r) = rect else { continue };
        let kind = if f.tag == "img" {
            "image"
        } else if f.text_chars > 0 {
            "text"
        } else {
            continue;
        };
        let area = clipped_area(r, vw, vh);
        if area <= 0 || best.as_ref().is_some_and(|b| b.area >= area) {
            continue;
        }
        best = Some(LargestFact {
            kind: kind.to_string(),
            selector: f.selector.clone(),
            src: if kind == "image" { f.src.clone() } else { None },
            area,
            snippet: f.snippet.clone(),
        });
    }
    best
}

/// Pixel widths of the title at 20 px and the meta description at 14 px, in the bundled sans font.
pub(super) fn title_and_description(
    doc: &Document,
    book: Option<&FontBook>,
) -> (Option<f64>, Option<f64>) {
    let Some(book) = book else {
        return (None, None);
    };
    let face = book.resolve("sans-serif", 400, false);
    let measure = |text: &str, px: f32| f64::from(book.advance(face, px, text));
    let title = doc.title.trim();
    let title_px = (!title.is_empty()).then(|| measure(title, 20.0));
    let description = meta_content(doc, "description").filter(|d| !d.is_empty());
    let description_px = description.map(|d| measure(&d, 14.0));
    (title_px, description_px)
}

/// The trimmed `content` of the first `<meta name=...>` with this name (case-insensitive).
fn meta_content(doc: &Document, name: &str) -> Option<String> {
    doc.elements.iter().find_map(|el| {
        if !el.tag_name.eq_ignore_ascii_case("meta") {
            return None;
        }
        let n = el.attr("name")?;
        n.trim()
            .eq_ignore_ascii_case(name)
            .then(|| el.attr("content").unwrap_or("").trim().to_string())
    })
}

/// `(content, user-scalable disabled, maximum-scale)` of the first viewport meta. Reads the elements in
/// document order, so a meta later in the page than a `<body>` is still found.
pub(super) fn viewport_meta(
    doc: &Document,
    order: &[usize],
) -> (Option<String>, bool, Option<f32>) {
    let found = order.iter().find_map(|&i| {
        let el = &doc.elements[i];
        if !el.tag_name.eq_ignore_ascii_case("meta") {
            return None;
        }
        el.attr("name")
            .filter(|n| n.trim().eq_ignore_ascii_case("viewport"))
            .map(|_| el.attr("content").unwrap_or("").trim().to_string())
    });
    let Some(content) = found else {
        return (None, false, None);
    };
    let tokens: Vec<String> = content
        .split(',')
        .map(|t| t.trim().to_ascii_lowercase().replace(' ', ""))
        .collect();
    let no_zoom = tokens
        .iter()
        .any(|t| t == "user-scalable=no" || t == "user-scalable=0");
    let max_scale = tokens.iter().find_map(|t| {
        t.strip_prefix("maximum-scale=")
            .and_then(|v| v.parse::<f32>().ok())
    });
    (Some(content), no_zoom, max_scale)
}
