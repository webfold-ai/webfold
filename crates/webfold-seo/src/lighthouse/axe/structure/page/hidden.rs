//! Rule `hidden-content`: content the audit could not see has to be reported, not passed over.
//!
//! axe selects every element of the page and asks whether it holds content that CSS hides —
//! `display: none`, or a `visibility: hidden` the parent does not also have. Such content was
//! never analysed, so axe returns "undefined" for it: the element lands in the review list, not
//! in the pass list. webfold does the same, and says why.

use crate::lighthouse::axe::structure::util::{
    all_elements, attr_nonblank, has_attr, has_text, is_visual_content, node, parent_of, tag_of,
    undecided, View,
};
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};

pub(crate) const HIDDEN_CONTENT: RuleDef = RuleDef {
    id: "hidden-content",
    impact: "minor",
    tags: &[
        "cat.structure",
        "best-practice",
        "experimental",
        "review-item",
    ],
    check: check_hidden_content,
};

/// The elements whose own text is never read (axe's allowlist).
const NEVER_READ: &[&str] = &["script", "head", "title", "noscript", "style", "template"];

/// The element holds something a screen reader would read: text, a picture, or an ARIA label.
fn has_content(view: &View<'_>, el: usize) -> bool {
    let doc = view.doc;
    has_text(doc, el)
        || is_visual_content(doc, el)
        || attr_nonblank(doc, el, "aria-label").is_some()
}

/// Chromium's user-agent stylesheet hides an `<audio>` that offers no controls
/// (`audio:not([controls]) { display: none }`). webfold's own user-agent stylesheet
/// (`css::UA_CSS`) does not carry that rule yet, so the fact is read here; the request to move it
/// into the stylesheet is in this task's report. Until then an `<audio>` without `controls` is
/// hidden from the screen, and the content inside it — and the poster-less player itself — is
/// exactly what axe could not analyse.
fn ua_hides_audio(doc: &crate::dom::Document, el: usize) -> bool {
    tag_of(doc, el) == "audio" && !has_attr(doc, el, "controls")
}

/// `hidden-content`: the content CSS hides was never analysed, so it is reported for review.
fn check_hidden_content(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let mut hidden = Vec::new();
    for el in all_elements(doc) {
        if NEVER_READ.contains(&tag_of(doc, el).as_str()) {
            continue;
        }
        let style = view.style(el);
        let hidden_by_display = style.display_none() || ua_hides_audio(doc, el);
        let hidden_by_visibility = style.visibility_hidden()
            && !parent_of(doc, el)
                .map(|p| view.style(p).visibility_hidden())
                .unwrap_or(false);
        if !(hidden_by_display || hidden_by_visibility) {
            continue;
        }
        if !has_content(&view, el) {
            continue;
        }
        hidden.push(node(
            doc,
            el,
            "There is hidden content on the page that was not analyzed; it has to be shown before it can be audited.",
        ));
    }
    undecided(hidden)
}
