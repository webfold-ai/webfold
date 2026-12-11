//! Helpers shared by the structure and visual rules: element walks, the assistive-technology
//! visibility test, text and opening-tag snippets, attribute reads and the node builders.

use crate::a11y::{
    describe_selector, element_rect, is_focusable, is_natively_focusable, is_valid_aria_role,
    NameComputer,
};
use crate::css::{ComputedStyle, StyleResolver};
use crate::dom::{ChildRef, Document};
use crate::layout::ElementRect;
use crate::lighthouse::artifacts::AxeNode;
use crate::lighthouse::axe::{AxeCx, Outcome};
use std::rc::Rc;

/// Most nodes one rule reports.
pub const MAX_NODES: usize = 100;
const MAX_SNIPPET_CHARS: usize = 200;

/// The document, its cascade and its geometry, as one rule reads them.
pub struct View<'a> {
    pub doc: &'a Document,
    pub styles: StyleResolver<'a>,
    pub rects: &'a [ElementRect],
    pub viewport: (i64, i64),
}

impl<'a> View<'a> {
    pub fn new(cx: &AxeCx<'a>) -> Self {
        View {
            doc: cx.doc,
            styles: StyleResolver::new(cx.doc, cx.sheet),
            rects: cx.rects,
            viewport: (cx.viewport_width, cx.viewport_height),
        }
    }

    pub fn style(&self, el: usize) -> Rc<ComputedStyle> {
        self.styles.style(el)
    }

    /// Hidden from assistive technology on `el` or on an ancestor (`hidden`, `aria-hidden`,
    /// `display:none`, `visibility:hidden`), the way axe's `isVisibleToScreenReaders` decides it.
    pub fn hidden(&self, el: usize) -> bool {
        let names = NameComputer::with_styles(self.doc, &self.styles);
        let mut cur = Some(el);
        while let Some(i) = cur {
            if names.is_hidden(i) {
                return true;
            }
            cur = parent_of(self.doc, i);
        }
        false
    }

    /// The element's painted box at the emulated viewport, if layout produced one.
    pub fn rect(&self, el: usize) -> Option<ElementRect> {
        element_rect(self.rects, el).copied()
    }

    /// The element is hidden by CSS (`display: none`, `visibility: hidden`) — the part of
    /// `hidden` that decides focusability: an `aria-hidden` element is still focusable.
    pub fn css_hidden(&self, el: usize) -> bool {
        let st = self.style(el);
        st.display_none() || st.visibility_hidden()
    }

    /// The element's focusability, the way axe decides it: a tab stop or a natively focusable
    /// element that CSS does not hide.
    pub fn focusable(&self, el: usize) -> bool {
        is_focusable(self.doc, el) && !self.css_hidden(el)
    }

    /// The element is focusable in the wider sense axe uses when it asks whether an element can
    /// hold the focus: a natively focusable element, or one with a `tabindex` — a negative one
    /// included, because script can still focus it.
    pub fn focusable_in_general(&self, el: usize) -> bool {
        !self.css_hidden(el)
            && (is_natively_focusable(self.doc, el)
                || attr(self.doc, el, "tabindex")
                    .and_then(|v| leading_int(&v))
                    .is_some())
    }

    /// Elements in document order that satisfy `keep` and are not hidden from assistive technology.
    pub fn visible_elements(&self, keep: impl Fn(usize) -> bool) -> Vec<usize> {
        all_elements(self.doc)
            .into_iter()
            .filter(|&el| keep(el) && !self.hidden(el))
            .collect()
    }

    /// Text under `el` that a screen reader would read: hidden descendants and script, style
    /// and template content are left out. Whitespace is collapsed.
    pub fn visible_text(&self, el: usize) -> String {
        let mut out = String::new();
        self.push_visible_text(el, &mut out);
        collapse(&out)
    }

    fn push_visible_text(&self, el: usize, out: &mut String) {
        let Some(e) = self.doc.elements.get(el) else {
            return;
        };
        if is_text_excluded(&e.tag_name.to_ascii_lowercase()) {
            return;
        }
        for c in &e.node.children {
            match c {
                ChildRef::Text(i) => {
                    if let Some(n) = self.doc.nodes.get(*i) {
                        out.push_str(&n.node_value);
                        out.push(' ');
                    }
                }
                ChildRef::Element(i) => {
                    if !self.hidden(*i) {
                        self.push_visible_text(*i, out);
                    }
                }
            }
        }
    }
}

fn is_text_excluded(tag: &str) -> bool {
    matches!(tag, "script" | "style" | "template")
}

/// Every element of the document in document order (pre-order), from the document's root elements.
pub fn all_elements(doc: &Document) -> Vec<usize> {
    let mut out = Vec::new();
    let roots: Vec<usize> = doc.node.children.iter().filter_map(element_ref).collect();
    let roots = if roots.is_empty() {
        doc.document_element.into_iter().collect()
    } else {
        roots
    };
    let mut stack: Vec<usize> = roots.into_iter().rev().collect();
    while let Some(el) = stack.pop() {
        if out.len() > doc.elements.len() {
            break;
        }
        out.push(el);
        if let Some(e) = doc.elements.get(el) {
            stack.extend(e.node.children.iter().rev().filter_map(element_ref));
        }
    }
    out
}

