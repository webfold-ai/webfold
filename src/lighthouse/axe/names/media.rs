//! Text alternatives of images, SVG graphics, objects and frames, and the document title.

use super::helpers::{elements_with_generated_text, referenced_elements};
use crate::a11y::NameSource;
use crate::lighthouse::axe::aria::roles;
use crate::lighthouse::axe::aria::support::{
    elements, explicit_name, is_presentational, node, role_attr, screen_hidden, tag, Names, Tally,
};
use crate::lighthouse::axe::structure::util::{parent_of, View};
use crate::lighthouse::axe::{AxeCx, Outcome};

/// `image-alt`: an `img` needs an `alt` attribute (empty for a decorative image) and an alt that
/// is not only whitespace; without `alt`, an explicit name must exist.
pub(crate) fn image_alt(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        if tag(cx.doc, el) != "img"
            || screen_hidden(&nc, cx.doc, el)
            || is_presentational(cx.doc, el)
        {
            continue;
        }
        t.select();
        match e.attr("alt") {
            Some(alt) if alt.is_empty() => {}
            Some(alt) if alt.trim().is_empty() => t.fail(node(
                cx.doc,
                el,
                "The image's alt is only whitespace; use an empty alt for a decorative image or a real description.",
            )),
            Some(_) => {}
            None if explicit_name(&nc, cx.doc, el) => {}
            None => t.fail(node(
                cx.doc,
                el,
                "The image has no alt attribute; add alt text that describes it, or alt=\"\" if it is decorative.",
            )),
        }
    }
    t.finish()
}

/// `role-img-alt`: an element with `role="img"` or `role="image"` needs alternative text.
///
/// The facts this rule reads are the `role` attribute, the element's tag and namespace, and the
/// three naming routes axe accepts (`aria-label`, an `aria-labelledby` that resolves to text,
/// and a `title`). All of them are computable, so the rule is undecided only when the name may
/// come from text CSS generates on an `aria-labelledby` reference, which webfold cannot compute.
pub(crate) fn role_img_alt(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let generated = elements_with_generated_text(cx.doc, cx.sheet);
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        let raw = e.attr("role").unwrap_or("");
        if !raw
            .split_whitespace()
            .any(|tok| tok == "img" || tok == "image")
        {
            continue;
        }
        // axe's selector: `:is([role='img'], [role='image']):not(img, area, input, object)`.
        if matches!(
            tag(cx.doc, el).as_str(),
            "img" | "area" | "input" | "object"
        ) {
            continue;
        }
        // axe's `html-namespace-matches`: an SVG element is out of the rule.
        if e.namespace_uri.as_deref() == Some(crate::dom::SVG_NS) {
            continue;
        }
        if screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        let named = matches!(
            nc.name_source(el).source,
            NameSource::AriaLabel | NameSource::LabelledBy | NameSource::Title
        );
        if named {
            continue;
        }
        // The name may be text CSS generates on an `aria-labelledby` reference.
        if referenced_elements(cx.doc, el)
            .iter()
            .any(|r| generated.contains(r))
        {
            t.review(node(
                cx.doc,
                el,
                "The element's name may be text that CSS generates, which webfold cannot compute; whether it has alternative text cannot be decided.",
            ));
            continue;
        }
        t.fail(node(
            cx.doc,
            el,
            "The element with role \"img\" has no alternative text; add an aria-label, an aria-labelledby or a title.",
        ));
    }
    t.finish()
}

/// Whitespace-collapsed, lowercase text, for comparing link text with alt text.
fn comparable(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// `image-redundant-alt`: an image's alternative text should not repeat the text next to it,
/// because a screen reader reads both.
///
/// axe's selector is every `img` (visible to screen readers), and the check behind it —
/// `duplicate-img-label` in the rule's `none` list — compares two facts: the text of the nearest
/// ancestor matching `button, [role=button], a[href], p, li, td, th`, collected from text nodes
/// only, and the image's accessible name. An image whose role is presentational is left alone,
/// and so is one with no such ancestor or no text beside it. Every fact here is computable, so the
/// rule has no undecided case.
pub(crate) fn image_redundant_alt(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let view = View::new(cx);
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        if tag(cx.doc, el) != "img" || view.hidden(el) {
            continue;
        }
        t.select();
        if is_presentational(cx.doc, el) {
            continue;
        }
        let Some(container) = label_container(cx.doc, el) else {
            continue;
        };
        let beside = comparable(&view.visible_text(container));
        if beside.is_empty() || beside != comparable(&nc.name(el)) {
            continue;
        }
        t.fail(node(
            cx.doc,
            el,
            "The image's alt repeats the text next to it; make the alt empty or describe something else.",
        ));
    }
    t.finish()
}

