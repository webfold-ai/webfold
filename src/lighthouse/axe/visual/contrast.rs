//! Rule `color-contrast`: text against the colour behind it, at WCAG 2.x's thresholds (4.5:1, or
//! 3:1 for large text). A backdrop that is an image or gradient, or a colour the cascade cannot
//! parse, is undecided rather than passed.

use crate::a11y::contrast_ratio;
use crate::css::{parse_css_color, selector::natively_disabled, ComputedStyle, Rgba};
use crate::layout::Color;
use crate::lighthouse::axe::structure::util::{
    has_own_text, node, parent_of, tag_of, text_of, undecided, verdict, View,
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
    let r = f64::from(contrast_ratio(to_color(fg), to_color(bg)));
    (r * 100.0 + 1e-6).floor() / 100.0
}

fn check_color_contrast(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let candidates = view.visible_elements(|el| {
        !matches!(
            tag_of(doc, el).as_str(),
            "script" | "style" | "option" | "template" | "noscript" | "title"
        ) && has_own_text(doc, el)
            && !natively_disabled(doc, el)
    });
    if candidates.is_empty() {
        return Outcome::NotApplicable;
    }
    let mut violations = Vec::new();
    let mut unknown = Vec::new();
    for el in candidates {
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

/// Font style that differs from normal (italic or oblique).
pub(super) fn is_slanted(s: &ComputedStyle) -> bool {
    s.get("font-style")
        .is_some_and(|v| !v.trim().eq_ignore_ascii_case("normal"))
}
