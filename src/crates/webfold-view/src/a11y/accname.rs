//! Accessible name and description computation (W3C accname 1.2 + HTML-AAM subset).
//!
//! Implemented, in accname order, for the node whose name is being computed:
//!   2A hidden nodes (skipped unless directly referenced by `aria-labelledby`/`-describedby`);
//!   2B `aria-labelledby` with several ids, recursion into each referenced node (the referenced
//!      node's own `aria-labelledby` is ignored), cycle protection by a visited stack;
//!   2C `aria-label`;
//!   2E embedded controls inside a label (textbox value, combobox/listbox selection, range
//!      value) — only when the control is reached by recursion, never for the root node;
//!   2D native host-language labelling: `label[for]` and implicit `label`, `fieldset>legend`,
//!      `table>caption`, `figure>figcaption`, `img`/`area`/`input[type=image]` `alt`, button
//!      `value`, `svg>title`, `optgroup`/`option` `label`;
//!   2F name from content, for roles that allow it and for every node reached by recursion;
//!   2I `title`, then `placeholder` for text inputs.
//!
//! **Known approximations** (documented rather than hidden):
//!   - The DOM builder trims every text node, so inter-element whitespace is lost. Content
//!     pieces are therefore always joined with one space ("Hel<b>lo</b>" becomes "Hel lo").
//!   - CSS generated content (`::before`/`::after` `content:`) is not part of the name.
//!   - Hidden detection is attribute- and inline-style-based unless a stylesheet is supplied
//!     (see [`NameComputer::with_styles`]).

use super::roles::effective_role;
use crate::css::{parse_declaration_block, StyleResolver};
use crate::dom::{ChildRef, Document};

/// Which accname step produced the name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameSource {
    None,
    LabelledBy,
    AriaLabel,
    /// `<label>`, `<legend>`, `<caption>`, `<figcaption>`.
    RelatedElement,
    /// `alt`, `value`, `label` attribute, SVG `<title>`.
    NativeAttribute,
    Contents,
    Title,
    Placeholder,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccName {
    pub text: String,
    pub source: NameSource,
}

/// Roles whose name may be computed from their content (accname 1.2, "name from: contents").
const NAME_FROM_CONTENT_ROLES: &[&str] = &[
    "button",
    "cell",
    "checkbox",
    "columnheader",
    "gridcell",
    "heading",
    "link",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "option",
    "radio",
    "row",
    "rowheader",
    "switch",
    "tab",
    "tooltip",
    "treeitem",
];

/// Tags that never contribute rendered text.
const NON_RENDERED_TAGS: &[&str] = &["script", "style", "template", "noscript", "head", "title"];

#[derive(Clone, Copy)]
struct Trav {
    root: usize,
    /// Reached through `aria-labelledby`/`aria-describedby`: do not follow `aria-labelledby` again.
    in_reference: bool,
    /// Reached by recursion (a descendant, label content, or a referenced node).
    embedded: bool,
    /// The node itself was the direct target of a reference (hidden is allowed).
    direct_ref: bool,
}

/// Reusable name/description computation over one document.
pub struct NameComputer<'a> {
    doc: &'a Document,
    styles: Option<&'a StyleResolver<'a>>,
}

fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn join(parts: Vec<String>) -> String {
    collapse(
        &parts
            .into_iter()
            .filter(|p| !p.trim().is_empty())
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn non_empty(s: String) -> Option<String> {
    let c = collapse(&s);
    if c.is_empty() {
        None
    } else {
        Some(c)
    }
}

impl<'a> NameComputer<'a> {
    pub fn new(doc: &'a Document) -> Self {
        NameComputer { doc, styles: None }
    }

    /// Also treat stylesheet-driven `display:none`/`visibility:hidden` as hidden.
    pub fn with_styles(doc: &'a Document, styles: &'a StyleResolver<'a>) -> Self {
        NameComputer {
            doc,
            styles: Some(styles),
        }
    }

    fn attr(&self, el: usize, key: &str) -> Option<&'a str> {
        self.doc.elements.get(el)?.attr(key)
    }

    fn tag(&self, el: usize) -> String {
        self.doc
            .elements
            .get(el)
            .map(|e| e.tag_name.to_ascii_lowercase())
            .unwrap_or_default()
    }

    /// Is `el` hidden from the accessibility tree by its own attributes or style?
    pub fn is_hidden(&self, el: usize) -> bool {
        let Some(e) = self.doc.elements.get(el) else {
            return true;
        };
        if e.attr("hidden").is_some()
            || e.attr("aria-hidden")
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
        {
            return true;
        }
        let tag = e.tag_name.to_ascii_lowercase();
        if NON_RENDERED_TAGS.contains(&tag.as_str()) {
            return true;
        }
        if let Some(style) = e.attr("style") {
            for (p, v, _) in parse_declaration_block(style) {
                let v = v.to_ascii_lowercase();
                if (p == "display" && v == "none")
                    || (p == "visibility" && (v == "hidden" || v == "collapse"))
                {
                    return true;
                }
            }
        }
        if let Some(r) = self.styles {
            let st = r.style(el);
            return st.display_none() || st.visibility_hidden();
        }
        false
    }

    pub fn name(&self, el: usize) -> String {
        self.name_source(el).text
    }

    pub fn name_source(&self, el: usize) -> AccName {
        let t = Trav {
            root: el,
            in_reference: false,
            embedded: false,
            direct_ref: false,
        };
        let mut visited = Vec::new();
        self.compute(el, t, &mut visited).unwrap_or(AccName {
            text: String::new(),
            source: NameSource::None,
        })
    }

    /// Accessible description: `aria-describedby`, then `aria-description`, then `title` when it
    /// was not already used as the name.
    pub fn description(&self, el: usize) -> String {
        if let Some(ids) = self.attr(el, "aria-describedby") {
            let mut parts = Vec::new();
            for id in ids.split_whitespace() {
                if let Some(target) = self.doc.get_element_by_id(id) {
                    let t = Trav {
                        root: el,
                        in_reference: true,
                        embedded: true,
                        direct_ref: true,
                    };
                    let mut visited = vec![el];
                    if let Some(n) = self.compute(target, t, &mut visited) {
                        parts.push(n.text);
                    }
                }
            }
            let d = join(parts);
            if !d.is_empty() {
                return d;
            }
        }
        if let Some(d) = self
            .attr(el, "aria-description")
            .and_then(|s| non_empty(s.into()))
        {
            return d;
        }
        let name = self.name_source(el);
        if name.source != NameSource::Title {
            if let Some(t) = self.attr(el, "title").and_then(|s| non_empty(s.into())) {
                return t;
            }
        }
        String::new()
    }

    // ── core recursion ──────────────────────────────────────────────────────────────────

    fn compute(&self, el: usize, t: Trav, visited: &mut Vec<usize>) -> Option<AccName> {
        if visited.contains(&el) {
            return None; // cycle protection
        }
        if self.doc.elements.get(el).is_none() {
            return None;
        }
        if self.is_hidden(el) && !t.direct_ref {
            return None;
        }
        visited.push(el);
        let out = self.compute_inner(el, t, visited);
        visited.pop();
        out
    }

    fn compute_inner(&self, el: usize, t: Trav, visited: &mut Vec<usize>) -> Option<AccName> {
        let role = effective_role(self.doc, el);
        // 2B aria-labelledby
        if !t.in_reference {
            if let Some(ids) = self.attr(el, "aria-labelledby") {
                let mut parts = Vec::new();
                for id in ids.split_whitespace() {
                    if let Some(target) = self.doc.get_element_by_id(id) {
                        let nt = Trav {
                            root: t.root,
                            in_reference: true,
                            embedded: true,
                            direct_ref: true,
                        };
                        // The referenced node may be the element itself; it was pushed already,
                        // so allow it through by computing on a fresh visited stack entry.
                        let r = if target == el {
                            visited.pop();
                            let r = self.compute(target, nt, visited);
                            visited.push(el);
                            r
                        } else {
                            self.compute(target, nt, visited)
                        };
                        if let Some(n) = r {
                            parts.push(n.text);
                        }
                    }
                }
                let text = join(parts);
                if !text.is_empty() {
                    return Some(AccName {
                        text,
                        source: NameSource::LabelledBy,
                    });
                }
            }
        }
        // 2C aria-label (skipped for embedded controls, which use 2E instead)
        let embedded_control = t.embedded && is_embedded_control(&role);
        if !embedded_control {
            if let Some(l) = self
                .attr(el, "aria-label")
                .and_then(|s| non_empty(s.into()))
            {
                return Some(AccName {
                    text: l,
                    source: NameSource::AriaLabel,
                });
            }
        }
        // 2E embedded control value
        if embedded_control {
            if let Some(v) = self.control_value(el, &role) {
                return Some(AccName {
                    text: v,
                    source: NameSource::NativeAttribute,
                });
            }
        }
        // 2D native host-language labelling
        match self.native(el, t, visited) {
            Native::Name(n) => return Some(n),
            Native::Empty => {
                return Some(AccName {
                    text: String::new(),
                    source: NameSource::NativeAttribute,
                })
            }
            Native::Nothing => {}
        }
        // 2F name from content
        let from_content = NAME_FROM_CONTENT_ROLES.contains(&role.as_str())
            || t.embedded
            || matches!(
                self.tag(el).as_str(),
                "summary" | "legend" | "caption" | "figcaption"
            );
        if from_content {
            if let Some(c) = non_empty(self.content(el, t, visited)) {
                return Some(AccName {
                    text: c,
                    source: NameSource::Contents,
                });
            }
        }
        // 2I tooltip, then placeholder
        if let Some(title) = self.attr(el, "title").and_then(|s| non_empty(s.into())) {
            return Some(AccName {
                text: title,
                source: NameSource::Title,
            });
        }
        if matches!(self.tag(el).as_str(), "input" | "textarea") {
            if let Some(p) = self
                .attr(el, "placeholder")
                .and_then(|s| non_empty(s.into()))
            {
                return Some(AccName {
                    text: p,
                    source: NameSource::Placeholder,
                });
            }
        }
        None
    }

    /// Concatenate the name pieces of `el`'s children (text nodes and recursively computed
    /// element names).
    fn content(&self, el: usize, t: Trav, visited: &mut Vec<usize>) -> String {
        let Some(e) = self.doc.elements.get(el) else {
            return String::new();
        };
        let mut parts = Vec::new();
        for child in &e.node.children {
            match child {
                ChildRef::Text(i) => {
                    if let Some(n) = self.doc.nodes.get(*i) {
                        parts.push(n.node_value.clone());
                    }
                }
                ChildRef::Element(c) => {
                    if self.tag(*c) == "br" {
                        continue;
                    }
                    let nt = Trav {
                        embedded: true,
                        direct_ref: false,
                        ..t
                    };
                    if let Some(n) = self.compute(*c, nt, visited) {
                        parts.push(n.text);
                    }
                }
            }
        }
        join(parts)
    }

    // ── native labelling ────────────────────────────────────────────────────────────────

    /// Names of all `<label>`s associated with `el`, in document order.
    pub fn labels_of(&self, el: usize) -> Vec<usize> {
        let doc = self.doc;
        let Some(root) = doc.document_element else {
            return Vec::new();
        };
        let id = doc.elements.get(el).and_then(|e| e.id.clone());
        let mut out = Vec::new();
        let mut consider = |idx: usize| {
            let Some(l) = doc.elements.get(idx) else {
                return;
            };
            if !l.tag_name.eq_ignore_ascii_case("label") {
                return;
            }
            match l.attr("for") {
                Some(f) => {
                    if id.as_deref() == Some(f) {
                        out.push(idx);
                    }
                }
                None => {
                    if first_labelable_descendant(doc, idx) == Some(el) {
                        out.push(idx);
                    }
                }
            }
        };
        consider(root);
        doc.walk_children(root, &mut |idx, _| consider(idx));
        out
    }

    /// Text of one `<label>`: its content with the labelled control itself excluded and any
    /// other embedded control contributing its value. `None` when empty.
    pub fn label_text(&self, label: usize) -> Option<String> {
        let ctrl = first_labelable_descendant(self.doc, label);
        let t = Trav {
            root: ctrl.unwrap_or(label),
            in_reference: false,
            embedded: true,
            direct_ref: false,
        };
        let mut visited = vec![label];
        visited.extend(ctrl);
        non_empty(self.content(label, t, &mut visited))
    }

    /// Joined text of every visible `<label>` associated with `control`, `None` if there is none.
    pub fn labels_text(&self, control: usize) -> Option<String> {
        if !is_labelable(self.doc, control) {
            return None;
        }
        let parts: Vec<String> = self
            .labels_of(control)
            .into_iter()
            .filter(|l| !self.is_hidden(*l))
            .filter_map(|l| self.label_text(l))
            .collect();
        non_empty(join(parts))
    }

    fn labels_name(&self, el: usize, t: Trav, visited: &mut Vec<usize>) -> Option<String> {
        if !is_labelable(self.doc, el) {
            return None;
        }
        let mut parts = Vec::new();
        for l in self.labels_of(el) {
            if self.is_hidden(l) {
                continue;
            }
            let lt = Trav {
                root: t.root,
                embedded: true,
                direct_ref: false,
                ..t
            };
            // The label's own content (it has no ARIA name of its own).
            visited.push(l);
            parts.push(self.content(l, lt, visited));
            visited.pop();
        }
        non_empty(join(parts))
    }

    fn native(&self, el: usize, t: Trav, visited: &mut Vec<usize>) -> Native {
        let Some(e) = self.doc.elements.get(el) else {
            return Native::Nothing;
        };
        let tag = e.tag_name.to_ascii_lowercase();
        let attr_name = |text: String| {
            Native::Name(AccName {
                text,
                source: NameSource::NativeAttribute,
            })
        };
        let related = |text: String| {
            Native::Name(AccName {
                text,
                source: NameSource::RelatedElement,
            })
        };
        match tag.as_str() {
            "img" => match e.attr("alt") {
                Some(a) if !a.trim().is_empty() => return attr_name(collapse(a)),
                Some(_) => return Native::Empty,
                None => {}
            },
            "area" => {
                if let Some(a) = e.attr("alt").and_then(|a| non_empty(a.into())) {
                    return attr_name(a);
                }
            }
            "input" => {
                let ty = e.attr("type").unwrap_or("text").to_ascii_lowercase();
                match ty.as_str() {
                    "image" => {
                        if let Some(a) = e.attr("alt").and_then(|a| non_empty(a.into())) {
                            return attr_name(a);
                        }
                        if let Some(v) = e.attr("value").and_then(|a| non_empty(a.into())) {
                            return attr_name(v);
                        }
                    }
                    "submit" | "reset" | "button" => {
                        if let Some(v) = e.attr("value").and_then(|a| non_empty(a.into())) {
                            return attr_name(v);
                        }
                        if let Some(n) = self.labels_name(el, t, visited) {
                            return related(n);
                        }
                        return match ty.as_str() {
                            "submit" => attr_name("Submit".into()),
                            "reset" => attr_name("Reset".into()),
                            _ => Native::Nothing,
                        };
                    }
                    "hidden" => return Native::Nothing,
                    _ => {}
                }
                if let Some(n) = self.labels_name(el, t, visited) {
                    return related(n);
                }
            }
            "button" | "select" | "textarea" | "meter" | "progress" | "output" => {
                if let Some(n) = self.labels_name(el, t, visited) {
                    return related(n);
                }
            }
            "fieldset" => {
                if let Some(n) = self.first_child_named(el, "legend", t, visited) {
                    return related(n);
                }
            }
            "table" => {
                if let Some(n) = self.first_child_named(el, "caption", t, visited) {
                    return related(n);
                }
            }
            "figure" => {
                if let Some(n) = self.first_child_named(el, "figcaption", t, visited) {
                    return related(n);
                }
            }
            "svg" => {
                if let Some(n) = self.first_child_named(el, "title", t, visited) {
                    return attr_name(n);
                }
            }
            "optgroup" => {
                if let Some(l) = e.attr("label").and_then(|a| non_empty(a.into())) {
                    return attr_name(l);
                }
            }
            "option" => {
                if let Some(l) = e.attr("label").and_then(|a| non_empty(a.into())) {
                    return attr_name(l);
                }
            }
            _ => {}
        }
        Native::Nothing
    }

    fn first_child_named(
        &self,
        el: usize,
        tag: &str,
        t: Trav,
        visited: &mut Vec<usize>,
    ) -> Option<String> {
        let e = self.doc.elements.get(el)?;
        for c in &e.node.children {
            if let ChildRef::Element(ci) = c {
                if self.tag(*ci) == tag {
                    if self.is_hidden(*ci) && tag != "title" {
                        return None;
                    }
                    let nt = Trav {
                        embedded: true,
                        direct_ref: tag == "title",
                        ..t
                    };
                    visited.push(*ci);
                    let text = self.content(*ci, nt, visited);
                    visited.pop();
                    return non_empty(text);
                }
            }
        }
        None
    }

    // ── embedded control values ─────────────────────────────────────────────────────────

    fn control_value(&self, el: usize, role: &str) -> Option<String> {
        let e = self.doc.elements.get(el)?;
        let tag = e.tag_name.to_ascii_lowercase();
        match role {
            "textbox" | "searchbox" => {
                if tag == "input" {
                    return e.attr("value").and_then(|v| non_empty(v.into()));
                }
                non_empty(self.doc.inner_text(el))
            }
            "combobox" | "listbox" => {
                if tag == "select" {
                    return self.selected_text(el);
                }
                e.attr("aria-valuetext")
                    .or_else(|| e.attr("value"))
                    .and_then(|v| non_empty(v.into()))
            }
            "slider" | "spinbutton" | "progressbar" | "meter" => e
                .attr("aria-valuetext")
                .or_else(|| e.attr("aria-valuenow"))
                .or_else(|| e.attr("value"))
                .and_then(|v| non_empty(v.into())),
            _ => None,
        }
    }

    pub fn selected_text(&self, select: usize) -> Option<String> {
        let mut options = Vec::new();
        let doc = self.doc;
        doc.walk_children(select, &mut |idx, el| {
            if el.tag_name.eq_ignore_ascii_case("option") {
                options.push(idx);
            }
        });
        let multiple = doc.elements[select].attr("multiple").is_some();
        let selected: Vec<usize> = options
            .iter()
            .copied()
            .filter(|&o| doc.elements[o].attr("selected").is_some())
            .collect();
        let chosen: Vec<usize> = if !selected.is_empty() {
            selected
        } else if !multiple {
            options.into_iter().take(1).collect()
        } else {
            Vec::new()
        };
        let texts: Vec<String> = chosen
            .into_iter()
            .map(|o| {
                doc.elements[o]
                    .attr("label")
                    .map(str::to_string)
                    .unwrap_or_else(|| doc.inner_text(o))
            })
            .collect();
        non_empty(join(texts))
    }
}

enum Native {
    Name(AccName),
    /// A native mechanism applies and says "no name" (e.g. `alt=""`); stop, do not fall back.
    Empty,
    Nothing,
}

fn is_embedded_control(role: &str) -> bool {
    matches!(
        role,
        "textbox" | "searchbox" | "combobox" | "listbox" | "slider" | "spinbutton"
    )
}

/// Elements `<label>` can label.
pub fn is_labelable(doc: &Document, el: usize) -> bool {
    let Some(e) = doc.elements.get(el) else {
        return false;
    };
    match e.tag_name.to_ascii_lowercase().as_str() {
        "button" | "meter" | "output" | "progress" | "select" | "textarea" => true,
        "input" => !e
            .attr("type")
            .is_some_and(|t| t.eq_ignore_ascii_case("hidden")),
        _ => false,
    }
}

fn first_labelable_descendant(doc: &Document, label: usize) -> Option<usize> {
    let mut found = None;
    doc.walk_children(label, &mut |idx, _| {
        if found.is_none() && is_labelable(doc, idx) {
            found = Some(idx);
        }
    });
    found
}

/// Compute `el_idx`'s accessible name (accname priority order, see the module doc).
/// Empty string when nothing resolves. Hidden detection uses attributes and inline style only;
/// use [`accessible_name_with_sheet`] to also honour stylesheet-driven hiding.
pub fn accessible_name(doc: &Document, el_idx: usize) -> String {
    NameComputer::new(doc).name(el_idx)
}

/// [`accessible_name`] that also treats `display:none`/`visibility:hidden` from `sheet` as hidden.
pub fn accessible_name_with_sheet(
    doc: &Document,
    sheet: &crate::css::Stylesheet,
    el_idx: usize,
) -> String {
    let resolver = StyleResolver::new(doc, sheet);
    NameComputer::with_styles(doc, &resolver).name(el_idx)
}

/// Accessible description (`aria-describedby` > `aria-description` > unused `title`).
pub fn accessible_description(doc: &Document, el_idx: usize) -> String {
    NameComputer::new(doc).description(el_idx)
}
