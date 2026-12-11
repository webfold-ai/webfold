//! Rule `avoid-inline-spacing`: text spacing set through a `style` attribute must be adjustable
//! with a custom stylesheet.

use crate::css::{parse_declaration_block, parse_length_px};
use crate::dom::Document;
use crate::lighthouse::axe::structure::util::{
    all_elements, attr, element_children, has_attr, has_own_text, node, undecided, verdict, View,
};
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};

/// The three spacing properties axe checks, and the smallest value each may take, as a multiple
/// of the font size.
const SPACING: [(&str, f64); 3] = [
    ("letter-spacing", 0.12),
    ("word-spacing", 0.16),
    ("line-height", 1.5),
];

pub(super) const AVOID_INLINE_SPACING: RuleDef = RuleDef {
    id: "avoid-inline-spacing",
    impact: "serious",
    tags: &[
        "cat.structure",
        "wcag21aa",
        "wcag1412",
        "EN-301-549",
        "EN-9.1.4.12",
        "ACT",
    ],
    check: check_avoid_inline_spacing,
};

/// What the spacing of one text container amounts to.
enum Value {
    /// The value, as a multiple of the container's font size.
    Number(f64),
    /// The value cannot be read, and the string says why.
    Unknown(String),
}

/// Rule `avoid-inline-spacing`.
///
/// The facts the rule reads are the `style` attribute of the element, the font size of the text
/// the spacing reaches, and the computed value of the property. All of them are readable, with
/// one exception: axe judges a line height only on text that runs over more than one line, and
/// the number of lines is not in the layout webfold has. So a `line-height` below 1.5 set with
/// `!important` is a review, and a `letter-spacing` or `word-spacing` below its minimum set with
/// `!important` is a violation.
fn check_avoid_inline_spacing(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let candidates: Vec<usize> = all_elements(doc)
        .into_iter()
        .filter(|&el| has_attr(doc, el, "style") && !view.visible_text(el).is_empty())
        .collect();
    if candidates.is_empty() {
        return Outcome::NotApplicable;
    }
    let mut violations = Vec::new();
    let mut reviews = Vec::new();
    for el in candidates {
        let decls = parse_declaration_block(&attr(doc, el, "style").unwrap_or_default());
        for (prop, min) in SPACING {
            let Some((value, important)) = declared_value(&decls, prop) else {
                continue;
            };
            if !important {
                continue;
            }
            let declared = value.trim().to_ascii_lowercase();
            // These do not set the value to important; they say to use the inherited one, which
            // the reader's stylesheet can still change.
            if matches!(
                declared.as_str(),
                "inherit" | "unset" | "revert" | "revert-layer"
            ) {
                continue;
            }
            if !is_kept(prop, &declared) {
                continue; // the browser drops the declaration, so the property is not set
            }
            let mut worst: Option<f64> = None;
            let mut unknown: Option<String> = None;
            for container in containers(&view, el, prop) {
                match relative_value(&view, el, container, prop, &declared) {
                    Value::Number(x) => worst = Some(worst.map_or(x, |w: f64| w.min(x))),
                    Value::Unknown(why) => {
                        unknown.get_or_insert(why);
                    }
                }
            }
            if let Some(why) = unknown {
                reviews.push(node(
                    doc,
                    el,
                    &format!("The {prop} in the style attribute cannot be read, so the spacing cannot be judged: {why}."),
                ));
                continue;
            }
            let Some(value) = worst else {
                continue; // no text takes its spacing from this element
            };
            if value >= min {
                continue;
            }
            if prop == "line-height" {
                reviews.push(node(
                    doc,
                    el,
                    "The line height is set in the style attribute with `!important` below 1.5, and whether the text runs over more than one line cannot be decided, so the spacing cannot be judged.",
                ));
            } else {
                violations.push(node(
                    doc,
                    el,
                    &format!(
                        "The {prop} is set in the style attribute with `!important` at {value:.2} of the font size; it must be at least {min:.2}, and a reader's stylesheet cannot raise it."
                    ),
                ));
            }
        }
    }
    if !violations.is_empty() {
        verdict(violations)
    } else {
        undecided(reviews)
    }
}

