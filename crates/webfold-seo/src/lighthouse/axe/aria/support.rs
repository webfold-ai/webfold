//! Helpers shared by the ARIA and name rules: element walks, the element's role, hidden-element
//! tests the way axe skips them, the node and snippet shapes, and the tally that turns a rule's
//! findings into an `Outcome`.

use super::roles::{self, ValueKind};
use crate::a11y::{describe_selector, NameComputer};
use crate::css::StyleResolver;
use crate::dom::{ChildRef, Document, Element};
use crate::lighthouse::artifacts::AxeNode;
use crate::lighthouse::axe::{AxeCx, Outcome};

/// At most this many nodes are kept per rule (axe lists every node; the report caps the list).
pub(crate) const MAX_NODES: usize = 100;

/// The longest snippet kept.
const MAX_SNIPPET: usize = 200;

/// Every element of the document, in document order: each top-level element (the document's
/// children, and its `document_element`) followed by its descendants. Sibling roots of a fragment
/// are included; an element reached twice is listed once.
pub(crate) fn elements(doc: &Document) -> Vec<usize> {
    let mut roots: Vec<usize> = doc
        .node
        .children
        .iter()
        .filter_map(|c| match c {
            ChildRef::Element(i) => Some(*i),
            ChildRef::Text(_) => None,
        })
        .collect();
    if let Some(root) = doc.document_element {
        roots.push(root);
    }
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for r in roots {
        if seen.insert(r) {
            out.push(r);
        }
        doc.walk_children(r, &mut |idx, _| {
            if seen.insert(idx) {
                out.push(idx);
            }
        });
    }
    out
}

/// Element index of every id in the document, found by scanning the id attributes. The
/// document's own id map is not filled for every parsed fragment, so it is not used here.
pub(crate) fn id_map(doc: &Document) -> std::collections::HashMap<String, usize> {
    let mut out = std::collections::HashMap::new();
    for el in elements(doc) {
        if let Some(id) = doc
            .elements
            .get(el)
            .and_then(|e| e.attr("id"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            out.entry(id.to_string()).or_insert(el);
        }
    }
    out
}

/// Element children of `el`, in order (text nodes carry no role and are skipped).
pub(crate) fn element_children(doc: &Document, el: usize) -> Vec<usize> {
    let Some(e) = doc.elements.get(el) else {
        return Vec::new();
    };
    e.node
        .children
        .iter()
        .filter_map(|c| match c {
            ChildRef::Element(i) => Some(*i),
            ChildRef::Text(_) => None,
        })
        .collect()
}

/// The element's tag, lowercase.
pub(crate) fn tag(doc: &Document, el: usize) -> String {
    doc.elements
        .get(el)
        .map(|e| e.tag_name.to_ascii_lowercase())
        .unwrap_or_default()
}

/// Trimmed value of attribute `name`, `None` when absent or blank.
pub(crate) fn attr_nonblank<'a>(el: &'a Element, name: &str) -> Option<&'a str> {
    el.attr(name).map(str::trim).filter(|v| !v.is_empty())
}

/// The `role` attribute, raw, when present.
pub(crate) fn role_attr(el: &Element) -> Option<&str> {
    el.attr("role")
}

/// The element's role for the rules: its explicit usable `role` if it has one, else its HTML-AAM
/// implicit role. `None` when it has neither (a `div`), or the role is `generic`.
pub(crate) fn role_of(doc: &Document, el: usize) -> Option<&'static str> {
    let e = doc.elements.get(el)?;
    if let Some(r) = e.attr("role").and_then(roles::resolve_role_attr) {
        return Some(r);
    }
    roles::native_role(e).filter(|r| *r != "generic")
}

/// The element's role with the presentational ones (`none`, `presentation`) taken as absent, the
/// way axe's `getRole(noPresentational)` reads it.
pub(crate) fn meaningful_role(doc: &Document, el: usize) -> Option<&'static str> {
    role_of(doc, el).filter(|r| *r != "none" && *r != "presentation")
}

/// Does the element carry a `role` attribute whose tokens are all `none` or `presentation`?
pub(crate) fn is_presentational(doc: &Document, el: usize) -> bool {
    doc.elements
        .get(el)
        .and_then(|e| e.attr("role"))
        .is_some_and(|raw| {
            let mut toks = raw.split_whitespace().peekable();
            toks.peek().is_some() && toks.all(|t| t == "none" || t == "presentation")
        })
}

