//! A Chromium-shaped accessibility tree computed from the DOM and cascade.
//!
//! The shape mirrors what `Accessibility.getFullAXTree` returns (flat node list, stable ids,
//! `ignored` nodes retained with reasons, `childIds`), so a CDP method is a thin serializer
//! over [`ax_tree`] / [`ax_node_for`]. Ids are stable for a given document: element nodes are
//! `ax:<element index>`, text nodes `ax:t<text-node index>`, the root `ax:root`.

use super::accname::{NameComputer, NameSource};
use super::roles::effective_role;
use super::{is_focusable, tab_index};
use crate::css::{natively_disabled, StyleResolver, Stylesheet};
use crate::dom::{ChildRef, Document};

#[derive(Debug, Clone, PartialEq)]
pub enum AxValue {
    Bool(bool),
    Int(i64),
    Num(f64),
    /// A token such as `"true"`, `"false"`, `"mixed"` (tristate) or `"menu"` (haspopup).
    Token(String),
    Str(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct AxProperty {
    pub name: &'static str,
    pub value: AxValue,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AxNode {
    pub id: String,
    /// The DOM element behind the node (`None` for the root web area and text nodes).
    pub el_idx: Option<usize>,
    pub role: String,
    pub name: String,
    pub name_source: NameSource,
    pub description: String,
    /// Current value (textbox text, selected option, range value).
    pub value: Option<String>,
    pub ignored: bool,
    /// Chromium-style reasons: `notRendered`, `notVisible`, `ariaHiddenElement`,
    /// `ariaHiddenSubtree`, `presentationalRole`, `uninteresting`.
    pub ignored_reasons: Vec<&'static str>,
    /// States and properties: `focusable`, `disabled`, `checked`, `expanded`, `required`,
    /// `level`, `selected`, `pressed`, `invalid`, `readonly`, `haspopup`, `url`, `valuenow`, ...
    pub properties: Vec<AxProperty>,
    pub parent_id: Option<String>,
    pub children: Vec<String>,
}

impl AxNode {
    pub fn property(&self, name: &str) -> Option<&AxValue> {
        self.properties
            .iter()
            .find(|p| p.name == name)
            .map(|p| &p.value)
    }
}

pub const ROOT_ID: &str = "ax:root";

fn el_id(el: usize) -> String {
    format!("ax:{el}")
}

fn text_id(node: usize) -> String {
    format!("ax:t{node}")
}

struct Builder<'a> {
    doc: &'a Document,
    styles: &'a StyleResolver<'a>,
    names: NameComputer<'a>,
}

fn tristate(v: &str) -> AxValue {
    match v.trim().to_ascii_lowercase().as_str() {
        "true" => AxValue::Token("true".into()),
        "mixed" => AxValue::Token("mixed".into()),
        _ => AxValue::Token("false".into()),
    }
}

impl<'a> Builder<'a> {
    fn new(doc: &'a Document, styles: &'a StyleResolver<'a>) -> Self {
        Builder {
            doc,
            styles,
            names: NameComputer::with_styles(doc, styles),
        }
    }

    fn attr(&self, el: usize, k: &str) -> Option<&'a str> {
        self.doc.elements.get(el)?.attr(k)
    }

    fn tag(&self, el: usize) -> String {
        self.doc.elements[el].tag_name.to_ascii_lowercase()
    }

    fn parent_of(&self, el: usize) -> Option<usize> {
        self.doc.elements.get(el).and_then(|e| e.node.parent)
    }

    fn hidden_reasons(&self, el: usize) -> Vec<&'static str> {
        let mut reasons = Vec::new();
        let rendered = {
            let mut cur = Some(el);
            let mut ok = true;
            while let Some(i) = cur {
                let st = self.styles.style(i);
                let tag = self.tag(i);
                if st.display_none()
                    || matches!(
                        tag.as_str(),
                        "script" | "style" | "template" | "head" | "title" | "meta" | "link"
                    )
                {
                    ok = false;
                    break;
                }
                cur = self.parent_of(i);
            }
            ok
        };
        if !rendered {
            reasons.push("notRendered");
        } else if self.styles.style(el).visibility_hidden() {
            reasons.push("notVisible");
        }
        let hidden_attr = |i: usize| {
            self.attr(i, "aria-hidden")
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
        };
        if hidden_attr(el) {
            reasons.push("ariaHiddenElement");
        } else {
            let mut cur = self.parent_of(el);
            while let Some(i) = cur {
                if hidden_attr(i) {
                    reasons.push("ariaHiddenSubtree");
                    break;
                }
                cur = self.parent_of(i);
            }
        }
        reasons
    }

