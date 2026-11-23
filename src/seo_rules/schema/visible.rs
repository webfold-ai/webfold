//! What a reader can see of a page, for the rules that require marked-up content to be shown.
//!
//! With layout facts, the page's text is read from the DOM the layout ran on, skipping every
//! element whose selector the layout reports as hidden (`hidden_text`). Without them, the text is
//! a static approximation (tags stripped, nothing hidden is known), and `estimated` says so.
//! Rendered text (after scripts ran) counts as shown when the rendered DOM holds it, since the
//! layout does not report hidden elements of the rendered DOM.

use super::html;
use crate::a11y::css_path;
use crate::dataset::markup::decode_entities;
use crate::dom::{ChildRef, Document};
use crate::headless::build_dom_tree;
use crate::seo_audit::CrawledPage;
use crate::seo_probe::layoutfacts::LayoutFacts;
use std::collections::HashSet;

/// Elements visited when reading text, to bound a very large page.
const MAX_VISIT: usize = 20_000;
/// Tags whose text is never shown.
const SKIP: [&str; 7] = [
    "head", "script", "style", "template", "noscript", "title", "meta",
];

/// The visible text of one page, normalised for matching.
pub struct Visible {
    text: String,
    rendered: String,
    /// True when the text is the static approximation, not the layout's DOM.
    pub estimated: bool,
    breadcrumb: Option<bool>,
}

impl Visible {
    /// `layout` must be usable (no error, laid out). `rendered` is the rendered DOM, when the
    /// engine ran the page's scripts.
    pub fn new(
        page: &CrawledPage,
        layout: Option<&LayoutFacts>,
        rendered: Option<&str>,
    ) -> Visible {
        let rendered_text = rendered
            .map(|h| pruned_text(&build_dom_tree(h, &page.url), &HashSet::new()))
            .map(|t| norm(&t))
            .unwrap_or_default();
        match layout {
            Some(l) => {
                let hidden: HashSet<String> =
                    l.hidden_text.iter().map(|h| h.selector.clone()).collect();
                let doc = build_dom_tree(&page.html, &page.url);
                Visible {
                    text: norm(&pruned_text(&doc, &hidden)),
                    rendered: rendered_text,
                    estimated: false,
                    breadcrumb: breadcrumb_from_layout(l, &hidden),
                }
            }
            None => Visible {
                text: norm(&html::visible_text(&page.html)),
                rendered: rendered_text,
                estimated: true,
                breadcrumb: None,
            },
        }
    }

    /// Whether `text` appears in the visible text of the page (or the rendered text).
    pub fn shows(&self, text: &str) -> bool {
        let n = norm(text);
        !n.is_empty() && (self.text.contains(&n) || self.rendered.contains(&n))
    }

    /// The normalised visible text, for tests.
    #[cfg(test)]
    pub fn text_for_test(&self) -> &str {
        &self.text
    }

    /// Whether a breadcrumb trail is visible, from the layout's element facts. `None` when the
    /// layout cannot say (no facts, or the facts were cut short), so the caller uses markup.
    pub fn breadcrumb(&self) -> Option<bool> {
        self.breadcrumb
    }
}

/// Lowercased, entity-decoded text with runs of whitespace collapsed.
fn norm(s: &str) -> String {
    decode_entities(s)
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The text of the document with hidden subtrees removed.
fn pruned_text(doc: &Document, hidden: &HashSet<String>) -> String {
    // `document_element` is set only on some parse paths (fragments leave it empty), so walk from
    // every element without a parent.
    let roots: Vec<usize> = doc
        .elements
        .iter()
        .enumerate()
        .filter(|(_, e)| e.node.parent.is_none())
        .map(|(i, _)| i)
        .collect();
    // Only elements whose tag appears in a hidden selector need a path computed, which keeps the
    // path work small on large pages.
    let candidates: HashSet<String> = hidden.iter().filter_map(|s| last_tag(s)).collect();
    let mut out = String::new();
    let mut budget = MAX_VISIT;
    for root in roots {
        walk(doc, root, hidden, &candidates, &mut out, &mut budget, 0);
    }
    out
}

fn walk(
    doc: &Document,
    idx: usize,
    hidden: &HashSet<String>,
    candidates: &HashSet<String>,
    out: &mut String,
    budget: &mut usize,
    depth: usize,
) {
    if depth > 256 || *budget == 0 {
        return;
    }
    *budget -= 1;
    let Some(el) = doc.elements.get(idx) else {
        return;
    };
    let tag = el.tag_name.to_ascii_lowercase();
    if SKIP.contains(&tag.as_str()) {
        return;
    }
    if !hidden.is_empty() && candidates.contains(&tag) && hidden.contains(&css_path(doc, idx)) {
        return;
    }
    for child in &el.node.children {
        match child {
            ChildRef::Text(t) => {
                if let Some(n) = doc.nodes.get(*t) {
                    out.push_str(&n.node_value);
                    out.push(' ');
                }
            }
            ChildRef::Element(e) => walk(doc, *e, hidden, candidates, out, budget, depth + 1),
        }
    }
}

/// The tag a selector's last segment names (`div#main` gives `div`).
fn last_tag(selector: &str) -> Option<String> {
    let seg = selector.rsplit(" > ").next()?;
    let tag: String = seg
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    (!tag.is_empty()).then(|| tag.to_ascii_lowercase())
}

/// Whether some visible element is a breadcrumb trail. Elements whose box is empty at both
/// viewports, or that sit under a hidden element, do not count.
fn breadcrumb_from_layout(l: &LayoutFacts, hidden: &HashSet<String>) -> Option<bool> {
    let crumbs = |e: &&crate::seo_probe::layoutfacts::ElementFact| {
        e.classes
            .iter()
            .any(|c| c.to_ascii_lowercase().contains("breadcrumb"))
            || e.id
                .as_deref()
                .is_some_and(|i| i.to_ascii_lowercase().contains("breadcrumb"))
    };
    let mut any = false;
    for e in l.elements.iter().filter(crumbs) {
        any = true;
        let has_box =
            |r: &Option<crate::seo_probe::layoutfacts::Rect>| r.is_some_and(|r| r.w > 0 && r.h > 0);
        let under_hidden = hidden
            .iter()
            .any(|h| e.selector == *h || e.selector.starts_with(&format!("{h} > ")));
        if (has_box(&e.desktop) || has_box(&e.mobile)) && !under_hidden {
            return Some(true);
        }
    }
    if !any && l.elements_truncated {
        return None;
    }
    Some(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_tag_of_selectors() {
        assert_eq!(last_tag("html > body > div#main"), Some("div".into()));
        assert_eq!(last_tag("p:nth-of-type(2)"), Some("p".into()));
        assert_eq!(last_tag(""), None);
    }

    #[test]
    fn norm_decodes_and_collapses() {
        assert_eq!(norm("  Price &amp;\n  Stock "), "price & stock");
    }
}
