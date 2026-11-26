//! Rule `color-contrast`: text against the colour behind it, at WCAG 2.x's thresholds (4.5:1, or
//! 3:1 for large text). A backdrop that is an image or gradient, or a colour the cascade cannot
//! parse, is undecided rather than passed.

use crate::a11y::contrast_ratio;
use crate::css::{
    parse_css_color, parse_length_px, selector::natively_disabled, ComputedStyle, Rgba,
};
use crate::layout::Color;
use crate::lighthouse::axe::structure::util::{
    has_attr, has_own_text, node, parent_of, tag_of, text_of, undecided, verdict, View,
};
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};

pub(super) const COLOR_CONTRAST: RuleDef = RuleDef {
    id: "color-contrast",
    impact: "serious",
    tags: &[
        "cat.color",
        "wcag2aa",
        "wcag143",
        "TTv5",
        "TT13.c",
        "EN-301-549",
        "EN-9.1.4.3",
        "ACT",
        "RGAAv4",
        "RGAA-3.2.1",
    ],
    check: check_color_contrast,
};

pub(super) const COLOR_CONTRAST_ENHANCED: RuleDef = RuleDef {
    id: "color-contrast-enhanced",
    impact: "serious",
    tags: &["cat.color", "wcag2aaa", "wcag146", "ACT"],
    check: check_color_contrast_enhanced,
};