/// The element's `aria-*` attribute names, as written.
pub(crate) fn aria_attr_names(el: &Element) -> Vec<String> {
    el.attr_order
        .iter()
        .filter(|k| k.starts_with("aria-"))
        .cloned()
        .collect()
}

/// Does the element carry any `aria-*` attribute?
pub(crate) fn has_aria_attr(el: &Element) -> bool {
    el.attr_order.iter().any(|k| k.starts_with("aria-"))
}

/// The first global `aria-*` attribute the element has, when it has one.
pub(crate) fn global_aria_attr(el: &Element) -> Option<&'static str> {
    roles::ATTRS
        .iter()
        .filter(|a| a.global)
        .map(|a| a.name)
        .find(|name| el.attr(name).is_some())
}

/// Is `el` or any ancestor hidden from assistive technology: the `hidden` attribute,
/// `aria-hidden="true"`, `display:none` or `visibility:hidden` (inline or from the cascade)?
pub(crate) fn screen_hidden(nc: &NameComputer<'_>, doc: &Document, el: usize) -> bool {
    let mut cur = Some(el);
    while let Some(i) = cur {
        if nc.is_hidden(i) {
            return true;
        }
        cur = doc.elements.get(i).and_then(|e| e.node.parent);
    }
    false
}

/// Ancestors of `el`, nearest first.
pub(crate) fn ancestors(doc: &Document, el: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut cur = doc.elements.get(el).and_then(|e| e.node.parent);
    while let Some(i) = cur {
        out.push(i);
        cur = doc.elements.get(i).and_then(|e| e.node.parent);
    }
    out
}

/// Does `el` have an accessible name from an explicit source: `aria-label`,
/// `aria-labelledby` resolving to text, or a non-empty `title`?
pub(crate) fn explicit_name(nc: &NameComputer<'_>, doc: &Document, el: usize) -> bool {
    let Some(e) = doc.elements.get(el) else {
        return false;
    };
    attr_nonblank(e, "aria-label").is_some()
        || (attr_nonblank(e, "aria-labelledby").is_some() && !nc.name(el).is_empty())
        || attr_nonblank(e, "title").is_some()
}

/// The element's opening tag, as written: `<tag attr="value" ...>`, capped at 200 characters.
pub(crate) fn snippet(doc: &Document, el: usize) -> String {
    let Some(e) = doc.elements.get(el) else {
        return String::new();
    };
    let mut s = format!("<{}", e.tag_name.to_ascii_lowercase());
    let mut seen: Vec<&str> = Vec::new();
    for k in &e.attr_order {
        if seen.contains(&k.as_str()) {
            continue;
        }
        seen.push(k);
        if let Some(v) = e.content_attr(k) {
            s.push_str(&format!(" {k}=\"{v}\""));
        }
    }
    for (k, v) in e.attrs() {
        if seen.contains(&k.as_str()) {
            continue;
        }
        s.push_str(&format!(" {k}=\"{v}\""));
    }
    s.push('>');
    s.chars().take(MAX_SNIPPET).collect()
}

/// One node of a finding.
pub(crate) fn node(doc: &Document, el: usize, explanation: impl Into<String>) -> AxeNode {
    AxeNode {
        selector: describe_selector(doc, el),
        snippet: snippet(doc, el),
        explanation: explanation.into(),
        related: Vec::new(),
    }
}

/// One node with the other elements involved, as selectors.
pub(crate) fn node_related(
    doc: &Document,
    el: usize,
    explanation: impl Into<String>,
    related: &[usize],
) -> AxeNode {
    let mut n = node(doc, el, explanation);
    n.related = related.iter().map(|r| describe_selector(doc, *r)).collect();
    n
}

/// Collects one rule's selected elements and findings and turns them into an `Outcome`.
#[derive(Default)]
pub(crate) struct Tally {
    selected: usize,
    fails: Vec<AxeNode>,
    fail_total: usize,
    review: Vec<AxeNode>,
    review_total: usize,
}

impl Tally {
    /// One element the rule selects, pass or fail.
    pub(crate) fn select(&mut self) {
        self.selected += 1;
    }