    fn value_of(&self, el: usize, role: &str) -> Option<String> {
        let e = &self.doc.elements[el];
        let tag = self.tag(el);
        let non_empty = |s: String| (!s.trim().is_empty()).then_some(s);
        match role {
            "textbox" | "searchbox" | "combobox" | "spinbutton" | "slider" => {
                if tag == "input" {
                    return e.attr("value").map(str::to_string).and_then(non_empty);
                }
                if tag == "textarea" {
                    return non_empty(self.doc.inner_text(el));
                }
                if tag == "select" {
                    return non_empty(self.names.selected_text(el)?);
                }
                e.attr("aria-valuetext")
                    .or_else(|| e.attr("aria-valuenow"))
                    .map(str::to_string)
                    .and_then(non_empty)
            }
            "listbox" if tag == "select" => non_empty(self.names.selected_text(el)?),
            _ => None,
        }
    }

    fn properties(&self, el: usize, role: &str) -> Vec<AxProperty> {
        let e = &self.doc.elements[el];
        let tag = self.tag(el);
        let mut p: Vec<AxProperty> = Vec::new();
        let mut push = |name: &'static str, value: AxValue| p.push(AxProperty { name, value });
        // Chromium exposes a `<select>`'s options as focusable items of its popup
        if is_focusable(self.doc, el) || (tag == "option" && role == "option") {
            push("focusable", AxValue::Bool(true));
        }
        let aria_true = |k: &str| {
            e.attr(k)
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
        };
        if natively_disabled(self.doc, el) || aria_true("aria-disabled") {
            push("disabled", AxValue::Bool(true));
        }
        if matches!(
            role,
            "checkbox" | "radio" | "switch" | "menuitemcheckbox" | "menuitemradio"
        ) {
            let native = tag == "input" && e.attr("aria-checked").is_none();
            let v = if native {
                tristate(if e.attr("checked").is_some() {
                    "true"
                } else {
                    "false"
                })
            } else {
                tristate(e.attr("aria-checked").unwrap_or("false"))
            };
            push("checked", v);
        }
        if let Some(v) = e.attr("aria-expanded") {
            push(
                "expanded",
                AxValue::Bool(v.trim().eq_ignore_ascii_case("true")),
            );
        } else if tag == "details" {
            push("expanded", AxValue::Bool(e.attr("open").is_some()));
        } else if tag == "summary" {
            let open = self
                .parent_of(el)
                .and_then(|pp| self.doc.elements.get(pp))
                .is_some_and(|d| {
                    d.tag_name.eq_ignore_ascii_case("details") && d.attr("open").is_some()
                });
            push("expanded", AxValue::Bool(open));
        }
        if e.attr("required").is_some() || aria_true("aria-required") {
            push("required", AxValue::Bool(true));
        }
        if role == "heading" || e.attr("aria-level").is_some() {
            let level = match tag.as_str() {
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" if e.attr("aria-level").is_none() => {
                    tag[1..].parse::<i64>().ok()
                }
                _ => e
                    .attr("aria-level")
                    .and_then(|v| v.trim().parse::<i64>().ok()),
            };
            if let Some(l) = level {
                push("level", AxValue::Int(l));
            }
        }
        if let Some(v) = e.attr("aria-selected") {
            push(
                "selected",
                AxValue::Bool(v.trim().eq_ignore_ascii_case("true")),
            );
        } else if tag == "option" && e.attr("selected").is_some() {
            push("selected", AxValue::Bool(true));
        }
        if let Some(v) = e.attr("aria-pressed") {
            push("pressed", tristate(v));
        }
        if let Some(v) = e.attr("aria-invalid") {
            if !v.trim().eq_ignore_ascii_case("false") {
                push("invalid", AxValue::Token(v.trim().to_ascii_lowercase()));
            }
        }
        if e.attr("readonly").is_some() || aria_true("aria-readonly") {
            push("readonly", AxValue::Bool(true));
        }
        if aria_true("aria-multiselectable") || (tag == "select" && e.attr("multiple").is_some()) {
            push("multiselectable", AxValue::Bool(true));
        }
        if let Some(v) = e.attr("aria-haspopup") {
            if !v.trim().eq_ignore_ascii_case("false") {
                push("haspopup", AxValue::Token(v.trim().to_ascii_lowercase()));
            }
        }
        if aria_true("aria-modal") {
            push("modal", AxValue::Bool(true));
        }
        if role == "link" {
            if let Some(h) = e.attr("href") {
                push("url", AxValue::Str(h.to_string()));
            }
        }
        if matches!(
            role,
            "slider" | "spinbutton" | "scrollbar" | "progressbar" | "meter"
        ) {
            let num = |k: &str| e.attr(k).and_then(|v| v.trim().parse::<f64>().ok());
            if let Some(v) = num("aria-valuenow").or_else(|| num("value")) {
                push("valuenow", AxValue::Num(v));
            }
            if let Some(v) = num("aria-valuemin").or_else(|| num("min")) {
                push("valuemin", AxValue::Num(v));
            }
            if let Some(v) = num("aria-valuemax").or_else(|| num("max")) {
                push("valuemax", AxValue::Num(v));
            }
            if let Some(v) = e.attr("aria-valuetext") {
                push("valuetext", AxValue::Str(v.to_string()));
            }
        }
        if let Some(v) = e.attr("aria-autocomplete") {
            push(
                "autocomplete",
                AxValue::Token(v.trim().to_ascii_lowercase()),
            );
        }
        if let Some(v) = e.attr("placeholder") {
            push("placeholder", AxValue::Str(v.to_string()));
        }
        p
    }

    fn element_node(&self, el: usize, parent_id: Option<String>) -> AxNode {
        let role = effective_role(self.doc, el);
        let src = self.names.name_source(el);
        let description = self.names.description(el);
        let mut reasons = self.hidden_reasons(el);
        let focusable = is_focusable(self.doc, el) || tab_index(self.doc, el).is_some();
        if reasons.is_empty() {
            if matches!(role.as_str(), "none" | "presentation") && !focusable {
                reasons.push("presentationalRole");
            } else if role == "generic"
                && src.text.is_empty()
                && description.is_empty()
                && !focusable
            {
                reasons.push("uninteresting");
            }
        }
        let children = self.doc.elements[el]
            .node
            .children
            .iter()
            .map(|c| match c {
                ChildRef::Element(i) => el_id(*i),
                ChildRef::Text(i) => text_id(*i),
            })
            .collect();
        AxNode {
            id: el_id(el),
            el_idx: Some(el),
            value: self.value_of(el, &role),
            properties: self.properties(el, &role),
            role,
            name: src.text,
            name_source: src.source,
            description,
            ignored: !reasons.is_empty(),
            ignored_reasons: reasons,
            parent_id,
            children,
        }
    }

    fn text_node(&self, text_idx: usize, parent: usize) -> Option<AxNode> {
        let value = self.doc.nodes.get(text_idx)?.node_value.trim().to_string();
        let reasons = self.hidden_reasons(parent);
        Some(AxNode {
            id: text_id(text_idx),
            el_idx: None,
            role: "StaticText".into(),
            name: value,
            name_source: NameSource::Contents,
            description: String::new(),
            value: None,
            ignored: !reasons.is_empty(),
            ignored_reasons: reasons,
            properties: Vec::new(),
            parent_id: Some(el_id(parent)),
            children: Vec::new(),
        })
    }

    fn walk(&self, el: usize, parent_id: Option<String>, out: &mut Vec<AxNode>) {
        let node = self.element_node(el, parent_id);
        let my_id = node.id.clone();
        out.push(node);
        let kids = self.doc.elements[el].node.children.clone();
        for c in kids {
            match c {
                ChildRef::Element(i) => self.walk(i, Some(my_id.clone()), out),
                ChildRef::Text(i) => {
                    if let Some(t) = self.text_node(i, el) {
                        out.push(t);
                    }
                }
            }
        }
    }
}