/// What the cascade says about one text element.
enum Resolved {
    Colours { fg: Rgba, bg: Rgba, large: bool },
    Unknown(&'static str),
}

/// Text colour and backdrop, composited as the page paints them: the element's own background and
/// its ancestors' backgrounds stacked over white, up to the first opaque layer, with `opacity`
/// applied along the chain.
fn resolve(view: &View<'_>, el: usize) -> Resolved {
    let doc = view.doc;
    let st = view.style(el);
    if st
        .get("color")
        .is_some_and(|v| parse_css_color(v).is_none())
    {
        return Resolved::Unknown("the text colour could not be parsed");
    }
    let mut layers: Vec<Rgba> = Vec::new();
    let mut image = false;
    let mut cur = Some(el);
    while let Some(i) = cur {
        let s = view.style(i);
        if s.get("background-color")
            .is_some_and(|v| parse_css_color(v).is_none())
        {
            return Resolved::Unknown("a background colour could not be parsed");
        }
        if s.has_background_image() {
            image = true;
        }
        let bg = s.background_color();
        if !bg.is_transparent() {
            layers.push(bg.with_alpha_scaled(s.opacity()));
            if bg.is_opaque() && s.opacity() >= 0.999 {
                break;
            }
        }
        cur = parent_of(doc, i);
    }
    if image {
        return Resolved::Unknown("the background is an image or gradient");
    }
    let mut opacity = 1.0f32;
    let mut cur = Some(el);
    while let Some(i) = cur {
        opacity *= view.style(i).opacity();
        cur = parent_of(doc, i);
    }
    let mut bg = Rgba::WHITE;
    for layer in layers.into_iter().rev() {
        bg = layer.over(bg);
    }
    let fg = st.color().with_alpha_scaled(opacity).over(bg);
    Resolved::Colours {
        fg,
        bg,
        large: st.is_large_text(),
    }
}

fn to_color(c: Rgba) -> Color {
    Color(c.r, c.g, c.b)
}

fn hex(c: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

/// The ratio axe reports: truncated to two decimals.
pub(super) fn ratio_of(fg: Rgba, bg: Rgba) -> f64 {
    let r = raw_ratio(fg, bg);
    (r * 100.0 + 1e-6).floor() / 100.0
}

/// The contrast ratio itself, as axe computes it.
fn raw_ratio(fg: Rgba, bg: Rgba) -> f64 {
    f64::from(contrast_ratio(to_color(fg), to_color(bg)))
}

/// The elements the contrast rules judge: the visible elements with text of their own.
fn text_candidates(view: &View<'_>) -> Vec<usize> {
    let doc = view.doc;
    view.visible_elements(|el| {
        !matches!(
            tag_of(doc, el).as_str(),
            "script" | "style" | "option" | "template" | "noscript" | "title"
        ) && has_own_text(doc, el)
            && !natively_disabled(doc, el)
    })
}

/// The user-agent widgets whose interior neither the cascade nor webfold's layout describes.
const UA_WIDGETS: &[&str] = &["button", "input", "select", "textarea", "meter", "progress"];

/// Why the colours behind this element's text cannot be decided, when they cannot.
///
/// axe decides the background behind a text from the *painted* text rectangles: the element that
/// paints the background must fully encompass them (its `elmPartiallyObscured` and `bgOverlap`
/// reviews). webfold's rules are given one box per element and no text rectangles, and two kinds
/// of element lay their text out in a way the cascade does not describe: a form control sizes and
/// places its content in the browser's own control layout, and a closed `details` keeps its
/// content in a slot. When the author sized the control, or the `details` is closed, the box the
/// text is painted in may not be the box webfold computed, so the colour the cascade resolves may
/// not be the colour behind the text. That is the fact webfold cannot compute, and the rule says
/// so instead of passing.
fn widget_text_undecided(view: &View<'_>, el: usize) -> Option<&'static str> {
    let doc = view.doc;
    let tag = tag_of(doc, el);
    if tag == "details" && !has_attr(doc, el, "open") {
        return Some(
            "the browser keeps a closed details element's content in a slot that webfold's cascade does not model, so the box painted behind this text cannot be determined",
        );
    }
    if !UA_WIDGETS.contains(&tag.as_str()) {
        return None;
    }
    // An auto-sized control grows to its text; one the author sized may not fit it.
    let style = view.style(el);
    let sized = ["width", "height"].iter().any(|prop| {
        style
            .get(prop)
            .is_some_and(|v| parse_length_px(v.trim(), 16.0).is_some())
    });
    sized.then_some(
        "webfold's layout does not model the interior of a form control, so a control the author sized may paint its text outside the box webfold computed, and the colour behind the text cannot be determined",
    )
}

fn check_color_contrast(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let candidates = text_candidates(&view);
    if candidates.is_empty() {
        return Outcome::NotApplicable;
    }
    let mut violations = Vec::new();
    let mut unknown = Vec::new();
    for el in candidates {
        if let Some(why) = widget_text_undecided(&view, el) {
            unknown.push(node(
                doc,
                el,
                &format!("The contrast cannot be decided because {why}."),
            ));
            continue;
        }
        match resolve(&view, el) {
            Resolved::Unknown(why) => unknown.push(node(
                doc,
                el,
                &format!("The contrast cannot be decided because {why}."),
            )),
            Resolved::Colours { fg, bg, large } => {
                let need = if large { 3.0 } else { 4.5 };
                let ratio = ratio_of(fg, bg);
                if ratio >= need {
                    continue;
                }
                // Axe leaves a one-character text undecided: a single glyph says little about its colour.
                if text_of(doc, el, None).chars().count() == 1 {
                    unknown.push(node(
                        doc,
                        el,
                        "The contrast of a single character is too short to judge.",
                    ));
                    continue;
                }
                violations.push(node(
                    doc,
                    el,
                    &format!(
                        "Text colour {} on background {} has a contrast ratio of {ratio:.2}:1; this text needs at least {need:.1}:1.",
                        hex(fg),
                        hex(bg)
                    ),
                ));
            }
        }
    }
    if !violations.is_empty() {
        verdict(violations)
    } else {
        undecided(unknown)
    }
}

/// Rule `color-contrast-enhanced`.
///
/// The rule asks the same contrast ratio the plain rule asks, against the AAA thresholds: 7:1
/// for normal text, 4.5:1 for large text. The facts it reads — the text colour, the colours
/// behind it, and the size and weight of the text — are the ones the plain rule reads, so the
/// same pages are undecided: a backdrop that is an image or a gradient, or a colour the cascade
/// cannot parse. axe reads two facts the port does not have: the colour of a text stroke and the
/// colour of a text shadow, either of which can make an otherwise faint text readable.
fn check_color_contrast_enhanced(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let candidates = text_candidates(&view);
    if candidates.is_empty() {
        return Outcome::NotApplicable;
    }
    let mut violations = Vec::new();
    let mut unknown = Vec::new();
    for el in candidates {
        if let Some(why) = widget_text_undecided(&view, el) {
            unknown.push(node(
                doc,
                el,
                &format!("The contrast cannot be decided because {why}."),
            ));
            continue;
        }
        match resolve(&view, el) {
            Resolved::Unknown(why) => unknown.push(node(
                doc,
                el,
                &format!("The contrast cannot be decided because {why}."),
            )),
            Resolved::Colours { fg, bg, large } => {
                let (expected, lowest) = if large { (4.5, 3.0) } else { (7.0, 4.5) };
                let ratio = raw_ratio(fg, bg);
                // axe leaves an element alone whose ratio is below the rule's own lowest
                // threshold: the check passes for a ratio that is out of the band it judges.
                if ratio < lowest || ratio > expected {
                    continue;
                }
                // Axe leaves a one-character text undecided: a single glyph says little about its
                // colour.
                if text_of(doc, el, None).chars().count() == 1 {
                    unknown.push(node(
                        doc,
                        el,
                        "The contrast of a single character is too short to judge.",
                    ));
                    continue;
                }
                violations.push(node(
                    doc,
                    el,
                    &format!(
                        "Text colour {} on background {} has a contrast ratio of {ratio:.2}:1; this text needs at least {expected:.1}:1.",
                        hex(fg),
                        hex(bg)
                    ),
                ));
            }
        }
    }
    if !violations.is_empty() {
        verdict(violations)
    } else {
        undecided(unknown)
    }
}

/// Font style that differs from normal (italic or oblique).
pub(super) fn is_slanted(s: &ComputedStyle) -> bool {
    s.get("font-style")
        .is_some_and(|v| !v.trim().eq_ignore_ascii_case("normal"))
}