    pub(crate) fn fail(&mut self, n: AxeNode) {
        self.fail_total += 1;
        if self.fails.len() < MAX_NODES {
            self.fails.push(n);
        }
    }

    /// A node the rule cannot decide.
    pub(crate) fn review(&mut self, n: AxeNode) {
        self.review_total += 1;
        if self.review.len() < MAX_NODES {
            self.review.push(n);
        }
    }

    /// `NotApplicable` when nothing was selected, `Violation` when a node failed, `Incomplete`
    /// when a node could not be decided, `Pass` otherwise.
    pub(crate) fn finish(self) -> Outcome {
        if self.selected == 0 {
            Outcome::NotApplicable
        } else if self.fail_total > 0 {
            Outcome::Violation(self.fails)
        } else if self.review_total > 0 {
            Outcome::Incomplete(self.review)
        } else {
            Outcome::Pass
        }
    }
}

/// The stylesheet-aware name computer and the style resolver it borrows.
pub(crate) struct Names<'a> {
    pub(crate) doc: &'a Document,
    pub(crate) styles: StyleResolver<'a>,
}

impl<'a> Names<'a> {
    pub(crate) fn new(cx: &AxeCx<'a>) -> Self {
        Names {
            doc: cx.doc,
            styles: StyleResolver::new(cx.doc, cx.sheet),
        }
    }

    pub(crate) fn computer(&self) -> NameComputer<'_> {
        NameComputer::with_styles(self.doc, &self.styles)
    }
}

/// Is the value `raw` acceptable for a state or property of the given value type?
pub(crate) fn value_ok(
    ids: &std::collections::HashMap<String, usize>,
    kind: ValueKind,
    empty_ok: bool,
    raw: &str,
) -> bool {
    let v = raw.trim();
    if v.is_empty() {
        return empty_ok;
    }
    match kind {
        ValueKind::Boolean => v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("false"),
        ValueKind::Token(list) => list.iter().any(|t| t.eq_ignore_ascii_case(v)),
        ValueKind::Tokens(list) => v
            .split_whitespace()
            .all(|t| list.iter().any(|x| x.eq_ignore_ascii_case(t))),
        ValueKind::IdRef => ids.contains_key(v),
        ValueKind::IdRefs => v.split_whitespace().any(|id| ids.contains_key(id)),
        ValueKind::Int(min) => v.parse::<i64>().is_ok_and(|n| n >= min),
        ValueKind::Decimal => v.parse::<f64>().is_ok_and(f64::is_finite),
        ValueKind::Text => true,
    }
}

#[cfg(test)]
pub(crate) mod test_util {
    use crate::css::Stylesheet;
    use crate::dom::Document;
    use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};

    /// Parse `html` the way the page is parsed (the real HTML builder).
    pub(crate) fn doc(html: &str) -> Document {
        let trimmed = html.trim_start();
        if trimmed.starts_with("<html") || trimmed.starts_with("<!") {
            crate::headless::build_dom_tree(html, "http://test/")
        } else {
            // One container, so the parser's document element covers every fixture node.
            crate::headless::build_dom_tree(&format!("<div>{html}</div>"), "http://test/")
        }
    }

    /// Run `rule` against `html` with an empty stylesheet and no layout.
    pub(crate) fn run(rule: &RuleDef, html: &str) -> Outcome {
        let d = doc(html);
        let sheet = Stylesheet::default();
        let cx = AxeCx {
            doc: &d,
            sheet: &sheet,
            rects: &[],
            viewport_width: 1350,
            viewport_height: 940,
        };
        (rule.check)(&cx)
    }

    /// The rule with id `id` from `rules`.
    pub(crate) fn find<'a>(rules: &'a [RuleDef], id: &str) -> &'a RuleDef {
        rules
            .iter()
            .find(|r| r.id == id)
            .unwrap_or_else(|| panic!("no rule {id}"))
    }

    /// Asserts that `out` is a violation with `n` nodes.
    pub(crate) fn assert_violation(out: &Outcome, n: usize) {
        match out {
            Outcome::Violation(nodes) => assert_eq!(nodes.len(), n, "{nodes:?}"),
            other => panic!("expected a violation, got {other:?}"),
        }
    }
}