fn element_ref(c: &ChildRef) -> Option<usize> {
    match c {
        ChildRef::Element(i) => Some(*i),
        ChildRef::Text(_) => None,
    }
}

/// The `html` element, if the document has one.
pub fn html_element(doc: &Document) -> Option<usize> {
    all_elements(doc)
        .into_iter()
        .find(|&el| tag_of(doc, el) == "html")
}

/// The `body` element, if the document has one.
pub fn body_element(doc: &Document) -> Option<usize> {
    all_elements(doc)
        .into_iter()
        .find(|&el| tag_of(doc, el) == "body")
}

/// The descendants of `el`, in document order (pre-order).
pub fn descendants(doc: &Document, el: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut stack: Vec<usize> = element_children(doc, el).into_iter().rev().collect();
    while let Some(e) = stack.pop() {
        out.push(e);
        for c in element_children(doc, e).into_iter().rev() {
            stack.push(c);
        }
    }
    out
}

/// True when `el` has an ancestor with one of the given tag names.
pub fn has_ancestor_tag(doc: &Document, el: usize, tags: &[&str]) -> bool {
    let mut cur = parent_of(doc, el);
    while let Some(i) = cur {
        let Some(e) = doc.elements.get(i) else {
            break;
        };
        if tags.iter().any(|t| e.tag_name.eq_ignore_ascii_case(t)) {
            return true;
        }
        cur = parent_of(doc, i);
    }
    false
}

/// Lower-case tag name, or an empty string for an unknown index.
pub fn tag_of(doc: &Document, el: usize) -> String {
    doc.elements
        .get(el)
        .map(|e| e.tag_name.to_ascii_lowercase())
        .unwrap_or_default()
}

/// The parent element (`None` for the root or a node outside the element arena).
pub fn parent_of(doc: &Document, el: usize) -> Option<usize> {
    let p = doc.elements.get(el)?.node.parent?;
    doc.elements.get(p).map(|_| p)
}

/// The element children of `el`, in order.
pub fn element_children(doc: &Document, el: usize) -> Vec<usize> {
    let Some(e) = doc.elements.get(el) else {
        return Vec::new();
    };
    e.node.children.iter().filter_map(element_ref).collect()
}

/// True when either element is an ancestor of the other.
pub fn is_ancestor_or_descendant(doc: &Document, a: usize, b: usize) -> bool {
    contains_chain(doc, a, b) || contains_chain(doc, b, a)
}

fn contains_chain(doc: &Document, ancestor: usize, el: usize) -> bool {
    let mut cur = parent_of(doc, el);
    while let Some(p) = cur {
        if p == ancestor {
            return true;
        }
        cur = parent_of(doc, p);
    }
    false
}

/// Text in `el`'s subtree, skipping script, style and template, with the subtree of `skip` left out.
pub fn text_of(doc: &Document, el: usize, skip: Option<usize>) -> String {
    let mut out = String::new();
    push_text(doc, el, skip, &mut out);
    collapse(&out)
}

fn push_text(doc: &Document, el: usize, skip: Option<usize>, out: &mut String) {
    if skip == Some(el) {
        return;
    }
    let Some(e) = doc.elements.get(el) else {
        return;
    };
    if is_text_excluded(&e.tag_name.to_ascii_lowercase()) {
        return;
    }
    for c in &e.node.children {
        match c {
            ChildRef::Text(i) => {
                if let Some(n) = doc.nodes.get(*i) {
                    out.push_str(&n.node_value);
                    out.push(' ');
                }
            }
            ChildRef::Element(i) => push_text(doc, *i, skip, out),
        }
    }
}

/// True when `el`'s subtree holds non-blank text (script, style and template excluded).
pub fn has_text(doc: &Document, el: usize) -> bool {
    !text_of(doc, el, None).is_empty()
}

/// True when the text directly inside `el` (not in its child elements) has non-blank content.
pub fn has_own_text(doc: &Document, el: usize) -> bool {
    let Some(e) = doc.elements.get(el) else {
        return false;
    };
    e.node.children.iter().any(|c| match c {
        ChildRef::Text(i) => doc
            .nodes
            .get(*i)
            .is_some_and(|n| !n.node_value.trim().is_empty()),
        ChildRef::Element(_) => false,
    })
}

/// Collapse runs of white space to one space and trim both ends.
pub fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The attribute's value, if the element has it.
pub fn attr(doc: &Document, el: usize, name: &str) -> Option<String> {
    doc.elements.get(el)?.attr(name).map(str::to_string)
}

