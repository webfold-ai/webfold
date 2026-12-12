//! Rule `region`: all the page's content must sit inside a landmark.
//!
//! A screen reader user moves through the page landmark by landmark; content that is not in
//! one of them is content the user has to stumble over. axe walks the page and collects the
//! elements that hold content outside every landmark, then reports the outermost such element
//! — the one just below the body — so that the finding names the block that needs a landmark,
//! not every paragraph inside it.
//!
//! **Facts read:** the element tree, the effective role of every element, the `aria-live`
//! attribute, and whether an element is visible to a screen reader. All of them come out of the
//! document and the cascade, so the rule has no undecided case.
//!
//! Two approximations are worth naming. A fragment link (`href="#main"`) is read here as a skip
//! link — a link that jumps inside the page — while axe also asks whether it comes before the
//! page's first outbound link. And an `iframe` is read as a region of its own: its content is
//! not in this document, so axe treats the frame as a region and never reports it.

use crate::a11y::effective_role;
use crate::dom::Document;
use crate::lighthouse::axe::structure::util::{
    attr, attr_nonblank, body_element, element_children, has_own_text, is_visual_content, node,
    parent_of, tag_of, verdict, View,
};
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};
use std::collections::HashSet;

pub(crate) const REGION: RuleDef = RuleDef {
    id: "region",
    impact: "moderate",
    tags: &["cat.keyboard", "best-practice", "RGAAv4", "RGAA-9.2.1"],
    check: check_region,
};

/// The roles that announce themselves when they change (axe's implicit live regions).
const LIVE_ROLES: &[&str] = &["alert", "log", "status"];

/// The walk over the page's elements.
struct RegionWalk<'a, 'b> {
    doc: &'a Document,
    view: &'a View<'b>,
    /// The elements that hold a region somewhere inside them.
    has_region: HashSet<usize>,
    /// The elements that hold content outside every landmark.
    regionless: Vec<usize>,
}

impl RegionWalk<'_, '_> {
    fn walk(&mut self, el: usize) {
        if self.is_region(el) {
            self.mark(el);
            return;
        }
        if self.has_content(el) && !self.shallowly_hidden(el) {
            self.regionless.push(el);
            return;
        }
        for child in element_children(self.doc, el) {
            self.walk(child);
        }
    }

    /// Mark the element and everything above it as holding a region.
    fn mark(&mut self, el: usize) {
        let mut cur = Some(el);
        while let Some(c) = cur {
            self.has_region.insert(c);
            cur = parent_of(self.doc, c);
        }
    }

    /// The element is a region: a landmark, a live region, a dialog, a button, a skip link, a
    /// frame, or content no screen reader can see.
    fn is_region(&self, el: usize) -> bool {
        let doc = self.doc;
        let tag = tag_of(doc, el);
        let role = effective_role(doc, el);
        if role == "button" || super::is_landmark_role(&role) {
            return true;
        }
        if matches!(role.as_str(), "dialog" | "alertdialog") {
            return true;
        }
        if is_live(doc, el) {
            return true;
        }
        if tag == "svg" || matches!(tag.as_str(), "iframe" | "frame") {
            return true;
        }
        if is_skip_link(doc, el) {
            return true;
        }
        self.view.hidden(el)
    }

    /// The element holds something a screen reader reads: text of its own, a picture, or an
    /// ARIA label.
    fn has_content(&self, el: usize) -> bool {
        has_own_text(self.doc, el)
            || is_visual_content(self.doc, el)
            || attr_nonblank(self.doc, el, "aria-label").is_some()
    }

    /// The element itself is not read, but its descendants might be.
    fn shallowly_hidden(&self, el: usize) -> bool {
        matches!(
            effective_role(self.doc, el).as_str(),
            "none" | "presentation"
        ) && !has_own_text(self.doc, el)
    }
}

/// The element announces its changes: an `aria-live` region, or a live role.
fn is_live(doc: &Document, el: usize) -> bool {
    let live = attr_nonblank(doc, el, "aria-live").map(|v| v.trim().to_ascii_lowercase());
    if matches!(live.as_deref(), Some("assertive") | Some("polite")) {
        return true;
    }
    LIVE_ROLES.contains(&effective_role(doc, el).as_str())
}

/// The element is a link that jumps inside this page.
fn is_skip_link(doc: &Document, el: usize) -> bool {
    if tag_of(doc, el) != "a" {
        return false;
    }
    let Some(href) = attr(doc, el, "href") else {
        return false;
    };
    let Some(frag) = href.strip_prefix('#').filter(|f| !f.is_empty()) else {
        return false;
    };
    doc.get_element_by_id(frag).is_some()
}

/// `region`: the content that is not inside a landmark.
fn check_region(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let Some(body) = body_element(doc) else {
        return Outcome::NotApplicable;
    };
    let children = element_children(doc, body);
    if children.is_empty() {
        return Outcome::NotApplicable;
    }
    let mut walk = RegionWalk {
        doc,
        view: &view,
        has_region: HashSet::new(),
        regionless: Vec::new(),
    };
    for child in children {
        walk.walk(child);
    }
    // Climb each element that holds content outside a landmark to the outermost one that is not
    // inside a landmark: that is the element axe reports.
    let mut reported: Vec<usize> = Vec::new();
    for &el in &walk.regionless {
        let mut top = el;
        while let Some(p) = parent_of(doc, top) {
            if p == body || walk.has_region.contains(&p) {
                break;
            }
            top = p;
        }
        if !reported.contains(&top) {
            reported.push(top);
        }
    }
    if reported.is_empty() {
        return Outcome::Pass;
    }
    verdict(
        reported
            .iter()
            .map(|&el| {
                node(
                    doc,
                    el,
                    "This content is not contained by a landmark; wrap it in a landmark region.",
                )
            })
            .collect(),
    )
}