/// The last declaration of `prop` in a declaration list, with its importance. The last one wins,
/// as in CSS.
fn declared_value(decls: &[(String, String, bool)], prop: &str) -> Option<(String, bool)> {
    decls
        .iter()
        .filter(|(p, _, _)| p.eq_ignore_ascii_case(prop))
        .next_back()
        .map(|(_, v, important)| (v.clone(), *important))
}

/// Does the browser keep the declaration? A `letter-spacing` without a unit is not a length, so
/// the browser drops the declaration and the property is not set at all. A value written with a
/// variable or a function is kept, but webfold cannot read it.
fn is_kept(prop: &str, value: &str) -> bool {
    if value == "normal" {
        return true;
    }
    if value.contains("var(") || value.contains("calc(") {
        return true;
    }
    if prop == "line-height" {
        if let Some(pct) = value.strip_suffix('%') {
            return pct.trim().parse::<f64>().is_ok_and(|n| n.is_finite());
        }
        if let Ok(n) = value.parse::<f64>() {
            return n.is_finite();
        }
    }
    parse_length_px(value, 16.0).is_some()
}

/// The elements whose own text takes its spacing from `target`: the target and its descendants
/// with text of their own, stopping where the property is declared again.
fn containers(view: &View<'_>, target: usize, prop: &str) -> Vec<usize> {
    let mut out = Vec::new();
    collect_containers(view, target, target, prop, &mut out);
    out
}

fn collect_containers(view: &View<'_>, target: usize, el: usize, prop: &str, out: &mut Vec<usize>) {
    if has_own_text(view.doc, el) && !super::common::hidden_for_everyone(view, el) {
        if el != target {
            let here = view.style(el);
            let there = view.style(target);
            if here.get(prop) != there.get(prop) {
                // The text takes its spacing from somewhere else, and so does the text below it.
                return;
            }
        }
        out.push(el);
    }
    for child in element_children(view.doc, el) {
        if redeclares(view.doc, child, prop) {
            continue;
        }
        collect_containers(view, target, child, prop, out);
    }
}

/// Does the element declare the property in its own `style` attribute?
fn redeclares(doc: &Document, el: usize, prop: &str) -> bool {
    let Some(style) = attr(doc, el, "style") else {
        return false;
    };
    parse_declaration_block(&style)
        .into_iter()
        .any(|(p, v, _)| {
            p.eq_ignore_ascii_case(prop)
                && !matches!(
                    v.trim().to_ascii_lowercase().as_str(),
                    "" | "inherit" | "unset"
                )
        })
}

/// The spacing of one text container, as a multiple of that container's font size.
fn relative_value(
    view: &View<'_>,
    target: usize,
    container: usize,
    prop: &str,
    declared: &str,
) -> Value {
    let target_font = view.style(target).font_size_px();
    let container_font = view.style(container).font_size_px();
    if container_font <= 0.0 {
        return Value::Unknown("the font size of the text cannot be read".to_string());
    }
    if prop == "line-height" {
        if declared.eq_ignore_ascii_case("normal") {
            // The browser computes `normal` as the font size, which is 1.
            return Value::Number(1.0);
        }
        if let Some(pct) = declared.strip_suffix('%') {
            return match pct.trim().parse::<f64>() {
                Ok(n) if n.is_finite() => Value::Number(n / 100.0),
                _ => Value::Unknown(format!("`{declared}` is not a number")),
            };
        }
        if let Ok(n) = declared.parse::<f64>() {
            // A number is a multiple of the font size, not a length.
            return if n.is_finite() {
                Value::Number(n)
            } else {
                Value::Unknown(format!("`{declared}` is not a number"))
            };
        }
    }
    match parse_length_px(declared, target_font) {
        // axe rounds the ratio to two decimals before it compares it with the minimum.
        Some(px) => Value::Number(((px / container_font) * 100.0).round() / 100.0),
        None => Value::Unknown(format!("`{declared}` is not a length webfold can read")),
    }
}