/// The nearest ancestor axe's `duplicate-img-label` reads the text beside an image from:
/// `button, [role=button], a[href], p, li, td, th`.
fn label_container(doc: &crate::dom::Document, el: usize) -> Option<usize> {
    crate::lighthouse::axe::aria::support::ancestors(doc, el)
        .into_iter()
        .find(|&a| {
            let Some(e) = doc.elements.get(a) else {
                return false;
            };
            match tag(doc, a).as_str() {
                "button" | "p" | "li" | "td" | "th" => true,
                "a" => e.attr("href").is_some(),
                _ => role_attr(e)
                    .and_then(roles::resolve_role_attr)
                    .is_some_and(|r| r == "button"),
            }
        })
}

/// axe's `svg-namespace-matches`: the element is an `svg`, or it sits inside one. The rule's
/// selector picks up `[role="img"]` anywhere, and this match is what keeps `svg-img-alt` off a
/// non-SVG element: a `<div role="img">` is `role-img-alt`'s business, and axe marks
/// `svg-img-alt` not-applicable on it. The port fired both rules on that element — the
/// `role-img-alt` fixture, measured as a false positive in the 2026-11-24 and 2026-11-27 benches.
fn in_svg_namespace(doc: &crate::dom::Document, el: usize) -> bool {
    let mut cur = Some(el);
    while let Some(i) = cur {
        if tag(doc, i) == "svg" {
            return true;
        }
        cur = parent_of(doc, i);
    }
    false
}

/// `svg-img-alt`: an SVG graphic (`role="img"`, `role="graphics-symbol"`, or an `svg` with
/// `role="graphics-document"`) needs a name, from `aria-label`, `aria-labelledby`, a `title` or an
/// SVG `<title>` child.
pub(crate) fn svg_img_alt(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        let Some(role) = role_attr(e).and_then(roles::resolve_role_attr) else {
            continue;
        };
        let wanted = match role {
            "img" | "graphics-symbol" => true,
            "graphics-document" => tag(cx.doc, el) == "svg",
            _ => false,
        };
        if !wanted || !in_svg_namespace(cx.doc, el) || screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        if nc.name(el).is_empty() {
            t.fail(node(
                cx.doc,
                el,
                format!("The SVG graphic with role \"{role}\" has no name; add a <title>, an aria-label or an aria-labelledby."),
            ));
        }
    }
    t.finish()
}

/// `object-alt`: an `object` with data needs a text alternative from `aria-label`,
/// `aria-labelledby` or a `title`. Whether the object loaded is not decided here.
pub(crate) fn object_alt(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        if tag(cx.doc, el) != "object" || e.attr("data").is_none() {
            continue;
        }
        if screen_hidden(&nc, cx.doc, el) || is_presentational(cx.doc, el) {
            continue;
        }
        t.select();
        if !explicit_name(&nc, cx.doc, el) {
            t.fail(node(cx.doc, el, "The object has no text alternative; add an aria-label, an aria-labelledby or a title."));
        }
    }
    t.finish()
}

/// `frame-title`: an `iframe` or `frame` needs a title. A frame that is not in the tab order
/// (`tabindex="-1"`) is skipped, as axe does.
pub(crate) fn frame_title(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        if !matches!(tag(cx.doc, el).as_str(), "iframe" | "frame") {
            continue;
        }
        if e.attr("tabindex").map(str::trim) == Some("-1") || screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        if is_presentational(cx.doc, el) {
            continue;
        }
        t.select();
        if !explicit_name(&nc, cx.doc, el) {
            t.fail(node(
                cx.doc,
                el,
                "The frame has no title; add a title that says what it contains.",
            ));
        }
    }
    t.finish()
}

/// `document-title`: the page needs a non-empty `<title>`.
pub(crate) fn document_title(cx: &AxeCx<'_>) -> Outcome {
    let mut t = Tally::default();
    if let Some(html) = cx.doc.document_element {
        t.select();
        if cx.doc.title.trim().is_empty() {
            t.fail(node(
                cx.doc,
                html,
                "The document has no <title>, or its <title> is empty.",
            ));
        }
    }
    t.finish()
}