/// The whole accessibility tree, pre-order, root web area first. Ignored nodes are kept
/// (flagged), like `Accessibility.getFullAXTree`.
pub fn ax_tree(doc: &Document, sheet: &Stylesheet) -> Vec<AxNode> {
    let styles = StyleResolver::new(doc, sheet);
    let b = Builder::new(doc, &styles);
    let mut out = Vec::new();
    let title = doc
        .get_elements_by_tag_name("title")
        .first()
        .map(|&t| doc.inner_text(t))
        .unwrap_or_else(|| doc.title.clone());
    let mut root = AxNode {
        id: ROOT_ID.into(),
        el_idx: None,
        role: "RootWebArea".into(),
        name: title,
        name_source: NameSource::Contents,
        description: String::new(),
        value: None,
        ignored: false,
        ignored_reasons: Vec::new(),
        properties: vec![AxProperty {
            name: "focusable",
            value: AxValue::Bool(true),
        }],
        parent_id: None,
        children: Vec::new(),
    };
    if let Some(r) = doc.document_element {
        root.children.push(el_id(r));
        out.push(root);
        b.walk(r, Some(ROOT_ID.into()), &mut out);
    } else {
        out.push(root);
    }
    out
}

/// The node for one element, computed without a stylesheet (the UA rules, `hidden`, inline
/// `style` and ARIA attributes still apply). Use [`ax_tree`] for author-CSS-aware results.
pub fn ax_node_for(doc: &Document, el_idx: usize) -> Option<AxNode> {
    doc.elements.get(el_idx)?;
    let sheet = Stylesheet::default();
    let styles = StyleResolver::new(doc, &sheet);
    let b = Builder::new(doc, &styles);
    let parent = doc
        .elements
        .get(el_idx)
        .and_then(|e| e.node.parent)
        .map(el_id)
        .or_else(|| (doc.document_element == Some(el_idx)).then(|| ROOT_ID.to_string()));
    Some(b.element_node(el_idx, parent))
}

/// Nodes of `tree` whose role and/or accessible name match (`Accessibility.queryAXTree`).
/// `name` and `role` compare exactly (case-sensitive), `None` means "any".
pub fn query_ax_tree<'t>(
    tree: &'t [AxNode],
    name: Option<&str>,
    role: Option<&str>,
) -> Vec<&'t AxNode> {
    tree.iter()
        .filter(|n| !n.ignored)
        .filter(|n| name.is_none_or(|x| n.name == x))
        .filter(|n| role.is_none_or(|x| n.role == x))
        .collect()
}