/// The attribute's value with white space trimmed, or `None` when absent or blank.
pub fn attr_nonblank(doc: &Document, el: usize, name: &str) -> Option<String> {
    attr(doc, el, name)
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// True when the attribute is present, even with an empty value.
pub fn has_attr(doc: &Document, el: usize, name: &str) -> bool {
    doc.elements.get(el).and_then(|e| e.attr(name)).is_some()
}

/// The first token of the `role` attribute, lower-cased. `None` when absent or blank.
pub fn explicit_role(doc: &Document, el: usize) -> Option<String> {
    attr(doc, el, "role")?
        .split_ascii_whitespace()
        .next()
        .map(str::to_ascii_lowercase)
}

/// The `role` attribute is set and not empty (axe's `no-role-matches` negated).
pub fn has_role_attr(doc: &Document, el: usize) -> bool {
    attr(doc, el, "role").is_some_and(|v| !v.is_empty())
}

/// The element's explicit role, but only when the whole `role` attribute names one valid role
/// — the way axe's `getExplicitRole` reads it (no fallback to a later token of the list).
pub fn explicit_role_strict(doc: &Document, el: usize) -> Option<String> {
    let raw = attr(doc, el, "role")?.trim().to_ascii_lowercase();
    (!raw.is_empty() && is_valid_aria_role(&raw)).then_some(raw)
}

/// The roles that carry something a screen reader reads even without text (axe's visual roles).
const VISUAL_ROLES: &[&str] = &[
    "checkbox",
    "img",
    "meter",
    "progressbar",
    "scrollbar",
    "radio",
    "slider",
    "spinbutton",
    "textbox",
];

/// The element paints something on its own (axe's `isVisualContent`): an image, a media element,
/// a control, or a role that carries a value.
pub fn is_visual_content(doc: &Document, el: usize) -> bool {
    if let Some(role) = explicit_role_strict(doc, el) {
        return VISUAL_ROLES.contains(&role.as_str());
    }
    let Some(e) = doc.elements.get(el) else {
        return false;
    };
    match e.tag_name.to_ascii_lowercase().as_str() {
        "img" | "iframe" | "object" | "video" | "audio" | "canvas" | "svg" | "math" | "button"
        | "select" | "textarea" | "keygen" | "progress" | "meter" => true,
        "input" => !e
            .attr("type")
            .is_some_and(|t| t.eq_ignore_ascii_case("hidden")),
        _ => false,
    }
}

/// JavaScript's `parseInt(value, 10)` on the leading integer, `None` when there is none.
pub fn leading_int(s: &str) -> Option<i64> {
    let t = s.trim_start();
    let (sign, digits) = match t.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, t.strip_prefix('+').unwrap_or(t)),
    };
    let end = digits
        .char_indices()
        .find(|(_, c)| !c.is_ascii_digit())
        .map_or(digits.len(), |(i, _)| i);
    if end == 0 {
        return None;
    }
    digits[..end].parse::<i64>().ok().map(|n| sign * n)
}

/// JavaScript's `parseFloat` on the leading decimal number: NaN when there is none.
pub fn leading_float(s: &str) -> f64 {
    let t = s.trim_start();
    let mut seen_dot = false;
    let mut end = 0;
    for (i, c) in t.char_indices() {
        let ok = match c {
            '0'..='9' => true,
            '.' if !seen_dot => {
                seen_dot = true;
                true
            }
            '-' | '+' if i == 0 => true,
            _ => false,
        };
        if !ok {
            break;
        }
        end = i + c.len_utf8();
    }
    t[..end].parse::<f64>().unwrap_or(f64::NAN)
}

/// Opening tag of `el`, such as `<a href="#main">`, capped at 200 characters.
pub fn snippet(doc: &Document, el: usize) -> String {
    let Some(e) = doc.elements.get(el) else {
        return String::new();
    };
    let mut s = format!("<{}", e.tag_name.to_ascii_lowercase());
    for (k, v) in e.attrs() {
        s.push(' ');
        s.push_str(k);
        s.push_str("=\"");
        s.push_str(&v.replace('"', "&quot;"));
        s.push('"');
    }
    s.push('>');
    s.chars().take(MAX_SNIPPET_CHARS).collect()
}

/// A node for `el` with its explanation.
pub fn node(doc: &Document, el: usize, explanation: &str) -> AxeNode {
    node_related(doc, el, explanation, &[])
}

/// A node for `el` that names other elements involved (the duplicate, the label, ...).
pub fn node_related(doc: &Document, el: usize, explanation: &str, related: &[usize]) -> AxeNode {
    AxeNode {
        selector: describe_selector(doc, el),
        snippet: snippet(doc, el),
        explanation: explanation.to_string(),
        related: related.iter().map(|&r| describe_selector(doc, r)).collect(),
    }
}

/// `Violation` with the nodes (capped), or `Pass` when there are none.
pub fn verdict(nodes: Vec<AxeNode>) -> Outcome {
    if nodes.is_empty() {
        Outcome::Pass
    } else {
        Outcome::Violation(cap(nodes))
    }
}

/// `Incomplete` with the nodes (capped), or `Pass` when there are none.
pub fn undecided(nodes: Vec<AxeNode>) -> Outcome {
    if nodes.is_empty() {
        Outcome::Pass
    } else {
        Outcome::Incomplete(cap(nodes))
    }
}

/// At most [`MAX_NODES`] nodes.
pub fn cap(mut nodes: Vec<AxeNode>) -> Vec<AxeNode> {
    nodes.truncate(MAX_NODES);
    nodes
}
